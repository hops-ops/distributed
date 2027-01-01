/**
 * The fourth review of the offline command queue (pull request 666). Each test is named
 * for what it proves, and fails as long as its finding is open. They are left out of
 * `npm test`: run them with `OFFLINE_REVIEW=1`.
 */
import assert from 'node:assert/strict';
import test from 'node:test';
import { macrotask } from './fixtures/fake-browser.mjs';
import { CommandWorld, commandPage, kept } from './fixtures/offline-commands.mjs';
import { SAVED } from './fixtures/offline-world.mjs';

const finding = (text) => ({ skip: process.env.OFFLINE_REVIEW === undefined && text });
const turns = async (count) => {
	for (let turn = 0; turn < count; turn += 1) await macrotask();
};
const title = (world) => world.service.rows('ada').todos.get('1').title;
const ran = (world, id = '1') =>
	world.service.ran.filter(({ input }) => input.id === id).map((one) => one.input.title);

/** From now on a database that this page opens is there only once that is called. */
function slowToOpen({ tab }) {
	const { indexedDB } = tab;
	let open;
	const opened = new Promise((done) => (open = done));
	tab.indexedDB = {
		...indexedDB,
		open: (...of) => {
			const request = indexedDB.open(...of);
			const late = {
				get result() {
					return request.result;
				},
				get error() {
					return request.error;
				}
			};
			request.onupgradeneeded = () => late.onupgradeneeded?.();
			request.onerror = () => late.onerror();
			request.onsuccess = () => void opened.then(() => late.onsuccess());
			return late;
		}
	};
	return open;
}

/*
 * I1. A store does not have a command wait for a disk that takes more than 100 ms to open.
 * What the store before has left is noted (`left`), but of an open store only a command
 * that is `behind` another one in the command runtime looks there (`keep`), and nothing is
 * in there of a store that has ended. So the older edit runs after the newer one.
 */
for (const how of ['in the place of the first', 'after the first has ended']) {
	test(
		`an edit that is not kept does not run before an older one on its row, if the next store is opened ${how} and its disk takes 150 ms`,
		finding('I1: what a store has left is overtaken while the next one waits for its disk'),
		async () => {
			const world = new CommandWorld();
			const page = commandPage(world, { user: 'ada' });
			page.render('tasks');
			await world.advance(SAVED);
			world.online = false;
			page.issue('todo.rename', { id: '1', title: 'the older' });
			await world.advance(SAVED);
			assert.equal(kept(world).length, 1);

			const open = slowToOpen(page);
			if (how !== 'in the place of the first') page.offline.destroy();
			page.openOffline('ada');
			world.online = true;
			page.tab.dispatch('online');
			page.issue('secret.write', { id: '1', title: 'the newer' });
			await world.advance(150);
			open();
			await world.advance(30_000);

			assert.equal(page.state.status, 'on', 'nothing has failed');
			assert.deepEqual(kept(world), []);
			assert.equal(ran(world).at(-1), 'the newer', `they ran as: ${ran(world)}`);
			assert.equal(title(world), 'the newer');
		}
	);
}

/*
 * I2. A kept command waits on its own page for one that is not kept and came first, and
 * another tab, which takes it from the disk, knows nothing of that one.
 */
test(
	'another tab does not send an edit before an older one on its row that is on its way and not kept',
	finding('I2: another tab sends a kept command before an older one that is not kept'),
	async () => {
		const world = new CommandWorld();
		const [page, other] = [0, 1].map(() => commandPage(world, { user: 'ada' }));
		page.render('tasks');
		other.render('tasks');
		await world.advance(SAVED);
		// How long each request and each answer takes; only the one that is not kept is slow.
		const legs = [3, 0, 6, 1, 1, 1, 33];
		world.transit = () => legs.shift() ?? 1;
		// The other tab is sending, so it goes on with whatever comes next.
		other.issue('todo.rename', { id: '2', title: 'of the other' });
		await turns(8);
		page.issue('todo.rename', { id: '1', title: 'the first' });
		page.issue('secret.write', { id: '1', title: 'the older' });
		await turns(20);
		page.issue('todo.rename', { id: '1', title: 'the newer' });
		await world.advance(30_000);
		assert.deepEqual(kept(world), []);
		assert.equal(ran(world).at(-1), 'the newer', `they ran as: ${ran(world)}`);
	}
);

/*
 * I3. "At once, as long as the disk was not given it" holds only as long as nothing else
 * ends the preparation of the first one, which waits for the disk.
 */
for (const [what, change] of [
	['the rights of its user have changed', async ({ world, page }) => {
		world.service.role = 'owner';
		void page.refresh('tasks').catch(() => undefined);
		await turns(12);
	}],
	['its store has ended', async ({ page }) => {
		page.offline.destroy();
		await turns(12);
	}]
]) {
	test(
		`a signal ends at once what a disk that does not answer was never given, also if ${what} meanwhile`,
		finding('I3: a signal is heard only after 30 seconds'),
		async () => {
			const world = new CommandWorld();
			const page = commandPage(world, { user: 'ada' });
			page.render('tasks');
			await world.advance(SAVED);
			page.tab.told = () => false;
			page.issue('todo.rename', { id: '1', title: 'given to the disk' });
			await turns(3);
			const gives = new AbortController();
			const { commandId } = page.issue(
				'todo.rename',
				{ id: '2', title: 'never given to it' },
				{ signal: gives.signal }
			);
			await turns(3);
			await change({ world, page });
			gives.abort();
			await turns(20);
			assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_ABORTED');
		}
	);
}
