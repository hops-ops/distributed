/**
 * What the review of the offline command queue (#666) found. Each test states a rule
 * of `src/offline/index.ts` or of the README that the product does not keep, and is
 * skipped with its finding. `OFFLINE_REVIEW=1` runs them all.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CommandWorld, commandPage, kept } from './fixtures/offline-commands.mjs';
import { walk } from './fixtures/offline-commands-walk.mjs';
import { macrotask } from './fixtures/fake-browser.mjs';
import { SAVED } from './fixtures/offline-world.mjs';

const MINUTE = 60_000;
const finding = (text) => ({ skip: process.env.OFFLINE_REVIEW === undefined && text });
const WAITED = finding('F1: what waited behind another command is sent without asking whose session it is');
const ENDED = finding('F2: a command is sent after its store has ended, in the session of whoever is signed in');
const STUCK = finding('F3: a command that is on the disk again after its answer stops the queue of a page for good');
const SWAPPED = finding('F4: of two edits of a row the older one wins if the store ends before the newer one is on the disk');
const MANY = finding('F5: 256 kept commands end every request for a query, also once all of them have run');
const TAKEN = finding('F6: what was taken back is sent by another page, in place of what was issued instead');
const ASKED = finding('F7: a query is asked for once for each kept command that was sent twice');
const MISTOLD = finding('F8: who waits for a command is told that it stays, and signing out has deleted it');
const LATER = finding('F9: signing out on a page that cannot open the database deletes the commands of everybody');
const COPIED = finding('F10: a value of the copy stays on the screen, as confirmed, in a prediction');
const LOST = finding('F11: a page that ends right after an answer leaves neither the command nor its effect');

const reported = [];
globalThis.reportError = (error) => reported.push(error);

const opened = (world, options) => {
	const page = commandPage(world, options);
	page.render('tasks');
	return page;
};
const ran = (world) => world.service.ran.map(({ user, input }) => `${user}: ${input.title}`);
const titles = (world) => kept(world).map(({ input }) => input.title);
const shown = (page) => page.shown('tasks').data?.todos?.map(({ title }) => title);
const turns = async (number) => {
	for (let turn = 0; turn < number; turn += 1) await macrotask();
};

/** The answer to the command that gives a row this title takes long to arrive. */
function slowly(world, title) {
	world.transit = () => 0;
	world.silences = (_query, variables) => {
		if (variables?.input?.title === title) {
			world.transit = () => {
				world.transit = () => 0;
				return 900;
			};
		}
		return false;
	};
}

/** Until the server has run the command that gives a row this title. */
async function hasRun(world, title) {
	for (let turn = 0; turn < 600 && !ran(world).some((one) => one.endsWith(title)); turn += 1) await macrotask();
	assert.ok(ran(world).some((one) => one.endsWith(title)), `${title} has run`);
	await turns(60);
}

/* F1. A page is not told that the cookie is another user's now. */

for (const [store, offline, skip] of [
	['with a store', {}, WAITED],
	['without a store', false, {}]
]) {
	test(`of two commands issued at once the second runs as its user too, ${store}`, skip, async () => {
		const world = new CommandWorld();
		const page = opened(world, { offline });
		await world.advance(SAVED);
		slowly(world, 'one');
		page.issue('todo.rename', { id: '1', title: 'one' });
		page.issue('todo.rename', { id: '2', title: 'two' });
		await hasRun(world, 'one');
		world.session = 'bob';
		await world.advance(SAVED);
		assert.deepEqual(ran(world).filter((one) => one.startsWith('bob')), []);
	});

	test(`so does one that is issued while another page waits for an answer, ${store}`, skip, async () => {
		const world = new CommandWorld();
		const page = opened(world, { offline });
		const other = opened(world, { offline });
		await world.advance(SAVED);
		slowly(world, 'one');
		other.issue('todo.rename', { id: '2', title: 'one' });
		await hasRun(world, 'one');
		page.issue('todo.rename', { id: '1', title: 'two' });
		await turns(60);
		world.session = 'bob';
		await world.advance(SAVED);
		assert.deepEqual(ran(world).filter((one) => one.startsWith('bob')), []);
	});
}

test('one question does not do for all commands that have waited on the disk', WAITED, async () => {
	const world = new CommandWorld();
	const before = opened(world);
	await world.advance(SAVED);
	world.online = false;
	before.issue('todo.rename', { id: '2', title: 'zero' });
	before.issue('todo.rename', { id: '1', title: 'one' });
	before.issue('todo.rename', { id: '2', title: 'two' });
	await world.advance(SAVED);
	await before.close();
	world.online = true;
	slowly(world, 'one');
	opened(world);
	await hasRun(world, 'one');
	world.session = 'bob';
	await world.advance(SAVED);
	assert.deepEqual(ran(world).filter((one) => one.startsWith('bob')), []);
});

/* F2. The store has ended, and the command still goes out. */

for (const [how, ends] of [
	['she has signed out', (page) => page.offline.signOut()],
	['her store was closed', (page) => page.offline.destroy()],
	['somebody else has opened one', (_page, world) => void opened(world, { user: 'bob' })]
]) {
	test(`nothing that waited for a command that is not kept is sent once ${how}`, ENDED, async () => {
		const world = new CommandWorld();
		world.service.write('ada', 'secrets', '1', {});
		const page = opened(world);
		await world.advance(SAVED);
		slowly(world, 'not kept');
		page.issue('secret.write', { id: '1', title: 'not kept' });
		page.issue('todo.rename', { id: '1', title: 'kept' });
		await hasRun(world, 'not kept');
		const ending = ends(page, world);
		world.session = 'bob';
		await world.settle();
		await ending;
		await world.advance(SAVED);
		assert.deepEqual(ran(world), ['ada: not kept']);
	});
}

test('nor one that waited for a credential once she has signed out', ENDED, async () => {
	const world = new CommandWorld();
	let credential;
	const page = opened(world, {
		session: { getAuth: () => credential?.promise ?? { accessToken: 'a token' } }
	});
	await world.advance(SAVED);
	credential = Promise.withResolvers();
	page.issue('todo.rename', { id: '1', title: 'kept' });
	await turns(60);
	assert.deepEqual(titles(world), ['kept']);
	await page.offline.signOut();
	assert.deepEqual(titles(world), [], 'it was deleted');
	world.session = 'bob';
	credential.resolve({ accessToken: 'a token' });
	await world.advance(SAVED);
	assert.deepEqual(ran(world), []);
});

/* F3. A page has heard the answer to a command that is on the disk. */

/** `page` sends what it issues now. */
async function goesOn(world, page) {
	page.issue('todo.rename', { id: '2', title: 'later' });
	await world.advance(10 * MINUTE);
	page.tab.dispatch('visibilitychange');
	page.tab.dispatch('online');
	await world.advance(10 * MINUTE);
	assert.deepEqual(titles(world), []);
	assert.deepEqual(ran(world), ['ada: first', 'ada: later']);
}

test('the queue goes on after a page of another build put its command back and was closed', STUCK, async () => {
	const world = new CommandWorld();
	const old = opened(world);
	const page = opened(world, { build: 'another' });
	await world.advance(SAVED);
	world.online = false;
	old.issue('todo.rename', { id: '1', title: 'first' });
	await world.advance(MINUTE);
	page.tab.dispatch('visibilitychange');
	await world.advance(SAVED);
	// The new page sends it, and the old one cannot read the answer that it is told.
	world.online = true;
	page.tab.dispatch('online');
	await world.advance(200);
	assert.deepEqual([ran(world), titles(world)], [['ada: first'], []]);
	// Its caller waits, so it puts the command back to get the answer itself.
	world.online = false;
	old.tab.dispatch('visibilitychange');
	await world.advance(MINUTE);
	assert.deepEqual(titles(world), ['first']);
	await old.close();
	world.online = true;
	page.tab.dispatch('online');
	await goesOn(world, page);
});

test('the queue goes on after a page crashed between telling an answer and deleting the command', STUCK, async () => {
	const world = new CommandWorld();
	const page = opened(world);
	const other = opened(world);
	await world.advance(SAVED);
	world.online = false;
	other.issue('todo.rename', { id: '1', title: 'first' });
	await world.advance(SAVED);
	page.tab.dispatch('visibilitychange');
	await world.advance(SAVED);
	page.tab.hears = (data) => {
		if (typeof data !== 'string') other.kill();
		return true;
	};
	world.online = true;
	other.tab.dispatch('online');
	await world.settle();
	assert.deepEqual([ran(world), titles(world), other.tab.alive], [['ada: first'], ['first'], false]);
	await goesOn(world, page);
});

test('the author\'s model converges with seed 1346658959: the old page of a deployment puts three back', STUCK, async () => {
	// Two pages, a deployment while there is no network, and the old page is closed.
	await walk(1346658959, 60, reported);
});

/* F5. Bounds of the client that kept commands reach. */

/** Runs with what a page throws in its timers noted, and not thrown at the test. */
async function noting(run) {
	const thrown = new Set();
	const note = (error) => thrown.add(error.message);
	const before = process.listeners('uncaughtException');
	process.removeAllListeners('uncaughtException');
	process.on('uncaughtException', note);
	try {
		await run();
	} finally {
		process.off('uncaughtException', note);
		for (const listener of before) process.on('uncaughtException', listener);
	}
	return [...thrown];
}

for (const many of [255, 256]) {
	test(`a page asks for its queries after ${many} kept commands have run`, many > 255 ? MANY : {}, async () => {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		world.online = false;
		for (let number = 0; number < many; number += 1) {
			page.issue('todo.create', { id: `n${number}`, title: `${number}`, done: 'no' });
		}
		await world.advance(MINUTE);
		const thrown = await noting(async () => {
			world.online = true;
			page.tab.dispatch('online');
			await world.advance(30 * MINUTE);
		});
		assert.deepEqual([kept(world).length, ran(world).length], [0, many]);
		world.service.write('ada', 'todos', '1', { title: 'of another device' });
		await page.refresh('tasks');
		await world.advance(MINUTE);
		assert.equal(shown(page)[0], 'of another device');
		assert.equal(page.shown('tasks').stale, false);
		assert.deepEqual(thrown, []);
	});
}

test('who issues one command too many for a page is told by a code', MANY, async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	world.online = false;
	const calls = Array.from({ length: 257 }, (_, number) =>
		page.issue('todo.create', { id: `n${number}`, title: `${number}`, done: 'no' })
	);
	await world.advance(MINUTE);
	const outcome = page.outcomes.get(calls.at(-1).commandId);
	assert.equal(typeof outcome, 'string', `${outcome}`);
});

/* Not a finding in the product: no other test notices when this is left out. */

for (const code of ['COMMAND_EXPIRED', 'COMMAND_ID_REUSE']) {
	test(`the queries of a command of unknown outcome are asked for again: ${code}`, async () => {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		world.service.fails = () => code;
		const before = page.requests.length;
		const { commandId } = page.issue('todo.rename', { id: '1', title: 'unknown' });
		await world.advance(MINUTE);
		assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS');
		assert.deepEqual(page.requests.slice(before), ['Client_todo_rename', 'tasks']);
	});
}

/* F6. Two pages have a command, and its caller takes it back in one. */

test('a command that was taken back is not sent, and what replaces it is', TAKEN, async () => {
	const world = new CommandWorld();
	const other = opened(world);
	const page = opened(world);
	await world.advance(SAVED);
	world.online = false;
	// Something before it, so that it is not marked as sent.
	other.issue('todo.rename', { id: '2', title: 'before' });
	await world.advance(SAVED);
	const gives = new AbortController();
	const { commandId } = page.issue('todo.rename', { id: '1', title: 'taken back' }, { signal: gives.signal });
	await world.advance(SAVED);
	other.tab.dispatch('visibilitychange');
	await world.advance(SAVED);
	gives.abort();
	await world.advance(SAVED);
	assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_ABORTED');
	page.issue('todo.rename', { id: '1', title: 'instead' }, { commandId });
	await world.advance(SAVED);
	assert.deepEqual(titles(world), ['before', 'instead']);
	await page.close();
	world.online = true;
	other.tab.dispatch('online');
	await world.advance(10 * MINUTE);
	assert.deepEqual(ran(world), ['ada: before', 'ada: instead']);
});

/* F7. Requests. */

test('a query is asked for at most 24 times in ten minutes while a long queue is sent', ASKED, async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	world.online = false;
	for (let number = 0; number < 100; number += 1) {
		page.issue('todo.create', { id: `n${number}`, title: `${number}`, done: 'no' });
	}
	await world.advance(MINUTE);
	// Each of them fails once, as behind a server that is overloaded.
	let asked = 0;
	world.service.fails = () => ((asked += 1) % 2 === 1 ? 'INTERNAL' : undefined);
	const before = page.requests.length;
	world.online = true;
	page.tab.dispatch('online');
	await world.advance(10 * MINUTE);
	const requests = page.requests.slice(before).filter((query) => query === 'tasks').length;
	assert.ok(requests <= 24, `${requests} requests, for ${ran(world).length} commands`);
});

/* F10. Predictions over the copy. */

test('nothing of the copy is left once the server has answered, in a prediction either', COPIED, async () => {
	const world = new CommandWorld();
	const before = opened(world);
	await world.advance(SAVED);
	await before.close();
	world.service.write('ada', 'todos', '1', { title: 'of another device' });
	world.online = false;
	const page = opened(world);
	await world.advance(SAVED);
	page.issue('todo.cheer', { id: '1', title: 'cheered' });
	await world.advance(SAVED);
	assert.deepEqual([shown(page)[0], page.state.unconfirmed], ['ada/todos/1!', true]);
	// The server answers queries, and cannot run the command.
	world.service.fails = () => 'INTERNAL';
	world.online = true;
	page.tab.dispatch('online');
	await world.advance(10 * MINUTE);
	const { stale, status } = page.shown('tasks');
	assert.deepEqual([stale, status, page.state.unconfirmed], [false, 'ready', false]);
	assert.equal(shown(page)[0], 'of another device!');
});

/* F4 and F8. The store ends while a command is on its way to the disk. */

for (const [how, ends] of [
	['another store is opened', (page) => page.openOffline('ada')],
	['the store is closed, and one is opened on the next visit', async (page, world) => {
		page.offline.destroy();
		await world.advance(SAVED);
		await page.close();
		opened(world);
	}]
]) {
	test(`the last of two edits is what stays if ${how} right after them`, SWAPPED, async () => {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		page.issue('todo.rename', { id: '1', title: 'older' });
		await turns(1);
		page.issue('todo.rename', { id: '1', title: 'newer' });
		await turns(1);
		await ends(page, world);
		await world.advance(2 * MINUTE);
		assert.deepEqual(titles(world), []);
		assert.deepEqual(ran(world), ['ada: older', 'ada: newer']);
	});
}

test('who waits for a command that was never sent hears so as she signs out', MISTOLD, async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	world.online = false;
	const { commandId } = page.issue('todo.rename', { id: '1', title: 'never sent' });
	await turns(1);
	await page.offline.signOut();
	await world.advance(MINUTE);
	assert.deepEqual(titles(world), []);
	assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_ABORTED');
});

/* F11. Between the answer and the copy. */

test('a command that was shown and has run is not gone from the copy of the next visit', LOST, async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	const { commandId } = page.issue('todo.rename', { id: '1', title: 'renamed' });
	await world.settle();
	assert.deepEqual(page.outcomes.get(commandId), { id: '1', title: 'renamed' });
	assert.equal(shown(page)[0], 'renamed');
	await page.close();
	world.online = false;
	const next = opened(world);
	await world.advance(SAVED);
	assert.equal(shown(next)[0], 'renamed');
});

/* F9. A page of an earlier version signs out. */

test('signing out deletes the commands of one user, and reports them, whatever version has them', LATER, async () => {
	const world = new CommandWorld();
	const ada = opened(world);
	await world.advance(SAVED);
	world.online = false;
	ada.issue('todo.rename', { id: '1', title: 'of ada' });
	await world.advance(SAVED);
	await ada.close();
	world.online = true;
	world.session = 'bob';
	const later = world.profile.tab().indexedDB.open('distributed-offline:', 99);
	await world.settle();
	later.result.onversionchange = () => later.result.close();
	const bob = opened(world);
	await world.advance(SAVED);
	assert.equal(bob.state.reason, 'storage-failed');
	assert.deepEqual(titles(world), ['of ada']);
	reported.length = 0;
	await bob.offline.signOut();
	assert.ok(titles(world)?.includes('of ada') || reported.length > 0, 'it is gone, and nobody was told');
});
