/**
 * The fifth review of the offline command queue (pull request 666). Each test is named for
 * what it proves. J1 to J4 fail at b82218d46, and are left out of `npm test`: run them with
 * `OFFLINE_REVIEW=1`. The last one holds, and is for a fault that no other test notices.
 */
import assert from 'node:assert/strict';
import test from 'node:test';
import { macrotask } from './fixtures/fake-browser.mjs';
import { CommandWorld, commandPage, kept, slowly } from './fixtures/offline-commands.mjs';
import { SAVED } from './fixtures/offline-world.mjs';

const finding = (name) =>
	process.env.OFFLINE_REVIEW === undefined ? { skip: `finding ${name} of the fifth review` } : {};
const turns = async (count) => {
	for (let turn = 0; turn < count; turn += 1) await macrotask();
};
const ran = (world) => world.service.ran.map(({ input }) => input.title);

/**
 * A page with a store, which has loaded no code of commands yet. The first command that it
 * issues has that loaded: it is there once `loaded` is called.
 */
async function firstCommand() {
	const world = new CommandWorld();
	let there = false;
	world.loads = async () => {
		while (!there) await macrotask();
		return true;
	};
	const page = commandPage(world, { user: 'ada' });
	page.render('tasks');
	await world.advance(SAVED);
	return { world, page, loaded: () => void (there = true) };
}

/*
 * J1 and J2, new with this round; both hold at 24da0ec37. The first command of a page goes
 * through the queue of its store, and once its code is loaded through that of the store
 * which is open by then (`sendCommand` is entered again). So two queues have an entry for
 * it, and both go by the same `PageCommand`, of which only the second is the `queue`.
 *
 * J1. The second has its answer, and tells the first. But that (`#stopped`) finds that it is
 * closed and the command `kept`, by the other one, and takes that for its own: it replaces
 * the rejection with `REPLICA_COMMAND_OUTCOME_PENDING`. The second takes its caller for
 * told, and reports nothing. The edit is gone, and the application waits for it.
 */
for (const how of ['another store takes its place', 'it ends, and another one is opened']) {
	test(
		`that the server has rejected a command is told to somebody, if its store is open as it is issued, and before the code of commands is loaded ${how}`,
		finding('J1'),
		async (t) => {
			const reported = [];
			const { reportError } = globalThis;
			globalThis.reportError = ({ commandId, code }) => reported.push([commandId, code]);
			t.after(() => (globalThis.reportError = reportError));
			const { world, page, loaded } = await firstCommand();

			const { commandId } = page.issue('todo.rename', { id: '1', title: 'refuse this' });
			if (how.startsWith('it ends')) page.offline.destroy();
			page.openOffline('ada');
			await turns(5);
			loaded();
			await world.advance(60_000);

			assert.equal(page.state.status, 'on');
			assert.deepEqual(kept(world), [], 'nothing is pending');
			assert.deepEqual(ran(world), []);
			const heard = [
				page.outcomes.get(commandId),
				...reported.filter(([id]) => id === commandId).map(([, code]) => code)
			];
			assert.ok(heard.includes('REPLICA_COMMAND_REJECTED'), `all that is told: ${heard}`);
		}
	);
}

/*
 * J2. The same two queues. The signal of its caller aborts as it is on its way. The first
 * (`#giveUp`) has nothing on the disk, and notes of the shared command that it is not
 * `kept`. So `sendCommand` takes it out of the order of the page, while the second queue
 * still sends it: the next command on its row waits for nothing.
 */
test(
	'the next edit of a row waits for a kept one that is on its way and whose caller has given it up, also if another store was opened before its code was loaded',
	finding('J2'),
	async () => {
		const { world, page, loaded } = await firstCommand();
		const gives = new AbortController();
		world.transit = (way) => (way === 'there' ? 80 : 0);
		const older = page.issue('todo.rename', { id: '1', title: 'older' }, { signal: gives.signal });
		page.openOffline('ada');
		await turns(5);
		loaded();
		await turns(40);
		assert.equal(page.sent.length, 1, 'it is on its way');
		gives.abort();
		await turns(5);
		world.transit = () => 0;
		const newer = page.issue('secret.write', { id: '1', title: 'newer' });
		await world.advance(60_000);

		assert.equal(page.outcomes.get(older.commandId), 'REPLICA_COMMAND_OUTCOME_PENDING');
		assert.equal(typeof page.outcomes.get(newer.commandId), 'object', 'it has run');
		assert.deepEqual(ran(world), ['older', 'newer']);
	}
);

/*
 * J3, new with this round: at 24da0ec37 its caller gets the receipt. `commandFailure` knows
 * which codes say that a command did not run, and `REPLICA_COMMAND_QUEUE_FULL` ("was never
 * kept") is not among them. A command that was sent before there was a store, and is
 * prepared again for other rights, is offered to the queue, which has 256 of an earlier visit.
 */
test(
	'nobody hears that the queue was full for a command that has run',
	finding('J3'),
	async () => {
		const world = new CommandWorld();
		const before = commandPage(world, { user: 'ada' });
		before.render('tasks');
		await world.advance(SAVED);
		world.online = false;
		for (let n = 0; n < 256; n += 1) before.issue('todo.rename', { id: '2', title: `${n}` });
		await world.advance(SAVED);
		assert.equal(kept(world).length, 256);
		await before.close();

		world.online = true;
		const page = commandPage(world, { user: 'ada', offline: false });
		page.render('tasks');
		await world.advance(SAVED);
		world.transit = (way) => (way === 'there' ? 0 : 60);
		const { commandId } = page.issue('todo.rename', { id: '1', title: 'sent at once' });
		await turns(8);
		assert.deepEqual(ran(world), ['sent at once']);
		page.openOffline('ada');
		world.service.role = 'owner';
		world.transit = () => 0;
		page.refresh('tasks').catch(() => undefined);
		await world.advance(5_000);

		const heard = page.outcomes.get(commandId);
		assert.notEqual(heard, 'pending');
		assert.notEqual(heard, 'REPLICA_COMMAND_QUEUE_FULL');
	}
);

/*
 * J4, new with the PR, and the same at 24da0ec37. The README has one exception to the order:
 * a command that was sent before the page had read the disk. A command has its turn before
 * it asks for a credential (`dispatchPrepared`), and is not asked again after that. So this
 * one is sent after the disk was read, and before what was found there.
 */
test(
	'an edit that is not kept, and waits for its credential while the disk is read is sent after what is found there on its row',
	finding('J4'),
	async () => {
		const world = new CommandWorld();
		const before = commandPage(world, { user: 'ada' });
		before.render('tasks');
		await world.advance(SAVED);
		world.online = false;
		before.issue('todo.rename', { id: '1', title: 'of the last visit' });
		await world.advance(SAVED);
		await before.close();

		world.online = true;
		const { clock } = world.profile;
		let takes = 0;
		const getAuth = () =>
			takes === 0 ? {} : new Promise((done) => clock.setTimeout(() => done({}), takes));
		const page = commandPage(world, { user: 'ada', offline: false, session: { getAuth } });
		page.render('tasks');
		await world.advance(SAVED);
		slowly(page, clock);
		page.slow = 150;
		takes = 200;
		page.openOffline('ada');
		page.issue('secret.write', { id: '1', title: 'of this one' });
		await world.advance(160);
		assert.equal(page.state.status, 'on', 'the disk has been read');
		assert.equal(page.sent.length, 0, 'and nothing was sent');
		await world.advance(60_000);

		assert.deepEqual(ran(world), ['of the last visit', 'of this one']);
	}
);

/*
 * It holds. But if the queue goes on at once (`#pass` without `await … change`) instead of
 * waiting for the one ahead, every other test passes, the model too: there an answer takes
 * a few turns. Here it takes ten seconds, in which the page would do nothing but read the disk.
 */
test('while the queue waits for the answer to one that is not kept, it leaves the disk alone', async () => {
	const world = new CommandWorld();
	const { clock } = world.profile;
	const page = commandPage(world, { user: 'ada' });
	page.render('tasks');
	await world.advance(SAVED);
	const late = () =>
		new ReadableStream({
			start(body) {
				clock.setTimeout(() => {
					body.enqueue(new TextEncoder().encode('{}'));
					body.close();
				}, 10_000);
			}
		});
	world.answers = (query) => (query === 'Client_secret_write' ? new Response(late()) : undefined);
	page.issue('secret.write', { id: '1', title: 'not kept' });
	const { commandId } = page.issue('todo.rename', { id: '1', title: 'behind it' });
	await world.advance(1_000);
	assert.equal(kept(world).length, 1);
	const { length } = world.profile.durabilities;
	await world.advance(8_000);

	assert.deepEqual(ran(world), [], 'it still waits');
	assert.ok(world.profile.durabilities.length - length < 5, 'it asks for the disk again and again');
	await world.advance(30_000);
	assert.equal(typeof page.outcomes.get(commandId), 'object');
	assert.deepEqual(kept(world), []);
});
