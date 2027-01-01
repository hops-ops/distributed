/**
 * What the second review of the offline command queue (#666) found. Each test states a
 * rule of `src/offline/index.ts` or of the README that the product does not keep yet, and
 * is skipped with its finding: `OFFLINE_REVIEW=1 node --test
 * tests/offline-commands-review-2.test.mjs` runs them.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CommandWorld, commandPage, kept } from './fixtures/offline-commands.mjs';
import { macrotask } from './fixtures/fake-browser.mjs';
import { SAVED } from './fixtures/offline-world.mjs';

const MINUTE = 60_000;

globalThis.reportError = () => undefined;

const finding = (text) => ({ skip: process.env.OFFLINE_REVIEW === undefined && text });
const titles = (world) => kept(world).map(({ input }) => input.title);

/* G1. One request after the other, without a pause, as long as both commands wait. */

for (const query of ['tasks', 'undone']) {
	test(`a page asks for its live query "${query}" in turn while one command waits and another is not projected yet`,
		finding('G1: an accepted command makes a new list of predictions of every answer'),
		async () => {
			const world = new CommandWorld();
			const page = commandPage(world);
			page.render(query, { live: true });
			await world.advance(SAVED);
			// The projector of the service is behind.
			world.service.lags = true;
			page.issue('todo.add', { id: 'n', title: 'new', done: 'no' });
			await world.advance(100);
			// Of a row that is not on this page; and the server fails to run it, so it waits.
			world.service.fails = (name) => (name === 'todo.rename' ? 'INTERNAL' : undefined);
			// More than it has any reason for: it is stopped then, or it would not end.
			let asked = 0;
			world.loses = () => void ((asked += 1) > 30 && page.tab.kill());
			page.issue('todo.rename', { id: 'gone', title: 'edited' });
			await world.settle();
			assert.ok(asked <= 30, 'more than 30 requests, and no time has passed');
		}
	);
}

/* G2. The older of two edits of a row wins, as F4, with more than one still to be written. */

for (const [how, ends] of [
	['another store is opened', () => undefined],
	['the store is closed and opened again', (page) => page.offline.destroy()]
]) {
	test(`the last of five edits of a row is what stays if ${how} before it`,
		finding('G2: a store does not wait for what the one before has still to write'),
		async () => {
			const world = new CommandWorld();
			const page = commandPage(world);
			page.render('tasks');
			await world.advance(SAVED);
			const edit = (title) => page.issue('todo.rename', { id: '1', title });
			for (const title of ['first', 'second', 'third', 'fourth']) edit(title);
			ends(page);
			page.openOffline('ada');
			edit('last');
			await world.advance(2 * MINUTE);
			assert.deepEqual(titles(world), []);
			assert.deepEqual(
				world.service.ran.map(({ input }) => input.title),
				['first', 'second', 'third', 'fourth', 'last']
			);
		}
	);
}

/* G3. Every page, with a store or without one. */

for (const [store, offline, name, more] of [
	['without a store', false, 'todo.create', { done: 'no' }],
	['with a store, if it is not one to keep', {}, 'secret.write', {}]
]) {
	test(`a page whose user has other rights now is not refused for ever, ${store}`,
		finding('G3: of SESSION_CHANGED only the queries on the same tables hear'),
		async () => {
			const world = new CommandWorld();
			const page = commandPage(world, { offline });
			// It shows none of the tables that the command changes.
			page.render('external');
			await world.advance(SAVED);
			world.service.role = 'owner';
			for (let number = 1; number <= 5; number += 1) {
				page.issue(name, { id: `n${number}`, title: `${number}`, ...more });
				await world.advance(MINUTE);
			}
			assert.ok(world.service.ran.length > 0, [...page.outcomes.values()].join());
		}
	);
}

/* G4. A page that began while the server was not well. */

test('the commands of the visit before are sent, though the first request was answered with a 503',
	finding('G4: a page whose first request got a 503 never asks again, and prepares nothing'),
	async () => {
		const world = new CommandWorld();
		const before = commandPage(world);
		before.render('tasks');
		await world.advance(SAVED);
		world.online = false;
		before.issue('todo.create', { id: 'n', title: 'kept', done: 'no' });
		await world.advance(SAVED);
		await before.close();
		Object.assign(world, { online: true, failing: true });
		const page = commandPage(world);
		page.render('tasks');
		await world.advance(SAVED);
		world.failing = false;
		await world.advance(10 * MINUTE);
		page.tab.dispatch('online');
		page.tab.dispatch('visibilitychange');
		await world.advance(10 * MINUTE);
		assert.deepEqual(titles(world), []);
	}
);

/* G5. The disk takes what it is given, and does not answer any more. */

const hangs = (page) => {
	const store = new Proxy({}, { get: () => () => ({}) });
	for (const connection of page.tab.connections) connection.transaction = () => ({ objectStore: () => store });
};

for (const [what, gives] of [
	['whose caller gives up', (_page, signal) => signal.abort()],
	['whose store is closed', (page) => page.offline.destroy()]
]) {
	test(`a command ${what} does not wait for a disk that does not answer`,
		finding('G5: nothing bounds the wait for the disk, as it does when the store opens'),
		async () => {
			const world = new CommandWorld();
			const page = commandPage(world);
			page.render('tasks');
			await world.advance(SAVED);
			hangs(page);
			const signal = new AbortController();
			page.issue('todo.create', { id: 'n', title: 'new', done: 'no' }, { signal: signal.signal });
			await world.advance(SAVED);
			gives(page, signal);
			await world.advance(10 * MINUTE);
			assert.notDeepEqual([...page.outcomes.values()], ['pending']);
		}
	);
}

/* G7. A store that ends, and nobody else hears what it leaves. */

test('the other tab sends what a store that ends has on the disk, at whatever moment that is',
	finding('G7: a store that ends with a command on the disk does not tell the other tabs'),
	async () => {
		const left = [];
		for (let moment = 0; moment < 40; moment += 1) {
			const world = new CommandWorld();
			const [other, page] = [commandPage(world), commandPage(world)];
			other.render('tasks');
			page.render('tasks');
			await world.advance(SAVED);
			page.issue('todo.create', { id: 'n', title: 'new', done: 'no' });
			for (let turn = 0; turn < moment; turn += 1) await macrotask();
			page.offline.destroy();
			await world.advance(5 * MINUTE);
			assert.equal(other.state.status, 'on');
			if (world.service.ran.length === 0) left.push(moment);
		}
		assert.deepEqual(left, [], 'never sent, though a tab of the same user is open');
	}
);

/* G8. The caller hears of a refusal before the disk does. */

test('a command that was told as refused is not sent again unless its user issues it again',
	finding('G8: a refusal is told before it is on the disk'),
	async () => {
		const world = new CommandWorld();
		world.service.role = 'guest';
		const page = commandPage(world);
		page.render('tasks');
		await world.advance(SAVED);
		let told;
		page.issue('todo.create', { id: 'n', title: 'new', done: 'no' }).catch(({ code }) => {
			told = code;
			// The application loads the page anew as it hears that.
			page.tab.kill();
		});
		await world.advance(MINUTE);
		assert.equal(told, 'REPLICA_COMMAND_REJECTED');
		// She has the role by then.
		world.service.role = 'member';
		commandPage(world).render('tasks');
		await world.advance(MINUTE);
		assert.deepEqual(world.service.ran, []);
	}
);
