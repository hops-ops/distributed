/**
 * Commands that are issued while the offline store is open: each rule about them in
 * `src/offline/index.ts`, one at a time. `offline-commands-model.test.mjs` has them in
 * any order of events, and `browser/offline-commands.mjs` against the Rust origin.
 */
import assert from 'node:assert/strict';
import { getEventListeners } from 'node:events';
import { test } from 'node:test';
import { CommandWorld, REPLAYS_MS, commandPage, kept, schemaHash, slowly } from './fixtures/offline-commands.mjs';
import { commandCaller } from '../dist/replica/command-runtime/lib/sent.js';
import { PageCommand, PageOrder, commandFailure } from '../dist/replica/command-runtime/lib/order.js';
import { ReplicaCommandContractError } from '../dist/replica/commands/errors.js';
import { ReplicaCommandRuntimeError } from '../dist/replica/command-runtime/errors.js';
import { assertCommandSession, commandSession } from '../dist/replica/command-runtime/lib/session.js';
import { DAYS, deferred, macrotask } from './fixtures/fake-browser.mjs';
import { ASKED, DATABASE, HOUR, LIFETIME, SAVED, sessionOf } from './fixtures/offline-world.mjs';

const MINUTE = 60_000;
const ONE = Object.freeze({ id: '1', title: 'ONE' });
const TWO = Object.freeze({ id: '2', title: 'TWO' });
const OLD = ['ada/todos/1', 'ada/todos/2'];
const PENDING = 'REPLICA_COMMAND_OUTCOME_PENDING';
const ABORTED = 'REPLICA_COMMAND_ABORTED';

/** What `reportError` is given, which is what a browser shows of an unhandled error. */
const reported = [];
globalThis.reportError = (error) => reported.push(error);
/** What was reported since this was called last, as its codes. */
const reports = () => reported.splice(0).map(({ code, message }) => code ?? message);

const titles = (page, query = 'tasks') =>
	page.shown(query).data?.todos.map(({ title }) => title);
const ids = (commands) => commands.map((command) => command.commandId);
/** The commands that left a page, without the questions for one. */
const commands = ({ sent }) => sent.filter(({ name }) => name !== 'status');

function opened(world, options) {
	const page = commandPage(world, options);
	page.render('tasks');
	return page;
}

/** The world after ada has seen her tasks, and her page, without a network. */
async function disconnected(world = new CommandWorld()) {
	const page = opened(world);
	page.render('undone');
	await world.advance(SAVED);
	assert.deepEqual(titles(page), OLD);
	page.leave('undone');
	world.online = false;
	return { world, page };
}

/** She issues commands without a network, and leaves. */
async function left(...issued) {
	const { world, page } = await disconnected();
	const calls = issued.map(([name, input]) => page.issue(name, input));
	await world.advance(SAVED);
	await page.close();
	reports();
	return { world, calls };
}

/** There is a network again, and the browser says so. */
async function connected(world, ...pages) {
	world.online = true;
	for (const page of pages) page.tab.dispatch('online');
	await world.advance(SAVED);
}

/** Nothing is kept or predicted, and each page shows what the server would answer. */
function converged(world, ...pages) {
	assert.deepEqual(kept(world), []);
	for (const page of pages) {
		for (const query of page.queries) {
			const { data, complete } = page.shown(query);
			assert.equal(complete, true);
			const session = sessionOf(page.replica.scope) ?? page.user;
			assert.deepEqual(data, world.service.resolve(session, query).data);
		}
	}
}

/* 1. A command is kept, its prediction is shown, and both survive a reload. */

test('a command without a network is shown at once and kept, its id, name and input alone', async () => {
	const { world, page } = await disconnected();
	const renamed = page.issue('todo.rename', ONE);
	const created = page.issue('todo.create', { title: 'new', done: 'no' });
	assert.deepEqual(titles(page), ['new', 'ONE', OLD[1]], 'in the same turn');
	await world.advance(SAVED);
	assert.deepEqual(
		kept(world).map(({ order, commandId, user, name, input }) => [order, commandId, user, name, input]),
		[
			[1, renamed.commandId, 'ada', 'todo.rename', ONE],
			[2, created.commandId, 'ada', 'todo.create', created.input]
		]
	);
	assert.match(created.input.id, /^[0-9a-f-]{36}$/, 'what was generated for it too');
	assert.doesNotMatch(JSON.stringify(kept(world)), /mutation|extensions|schemaHash/);
	assert.deepEqual([...page.outcomes.values()], ['pending', 'pending']);
});

test('a page that is loaded again shows it, and sends it under its own id', async () => {
	const { world, calls } = await left(
		['todo.rename', ONE],
		['todo.create', { title: 'new', done: 'no' }]
	);
	for (let visits = 0; visits < 2; visits += 1) {
		const page = opened(world);
		await world.advance(SAVED);
		assert.deepEqual(titles(page), ['new', 'ONE', OLD[1]]);
		assert.equal(page.shown('tasks').data.todos[0].id, calls[1].input.id);
		assert.equal(page.state.unconfirmed, true);
		assert.equal(page.replica.scope, undefined, 'the copy is no authority');
		await page.close();
	}
	const page = opened(world);
	await world.advance(SAVED);
	await connected(world, page);
	assert.deepEqual(ids(commands(page)), ids(calls));
	assert.deepEqual(ids(world.service.ran), ids(calls));
	assert.deepEqual(titles(page), ['new', 'ONE', OLD[1]]);
	converged(world, page);
	assert.deepEqual(reports(), []);
});

test('so does one that has its commands later than its store', async () => {
	const { world } = await left(['todo.rename', ONE]);
	let create;
	const page = opened(world, { late: (commands) => (create = commands) });
	await world.advance(SAVED);
	assert.deepEqual(titles(page), OLD);
	create();
	await world.advance(SAVED);
	assert.deepEqual(titles(page), ['ONE', OLD[1]]);
	await connected(world, page);
	converged(world, page);
});

test('predictions stay in the order of issue, also as more of the copy is shown', async () => {
	const { world } = await left(['todo.rename', ONE], ['todo.rename', TWO]);
	const page = opened(world);
	await world.advance(SAVED);
	page.issue('todo.rename', { id: '1', title: 'later' });
	await world.advance(SAVED);
	assert.deepEqual(titles(page), ['later', 'TWO']);
	// Each row of the copy may change a prediction, so all are prepared again.
	page.render('undone');
	await world.advance(SAVED);
	for (const query of ['tasks', 'undone']) assert.deepEqual(titles(page, query), ['later', 'TWO']);
	await connected(world, page);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE', 'TWO', 'later']);
	converged(world, page);
});

test('also if one is issued just as the others are prepared again', async () => {
	for (let turns = 0; turns < 60; turns += 1) {
		const { world } = await left(['todo.cheer', { id: '1', title: `${OLD[0]}!` }]);
		const page = opened(world);
		await world.advance(SAVED);
		page.render('undone');
		for (let turn = 0; turn < turns; turn += 1) await (turn % 6 === 5 ? macrotask() : undefined);
		page.issue('todo.rename', { id: '1', title: 'later' });
		await world.advance(SAVED);
		for (const query of ['tasks', 'undone']) {
			assert.deepEqual(titles(page, query), ['later', OLD[1]], `after ${turns}`);
		}
	}
});

test('a prediction that is computed from a row is there as soon as the row is', async () => {
	const { world } = await left(['todo.cheer', { id: '1', title: `${OLD[0]}!` }]);
	const page = commandPage(world);
	page.render('secrets');
	await world.advance(SAVED);
	assert.equal(page.shown('secrets').complete, false, 'it is not stored');
	page.render('tasks');
	await world.advance(SAVED);
	assert.deepEqual(titles(page), [`${OLD[0]}!`, OLD[1]]);
	await connected(world, page);
	converged(world, page);
});

test('a page that was opened without a network takes commands as soon as one request was lost', async () => {
	const { world } = await left();
	const page = opened(world);
	page.render('undone');
	await world.settle();
	page.issue('todo.finish', { id: '1', done: 'yes' });
	assert.deepEqual(titles(page, 'undone'), [OLD[1]], 'computed from the copy');
	await connected(world, page);
	assert.equal(page.outcomes.values().next().value.done, 'yes');
	converged(world, page);
});

test('a command is taken before the store has opened, and waits for those of before', async () => {
	const { world } = await left(['todo.rename', ONE]);
	world.online = true;
	const page = opened(world, { offline: false });
	await world.settle();
	world.online = false;
	page.openOffline('ada');
	const call = page.issue('todo.rename', { id: '1', title: 'later' });
	await world.advance(SAVED);
	assert.equal(titles(page)[0], 'later', 'the last prediction is above the others');
	await connected(world, page);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE', 'later']);
	assert.equal(page.outcomes.get(call.commandId).title, 'later');
	converged(world, page);
});

test('a page that has just begun knows nobody, and its command is refused as without a store', async () => {
	const { world } = await left(['todo.rename', ONE]);
	const page = opened(world);
	page.issue('todo.rename', TWO);
	await world.advance(SAVED);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_AUTHORITY_UNAVAILABLE']);
	page.issue('todo.rename', TWO);
	await world.advance(SAVED);
	assert.deepEqual(kept(world).map(({ input }) => input.title), ['ONE', 'TWO']);
});

test('so does one that shows a copy, once its credential is another', async () => {
	const { world } = await left(['todo.rename', ONE]);
	const page = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(titles(page), ['ONE', OLD[1]]);
	page.replica.invalidateAuthorization();
	page.issue('todo.rename', TWO);
	await world.advance(SAVED);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_AUTHORITY_UNAVAILABLE']);
	assert.doesNotMatch(JSON.stringify(page.shown('tasks')), /ada|ONE/);
	assert.deepEqual(kept(world).map(({ input }) => input.title), ['ONE']);
});

test('a page that reads the disk as the answer comes does not show the prediction again', async () => {
	// Rejected, which is recorded, and refused, which leaves it to its user.
	for (const fails of [undefined, () => 'FORBIDDEN']) {
		for (let turns = 0; turns < 60; turns += 1) {
			const { world, page } = await disconnected();
			const title = fails === undefined ? 'refuse' : 'ONE';
			page.issue('todo.rename', { id: '1', title });
			const pages = [page, opened(world)];
			await world.advance(SAVED);
			const seen = pages.map((each) => {
				const shown = [];
				each.watch('tasks').subscribe(() => shown.push(titles(each)?.[0]));
				return shown;
			});
			if (fails !== undefined) world.service.fails = fails;
			world.online = true;
			page.tab.dispatch('online');
			for (let turn = 0; turn < turns; turn += 1) await macrotask();
			for (const { tab } of pages) tab.dispatch('visibilitychange');
			await world.advance(SAVED);
			for (const shown of seen) {
				const changes = shown.filter((each, at) => each !== shown[at - 1]);
				assert.deepEqual(changes, [title, OLD[0]], `read after ${turns}`);
			}
			assert.equal(pages.flatMap(commands).length, 1, 'nor send it again');
			reports();
		}
	}
});

test('one that another page has kept stays where it is, whoever issues it again', async () => {
	const { world, page } = await disconnected();
	const other = opened(world);
	await world.advance(SAVED);
	// The other page has not heard of it.
	other.tab.hears = () => false;
	const { commandId } = page.issue('todo.rename', ONE);
	page.issue('todo.rename', TWO);
	await world.advance(SAVED);
	other.issue('todo.rename', ONE, { commandId });
	await world.advance(SAVED);
	assert.deepEqual(kept(world).map(({ input }) => input.title), ['ONE', 'TWO']);
	await connected(world, page, other);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE', 'TWO']);
	assert.deepEqual([...other.outcomes.values()].map(({ title }) => title), ['ONE']);
	converged(world, page, other);
});

test('only a command on tables that may be stored is kept', async () => {
	const { world, page } = await disconnected();
	page.issue('secret.write', { id: '1s', title: 'SECRET' });
	await world.advance(SAVED);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
	assert.doesNotMatch(world.profile.rawText(), /SECRET/);
	await page.close();
	// Nor is it sent for a user that no server has named yet.
	const later = opened(world);
	await world.advance(SAVED);
	later.issue('secret.write', { id: '1s', title: 'SECRET' });
	await world.settle();
	assert.deepEqual([...later.outcomes.values()], ['REPLICA_COMMAND_AUTHORITY_UNAVAILABLE']);
	assert.doesNotMatch(world.profile.rawText(), /SECRET/);
	later.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.equal(kept(world).length, 1);
});

test('with a network a command is sent at once, and leaves nothing on the disk', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	const { length } = page.requests;
	page.issue('todo.rename', ONE);
	await world.advance(MINUTE);
	assert.equal([...page.outcomes.values()][0].title, 'ONE');
	// It asks nothing before, and no query after.
	assert.deepEqual(page.requests.slice(length), ['Client_todo_rename']);
	converged(world, page);
});

test('one that is not kept goes after those on its row, unless the store ends first', async () => {
	const secret = { id: '1', title: 'secret' };
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	page.issue('todo.rename', ONE);
	page.issue('secret.write', secret);
	await world.advance(SAVED);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE', 'secret']);
	for (const end of ['connected', 'destroyed']) {
		world.online = false;
		page.issue('todo.rename', ONE);
		const call = page.issue('secret.write', secret, { transportRetries: 1 });
		await world.advance(SAVED);
		assert.equal(page.outcomes.get(call.commandId), 'pending');
		if (end === 'destroyed') page.offline.destroy();
		await connected(world, page);
		const outcome = page.outcomes.get(call.commandId);
		assert.equal(outcome.title ?? outcome, end === 'connected' ? 'secret' : ABORTED);
	}
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE', 'secret', 'ONE', 'secret']);
});

test('a disk that fails ends the store, and the command is sent as without one', async () => {
	const { world, page } = await disconnected();
	world.online = true;
	world.profile.fail.put = new DOMException('no', 'QuotaExceededError');
	page.issue('todo.rename', ONE);
	await world.settle();
	assert.equal(page.state.reason, 'storage-failed');
	assert.equal([...page.outcomes.values()][0].title, 'ONE');
	assert.deepEqual(ids(world.service.ran), [...page.outcomes.keys()]);
});

/* 2. One at a time, in order, each with its own id. */

test('commands are sent one at a time, in the order of issue', async () => {
	const { world } = await left(['todo.rename', ONE], ['todo.rename', TWO]);
	const page = opened(world);
	await world.advance(SAVED);
	page.issue('todo.rename', { id: '1', title: 'three' });
	let under = 0;
	let most = 0;
	world.transit = (leg) => {
		under += leg === 'there' ? 1 : -1;
		most = Math.max(most, under);
		return 3;
	};
	page.leave('tasks');
	await connected(world, page);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE', 'TWO', 'three']);
	assert.equal(most, 1);
	assert.deepEqual(kept(world), []);
});

test('one on the same row that was sent before there was a store goes first', async () => {
	const world = new CommandWorld();
	const page = opened(world, { offline: false });
	await world.advance(SAVED);
	world.transit = () => {
		world.transit = () => 0;
		return 500;
	};
	page.issue('todo.rename', ONE);
	while (page.sent.length === 0) await macrotask();
	page.openOffline('ada', {});
	page.issue('todo.rename', { id: '1', title: 'later' });
	await world.advance(SAVED);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE', 'later']);
	converged(world, page);
});

test('while an application reloads nothing is sent, and it is told of a newer version', async () => {
	let reloading = true;
	let updates = 0;
	const lifecycle = {
		assertDispatchOpen() {
			if (reloading) throw new Error('reloading');
		},
		updateRequired: () => (updates += 1)
	};
	const { world } = await left(['todo.rename', ONE]);
	world.online = true;
	reloading = false;
	const page = opened(world, { lifecycle });
	world.silences = (query) => {
		// Between the question and the command.
		if (query === 'Status') reloading = true;
		return false;
	};
	await world.advance(SAVED);
	assert.deepEqual([commands(page).length, kept(world).length], [0, 1]);
	reloading = false;
	world.silences = () => false;
	const code = 'CLIENT_UPDATE_REQUIRED';
	const required = { errors: [{ message: code, extensions: { code } }] };
	world.answers = (query) =>
		query === 'Client_todo_rename' ? Response.json(required, { status: 409 }) : undefined;
	await world.advance(MINUTE);
	assert.ok(updates > 0);
	assert.equal(kept(world).length, 1);
	world.answers = () => undefined;
	await world.advance(2 * MINUTE);
	converged(world, page);
});

test('a command that ran, but whose answer was lost, takes effect once', async () => {
	const { world, page } = await disconnected();
	world.online = true;
	let lost = 0;
	world.silences = (query) => query === 'Client_todo_rename' && (lost += 1) === 1;
	const call = page.issue('todo.rename', ONE);
	page.issue('todo.rename', { id: '1', title: 'later' });
	await world.advance(SAVED);
	assert.equal(world.service.ran.length, 1);
	assert.deepEqual([...page.outcomes.values()], ['pending', 'pending']);
	assert.deepEqual(titles(page), ['later', OLD[1]]);
	await world.advance(ASKED);
	assert.deepEqual(ids(commands(page)), [call.commandId, ...page.outcomes.keys()]);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE', 'later']);
	assert.equal(page.outcomes.get(call.commandId).title, 'ONE', 'the recorded answer');
	converged(world, page);
});

test('so does one whose page was gone before the answer came', async () => {
	const { world, page } = await disconnected();
	world.online = true;
	world.silences = (query) => query === 'Client_todo_rename';
	page.issue('todo.rename', ONE);
	await world.settle();
	page.kill();
	world.silences = () => false;
	// Somebody else has changed the row since.
	world.service.write('ada', 'todos', '1', { title: 'other' });
	const later = opened(world);
	await world.advance(SAVED);
	assert.equal(world.service.ran.length, 1);
	assert.deepEqual(titles(later), ['other', OLD[1]], 'and its old answer is not the last word');
	converged(world, later);
	assert.deepEqual(reports(), []);
});

/* 3. It leaves only for an answer that the server recorded. */

for (const [what, begin, end] of [
	['no network', (world) => (world.online = false), (world) => (world.online = true)],
	['a server that fails', (world) => (world.failing = true), (world) => (world.failing = false)],
	...['INTERNAL', 'CONCURRENT_WRITE', 'COMMAND_IN_PROGRESS', 'UNAUTHORIZED', 'NEVER_HEARD_OF'].map(
		(code) => [
			`the code ${code}`,
			({ service }) => (service.fails = () => code),
			({ service }) => (service.fails = () => undefined)
		]
	),
	[
		'an answer without the envelope of the session',
		({ service }) => (service.envelope = () => ({})),
		({ service }) => delete service.envelope
	],
	['a recorded answer as a failure', (world) => (world.status = 500), (world) => (world.status = 200)],
	...Object.entries({
		'an answer to another command': { commandId: '01a2cfb1-afc7-7b98-adc7-9620522bd452' },
		'an answer that it is still being run': { state: 'in_progress' }
	}).map(([what, says]) => [
		what,
		({ service }) => {
			const { envelope } = service;
			service.envelope = (user, operation, command) =>
				envelope.call(service, user, operation, command && { ...command, ...says });
		},
		({ service }) => delete service.envelope
	])
]) {
	test(`${what} pauses the queue, and drops nothing`, async () => {
		const { world, page } = await disconnected();
		world.online = true;
		begin(world);
		page.issue('todo.rename', ONE);
		page.issue('todo.rename', TWO);
		await world.advance(SAVED);
		assert.ok(commands(page).length <= 1, 'the second waits for the first');
		await world.advance(10 * MINUTE);
		assert.deepEqual([...page.outcomes.values()], ['pending', 'pending']);
		assert.deepEqual(titles(page), ['ONE', 'TWO']);
		assert.deepEqual(ids(kept(world)), [...page.outcomes.keys()]);
		end(world);
		await world.advance(MINUTE);
		assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE', 'TWO']);
		assert.equal(world.service.ran.length, 2);
		converged(world, page);
		assert.deepEqual(reports(), []);
	});
}

test('a page asks for a command after pauses, twice in each at most, however long it is', async () => {
	const { world, page } = await disconnected();
	page.leave('tasks');
	await world.advance(10 * MINUTE);
	const asked = () => page.requests.filter((query) => /Client|Status/.test(query)).length;
	for (let issued = 0; issued < 5; issued += 1) {
		page.issue('todo.rename', { id: '1', title: `${issued}` });
	}
	await world.advance(MINUTE);
	// At once, and after 2, 4, 8 and 16 seconds; the next is after 32 more.
	assert.equal(asked(), 5);
	await world.advance(HOUR);
	assert.equal(asked(), 65);
	// More commands do not begin the pauses again.
	page.issue('todo.rename', { id: '1', title: 'more' });
	await world.advance(MINUTE);
	assert.equal(asked(), 66);
	// Only the browser does, as it says that there is a network, and however often it does:
	// once for each time, after 2, 4, 8 and 16 seconds, 32 more, and then each minute.
	for (let time = 0; time < 5; time += 1) {
		page.tab.dispatch('online');
		await world.settle();
	}
	assert.equal(asked(), 71);
	await world.advance(MINUTE);
	assert.equal(asked(), 75);
	await world.advance(10 * MINUTE);
	assert.equal(asked(), 85);
	// A server that fails is asked whose session it is, and then sent the command.
	world.online = true;
	world.service.fails = () => 'INTERNAL';
	await world.advance(HOUR);
	assert.equal(asked(), 85 + 2 * 60);
	// A recorded answer begins the pauses again as well: the first one has its own now.
	world.service.fails = (_, { title }) => (title === '0' ? undefined : 'INTERNAL');
	await world.advance(2 * MINUTE);
	assert.equal(world.service.ran.length, 1);
	const more = asked() - (85 + 2 * 60);
	assert.ok(more >= 3 + 2 * 4, `${more} requests, and not 2 each minute`);
	world.service.fails = () => undefined;
	await connected(world, page);
	assert.equal(world.service.ran.length, 6);
	assert.deepEqual(kept(world), []);
});

test('a command whose code cannot be loaded is kept, and tried again after pauses', async () => {
	const { world } = await left(['todo.rename', ONE]);
	let tried = 0;
	world.loads = () => {
		tried += 1;
		return false;
	};
	world.online = true;
	const page = opened(world);
	await world.advance(10 * MINUTE);
	assert.ok(tried > 10 && tried < 20, `${tried} times in ten minutes`);
	assert.equal(kept(world).length, 1);
	assert.deepEqual(titles(page), OLD);
	world.loads = () => true;
	await world.advance(MINUTE);
	assert.equal(world.service.ran.length, 1);
	converged(world, page);
	assert.deepEqual(reports(), []);
});

test('a page does not ask without end for what only a prediction leaves open', async () => {
	const { world } = await left(['todo.finish', { id: '1', done: 'yes' }]);
	// Another device has deleted the row, and the server takes no command at the moment.
	world.service.delete('ada', 'todos', '1');
	world.service.fails = () => 'COMMAND_IN_PROGRESS';
	world.online = true;
	const page = commandPage(world);
	page.render('tasks', { live: true });
	await world.advance(SAVED);
	// The row is in the list again, without its title, which nobody has.
	assert.equal(page.shown('tasks').complete, false);
	await world.advance(MINUTE);
	const asked = () => page.requests.filter((query) => query === 'tasks').length;
	assert.ok(asked() <= 2, `${asked()} requests in a minute`);
	// The server may know more of a row than this page does, so it asks once.
	const before = asked();
	page.issue('todo.finish', { id: '9', done: 'yes' });
	await world.advance(MINUTE);
	assert.equal(asked(), before + 1);
	world.service.fails = () => undefined;
	await world.advance(2 * MINUTE);
	converged(world, page);
});

test('nor again as the answer to another query changes a row of it', async () => {
	const world = new CommandWorld();
	const page = commandPage(world);
	page.render('tasks');
	page.render('undone', { live: true });
	await world.advance(SAVED);
	world.service.delete('ada', 'todos', '1');
	world.service.fails = () => 'COMMAND_IN_PROGRESS';
	const before = page.requests.length;
	page.issue('todo.finish', { id: '1', done: 'yes' });
	page.issue('todo.rename', { id: 'gone', title: 'edited' });
	await page.refresh('tasks');
	await world.advance(MINUTE);
	assert.equal(page.shown('tasks').complete, false);
	const asked = page.requests.slice(before).filter((query) => ['tasks', 'undone'].includes(query));
	assert.deepEqual(asked, ['tasks', 'undone']);
});

test('nor while one command is not projected yet, and another has no answer, without a store either', async () => {
	const world = new CommandWorld();
	const page = commandPage(world, { offline: false });
	page.render('tasks', { live: true });
	await world.advance(SAVED);
	world.service.lags = true;
	page.issue('todo.add', { id: 'n', title: 'new', done: 'no' });
	await world.advance(SAVED);
	// The next request is the command, and takes as long to arrive as hundreds of others.
	world.transit = () => {
		world.transit = () => 0;
		return 900;
	};
	const asked = () => page.requests.filter((query) => query === 'tasks').length;
	const before = asked();
	page.issue('todo.rename', { id: 'gone', title: 'edited' });
	await world.advance(SAVED);
	assert.equal(commands(page).length, 2);
	assert.ok(asked() - before <= 5, `${asked() - before} requests`);
});

test('a rejected command loses its prediction, its caller is told, and the next goes on', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', { id: '1', title: 'refuse' });
	page.issue('todo.rename', TWO);
	await world.advance(SAVED);
	assert.deepEqual(titles(page), ['refuse', 'TWO']);
	await connected(world, page);
	const [rejected, renamed] = page.outcomes.values();
	assert.equal(rejected, 'REPLICA_COMMAND_REJECTED');
	assert.equal(renamed.title, 'TWO');
	assert.deepEqual(titles(page), [OLD[0], 'TWO']);
	converged(world, page);
	assert.deepEqual(reports(), []);
});

test('after a reload nobody waits for it, and it is reported as an unhandled error, once', async () => {
	const { world, calls } = await left(
		['todo.rename', { id: '1', title: 'refuse' }],
		['todo.rename', { id: '2', title: 'unfit: NOT_FOUND' }]
	);
	const pages = [opened(world), opened(world)];
	await world.advance(SAVED);
	assert.deepEqual(titles(pages[1]), ['refuse', 'unfit: NOT_FOUND']);
	await connected(world, ...pages);
	assert.deepEqual(
		reported.map(({ code, commandId, cause }) => [code, commandId, cause.message]),
		[
			['REPLICA_COMMAND_REJECTED', calls[0].commandId, 'not this one'],
			['REPLICA_COMMAND_REJECTED', calls[1].commandId, 'unfit']
		]
	);
	reports();
	converged(world, ...pages);
	assert.deepEqual(pages.map(({ outcomes }) => outcomes.size), [0, 0]);
});

test('a command may itself refuse its input, and that is an answer like any other', async () => {
	for (const code of ['BAD_REQUEST', 'NOT_FOUND', 'UNAUTHORIZED', 'FORBIDDEN']) {
		const { world, page } = await disconnected();
		page.issue('todo.rename', { id: '1', title: `unfit: ${code}` });
		await connected(world, page);
		assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_REJECTED']);
		assert.equal(page.sent.at(-1).name, 'status', 'the server was asked which it is');
		converged(world, page);
	}
});

test('a command that the server has under its id, but tells nothing of, leaves as one of unknown outcome', async () => {
	// Its answer was lost, and then it took long until there was a network again.
	for (const change of [
		(world) => world.advance(REPLAYS_MS + 1),
		(world) => world.service.deploy(2)
	]) {
		const { world, page } = await disconnected();
		world.online = true;
		world.silences = (query) => query === 'Client_todo_rename';
		page.issue('todo.rename', ONE);
		await world.settle();
		await page.close();
		reports();
		world.silences = () => false;
		await change(world);
		const later = opened(world);
		await world.advance(SAVED);
		assert.deepEqual(reports(), ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
		assert.equal(world.service.ran.length, 1);
		assert.deepEqual(titles(later), ['ONE', OLD[1]]);
		converged(world, later);
	}
});

/* What needs the user. */

test('a command that a new contract refuses stays, is told of, and holds nobody up', async () => {
	const { world, calls } = await left(
		['todo.finish', { id: '1', done: 'yes' }],
		['todo.rename', ONE],
		['todo.create', { id: '3', title: 'new', done: 'no' }]
	);
	world.service.deploy(3);
	world.online = true;
	const page = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(ids(world.service.ran), [calls[2].commandId]);
	assert.deepEqual(ids(reported).sort(), ids(calls.slice(0, 2)).sort());
	// The first was sent without a network, and nobody knows that it did not arrive.
	const codes = ['REPLICA_COMMAND_REJECTED', 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS'];
	assert.deepEqual(reports().sort(), codes);
	assert.deepEqual(titles(page), [...OLD, 'new'], 'it is not shown any more');
	assert.deepEqual(
		kept(world).map(({ commandId, refused }) => [commandId, typeof refused]),
		[[calls[0].commandId, 'string'], [calls[1].commandId, 'string']]
	);
	await world.advance(HOUR);
	assert.equal(commands(page).length, 1, 'nor sent');
	assert.deepEqual(reports(), []);
	await page.close();

	// The next page says so again.
	const later = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(reports().sort(), codes);
	// Its user decides: the same command, with what it lacks. It waits for the end of a
	// pause, and that it may have arrived once is not forgotten.
	world.online = false;
	const last = later.issue('todo.create', { id: '4', title: 'newer', done: 'no' });
	await world.advance(SAVED);
	later.issue(
		'todo.finish',
		{ id: '1', done: 'yes', title: 'finished' },
		{ commandId: calls[0].commandId }
	);
	await world.settle();
	// It is issued now, so it is the last.
	const { commandId, sent, refused } = kept(world).at(-1);
	assert.deepEqual([commandId, sent, refused], [calls[0].commandId, true, undefined]);
	await connected(world, later);
	assert.deepEqual(ids(world.service.ran), ids([calls[2], last, calls[0]]));
	assert.deepEqual(ids(kept(world)), [calls[1].commandId]);
});

test('nor where there are no locks, and the disk is read before it is known', async () => {
	const { world, calls } = await left(
		['todo.finish', { id: '1', done: 'yes' }],
		['todo.create', { id: '3', title: 'new', done: 'no' }]
	);
	world.service.deploy(3);
	world.online = true;
	opened(world, { missing: ['navigator'] });
	await world.advance(SAVED);
	assert.deepEqual(ids(world.service.ran), [calls[1].commandId]);
	assert.deepEqual(ids(kept(world)), [calls[0].commandId]);
	assert.deepEqual(reports(), ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
});

test('a command that takes no input any more is not sent without the one it was given', async () => {
	const commands = new Map([['todo.clear', { hasInput: false, send: () => assert.fail('sent') }]]);
	const caller = commandCaller(commands, async () => undefined);
	for (const name of ['todo.clear', 'todo.gone']) {
		await assert.rejects(caller.call(name, ONE, { commandId: 'id' }), { code: 'REPLICA_COMMAND_INPUT_INVALID' });
	}
});

test('so does one that the server refuses before it runs, for its input or its role', async () => {
	for (const code of ['BAD_REQUEST', 'NOT_FOUND', 'FORBIDDEN']) {
		// The first one was sent in vain, and may have arrived.
		const { world: once, page: first } = await disconnected();
		once.service.fails = () => code;
		first.issue('todo.rename', ONE);
		await once.advance(SAVED);
		await connected(once, first);
		assert.deepEqual([...first.outcomes.values()], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);

		const { world, page } = await disconnected();
		world.service.fails = (_, { id }) => (id === '2' ? code : undefined);
		const other = opened(world);
		await world.advance(SAVED);
		page.issue('todo.rename', ONE);
		page.issue('todo.rename', TWO);
		await world.advance(SAVED);
		assert.deepEqual(titles(other), ['ONE', 'TWO']);
		// Only one of them knows yet that there is a network.
		await connected(world, page);
		assert.equal([...page.outcomes.values()][1], 'REPLICA_COMMAND_REJECTED');
		assert.deepEqual(kept(world).map(({ refused }) => refused), [code]);
		for (const shown of [page, other]) assert.deepEqual(titles(shown), ['ONE', OLD[1]]);
		assert.deepEqual(reports(), [], 'told by the page that waited for it');
	}
});

test('a caller who asks for more attempts gets the answer all the same', async () => {
	const { world, page } = await disconnected();
	world.service.fails = () => 'BAD_REQUEST';
	page.issue('todo.rename', ONE, { transportRetries: 2 });
	await world.advance(SAVED);
	await connected(world, page);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
	assert.equal(kept(world)[0].refused, 'BAD_REQUEST');
	reports();
});

test('a deployment that leaves the command as it was does not keep it back', async () => {
	const { world, calls } = await left(['todo.rename', ONE]);
	world.service.deploy(2);
	// Without a network nothing is shown under a contract that it was not stored for.
	const page = opened(world);
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'schema-changed');
	assert.deepEqual(ids(kept(world)), ids(calls));
	await connected(world, page);
	assert.deepEqual(ids(world.service.ran), ids(calls));
	converged(world, page);
	assert.notEqual(schemaHash(1), schemaHash(2));
});

test('a page of the version before keeps its commands until one of the new version opens', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	world.service.deploy(2);
	await connected(world, page);
	await world.advance(MINUTE);
	assert.deepEqual(ids(kept(world)), [...page.outcomes.keys()]);
	assert.deepEqual(world.service.ran, []);
	await page.close();
	const later = opened(world);
	await world.advance(SAVED);
	assert.equal(world.service.ran.length, 1);
	converged(world, later);
});

/* 4. Trust. */

test('nobody else sees or sends the commands of a user, who finds them again', async () => {
	const { world, calls } = await left(['todo.rename', ONE]);
	// Bob signs in on the same computer, without a network at first.
	const early = opened(world, { user: 'bob' });
	await world.advance(SAVED);
	assert.doesNotMatch(JSON.stringify(early.shown('tasks')), /ONE/);
	await early.close();
	world.session = 'bob';
	world.online = true;
	const bob = opened(world);
	await world.advance(MINUTE);
	assert.equal(world.copy.user, 'bob');
	bob.issue('todo.rename', { id: '1', title: 'of bob' });
	await world.advance(MINUTE);
	assert.deepEqual(titles(bob), ['of bob', 'bob/todos/2']);
	assert.deepEqual(ids(kept(world)), ids(calls), 'hers stays');
	await bob.close();

	world.session = 'ada';
	const ada = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(
		world.service.ran.map(({ user, input }) => [user, input.title]),
		[['bob', 'of bob'], ['ada', 'ONE']]
	);
	converged(world, ada);
});

test('a session that became another\'s while there was no network gets none of them', async () => {
	// The browser sends its cookie by itself, and no page is told that it is another.
	for (const reload of [false, true]) {
		const { world, page } = await disconnected();
		page.issue('todo.rename', ONE);
		await world.advance(SAVED);
		let shown = page;
		if (reload) {
			await page.close();
			shown = opened(world);
			await world.advance(SAVED);
			assert.deepEqual(titles(shown), ['ONE', OLD[1]]);
		}
		// Nothing but the queue asks.
		shown.leave('tasks');
		world.session = 'bob';
		world.online = true;
		await world.advance(10 * MINUTE);
		assert.deepEqual(commands(shown), []);
		assert.deepEqual(world.service.ran, []);
		assert.equal(kept(world).length, 1);
		shown.render('tasks');
		await world.advance(SAVED);
		assert.equal(shown.state.reason, 'user-mismatch');
		assert.doesNotMatch(JSON.stringify(shown.shown('tasks')), /ONE/);
		if (!reload) {
			assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_OUTCOME_PENDING']);
		}
	}
});

test('where there is a network the copy does not say whose session it is', async () => {
	const { world } = await left(['todo.rename', ONE]);
	world.session = 'bob';
	world.online = true;
	world.transit = () => 200;
	const page = opened(world, { user: 'ada' });
	for (let turns = 0; turns < 100; turns += 1) await macrotask();
	page.issue('todo.rename', TWO);
	for (let turns = 0; turns < 20; turns += 1) await macrotask();
	// The server has not answered yet.
	assert.equal(page.replica.scope, undefined);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_AUTHORITY_UNAVAILABLE']);
	assert.doesNotMatch(JSON.stringify(page.shown('tasks')), /ONE/);
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.deepEqual([kept(world).length, world.service.ran], [1, []]);
	assert.deepEqual(page.sent, []);
});

test('a page that learns from the queue whose session it is shows nothing of hers', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	world.session = 'bob';
	await connected(world, page);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.doesNotMatch(JSON.stringify(page.shown('tasks')), /ada|ONE/);
	assert.deepEqual([commands(page), world.service.ran], [[], []]);
});

test('nor does it get one that was issued while the page paused', async () => {
	const { world, page } = await disconnected();
	const other = opened(world);
	page.issue('todo.rename', ONE);
	await world.settle();
	// The other page sends the first one, and ends; this one still pauses.
	world.online = true;
	other.tab.dispatch('online');
	await world.settle();
	assert.deepEqual(world.service.ran.map(({ user }) => user), ['ada']);
	await other.close();
	page.issue('todo.rename', TWO);
	await world.settle();
	page.leave('tasks');
	world.session = 'bob';
	await world.advance(MINUTE);
	assert.deepEqual(world.service.ran.map(({ user }) => user), ['ada']);
	assert.deepEqual(commands(page), []);
	assert.equal(kept(world).length, 1);
});

test('nor one that waits while somebody else signs in, in another tab', async () => {
	for (const [asked, ran] of [['Client_todo_rename', ['ada']], ['Status', []]]) {
		const { world } = await left(['todo.rename', ONE], ['todo.rename', TWO]);
		let bob;
		world.silences = (query) => {
			if (query === asked && bob === undefined) {
				// The answer to her is on its way for as long as that takes.
				world.transit = () => {
					world.transit = () => 0;
					return 1_000;
				};
				world.session = 'bob';
				bob = opened(world);
				void (async () => {
					for (let turns = 0; turns < 300; turns += 1) await macrotask();
					bob.tab.dispatch('visibilitychange');
				})();
			}
			return false;
		};
		// A server has named her to this page, which has never written to the disk.
		world.online = true;
		world.loses = (query) => query === 'Status';
		const page = commandPage(world);
		page.render('secrets');
		await world.advance(100);
		assert.equal(page.replica.scope.user, 'ada');
		page.leave('secrets');
		world.loses = () => false;
		await connected(world, page);
		assert.deepEqual(world.service.ran.map(({ user }) => user), ran);
		assert.deepEqual(commands(page).map(({ session }) => session), ran, 'no other was sent');
		assert.equal(kept(world).filter(({ user }) => user === 'ada').length, 2 - ran.length);
	}
});

test('nor one that awaits its turn while somebody else signs in', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	// Another tab sends, which takes its time, and then this one hears nothing.
	const { promise, resolve } = deferred();
	const [name] = world.profile.databases.keys();
	world.session = 'bob';
	const bob = commandPage(world, { offline: false });
	void bob.tab.navigator.locks.request(name, () => promise);
	page.issue('todo.rename', ONE);
	await world.settle();
	assert.deepEqual([kept(world).length, page.sent], [1, []]);
	page.tab.hears = () => false;
	bob.openOffline('bob', {});
	bob.render('tasks');
	await world.advance(SAVED);
	resolve();
	await world.advance(SAVED);
	assert.deepEqual([commands(page), world.service.ran], [[], []]);
	assert.deepEqual(kept(world).map(({ user }) => user), ['ada']);
});

test('one that arrives in the session of somebody else is refused there, and stays for its user', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	// Bob signs in while it is on its way, and no page can know.
	world.transit = (way) => {
		if (way === 'there' && page.sent.length > 0) world.session = 'bob';
		return 1;
	};
	const { commandId } = page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.deepEqual(commands(page).map(({ session }) => session), ['ada'], 'it left in her session');
	assert.deepEqual(world.service.ran, []);
	assert.deepEqual(kept(world).map(({ user, sent }) => [user, sent]), [['ada', true]]);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.doesNotMatch(JSON.stringify(page.shown('tasks').data ?? null), /ONE|ada/);
	assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_OUTCOME_PENDING');
	await page.close();
	world.transit = () => 1;
	world.session = 'ada';
	const hers = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(world.service.ran.map(({ user }) => user), ['ada']);
	converged(world, hers);
});

test('a confirmation does for what follows, until the session may have become another\'s', async () => {
	for (const online of [false, true]) {
		const { world } = await left(['todo.rename', ONE], ['todo.rename', TWO]);
		world.online = true;
		const page = opened(world);
		world.transit = (way) => {
			// The browser says that there is a network again, as the first one is on its way.
			if (online && way === 'there' && page.sent.at(-1)?.name === 'todo.rename' && world.service.ran.length === 0) {
				page.tab.dispatch('online');
			}
			return 1;
		};
		await world.advance(SAVED);
		assert.deepEqual(
			page.sent.map(({ name }) => name),
			['status', 'todo.rename', ...(online ? ['status'] : []), 'todo.rename']
		);
		converged(world, page);
	}
});

test('nor one that is issued over nothing but a copy of hers', async () => {
	const { world, page } = await disconnected();
	await page.close();
	const again = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(titles(again), OLD);
	world.session = 'bob';
	world.online = true;
	// Something on the way answers the question, and does not say whose session it is.
	world.answers = (query) => (query === 'Status' ? Response.json({}) : undefined);
	again.issue('todo.rename', ONE);
	await world.settle();
	assert.deepEqual(commands(again), [], 'nor is it sent for the server to refuse');
	world.answers = () => undefined;
	again.tab.dispatch('online');
	await world.settle();
	assert.deepEqual([commands(again), world.service.ran], [[], []]);
	assert.deepEqual(kept(world).map(({ user }) => user), ['ada']);
});

test('nor one that is refused for its credential, and the next one is another user\'s', async () => {
	let changed;
	let token = 'of ada';
	const world = new CommandWorld();
	const session = {
		getAuth: () => ({ accessToken: token }),
		subscribe: (run) => ((changed = run), () => undefined),
		renew: async () => {
			world.session = 'bob';
			token = 'of bob';
			changed();
		}
	};
	const page = opened(world, { session });
	await world.advance(SAVED);
	page.issue('todo.rename', ONE);
	// It is on its way, and her sign-in ends.
	while (page.sent.length === 0) await macrotask();
	world.session = null;
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.deepEqual(world.service.ran, []);
	assert.deepEqual(kept(world).map(({ user }) => user), ['ada']);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_OUTCOME_PENDING']);
});

test('an answer under other rights than those of the copy has it prepared under these', async () => {
	const { world } = await left(['todo.rename', ONE]);
	const page = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(titles(page), ['ONE', OLD[1]]);
	const { length } = page.sent;
	world.service.role = 'editor';
	world.online = true;
	void page.refresh('tasks');
	await world.advance(MINUTE);
	// It was not asked for in vain.
	assert.deepEqual(page.sent.slice(length).map(({ name }) => name), ['status', 'todo.rename']);
	converged(world, page);
});

test('another credential ends what was prepared for the one before, until a server names its user', async () => {
	let token = 'of ada';
	let changed;
	const session = {
		getAuth: () => ({ accessToken: token }),
		subscribe: (run) => ((changed = run), () => undefined)
	};
	const world = new CommandWorld();
	const page = opened(world, { session });
	await world.advance(SAVED);
	world.online = false;
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	token = 'of somebody';
	changed();
	await world.advance(MINUTE);
	assert.doesNotMatch(JSON.stringify(page.shown('tasks')), /ONE/);
	assert.equal(kept(world).length, 1);
	page.issue('todo.rename', TWO);
	await world.settle();
	assert.equal([...page.outcomes.values()].at(-1), 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE');
	// It is hers too.
	await connected(world, page);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE']);
	assert.equal([...page.outcomes.values()][0].title, 'ONE', 'who waited is told');
	converged(world, page);
	// With a network the name is there at once, and the prediction does not wait for more.
	world.service.fails = () => 'COMMAND_IN_PROGRESS';
	page.issue('todo.rename', TWO);
	await world.settle();
	token = 'hers again';
	changed();
	await world.settle();
	assert.deepEqual(titles(page), ['ONE', 'TWO']);
	world.service.fails = () => undefined;
	await world.advance(MINUTE);
	converged(world, page);

	// So it is over a copy, where the old credential was nothing but the copy's word.
	world.online = false;
	page.issue('todo.rename', { id: '1', title: 'again' });
	await world.advance(SAVED);
	await page.close();
	const later = opened(world, { session });
	await world.advance(SAVED);
	assert.deepEqual(titles(later), ['again', 'TWO']);
	token = 'and again';
	changed();
	await world.advance(SAVED);
	world.online = true;
	later.tab.dispatch('online');
	await world.settle();
	assert.deepEqual(titles(later), ['again', 'TWO']);
	assert.equal(world.service.ran.length, 3);
	reports();
});

test('signing out deletes the commands of the user, and says so for each', async () => {
	const { world, page } = await disconnected();
	world.online = true;
	world.silences = () => true;
	page.issue('todo.rename', ONE);
	await world.settle();
	page.issue('todo.rename', TWO);
	await world.settle();
	const other = opened(world);
	await world.settle();
	await page.offline.signOut();
	await world.settle();
	assert.deepEqual([...page.outcomes.values()], [
		'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS',
		'REPLICA_COMMAND_ABORTED'
	]);
	assert.deepEqual(kept(world), []);
	assert.doesNotMatch(world.profile.rawText(), /ONE|TWO/);
	assert.equal(other.state.reason, 'replaced');
	for (const shown of [page, other]) {
		assert.doesNotMatch(JSON.stringify(shown.shown('tasks')), /ONE|TWO/);
	}
	world.silences = () => false;
	await world.advance(MINUTE);
	assert.equal(world.service.ran.length, 1, 'the first had arrived before');
	assert.deepEqual(reports(), []);

	// Nobody waits for those of an earlier visit, and those of bob are his.
	const second = await left(['todo.rename', ONE]);
	second.world.session = 'bob';
	second.world.online = true;
	const bob = opened(second.world);
	await second.world.advance(SAVED);
	second.world.online = false;
	bob.issue('todo.rename', TWO);
	await second.world.advance(SAVED);
	await bob.offline.signOut();
	await second.world.settle();
	// It was sent without a network, and nobody knows that it did not arrive.
	assert.deepEqual([...bob.outcomes.values()], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
	assert.deepEqual(kept(second.world).map(({ user }) => user), ['ada']);
	await bob.close();
	const ada = opened(second.world, { user: 'ada' });
	await ada.offline.signOut();
	assert.deepEqual(kept(second.world), []);
	assert.deepEqual(reports(), ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
});

test('nor one of a page that has not heard that the copy is another\'s now', async () => {
	const { world } = await left();
	world.online = true;
	const page = commandPage(world);
	// It has saved nothing, so it goes on with the copy of whoever has it.
	page.render('secrets');
	await world.advance(SAVED);
	page.tab.hears = () => false;
	world.session = 'bob';
	const bob = opened(world);
	await world.advance(SAVED);
	assert.equal(world.copy.user, 'bob');
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.deepEqual(world.service.ran, []);
	assert.deepEqual(kept(world).map(({ user }) => user), ['ada']);
	assert.doesNotMatch(JSON.stringify(bob.shown('tasks')), /ONE/);
});

test('a page that has not heard of what is kept finds it as the server names its user', async () => {
	const { world } = await left();
	world.online = true;
	// It asks for nothing yet, so nobody is named to it, and it has read that nothing is kept.
	const page = commandPage(world);
	await world.advance(SAVED);
	page.tab.hears = () => false;
	const other = opened(world);
	await world.advance(SAVED);
	world.online = false;
	other.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.equal(kept(world).length, 1);
	await other.close();
	reports();
	world.online = true;
	assert.equal(page.replica.scope, undefined);
	page.render('tasks');
	await world.advance(SAVED);
	assert.equal(world.service.ran.length, 1);
	converged(world, page);
});

test('a command of a page that has not heard of the sign-out is not kept', async () => {
	const { world, page } = await disconnected();
	const other = opened(world);
	await world.advance(SAVED);
	page.tab.hears = () => false;
	await other.offline.signOut();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.deepEqual(kept(world), []);
	assert.equal(page.state.reason, 'replaced');
	assert.deepEqual(page.sent, [], 'nothing is sent for a store that has ended');
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_ABORTED']);
});

test('a sign-out that fails leaves the commands, and one tells once of what was refused', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	world.profile.fail.put = new DOMException('disk full', 'QuotaExceededError');
	await assert.rejects(page.offline.signOut(), world.profile.fail.put);
	world.profile.fail.put = undefined;
	await world.settle();
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_OUTCOME_PENDING']);
	assert.equal(kept(world).length, 1);
	await page.close();

	world.online = true;
	world.service.fails = () => 'BAD_REQUEST';
	const later = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(reports(), ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
	await later.offline.signOut();
	assert.deepEqual([kept(world), reports()], [[], []]);
});

test('without the copy there is no word for whose commands these are', async () => {
	// The store has ended, or the copy is another's now.
	for (const end of ['destroy', 'bob']) {
		const { world } = await left(['todo.rename', ONE]);
		const page = opened(world);
		await world.advance(SAVED);
		assert.deepEqual(titles(page), ['ONE', OLD[1]]);
		if (end === 'destroy') page.offline.destroy();
		else {
			world.online = true;
			world.session = 'bob';
			opened(world);
			while (world.copy?.user !== 'bob') await macrotask();
			world.online = false;
		}
		await world.settle();
		assert.doesNotMatch(JSON.stringify(page.shown('tasks')), /ada|ONE/);
		page.issue('todo.rename', TWO);
		await world.settle();
		assert.equal([...page.outcomes.values()].at(-1), 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE');
		assert.equal(kept(world).length, 1, end);
		assert.deepEqual(reports(), []);
	}
});

test('who signs out without a name signs out whoever has the copy', async () => {
	const { world } = await left(['todo.rename', ONE]);
	const page = opened(world, { user: null });
	assert.equal(page.state.reason, 'no-user');
	await page.offline.signOut();
	assert.deepEqual(kept(world), []);
	assert.deepEqual(reports(), ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
});

test('a refusal deletes the copy, and keeps the commands for who signs in again', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	// Her sign-in has expired.
	world.session = null;
	await connected(world, page);
	assert.equal(page.state.reason, 'refused');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_OUTCOME_PENDING']);
	assert.equal(kept(world).length, 1);
	assert.doesNotMatch(JSON.stringify(page.shown('tasks')), /ONE/);
	// Without the copy there is nobody to show it to.
	world.online = false;
	const early = opened(world, { user: 'ada' });
	await world.advance(SAVED);
	assert.equal(early.shown('tasks').complete, false);
	await early.close();

	world.session = 'ada';
	world.online = true;
	page.openOffline('ada');
	await world.advance(MINUTE);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE']);
	converged(world, page);
});

test('a credential that is renewed sends them on', async () => {
	let token = 1;
	const session = {
		getAuth: () => ({ accessToken: `ada-${token}` }),
		renew: async () => {
			token += 1;
			world.session = 'ada';
		}
	};
	const world = new CommandWorld();
	const page = opened(world, { session });
	await world.advance(SAVED);
	world.online = false;
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	world.session = null;
	page.leave('tasks');
	await connected(world, page);
	page.render('tasks');
	await world.advance(MINUTE);
	assert.equal(page.state.status, 'on');
	assert.equal(world.service.ran.length, 1);
	assert.equal([...page.outcomes.values()][0].title, 'ONE');
	converged(world, page);
});

test('so does one that is reached after the copy was shown', async () => {
	const { world, page } = await disconnected();
	await page.close();
	const later = opened(world);
	await world.advance(SAVED);
	assert.equal(later.state.unconfirmed, true);
	world.service.names = () => false;
	await connected(world, later);
	assert.equal(later.replica.scope.user, undefined);
	world.silences = () => true;
	later.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.equal(world.service.ran.length, 1);
	assert.deepEqual(kept(world), [], 'nobody is named, so it is nobody\'s');
});

test('a server that names nobody gets commands as without a store', async () => {
	const world = new CommandWorld();
	world.service.names = () => false;
	const page = opened(world);
	await world.advance(SAVED);
	page.issue('todo.rename', ONE);
	await world.settle();
	assert.equal([...page.outcomes.values()][0].title, 'ONE');
	world.online = false;
	page.issue('todo.rename', TWO);
	await world.advance(SAVED);
	assert.equal([...page.outcomes.values()][1], 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS');
	assert.doesNotMatch(world.profile.rawText(), /ONE|TWO/);
});

/* 5. Several pages. */

test('of several pages one sends, and all of them show what it was told', async () => {
	for (const missing of [[], ['navigator']]) {
		const { world, page } = await disconnected();
		const pages = [page, commandPage(world, { missing }), commandPage(world, { missing })];
		for (const other of pages.slice(1)) other.render('tasks');
		await world.advance(SAVED);
		for (const [at, { issue }] of pages.entries()) {
			issue('todo.rename', { id: '1', title: `of ${at}` });
			await world.settle();
		}
		for (const shown of pages) assert.deepEqual(titles(shown), ['of 2', OLD[1]]);
		// An answer takes its time, so that all would have sent the first one meanwhile.
		world.transit = () => 5;
		await connected(world, ...pages);
		await world.advance(MINUTE);
		assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['of 0', 'of 1', 'of 2']);
		pages.forEach(({ outcomes }, at) =>
			assert.deepEqual([...outcomes.values()].map(({ title }) => title), [`of ${at}`])
		);
		const sent = pages.flatMap(commands).length;
		assert.ok(missing.length === 0 ? sent === 3 : sent > 3, `${sent} were sent`);
		converged(world, ...pages);
	}
});

test('a page without locks that has heard the answer does not pause for its own', async () => {
	const world = new CommandWorld();
	const missing = ['navigator'];
	const other = opened(world, { missing });
	const page = opened(world, { missing });
	await world.advance(SAVED);
	world.online = false;
	page.issue('todo.rename', { id: '1', title: 'refuse' });
	await world.advance(SAVED);
	// What the second page is answered, which is every other answer, takes long.
	let answers = 0;
	world.transit = (way) => (way === 'back' && (answers += 1) % 2 === 0 ? 60 : 0);
	world.online = true;
	for (const each of [other, page]) each.tab.dispatch('online');
	while ([...page.outcomes.values()][0] === 'pending') await macrotask();
	assert.deepEqual([other, page].map((each) => commands(each).length), [1, 1], 'both have sent it');
	await other.close();
	await world.settle();
	page.issue('todo.rename', TWO);
	// The shortest pause is longer.
	await world.advance(900);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['TWO']);
	converged(world, page);
	assert.deepEqual(reports(), ['REPLICA_COMMAND_REJECTED'], 'the other page had no caller for it');
});

test('who waits on a page that missed the answer gets it, and is never told that it did not run', async () => {
	for (const end of ['signOut', 'answer']) {
		let token = 'of ada';
		let changed;
		const session = {
			getAuth: () => ({ accessToken: token }),
			subscribe: (run) => ((changed = run), () => undefined)
		};
		const world = new CommandWorld();
		const page = opened(world, { session });
		const other = opened(world);
		await world.advance(SAVED);
		world.online = false;
		page.issue('todo.rename', ONE);
		await world.advance(SAVED);
		// Nothing is prepared on this page until the server has named its user again.
		token = 'renewed';
		changed();
		await world.settle();
		await connected(world, other);
		world.loses = () => true;
		assert.equal(world.service.ran.length, 1);
		assert.deepEqual([...page.outcomes.values()], ['pending']);
		await world.advance(MINUTE);
		if (end === 'signOut') {
			await page.offline.signOut();
			await world.settle();
			assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
		} else {
			world.loses = () => false;
			await connected(world, page, other);
			assert.equal([...page.outcomes.values()][0].title, 'ONE');
			converged(world, page, other);
		}
		assert.equal(world.service.ran.length, 1);
		assert.deepEqual(reports(), []);
	}
});

test('nor as its user signs out while it is being put back', async () => {
	for (let turns = 0; turns < 40; turns += 1) {
		const { world, page } = await disconnected();
		const other = opened(world);
		await world.advance(SAVED);
		const { commandId } = page.issue('todo.rename', ONE);
		await world.advance(SAVED);
		page.tab.hears = () => false;
		await connected(world, other);
		assert.deepEqual([world.service.ran.length, kept(world), page.outcomes.get(commandId)], [1, [], 'pending']);
		page.tab.dispatch('online');
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		await page.offline.signOut();
		await world.settle();
		const outcome = page.outcomes.get(commandId);
		assert.ok(typeof outcome === 'object' || outcome === 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS', `${turns}: ${outcome}`);
		reports();
	}
});

test('an answer to what another page has sent may be an old one', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.settle();
	// This page pauses, and has not sent the second one.
	page.issue('todo.rename', TWO);
	const other = opened(world);
	world.silences = (_, variables) => variables?.input?.id === '2';
	await connected(world, other);
	assert.equal(world.service.ran.length, 2);
	other.kill();
	world.service.write('ada', 'todos', '2', { title: 'newer' });
	world.silences = () => false;
	await connected(world, page);
	assert.equal(world.service.ran.length, 2);
	assert.deepEqual(titles(page), ['ONE', 'newer']);
	converged(world, page);
});

test('two commands on a row go in the order of issue, also where a page has them in another', async () => {
	const { world, page } = await disconnected();
	const other = opened(world);
	await world.advance(SAVED);
	page.tab.hears = () => false;
	other.issue('todo.rename', ONE);
	await world.advance(SAVED);
	page.issue('todo.rename', { id: '1', title: 'and then' });
	await world.advance(SAVED);
	page.tab.hears = () => true;
	await other.close();
	assert.equal(kept(world).length, 2);
	await connected(world, page);
	await world.advance(MINUTE);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE', 'and then']);
	converged(world, page);
	reports();
});

test('one that is not kept, and waits for others on its row, goes in its place, and holds nobody up', async () => {
	const secret = { id: '1', title: 'secret' };
	const LATER = { id: '1', title: 'later' };
	const met = {
		async 'the first is of another page, and prepared here behind it'(world, page) {
			const other = opened(world);
			await world.advance(SAVED);
			page.tab.hears = () => false;
			other.issue('todo.rename', ONE);
			await world.advance(SAVED);
			page.issue('todo.rename', LATER);
			page.issue('secret.write', secret);
			await world.advance(SAVED);
			await other.close();
			reports();
			return ['ONE', 'later', 'secret'];
		},
		async 'the first has an answer that the page has missed'(world, page) {
			const other = opened(world);
			await world.advance(SAVED);
			page.issue('todo.rename', ONE);
			await world.advance(SAVED);
			page.issue('secret.write', secret);
			page.issue('todo.rename', LATER);
			await world.advance(SAVED);
			page.tab.hears = () => false;
			world.service.fails = (_, { title }) => (title === 'later' ? 'COMMAND_IN_PROGRESS' : undefined);
			await connected(world, other);
			assert.deepEqual(kept(world).map(({ input }) => input.title), ['later']);
			world.service.fails = () => undefined;
			await other.close();
		},
		async 'the last is issued once more'(world, page) {
			world.service.fails = () => 'BAD_REQUEST';
			const { commandId } = page.issue('todo.rename', LATER);
			await connected(world, page);
			reports();
			assert.equal(kept(world)[0].refused, 'BAD_REQUEST');
			world.online = false;
			world.service.fails = () => undefined;
			page.issue('todo.rename', ONE);
			page.issue('secret.write', secret);
			await world.advance(SAVED);
			page.issue('todo.rename', LATER, { commandId });
		}
	};
	for (const [what, happens] of Object.entries(met)) {
		const { world, page } = await disconnected();
		const order = (await happens(world, page)) ?? ['ONE', 'secret', 'later'];
		await world.advance(SAVED);
		page.tab.hears = () => true;
		await connected(world, page);
		await world.advance(MINUTE);
		assert.deepEqual(world.service.ran.map(({ input }) => input.title), order, what);
		converged(world, page);
	}
});

test('a page that hears nothing finds out, and asks for what has changed', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	const other = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(titles(other), ['ONE', OLD[1]]);
	// The browser has frozen it.
	other.tab.hears = () => false;
	await connected(world, page);
	assert.equal(world.service.ran.length, 1);
	other.tab.dispatch('visibilitychange');
	await world.advance(SAVED);
	converged(world, page, other);
	assert.deepEqual(reports(), [], 'it did not fail');
});

test('an answer that a page cannot read for its own it gets from the server', async () => {
	const { world, page } = await disconnected();
	const other = opened(world, { build: 'another' });
	await world.advance(SAVED);
	page.issue('todo.rename', ONE);
	await world.settle();
	other.issue('todo.rename', TWO);
	await world.advance(SAVED);
	await connected(world, page, other);
	await world.advance(MINUTE);
	assert.equal([...other.outcomes.values()][0].title, 'TWO');
	assert.equal(world.service.ran.length, 2);
	converged(world, page, other);
	assert.deepEqual(reports(), []);
});

test('a page that ends leaves its commands to another that is open', async () => {
	for (const end of ['close', 'kill']) {
		const { world, page } = await disconnected();
		const other = opened(world);
		await world.advance(SAVED);
		world.online = true;
		page.issue('todo.rename', ONE);
		while (page.sent.length === 0) await macrotask();
		// Its request is under way.
		page[end]();
		// One that crashes tells nobody: the other looks when it is shown.
		if (end === 'kill') other.tab.dispatch('visibilitychange');
		await world.advance(SAVED);
		assert.equal(commands(other).length, 1, end);
		assert.equal(world.service.ran.length, 1, end);
		converged(world, other);
		reports();
	}
});

/* What a caller can do. */

test('a caller who gives up takes back what was never sent, and nothing else', async () => {
	const { world, page } = await disconnected();
	const first = new AbortController();
	const second = new AbortController();
	page.issue('todo.rename', ONE, { signal: first.signal });
	page.issue('todo.rename', TWO, { signal: second.signal });
	await world.advance(SAVED);
	// The first was on its way, as far as anybody knows.
	first.abort();
	second.abort();
	await world.settle();
	assert.deepEqual([...page.outcomes.values()], [
		'REPLICA_COMMAND_OUTCOME_PENDING',
		'REPLICA_COMMAND_ABORTED'
	]);
	assert.deepEqual(titles(page), ['ONE', OLD[1]]);
	assert.deepEqual(ids(kept(world)), [[...page.outcomes.keys()][0]]);
	await connected(world, page);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE']);
	converged(world, page);
	assert.deepEqual(reports(), []);
});

test('one that is given up and stays goes on as it was, and keeps its place', async () => {
	const { world, page } = await disconnected();
	const gives = new AbortController();
	page.issue('todo.rename', ONE, { signal: gives.signal });
	page.issue('todo.rename', { id: '1', title: 'later' });
	await world.advance(SAVED);
	assert.deepEqual(titles(page), ['later', OLD[1]]);
	world.transit = () => 200;
	world.online = true;
	page.sent.length = 0;
	page.tab.dispatch('online');
	while (commands(page).length === 0) await macrotask();
	gives.abort();
	for (let turn = 0; turn < 40; turn += 1) await macrotask();
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_OUTCOME_PENDING', 'pending']);
	assert.deepEqual(titles(page), ['later', OLD[1]]);
	await world.advance(900);
	assert.deepEqual(commands(page).map(({ input }) => input.title), ['ONE', 'later'], 'once each, without a pause');
	converged(world, page);
	assert.deepEqual(reports(), []);
});

test('who gives up one that is not kept, or not yet, hears as without a store', async () => {
	for (const [name, before, ran, expected] of [
		['todo.rename', true, 0, ABORTED],
		['todo.rename', false, 0, ABORTED],
		['secret.write', true, 0, ABORTED],
		// It was sent, and nobody has said that it did not run.
		['secret.write', false, 1, 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']
	]) {
		for (const offline of [{}, false]) {
			const world = new CommandWorld();
			const { promise, resolve: loaded } = deferred();
			// The one is given up as its code is loaded, the other as the server has run it.
			if (name === 'todo.rename') world.loads = () => promise;
			const page = opened(world, { offline });
			await world.advance(SAVED);
			world.transit = (way) => (way === 'back' ? 900 : 0);
			const gives = new AbortController();
			if (before) gives.abort();
			page.issue(name, ONE, { signal: gives.signal });
			for (let turn = 0; turn < 300; turn += 1) await macrotask();
			const outcome = () => [...page.outcomes.values()];
			assert.deepEqual(outcome(), [before ? 'REPLICA_COMMAND_ABORTED' : 'pending']);
			gives.abort();
			loaded(true);
			await world.advance(SAVED);
			assert.deepEqual(outcome(), [expected], `${name}, ${before}`);
			assert.deepEqual([kept(world), world.service.ran.length], [[], ran]);
			assert.deepEqual(getEventListeners(gives.signal, 'abort'), []);
		}
	}
});

test('who gives up one as its answer comes is not told that it did not run', async () => {
	const seen = [];
	for (let steps = 0; steps < 40; steps += 1) {
		const { world } = await left();
		const gives = new AbortController();
		const giveUp = async () => {
			for (let step = 0; step < steps; step += 1) await undefined;
			gives.abort();
		};
		world.online = true;
		const page = opened(world, {
			through: (transport) => ({
				...transport,
				dispatch: async (...request) => {
					const answer = await transport.dispatch(...request);
					void giveUp();
					return answer;
				}
			})
		});
		await world.advance(SAVED);
		page.issue('todo.rename', ONE, { signal: gives.signal });
		await world.advance(SAVED);
		const [outcome] = page.outcomes.values();
		seen.push(outcome.title ?? outcome);
		converged(world, page);
	}
	assert.deepEqual([...new Set(seen)], ['REPLICA_COMMAND_OUTCOME_PENDING', 'ONE']);
	assert.deepEqual(reports(), []);
});

test('and may issue another one under its id as soon as it is told', async () => {
	for (let turns = 0; turns < 30; turns += 1) {
		const { world, page: before } = await disconnected();
		await before.close();
		// The caller hears through fewer promises from commands whose code was there at once.
		const page = opened(world, { eager: turns % 2 === 0 });
		await world.advance(SAVED);
		// The one that is given up is behind this one, and is not sent.
		page.issue('todo.rename', ONE);
		const gives = new AbortController();
		const call = page.issue('todo.finish', { id: '2', done: 'yes' }, { signal: gives.signal });
		call.catch(() => page.issue('todo.rename', TWO, { commandId: call.commandId }));
		for (let turn = 1; turn < turns; turn += 2) await macrotask();
		gives.abort();
		await world.advance(SAVED);
		assert.deepEqual(titles(page), ['ONE', 'TWO'], `given up after ${turns}`);
		await connected(world, page);
		assert.deepEqual(world.service.ran.map(({ input }) => input), [ONE, TWO]);
		assert.equal(page.outcomes.get(call.commandId).title, 'TWO');
		converged(world, page);
		assert.deepEqual(reports(), []);
	}
});

test('what is taken back is gone from every page', async () => {
	const { world, page } = await disconnected();
	const gives = new AbortController();
	page.issue('todo.rename', TWO);
	page.issue('todo.rename', ONE, { signal: gives.signal });
	await world.advance(SAVED);
	const other = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(titles(other), ['ONE', 'TWO']);
	gives.abort();
	await world.settle();
	assert.deepEqual([...page.outcomes.values()], ['pending', 'REPLICA_COMMAND_ABORTED']);
	assert.deepEqual(titles(other), [OLD[0], 'TWO']);
});

test('whenever that is, the next one goes on', async () => {
	const met = new Set();
	for (const anew of [false, true]) {
		for (let turns = 0; turns < 40; turns += 1) {
			const world = new CommandWorld();
			const page = opened(world);
			await world.advance(SAVED);
			const gives = new AbortController();
			page.issue('todo.rename', ONE, { signal: gives.signal });
			page.issue('todo.rename', TWO);
			if (anew) {
				// They are prepared once more, on the disk already.
				for (let turn = 0; turn < 2; turn += 1) await macrotask();
				page.replica.invalidateAuthorization();
			}
			for (let turn = 0; turn < turns; turn += 1) await macrotask();
			gives.abort();
			// The shortest pause is longer, and begins only after a request in vain.
			await world.advance(900);
			assert.ok(page.sent.length > 0 || kept(world)[0].sent, `it paused after ${turns}`);
			await world.advance(4_100);
			const [one, two] = [...page.outcomes.values()].map((outcome) => outcome.title ?? outcome);
			assert.equal(two, 'TWO', `given up after ${turns}`);
			const ran = one === 'ONE' || one === 'REPLICA_COMMAND_OUTCOME_PENDING';
			assert.equal(world.service.ran.length, ran ? 2 : 1, one);
			converged(world, page);
			met.add(one);
			await page.close();
		}
	}
	assert.deepEqual(
		['ONE', 'REPLICA_COMMAND_ABORTED', 'REPLICA_COMMAND_OUTCOME_PENDING'].filter((one) => !met.has(one)),
		[]
	);
	assert.deepEqual(reports(), []);
});

test('who gives up what another page has sent is not told that it did not run', async () => {
	const { world, page } = await disconnected();
	const other = opened(world);
	await world.advance(SAVED);
	const gives = new AbortController();
	page.issue('todo.rename', ONE, { signal: gives.signal });
	await world.advance(SAVED);
	page.tab.hears = () => false;
	// This one pauses, and does not know that there is a network.
	await connected(world, other);
	assert.equal(world.service.ran.length, 1);
	assert.deepEqual([kept(world), [...page.outcomes.values()]], [[], ['pending']]);
	gives.abort();
	await world.settle();
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_OUTCOME_PENDING']);
	await world.advance(MINUTE);
	assert.equal(world.service.ran.length, 1);
	converged(world, page, other);
	assert.deepEqual(reports(), []);
});

test('and when it was rejected meanwhile, somebody is told', async () => {
	let late = 0;
	for (let turns = 0; turns < 40; turns += 1) {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		const gives = new AbortController();
		page.issue('todo.rename', { id: '1', title: 'unfit: BAD_REQUEST' }, { signal: gives.signal });
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		gives.abort();
		await world.advance(5_000);
		const [outcome] = page.outcomes.values();
		const told = [outcome, ...reports()];
		const ran = world.service.ledger.size > 0;
		assert.deepEqual(told.filter((code) => code !== 'REPLICA_COMMAND_OUTCOME_PENDING'), [
			ran ? 'REPLICA_COMMAND_REJECTED' : 'REPLICA_COMMAND_ABORTED'
		], `given up after ${turns}`);
		late += told.length - 1;
		converged(world, page);
	}
	assert.ok(late > 0);
});

test('who gives up as the store is closed is told whether the command stays', async () => {
	const met = new Set();
	for (let turns = 0; turns < 12; turns += 1) {
		const { world, page } = await disconnected();
		const gives = new AbortController();
		page.issue('todo.rename', ONE, { signal: gives.signal });
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		gives.abort();
		for (let turn = 0; turn < 12; turn += 1) {
			if (turn === turns) page.offline.destroy();
			await undefined;
		}
		await world.settle();
		const [outcome] = page.outcomes.values();
		assert.equal(kept(world).length, outcome === 'REPLICA_COMMAND_OUTCOME_PENDING' ? 1 : 0, `${outcome} after ${turns}`);
		met.add(outcome);
	}
	assert.deepEqual([...met].sort(), ['REPLICA_COMMAND_ABORTED', 'REPLICA_COMMAND_OUTCOME_PENDING']);
});

test('who gives up just before a sign-out is told what has become of it', async () => {
	for (let turns = 0; turns < 60; turns += 1) {
		const { world, page } = await disconnected();
		page.issue('todo.rename', TWO);
		const gives = new AbortController();
		page.issue('todo.rename', ONE, { signal: gives.signal });
		await world.advance(SAVED);
		gives.abort();
		for (let turn = 0; turn < turns; turn += 1) await (turn < 50 ? undefined : macrotask());
		await page.offline.signOut();
		await world.settle();
		// Either it was taken back, or the sign-out has found it: it is told once.
		assert.deepEqual(
			[...page.outcomes.values()],
			['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS', 'REPLICA_COMMAND_ABORTED'],
			`after ${turns}`
		);
		assert.deepEqual(reports(), [], `after ${turns}`);
	}
});

test('and if it was sent and the sign-out deletes it, somebody hears of that', async () => {
	const met = new Set();
	for (let turns = 0; turns < 60; turns += 1) {
		const { world, page } = await disconnected();
		const gives = new AbortController();
		page.issue('todo.rename', ONE, { signal: gives.signal });
		await world.advance(SAVED);
		gives.abort();
		for (let turn = 0; turn < turns; turn += 1) await (turn < 50 ? undefined : macrotask());
		await page.offline.signOut();
		await world.settle();
		assert.deepEqual(kept(world), []);
		const told = [...page.outcomes.values(), ...reports()];
		if (told[0] === 'REPLICA_COMMAND_OUTCOME_PENDING') met.add(told.shift());
		assert.deepEqual(told, ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS'], `after ${turns}`);
	}
	assert.equal(met.size, 1, 'some had heard that it stays');
});

test('a store that is closed tells its callers that the outcome is open', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	page.offline.destroy();
	await world.settle();
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_OUTCOME_PENDING']);
	assert.deepEqual(titles(page), OLD);
	assert.equal(kept(world).length, 1);
	page.openOffline('ada');
	await connected(world, page);
	assert.equal(world.service.ran.length, 1);
	converged(world, page);
});

/* 5. A store that ends, and another one in its place. */

test('who gives up what was sent hears that it stays, also if the store is closed then', async () => {
	for (let turns = 0; turns < 24; turns += 1) {
		const { world, page } = await disconnected();
		const gives = new AbortController();
		page.issue('todo.rename', ONE, { signal: gives.signal });
		await world.advance(SAVED);
		// It arrives, and no answer comes back.
		world.silences = () => true;
		await connected(world, page);
		gives.abort();
		for (let turn = 0; turn < turns; turn += 1) await undefined;
		page.offline.destroy();
		await world.settle();
		assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_OUTCOME_PENDING'], `after ${turns}`);
		assert.equal(kept(world).length, 1);
		assert.deepEqual(reports(), []);
	}
});

test('a command that waits for a store to open is of the one that has taken its place', async () => {
	for (const turns of [0, 1, 5, 14]) {
		const { world } = await left(['todo.rename', TWO]);
		world.online = true;
		const page = opened(world);
		page.issue('todo.rename', ONE);
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		page.openOffline('ada');
		await world.advance(SAVED);
		assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['TWO', 'ONE'], `after ${turns}`);
		converged(world, page);
	}
});

test('on a disk that fails no later command overtakes one that it has', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	world.profile.fail.put = new DOMException('no', 'QuotaExceededError');
	page.issue('todo.rename', { id: '1', title: 'later' });
	world.online = true;
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'storage-failed');
	assert.deepEqual([...page.outcomes.values()], [
		'REPLICA_COMMAND_OUTCOME_PENDING',
		'REPLICA_COMMAND_ABORTED'
	]);
	assert.deepEqual(page.sent, []);
});

test('who signs out is not told that a command stays which another tab had the answer to', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	const other = opened(world);
	await world.advance(SAVED);
	page.tab.hears = () => false;
	await connected(world, other);
	assert.deepEqual([kept(world), [...page.outcomes.values()]], [[], ['pending']]);
	await page.offline.signOut();
	await world.settle();
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
	assert.deepEqual(reports(), []);
});

test('who waits in another tab as the user signs out is told that it is over', async () => {
	const { world, page } = await disconnected();
	const other = opened(world);
	await world.advance(SAVED);
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	await other.offline.signOut();
	await world.settle();
	assert.deepEqual(kept(world), []);
	// The page that deleted it says which it was, and this one only that it is gone.
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
	assert.deepEqual(reports(), ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
	await connected(world, page, other);
	assert.deepEqual(world.service.ran, []);
});

/* 6. Predictions and the copy. */

test('a list that the server has answered has nothing of the copy, whatever is predicted in it', async () => {
	const { world } = await left(
		['todo.create', { id: 'n', title: 'new', done: 'no' }],
		['todo.cheer', { id: '2', title: 'cheered' }],
		['todo.finish', { id: '1', done: 'yes' }]
	);
	// On another device one was deleted, and one made.
	world.service.delete('ada', 'todos', '2');
	world.service.write('ada', 'todos', '3', { title: 'of another device' });
	const page = opened(world);
	page.render('undone');
	await world.advance(SAVED);
	assert.deepEqual([titles(page), titles(page, 'undone')], [[OLD[0], `${OLD[1]}!`, 'new'], [`${OLD[1]}!`, 'new']]);
	assert.equal(page.state.unconfirmed, true);
	// The server answers the queries, and cannot run the commands.
	world.service.fails = () => 'INTERNAL';
	await connected(world, page);
	assert.equal(page.state.unconfirmed, false);
	for (const [query, expected] of [
		['tasks', [OLD[0], 'of another device', 'new']],
		['undone', ['of another device', 'new']]
	]) {
		const { stale, status } = page.shown(query);
		assert.deepEqual([titles(page, query), stale, status], [expected, false, 'ready'], query);
	}
	world.service.fails = () => undefined;
	await world.advance(10 * MINUTE);
	converged(world, page);
});

test('what is computed from a row of the copy goes with that row', async () => {
	const { world, page } = await disconnected();
	await page.close();
	const later = opened(world);
	await world.advance(SAVED);
	later.issue('todo.cheer', { id: '1', title: 'cheered' });
	later.issue('todo.rename', { id: '2', title: 'renamed' });
	await world.advance(SAVED);
	assert.deepEqual(titles(later), [`${OLD[0]}!`, 'renamed']);
	// Another tab of hers brings another copy.
	world.service.write('ada', 'todos', '1', { title: 'changed' });
	world.online = true;
	const other = commandPage(world, { offline: {} });
	world.service.fails = () => 'INTERNAL';
	other.render('tasks');
	await other.replica.revalidate({ dependencies: ['todos'], models: [], relationships: [] });
	await world.advance(SAVED);
	assert.deepEqual(titles(other), ['changed!', 'renamed']);
	world.service.fails = () => undefined;
	await connected(world, later, other);
	await world.advance(10 * MINUTE);
	converged(world, later, other);
});

test('every page that shows what a command did has it in the copy before the command goes', async () => {
	const done = new CommandWorld();
	done.service.write('ada', 'todos', '1', { done: 'yes' });
	const { world, page } = await disconnected(done);
	// This one sends, and its own query has no such row; the other one only hears the answer.
	const sender = commandPage(world);
	sender.render('undone');
	await world.advance(SAVED);
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	world.online = true;
	sender.tab.dispatch('online');
	for (let turn = 0; turn < 400 && kept(world).length > 0; turn += 1) await macrotask();
	// What a page has not finished as it ends the disk takes back.
	for (let turn = 0; turn < 20; turn += 1) await macrotask();
	await page.kill();
	await sender.kill();
	assert.deepEqual([kept(world), commands(page)], [[], []]);
	world.online = false;
	const later = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(titles(later)[0], 'ONE');
});

test('nothing leaves the page for a store that has ended, wherever a command was', async () => {
	const met = new Set();
	const requests = (page) => page.requests.filter((query) => query.startsWith('Client_')).length;
	for (const ends of ['signOut', 'destroy']) {
		for (let turns = 0; turns < 60; turns += 1) {
			const world = new CommandWorld();
			const page = opened(world);
			await world.advance(SAVED);
			page.issue('todo.rename', ONE);
			for (let turn = 0; turn < turns; turn += 1) await (turn < 40 ? undefined : macrotask());
			const before = requests(page);
			await page.offline[ends]();
			await world.settle();
			assert.equal(requests(page), before, `${ends} after ${turns}`);
			const [outcome] = page.outcomes.values();
			const told = outcome.title ?? outcome;
			met.add(told);
			if (told === 'REPLICA_COMMAND_ABORTED') assert.deepEqual([world.service.ran, kept(world)], [[], []]);
			if (ends === 'destroy' && told === 'REPLICA_COMMAND_OUTCOME_PENDING') assert.equal(kept(world).length, 1);
			if (ends === 'signOut') assert.notEqual(told, 'REPLICA_COMMAND_OUTCOME_PENDING');
			assert.deepEqual(reports(), []);
		}
	}
	assert.deepEqual(
		['REPLICA_COMMAND_ABORTED', 'REPLICA_COMMAND_OUTCOME_PENDING', 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS'].filter((one) => !met.has(one)),
		[]
	);
});

test('nor one that waited for a credential, or for a command that is not kept', async () => {
	for (const ends of ['signOut', 'destroy', 'online']) {
		for (const waits of ['credential', 'command', 'command of a plain transport']) {
			const world = new CommandWorld();
			let credential;
			const page = opened(world, {
				session: { getAuth: () => credential?.promise ?? {} },
				// One that does not say when it sends.
				...(waits.endsWith('transport')
					? { through: ({ dispatch, status }) => ({ dispatch: (request) => dispatch(request), status }) }
					: {})
			});
			await world.advance(SAVED);
			if (waits === 'credential') credential = deferred();
			else {
				world.transit = () => 400;
				page.issue('secret.write', { id: '1', title: 'first' });
			}
			page.issue('todo.rename', ONE);
			for (let turn = 0; turn < 60; turn += 1) await macrotask();
			assert.equal(kept(world).length, 1);
			const sent = () => page.requests.filter((query) => query === 'Client_todo_rename').length;
			assert.equal(sent(), 0);
			if (ends === 'online') page.tab.dispatch('online');
			else await page.offline[ends]();
			world.transit = () => 1;
			credential?.resolve({});
			await world.advance(5_000);
			// A store that goes on asks first whose session it is now.
			assert.deepEqual(
				page.sent.map(({ name }) => name).filter((name) => name !== 'secret.write'),
				ends === 'online' ? ['status', 'todo.rename'] : [],
				`${ends}, ${waits}`
			);
		}
	}
});

test('nor does one wait that is issued just as the queue has come to its end', async () => {
	for (let turns = 0; turns < 40; turns += 1) {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		const { locks } = page.tab.navigator;
		// The page hears late that it has given the lock back.
		page.tab.navigator.locks = {
			request: (name, run) =>
				locks.request(name, run).finally(() =>
					world.profile.work(async () => {
						for (let turn = 0; turn < 20; turn += 1) await macrotask();
					})
				)
		};
		page.issue('todo.rename', ONE);
		while (world.service.ran.length === 0 || kept(world).length > 0) await macrotask();
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		page.issue('todo.rename', TWO);
		await world.advance(SAVED);
		assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE', 'TWO'], `after ${turns}`);
	}
});

test('what comes to the disk after the next store has read it is sent all the same', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	// The store has much to do with the disk as it is replaced.
	for (let looks = 0; looks < 50; looks += 1) page.tab.dispatch('visibilitychange');
	page.issue('todo.rename', ONE);
	page.openOffline('ada');
	await world.advance(SAVED);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE']);
	converged(world, page);
});

test('a store whose disk fails as a command is refused says nothing more', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	world.service.fails = (name) => {
		if (name === undefined) return undefined;
		world.profile.fail.put = new DOMException('disk full', 'QuotaExceededError');
		return 'BAD_REQUEST';
	};
	// An error that nobody handles fails the test.
	await connected(world, page);
	assert.deepEqual([page.state.reason, page.state.error], ['storage-failed', world.profile.fail.put]);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_OUTCOME_PENDING']);
	assert.deepEqual(kept(world).map(({ refused }) => refused), [undefined], 'for the next store');
});

test('nor for one that another tab has ended, which this page has not heard of', async () => {
	const { world, page } = await disconnected();
	world.online = true;
	page.replica.invalidateAuthorization();
	await connected(world, page);
	const other = opened(world);
	await world.advance(SAVED);
	page.tab.hears = () => false;
	await other.offline.signOut();
	page.issue('todo.rename', ONE);
	await world.settle();
	assert.equal(page.state.reason, 'replaced');
	assert.deepEqual([commands(page), kept(world)], [[], []]);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_ABORTED']);
});

test('a command that waits for a store which ends before it has opened ends with it', async () => {
	for (const [ends, name, expected] of [
		['destroy', 'todo.rename', 'REPLICA_COMMAND_ABORTED'],
		['signOut', 'todo.rename', 'REPLICA_COMMAND_ABORTED'],
		// One that is not to be kept goes as without a store, and so does any if there is no disk.
		['destroy', 'secret.write', 'ONE'],
		['fails', 'todo.rename', 'ONE']
	]) {
		const world = new CommandWorld();
		const page = opened(world, { offline: false });
		await world.advance(SAVED);
		if (ends === 'fails') world.profile.fail.open = new DOMException('no', 'UnknownError');
		page.openOffline('ada');
		page.issue(name, ONE);
		if (ends !== 'fails') void page.offline[ends]();
		await world.settle();
		const [outcome] = page.outcomes.values();
		assert.deepEqual([outcome.title ?? outcome, world.service.ran.length], [expected, Number(expected === 'ONE')], `${ends}, ${name}`);
	}
});

test('nor does one that was issued on her page go as his, whose page it is once its code is loaded', async () => {
	const world = new CommandWorld();
	const { promise, resolve: loaded } = deferred();
	world.loads = () => promise;
	const page = opened(world);
	await world.advance(SAVED);
	page.issue('todo.rename', ONE);
	world.session = 'bob';
	await page.refresh('tasks').catch(() => undefined);
	await world.settle();
	assert.deepEqual([page.replica.scope.user, page.state.reason], ['bob', 'user-mismatch']);
	loaded(true);
	await world.advance(SAVED);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_SCOPE_INVALIDATED']);
	assert.deepEqual([world.service.ran, kept(world)], [[], []]);
});

/** What loads the code of commands for a page of this `world` waits for what this yields. */
function slowCode(world) {
	const { promise, resolve } = deferred();
	world.loads = () => promise;
	return () => resolve(true);
}

test('what is left on the disk is sent, though another store is opened before the code of commands is there', async () => {
	for (const how of ['in its place', 'after it']) {
		for (const between of [0, 2, 20, 60]) {
			for (const after of [0, 1, 40]) {
				const { world, calls } = await left(['todo.rename', ONE]);
				world.online = true;
				const loaded = slowCode(world);
				const page = opened(world);
				for (let turn = 0; turn < between; turn += 1) await macrotask();
				if (how === 'after it') page.offline.destroy();
				page.openOffline('ada');
				for (let turn = 0; turn < after; turn += 1) await macrotask();
				loaded();
				await world.advance(SAVED);
				assert.deepEqual(ids(commands(page)), ids(calls), `${how}, after ${between} turns and ${after}`);
				converged(world, page);
			}
		}
	}
	assert.deepEqual(reports(), []);
});

test('one that waits for the code of commands ends with its store, unless there is another by then', async () => {
	for (const ends of ['destroy', 'signOut', 'nobody', 'refused', 'another']) {
		const world = new CommandWorld();
		const loaded = slowCode(world);
		const page = opened(world);
		await world.advance(SAVED);
		const { commandId } = page.issue('todo.rename', ONE);
		await world.settle();
		if (ends === 'another' || ends === 'nobody') page.openOffline(ends === 'nobody' ? null : 'ada');
		else if (ends !== 'refused') await page.offline[ends]();
		else {
			world.session = null;
			void page.refresh('tasks');
		}
		await world.settle();
		loaded();
		await world.advance(SAVED);
		const outcome = page.outcomes.get(commandId);
		const expected = ends === 'another' ? ['ONE', ['ONE']] : [ABORTED, []];
		assert.deepEqual([outcome.title ?? outcome, first(world)], expected, ends);
		assert.deepEqual(kept(world), []);
	}
	assert.deepEqual(reports(), []);
});

test('and one over nothing but a copy ends as without a store, if nobody is named as the code comes', async () => {
	for (const refused of [true, false]) {
		const { world, page: before } = await disconnected();
		await before.close();
		const loaded = slowCode(world);
		const page = opened(world);
		await world.advance(SAVED);
		assert.deepEqual(titles(page), OLD);
		const { commandId } = page.issue('todo.rename', ONE);
		if (refused) {
			world.session = null;
			world.online = true;
			void page.refresh('tasks');
			// Another store for the same user knows them once it shows the copy.
		} else page.openOffline('ada');
		await world.settle();
		assert.deepEqual([page.state.reason, page.replica.scope], [refused ? 'refused' : undefined, undefined]);
		loaded();
		await world.advance(SAVED);
		assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_SCOPE_INVALIDATED');
		assert.deepEqual([first(world), kept(world), reports()], [[], [], []]);
	}
});

test('and so does one whose page is given another token, as it knows nobody until its next answer', async () => {
	const world = new CommandWorld();
	const loaded = slowCode(world);
	const page = opened(world);
	await world.advance(SAVED);
	assert.equal(page.replica.scope.user, 'ada');
	const { commandId } = page.issue('todo.rename', ONE);
	await world.settle();
	page.client.invalidateAuthorization();
	assert.equal(page.replica.scope, undefined);
	await world.settle();
	assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_SCOPE_INVALIDATED');
	// The next one is hers again, as soon as there was an answer.
	await page.refresh('tasks');
	page.issue('todo.rename', TWO);
	loaded();
	await world.advance(SAVED);
	assert.deepEqual([world.service.ran.map(({ input }) => input.title), kept(world), reports()], [['TWO'], [], []]);
});

test('however often another store is opened meanwhile, its caller hears the answer', async () => {
	for (const title of ['ONE', 'refuse']) {
		const world = new CommandWorld();
		const loaded = slowCode(world);
		// The first store is not open yet as it is issued.
		const page = opened(world);
		const { commandId } = page.issue('todo.rename', { id: '1', title });
		for (let stores = 0; stores < 3; stores += 1) {
			page.openOffline('ada');
			await world.advance(SAVED);
		}
		loaded();
		await world.advance(MINUTE);
		const outcome = page.outcomes.get(commandId);
		assert.equal(outcome.title ?? outcome, title === 'ONE' ? 'ONE' : 'REPLICA_COMMAND_REJECTED');
		converged(world, page);
	}
	assert.deepEqual(reports(), []);
});

test('a signal ends at once what waits for the code of commands, whichever store is open', async () => {
	for (const stores of [0, 1, 2]) {
		const world = new CommandWorld();
		const loaded = slowCode(world);
		const page = opened(world, stores === 0 ? { offline: false } : {});
		await world.advance(SAVED);
		const gives = new AbortController();
		const { commandId } = page.issue('todo.rename', ONE, { signal: gives.signal });
		await world.settle();
		if (stores === 2) page.openOffline('ada');
		await world.settle();
		gives.abort();
		await world.settle();
		assert.equal(page.outcomes.get(commandId), ABORTED);
		loaded();
		await world.advance(SAVED);
		assert.deepEqual([first(world), kept(world)], [[], []]);
		// It is in nobody's way.
		page.issue('secret.write', { id: '1', title: 'later' });
		await world.advance(SAVED);
		assert.deepEqual(first(world), ['later']);
	}
});

test('an attempt that is repeated gives way to what the disk has by then, as the first one does', async () => {
	const { world } = await left(['todo.rename', ONE]);
	world.online = true;
	let credential = {};
	const page = opened(world, { offline: false, session: { getAuth: () => credential } });
	await world.advance(SAVED);
	const { promise, resolve } = deferred();
	world.loses = (query) => {
		if (query !== 'Client_secret_write') return false;
		world.loses = () => false;
		credential = promise;
		return true;
	};
	const { commandId } = page.issue('secret.write', { id: '1', title: 'later' }, { transportRetries: 1 });
	await world.settle();
	assert.equal(commands(page).length, 1, 'and the next one waits for its credential');
	page.openOffline('ada');
	await world.settle();
	resolve({});
	await world.advance(SAVED);
	assert.deepEqual(first(world), ['ONE', 'later']);
	assert.equal(page.outcomes.get(commandId).title, 'later');
});

/* 7. A command is known by its place on the disk. */

test('a page that hears late that a command was taken back, and another issued under its id, has that', async () => {
	const { world, page } = await disconnected();
	const other = opened(world);
	await world.advance(SAVED);
	page.issue('todo.rename', TWO);
	const gives = new AbortController();
	const { commandId } = page.issue('todo.rename', ONE, { signal: gives.signal });
	await world.advance(SAVED);
	assert.deepEqual(titles(other), ['ONE', 'TWO']);
	other.tab.hears = () => false;
	gives.abort();
	await world.settle();
	page.issue('todo.rename', { id: '1', title: 'instead' }, { commandId });
	await world.advance(SAVED);
	await page.kill();
	other.tab.dispatch('visibilitychange');
	await world.settle();
	assert.deepEqual(titles(other), ['instead', 'TWO']);
	await connected(world, other);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['TWO', 'instead']);
	converged(world, other);
	assert.deepEqual(reports(), []);
});

test('nor does it send the one that was taken back in place of that', async () => {
	const { world, page } = await disconnected();
	const other = opened(world);
	await world.advance(SAVED);
	page.issue('todo.rename', TWO);
	const gives = new AbortController();
	const { commandId } = page.issue('todo.rename', ONE, { signal: gives.signal });
	await world.advance(MINUTE);
	// The other one sends the first, which takes its time, and hears nothing meanwhile.
	other.tab.hears = () => false;
	world.transit = () => 200;
	world.online = true;
	other.tab.dispatch('online');
	while (commands(other).length === 0) await macrotask();
	const turns = async () => {
		for (let turn = 0; turn < 40; turn += 1) await macrotask();
	};
	gives.abort();
	await turns();
	assert.deepEqual([...page.outcomes.values()], ['pending', 'REPLICA_COMMAND_ABORTED']);
	page.issue('todo.rename', { id: '1', title: 'instead' }, { commandId });
	await turns();
	assert.deepEqual(kept(world).map(({ input }) => input.title), ['TWO', 'instead']);
	await page.kill();
	await world.advance(900);
	assert.deepEqual(
		other.sent.map(({ name, input }) => input?.title ?? name),
		['status', 'TWO', 'instead'],
		'without a pause, or another question'
	);
	await world.advance(SAVED);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['TWO', 'instead']);
	converged(world, other);
});

test('a page goes on by itself after one whose answer it has heard, and that is still there', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	page.issue('todo.rename', TWO);
	await world.advance(SAVED);
	const other = opened(world);
	await world.advance(SAVED);
	other.tab.hears = (data) => {
		// The page that sent it ends before it can delete it.
		if (typeof data !== 'string') void page.kill();
		return true;
	};
	world.online = true;
	page.tab.dispatch('online');
	await world.settle();
	assert.deepEqual([world.service.ran.length, kept(world).length, page.tab.alive], [1, 2, false]);
	// No browser says that there is a network, and nobody does anything.
	await world.advance(2 * MINUTE);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE', 'TWO']);
	converged(world, other);
});

test('an id that is issued again after its answer is not taken for the one before', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	const other = opened(world);
	await world.advance(SAVED);
	world.online = false;
	const { commandId } = page.issue('todo.rename', { id: '1', title: 'refuse' });
	await world.advance(SAVED);
	await connected(world, page, other);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_REJECTED']);
	world.online = false;
	page.issue('todo.rename', { id: '1', title: 'refuse' }, { commandId });
	await world.advance(SAVED);
	other.tab.dispatch('visibilitychange');
	await world.advance(SAVED);
	assert.deepEqual([ids(kept(world)), titles(other)], [[commandId], ['refuse', OLD[1]]]);
	await connected(world, page, other);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_REJECTED']);
	converged(world, page, other);
	assert.deepEqual(reports(), []);
});

test('a page that hears of a refused one does not tell of it again, however often it looks', async () => {
	const { world, page } = await disconnected();
	const other = opened(world);
	await world.advance(SAVED);
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	world.service.fails = (name) => (name === undefined ? undefined : 'FORBIDDEN');
	await connected(world, other, page);
	for (const { tab } of [page, other, page, other]) {
		tab.dispatch('visibilitychange');
		await world.advance(SAVED);
	}
	assert.equal(kept(world).length, 1);
	// It was sent without a network before. The page that sent it knows of nobody who waits.
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
	assert.deepEqual(reports(), ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
});

test('a refused one that another page issues again is told of by a sign-out', async () => {
	const { world, page } = await disconnected();
	const { commandId } = page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	world.service.fails = (name) => (name === undefined ? undefined : 'FORBIDDEN');
	await connected(world, page);
	assert.equal(kept(world)[0].refused, 'FORBIDDEN');
	world.online = false;
	const other = opened(world);
	await world.advance(MINUTE);
	reports();
	other.issue('todo.rename', { id: '1', title: 'again' }, { commandId });
	await world.advance(SAVED);
	await other.close();
	page.tab.dispatch('visibilitychange');
	await world.advance(SAVED);
	assert.deepEqual(titles(page), ['again', OLD[1]]);
	reports();
	await page.offline.signOut();
	assert.deepEqual(kept(world), []);
	assert.deepEqual(reports(), ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
});

test('nor does one go untold that is refused once more as the store ends', async () => {
	const AMBIGUOUS = 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS';
	// Who sends it, and whether another page has told of the one before it, and is open then.
	for (const [sends, tells] of [['page', false], ['page', true], ['other', true]]) {
		for (let turns = 0; turns < 60; turns += 1) {
			const { world, page } = await disconnected();
			world.service.fails = (name) => (name === undefined ? undefined : 'FORBIDDEN');
			const { commandId } = page.issue('todo.rename', ONE);
			await connected(world, page);
			assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_REJECTED');
			const other = tells ? opened(world) : page;
			await world.advance(SAVED);
			assert.equal(reports().length, Number(tells));
			world.online = false;
			page.issue('todo.rename', TWO, { commandId });
			await world.advance(SAVED);
			if (sends === 'other') page.offline.destroy();
			world.online = true;
			(sends === 'other' ? other : page).tab.dispatch('online');
			for (let turn = 0; turn < turns; turn += 1) await macrotask();
			(sends === 'other' ? other : page).offline.destroy();
			await world.settle();
			await other.offline.signOut();
			await world.settle();
			const outcome = page.outcomes.get(commandId);
			assert.ok([PENDING, AMBIGUOUS].includes(outcome));
			// A page cannot know whether another one still told of what it had refused.
			const again = other !== page && sends === 'page';
			const told = outcome === PENDING || again ? [AMBIGUOUS] : [];
			assert.deepEqual(reports(), told, `${sends}, ${tells}, after ${turns}`);
		}
	}
});

test('a page that has told of a refused one tells of the next one under its id too, once', async () => {
	const { world, page } = await disconnected();
	world.service.fails = (name) => (name === undefined ? undefined : 'FORBIDDEN');
	const { commandId } = page.issue('todo.rename', ONE);
	await connected(world, page);
	const other = opened(world);
	await world.advance(SAVED);
	assert.equal(reports().length, 1);
	other.tab.hears = () => false;
	page.issue('todo.rename', TWO, { commandId });
	await world.advance(SAVED);
	assert.deepEqual([page.outcomes.get(commandId), reports()], ['REPLICA_COMMAND_REJECTED', []]);
	for (const told of [['REPLICA_COMMAND_REJECTED'], []]) {
		other.tab.dispatch('online');
		await world.advance(MINUTE);
		assert.deepEqual(reports(), told);
	}
});

test('who waits is not put in the place of another that has the id by now', async () => {
	const { world, page } = await disconnected();
	const { commandId } = page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	const other = opened(world);
	await world.advance(SAVED);
	page.tab.hears = () => false;
	await connected(world, other);
	assert.deepEqual([kept(world), [...page.outcomes.values()]], [[], ['pending']]);
	world.online = false;
	other.issue('todo.rename', { id: '1', title: 'again' }, { commandId });
	await world.advance(MINUTE);
	await other.close();
	page.tab.dispatch('visibilitychange');
	await world.advance(SAVED);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
	assert.deepEqual(kept(world).map(({ input }) => input.title), ['again']);
	assert.deepEqual(titles(page), ['again', OLD[1]]);
});

/* 8. What the answers leave in doubt. */

test('what the answers of a long queue leave in doubt is asked for now and then, and at its end', async () => {
	for (const ends of ['the queue', 'the store']) {
		const { world, page } = await disconnected();
		for (let number = 0; number < 40; number += 1) page.issue('todo.create', { id: `n${number}`, title: `${number}`, done: 'no' });
		await world.advance(MINUTE);
		// Each fails once, so each answer may be an old one.
		let tried = 0;
		world.service.fails = () => ((tried += 1) % 2 === 1 ? 'INTERNAL' : undefined);
		page.requests.length = 0;
		world.online = true;
		page.tab.dispatch('online');
		const asked = () => page.requests.filter((query) => query === 'tasks').length;
		const at = [];
		const until = ends === 'the queue' ? 0 : 20;
		for (let second = 0; second < 600 && kept(world).length > until; second += 1) {
			const before = asked();
			await world.advance(1_000);
			if (asked() > before) at.push(second);
		}
		assert.equal(kept(world).length <= until, true);
		const pauses = at.slice(1).map((second, before) => second - at[before]);
		if (ends === 'the queue') {
			assert.ok(pauses.length > 1 && pauses.slice(0, -1).every((pause) => pause >= 59 && pause <= 62), `asked at ${at}`);
			assert.ok(600 > at.at(-1) && world.service.ran.length === 40);
			await world.advance(1_000);
			converged(world, page);
			continue;
		}
		const before = asked();
		page.offline.destroy();
		await world.settle();
		assert.equal(asked(), before + 1, 'by the store that has ended');
	}
});

test('nor does one that is left in doubt wait for those behind it', async () => {
	const { world, page } = await disconnected();
	for (const id of ['a', 'b', 'c']) page.issue('todo.create', { id, title: id, done: 'no' });
	await world.advance(MINUTE);
	// The first two fail once, and the last one always.
	const tried = new Set();
	world.service.fails = (name, { id } = {}) => {
		if (name === undefined || (tried.has(id) && id !== 'c')) return undefined;
		tried.add(id);
		return 'INTERNAL';
	};
	page.requests.length = 0;
	world.online = true;
	page.tab.dispatch('online');
	const asked = () => page.requests.filter((query) => query === 'tasks').length;
	while (kept(world).length > 1) await world.advance(1_000);
	const before = asked();
	await world.advance(MINUTE - 5_000);
	assert.equal(asked(), before);
	await world.advance(10_000);
	assert.equal(asked(), before + 1, 'of the second');
	await world.advance(10 * MINUTE);
	assert.equal(asked(), before + 1, 'and then there is no doubt');
	assert.equal(kept(world).length, 1);
});

test('nor is it asked for sooner for one that came before', async () => {
	const { world, page } = await disconnected();
	await connected(world, page);
	const tried = new Set();
	world.service.fails = (name, { id } = {}) => {
		if (name === undefined || (tried.has(id) && id !== 'd')) return undefined;
		tried.add(id);
		return 'INTERNAL';
	};
	page.requests.length = 0;
	const asked = () => page.requests.filter((query) => query === 'tasks').length;
	const create = (id) => page.issue('todo.create', { id, title: id, done: 'no' });
	create('a');
	await world.advance(30_000);
	create('b');
	await world.advance(20_000);
	assert.equal(asked(), 2, 'each was the last');
	create('c');
	create('d');
	await world.advance(20_000);
	assert.deepEqual([asked(), kept(world).length], [2, 1]);
	await world.advance(30_000);
	assert.equal(asked(), 3, 'a minute after the second');
});

/* 9. The order of issue, also across a change of store. */

test('commands are sent in the order of issue, whenever another store is opened among them', async () => {
	const edit = (page, title) => page.issue('todo.rename', { id: '1', title });
	for (const ends of [false, true]) {
		for (const slow of [0, 10, 40]) {
			for (let moment = 0; moment < 60; moment += 3) {
				const world = new CommandWorld();
				const page = opened(world, { offline: false });
				await world.advance(SAVED);
				world.loads = async () => {
					for (let turn = 0; turn < slow; turn += 1) await macrotask();
					return true;
				};
				page.openOffline('ada');
				for (const title of ['1', '2', '3', '4']) edit(page, title);
				for (let turn = 0; turn < moment; turn += 1) await macrotask();
				if (ends) page.offline.destroy();
				page.openOffline('ada');
				edit(page, '5');
				await world.advance(2 * MINUTE);
				const ran = world.service.ran.map(({ input }) => input.title);
				assert.deepEqual(ran, ['1', '2', '3', '4', '5'], `${ends}, ${slow}, ${moment}`);
				// What the store that ended had on the disk its callers hear no more of.
				const told = [...page.outcomes.values()].map((outcome) => outcome.title ?? outcome);
				assert.ok(told.every((outcome, at) => [ran[at], PENDING].includes(outcome)), `${told}`);
				converged(world, page);
			}
		}
	}
});

test('what waits for a store that fails to open goes before what is issued as it tells of that', async () => {
	const world = new CommandWorld();
	const page = opened(world, { offline: false });
	await world.advance(SAVED);
	page.tab.indexedDB = { open: () => assert.fail('no') };
	page.openOffline('ada');
	page.issue('todo.rename', { id: '1', title: '1' });
	page.offline.subscribe(({ status }) => {
		if (status === 'off') page.issue('todo.rename', { id: '1', title: '2' });
	});
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'storage-failed');
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['1', '2']);
});

/* 10. A disk that does not answer. */

/** A page with a store whose disk takes what it is given, and says nothing any more. */
async function silent() {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	page.tab.told = () => false;
	return { world, page };
}

test('who waits for a disk that does not answer hears that the command may be there', async () => {
	const { world, page } = await silent();
	page.issue('todo.rename', ONE);
	await world.advance(29_000);
	assert.deepEqual([...page.outcomes.values()], ['pending']);
	await world.advance(2_000);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_OUTCOME_PENDING']);
	assert.equal(page.state.reason, 'storage-failed');
	assert.deepEqual([world.service.ran, kept(world).length], [[], 1]);
	await page.close();
	const next = opened(world);
	await world.advance(SAVED);
	assert.equal(world.service.ran.length, 1);
	converged(world, next);
});

test('nor is who takes one back told that it will not run', async () => {
	const { world, page } = await disconnected();
	const gives = new AbortController();
	page.issue('todo.rename', ONE, { signal: gives.signal });
	await world.advance(SAVED);
	page.tab.told = () => false;
	gives.abort();
	await world.advance(MINUTE);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_OUTCOME_PENDING']);
});

test('a store that does not open in time has its commands sent as without one', async () => {
	const world = new CommandWorld();
	const page = opened(world, { offline: false });
	await world.advance(SAVED);
	const { indexedDB } = page.tab;
	let late;
	page.tab.indexedDB = {
		open: (...args) => {
			const request = indexedDB.open(...args);
			return new Proxy(request, {
				set: (_, name, handler) => {
					if (name === 'onsuccess') request.onsuccess = () => (late = handler);
					else request[name] = handler;
					return true;
				},
				get: (_, name) => request[name]
			});
		},
		deleteDatabase: () => ({})
	};
	page.openOffline('ada');
	page.issue('todo.rename', ONE);
	await world.advance(29_000);
	assert.deepEqual([...page.outcomes.values()], ['pending']);
	await world.advance(2_000);
	assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE']);
	assert.equal(page.state.reason, 'storage-failed');
	late();
	await world.settle();
	assert.equal(page.tab.connections.size, 0, 'nobody uses it');
	// Nor is anybody told that the copy is gone.
	const signsOut = assert.rejects(page.offline.signOut(), /does not answer/);
	await world.advance(2 * MINUTE);
	await signsOut;
});

/* 11. Who hears that a command did not run can go by that. */

test('a command that there is no artifact for any more is told of once the disk has it so', async () => {
	const { world } = await left(['todo.rename', ONE]);
	world.service.deploy(3);
	world.online = true;
	const page = opened(world);
	const { reportError } = globalThis;
	let held;
	globalThis.reportError = () => {
		held = kept(world).map(({ refused }) => typeof refused);
		// The application loads the page anew as it hears that.
		page.tab.kill();
	};
	try {
		await world.advance(MINUTE);
	} finally {
		globalThis.reportError = reportError;
	}
	assert.deepEqual(held, ['string']);
	opened(world);
	await world.advance(MINUTE);
	assert.deepEqual(world.service.ran, []);
	reports();
});

test('nor is one that another page has sent since told as one that did not run', async () => {
	const { world } = await left(['todo.rename', ONE], ['todo.rename', TWO]);
	world.service.deploy(3);
	// It knows nobody, so it cannot say yet that there is no such command any more.
	const page = opened(world);
	await world.advance(SAVED);
	const { rows } = world.profile.databases.get(DATABASE).stores.get('commands');
	assert.deepEqual([...rows.values()].map(({ sent }) => sent), [true, false]);
	for (const row of rows.values()) row.sent = true;
	await connected(world, page);
	await world.advance(MINUTE);
	assert.deepEqual(kept(world).map(({ refused, sent }) => [typeof refused, sent]), [['string', true], ['string', true]]);
	assert.deepEqual(reports(), Array(2).fill('REPLICA_COMMAND_TRANSPORT_AMBIGUOUS'));
});

test('nor is a command told as refused that another page had run meanwhile', async () => {
	const { world, page } = await disconnected();
	// Without locks two pages send the same one. This one hears of nothing.
	page.tab.navigator = undefined;
	page.tab.hears = () => false;
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	const [{ order }] = kept(world);
	world.service.fails = () => {
		// The role is taken from the user as the other one is answered.
		world.service.fails = () => undefined;
		const { commandId } = kept(world)[0];
		world.service.command('ada', 'todo.rename', { commandId, input: ONE }, 'sha256:other');
		world.profile.databases.get(`${DATABASE}`).stores.get('commands').rows.delete(order);
		return 'FORBIDDEN';
	};
	await connected(world, page);
	await world.advance(MINUTE);
	assert.equal(world.service.ran.length, 1);
	assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE']);
	converged(world, page);
});

test('without locks a refusal is not told as one that did not run, for another page may have sent it', async () => {
	for (const missing of [[], ['navigator']]) {
		const world = new CommandWorld();
		const page = opened(world, { missing });
		await world.advance(SAVED);
		world.service.fails = (name) => (name === undefined ? undefined : 'FORBIDDEN');
		page.issue('todo.rename', ONE);
		await world.advance(SAVED);
		assert.deepEqual(
			[...page.outcomes.values()],
			[missing.length > 0 ? 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS' : 'REPLICA_COMMAND_REJECTED']
		);
	}
});

test('a sign-out tells of a refused one that the page had no time to tell of', async () => {
	const { world } = await left(['todo.rename', ONE]);
	world.service.fails = (name) => (name === undefined ? undefined : 'FORBIDDEN');
	const page = opened(world);
	let signsOut;
	world.profile.committed = () => {
		if (kept(world)[0]?.refused !== undefined) signsOut ??= page.offline.signOut();
	};
	await connected(world, page);
	await world.advance(MINUTE);
	await signsOut;
	assert.deepEqual(kept(world), []);
	// It was sent before, without a network.
	assert.deepEqual(reports(), ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
});

test('what is issued once the store has ended goes as without one', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	page.offline.destroy();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE']);
	assert.deepEqual(kept(world), []);
});

test('who waits for a store that ends is told by what the disk was given, once that is known', async () => {
	const { world, page } = await silent();
	page.issue('todo.rename', ONE);
	await world.settle();
	page.offline.destroy();
	await world.advance(2 * MINUTE);
	assert.equal(kept(world).length, 1);
	assert.deepEqual([...page.outcomes.values()], [PENDING]);
});

test('what waits for a store that fails does not go before what the last store has left', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', { id: '1', title: '1' });
	await world.advance(SAVED);
	const { indexedDB } = page.tab;
	page.tab.indexedDB = { open: () => assert.fail('no') };
	world.online = true;
	page.openOffline('ada');
	page.issue('todo.rename', { id: '1', title: '2' });
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'storage-failed');
	assert.deepEqual([...page.outcomes.values()], [PENDING, 'REPLICA_COMMAND_ABORTED']);
	assert.deepEqual(world.service.ran, []);
	page.tab.indexedDB = indexedDB;
	page.openOffline('ada');
	await world.advance(MINUTE);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['1']);
	converged(world, page);
	// Since a store has read the disk nothing is left that could come first.
	page.tab.indexedDB = { open: () => assert.fail('no') };
	page.openOffline('ada');
	page.issue('todo.rename', { id: '1', title: '3' });
	await world.advance(SAVED);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['1', '3']);
});

test('a store that ends tells the other pages after all that it still had to write', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	const other = opened(world);
	await world.advance(SAVED);
	// It has more to write than the command.
	page.tab.dispatch('visibilitychange');
	page.issue('todo.rename', ONE);
	page.offline.destroy();
	await world.advance(5_000);
	assert.deepEqual([...page.outcomes.values()], [PENDING]);
	assert.equal(world.service.ran.length, 1);
	converged(world, other);
});

test('a page that hears an answer to what it does not know looks once the other page is done', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	const other = opened(world);
	await world.advance(SAVED);
	other.tab.hears = (data) => {
		// The page that sent it ends before it can delete it.
		if (typeof data !== 'string') void page.kill();
		return true;
	};
	page.issue('todo.rename', ONE);
	await world.settle();
	assert.equal(page.tab.alive, false);
	// No browser says anything, and nobody does.
	await world.advance(MINUTE);
	assert.equal(world.service.ran.length, 1);
	converged(world, other);
});

test('a page whose credential has changed asks on after a 503, and sends what it keeps', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	world.failing = true;
	await connected(world, page);
	page.replica.invalidateAuthorization();
	await world.advance(5 * MINUTE);
	assert.equal(page.replica.scope, undefined);
	world.failing = false;
	await world.advance(MINUTE + SAVED);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE']);
	converged(world, page);
});

/* 12. Other rights, and another user, that only a command hears of. */

/** A page that shows nothing of what the commands change, without a store unless told. */
async function elsewhere(offline = false) {
	const world = new CommandWorld();
	const page = commandPage(world, { offline });
	page.render('external');
	await world.advance(SAVED);
	return { world, page };
}

test('a command of a user who has other rights now goes on under these, and runs once', async () => {
	const { world, page } = await elsewhere();
	world.service.role = 'owner';
	const call = page.issue('todo.create', { title: 'new', done: 'no' });
	await world.settle();
	assert.deepEqual(page.outcomes.get(call.commandId), call.input);
	assert.deepEqual(ids(commands(page)), [call.commandId, call.commandId], 'refused, and sent once more');
	assert.deepEqual(world.service.ran.map(({ input }) => input), [call.input]);
	assert.equal(page.replica.scope.authorizationGeneration, 'rights:owner');
	assert.deepEqual(page.shown('external').data, world.service.resolve('ada', 'external').data);
	page.issue('todo.rename', ONE);
	await world.settle();
	assert.equal(commands(page).length, 3, 'the page knows by now');
});

test('so does one that was on its way as a query told of them', async () => {
	for (const way of ['there', 'back']) {
		const { world, page } = await elsewhere();
		world.transit = (to) => (to === way && page.sent.length === 1 ? 20 : 1);
		page.issue('todo.rename', ONE);
		await macrotask();
		world.service.role = 'owner';
		world.transit = () => 1;
		await page.refresh('external');
		await world.advance(SAVED);
		assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE'], way);
		assert.equal(world.service.ran.length, 1);
	}
});

test('also if an attempt was lost before, which may have run', async () => {
	for (const ran of [false, true]) {
		const { world, page } = await elsewhere();
		world[ran ? 'silences' : 'loses'] = () => {
			Object.assign(world, { loses: () => false, silences: () => false });
			world.service.role = 'owner';
			return true;
		};
		page.issue('todo.rename', ONE, { transportRetries: 1 });
		await world.advance(SAVED);
		assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE']);
		assert.deepEqual([world.service.ran.length, commands(page).length], [1, 3]);
	}
});

test('nor is it told as one that did not run, if the last attempt is refused', async () => {
	const { world, page } = await elsewhere();
	world.transit = (to) => (to === 'back' ? 20 : 1);
	const failed = page.issue('todo.rename', ONE).catch((error) => error);
	while (world.service.ran.length === 0) await macrotask();
	world.service.role = 'owner';
	world.transit = (to) => {
		// The rights change once more while the second attempt is on its way.
		if (to === 'there' && commands(page).length === 2) world.service.role = 'guest';
		return 1;
	};
	const asked = page.refresh('external');
	page.leave('external');
	await asked;
	await world.advance(MINUTE);
	const { code, commandId, recovery } = await failed;
	assert.equal(code, 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS');
	assert.deepEqual([ids(commands(page)), world.service.ran.length], [[commandId, commandId], 1]);
	// The server can be asked what became of it.
	assert.equal(recovery.commandId, commandId);
});

test('whose code cannot be loaded is not issued again by itself', async () => {
	for (const offline of [{}, false]) {
		const world = new CommandWorld();
		let loads = 0;
		world.loads = () => void (loads += 1);
		const page = opened(world, { offline });
		await world.advance(SAVED);
		const before = loads;
		const { commandId } = page.issue('todo.rename', ONE);
		await world.advance(MINUTE);
		assert.equal(page.outcomes.get(commandId).message, 'Failed to fetch');
		assert.equal(loads - before, 1);
	}
});

test('a page of the next version is not told to ask about what is on the disk', async () => {
	const { world } = await left(['todo.rename', ONE]);
	world.online = true;
	world.silences = (query) => query === 'Client_todo_rename' || query === 'Client_secret_write';
	const page = opened(world);
	await world.advance(MINUTE);
	assert.ok(commands(page).length > 1, 'an attempt may have arrived');
	const { commandId } = page.issue('secret.write', TWO);
	assert.deepEqual(page.runtime().pendingCommandIds(), []);
	await macrotask();
	assert.deepEqual(page.runtime().pendingCommandIds(), [commandId]);
	world.silences = () => false;
	await world.advance(2 * MINUTE);
	reports();
});

test('not for another user: that command has not run, and the next one is theirs', async () => {
	const { world, page } = await elsewhere();
	world.session = 'bob';
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_SCOPE_INVALIDATED']);
	assert.deepEqual([world.service.ran, commands(page).length], [[], 1]);
	assert.equal(page.replica.scope.user, 'bob');
	page.issue('todo.rename', TWO);
	await world.advance(SAVED);
	assert.deepEqual(world.service.ran.map(({ user, input }) => [user, input.title]), [['bob', 'TWO']]);
});

test('nor where nobody is named, for that may be another user', async () => {
	const { world, page } = await elsewhere();
	world.service.names = () => false;
	world.service.role = 'owner';
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_SCOPE_INVALIDATED']);
	page.issue('todo.rename', TWO);
	await world.advance(SAVED);
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['TWO']);
});

test('nor a third time, should two servers disagree', async () => {
	const { world, page } = await elsewhere();
	let answers = 0;
	world.silences = () => {
		world.service.role = (answers += 1) % 2 === 0 ? 'member' : 'owner';
		return false;
	};
	world.service.role = 'owner';
	for (const title of ['1', '2', '3']) page.issue('todo.rename', { id: '1', title });
	await world.advance(MINUTE);
	assert.ok(commands(page).length <= 6, `${commands(page).length} sent`);
});

test('a page that shows a copy is moved off the scope of that, and does not go back to it', async () => {
	const world = new CommandWorld();
	const first = opened(world);
	first.render('undone');
	await world.advance(SAVED);
	await first.close();
	world.online = false;
	const page = opened(world);
	page.render('undone');
	await world.advance(SAVED);
	assert.equal(page.shown('tasks').data.todos.length, 2);

	// A new server answers first, and the page gives up its other request. An old one
	// answers that when it is sent again.
	const rights = ['owner', 'owner', 'member'];
	world.answers = () => {
		world.service.role = rights.shift() ?? 'owner';
		return undefined;
	};
	await connected(world, page);
	await world.advance(5_000);
	assert.deepEqual(rights, []);
	assert.equal(page.replica.scope.authorizationGeneration, 'rights:owner');
	assert.deepEqual(['tasks', 'undone'].map((query) => page.shown(query).complete), [true, true]);
});

test('it is sent once more as it was issued, whatever its caller has made of the input since', async () => {
	const { world, page } = await elsewhere();
	world.service.role = 'owner';
	const input = { ...ONE };
	page.issue('todo.rename', input);
	input.title = 'later';
	await world.settle();
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['ONE']);
});

test('the live queries of a page go on in the session that a command was answered in', async () => {
	const world = new CommandWorld();
	const page = commandPage(world, { offline: false });
	page.render('private', { live: true });
	await world.advance(SAVED);
	const [before] = page.sockets;
	world.service.role = 'owner';
	// Nor does it take an answer to one of them.
	world.loses = (query) => query === 'private';
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.equal(page.outcomes.values().next().value.title, 'ONE');
	assert.ok(page.sockets.length > 1 && page.sockets.at(-1) !== before, 'on a new socket');
	assert.equal(page.shown('private').complete, true);
});

test('a page shows what another one keeps, also while its own are prepared for other rights', async () => {
	const { world, page } = await elsewhere({});
	page.render('tasks');
	await world.advance(SAVED);
	world.online = false;
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	world.service.role = 'owner';
	// It is answered in the session that there is now, and never done.
	world.service.fails = () => 'COMMAND_IN_PROGRESS';
	await connected(world, page);
	await world.advance(MINUTE);
	assert.equal(page.replica.scope.authorizationGeneration, 'rights:owner');
	assert.deepEqual(titles(page), ['ONE', OLD[1]]);
	const other = opened(world);
	await world.advance(MINUTE);
	other.issue('todo.rename', TWO);
	await world.advance(2 * MINUTE);
	assert.equal(kept(world).length, 2);
	assert.deepEqual(titles(page), ['ONE', 'TWO']);
});

test('a page that shows no query takes the session from the answer to a kept command too', async () => {
	for (const session of ['ada', 'bob', 'ada@south']) {
		const { world, page } = await elsewhere({});
		page.leave('external');
		await world.advance(MINUTE);
		world.service.role = 'owner';
		world.session = session;
		page.issue('todo.rename', ONE);
		await world.advance(MINUTE);
		if (session === 'ada') {
			assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE']);
			assert.deepEqual([page.state.status, kept(world)], ['on', []]);
		} else {
			assert.deepEqual([...page.outcomes.values()], [PENDING]);
			assert.deepEqual([page.state.reason, kept(world).length, world.service.ran], ['user-mismatch', 1, []]);
		}
	}
});

test('nothing of the copy is left once a command was answered in the session that there is now', async () => {
	const { world } = await left(['todo.rename', ONE]);
	const page = opened(world);
	await world.advance(MINUTE);
	assert.deepEqual([titles(page), page.state.unconfirmed], [['ONE', OLD[1]], true]);
	page.leave('tasks');
	world.service.role = 'owner';
	await connected(world, page);
	await world.advance(MINUTE);
	assert.deepEqual([world.service.ran.length, kept(world)], [1, []]);
	assert.equal(page.state.unconfirmed, false);
	// A command that is not to be kept goes as without a store: the server has answered.
	page.issue('secret.write', { id: '1', title: 'mine' });
	await world.advance(SAVED);
	assert.equal(typeof [...page.outcomes.values()][0], 'object');
});

test('a page that only the queue hears of it prepares its commands again, and sends them', async () => {
	const { world, page } = await elsewhere({});
	world.online = false;
	page.issue('todo.rename', ONE);
	page.issue('todo.create', { title: 'new', done: 'no' });
	await world.advance(SAVED);
	world.service.role = 'owner';
	await connected(world, page);
	await world.advance(MINUTE);
	assert.equal(page.state.status, 'on');
	assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE', 'new']);
	assert.equal(world.service.ran.length, 2);
	assert.deepEqual(kept(world), []);
});

test('a page of another contract takes no session from the answer to a command, and keeps its rows', async () => {
	const world = new CommandWorld();
	const page = opened(world, { offline: false });
	await world.advance(SAVED);
	world.answers = (query) =>
		query === 'Client_todo_rename'
			? Response.json({
					data: null,
					errors: [{ message: 'no', extensions: { code: 'SESSION_CHANGED' } }],
					...world.service.envelope('ada', 'x')
				})
			: undefined;
	const { scope } = page.replica;
	world.service.schema = schemaHash(2);
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_PROTOCOL_INVALID']);
	assert.deepEqual([page.replica.scope, titles(page)], [scope, OLD]);
	// Once the server is the old one again the page goes on as if nothing had been.
	world.answers = () => undefined;
	world.service.schema = schemaHash(1);
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.deepEqual(world.service.ran.map(({ input }) => input), [ONE]);
});

/* 13. Too many commands, and an id that is in use. */

test('a page keeps 256 commands, refuses the next one, and goes on once they were sent', async () => {
	const { world, page } = await disconnected();
	const edit = (title) => page.issue('todo.rename', { id: '1', title: `${title}` });
	for (let number = 1; number <= 257; number += 1) edit(number);
	await world.advance(SAVED);
	const told = [...page.outcomes.values()];
	assert.deepEqual([...new Set(told.slice(0, 256)), told[256]], ['pending', 'REPLICA_COMMAND_QUEUE_FULL']);
	assert.deepEqual([kept(world).length, titles(page)[0]], [256, '256']);
	// One that is not kept is no more than without a store, and this one is sent at once.
	await connected(world, page);
	await world.advance(MINUTE);
	assert.equal(world.service.ran.length, 256);
	edit('after');
	await world.advance(SAVED);
	assert.equal(world.service.ran.at(-1).input.title, 'after');
	converged(world, page);
});

test('an id that is pending is refused by a code, with a store, without one, and after a reload', async () => {
	const inUse = async (world, page, commandId) => {
		let code = PENDING;
		page.issue('todo.rename', TWO, { commandId }).catch((error) => (code = error.code));
		await world.settle();
		assert.equal(code, 'REPLICA_COMMAND_ID_IN_USE');
	};
	const { world, calls } = await left(['todo.rename', ONE]);
	const [{ commandId }] = calls;
	const page = opened(world);
	await world.advance(SAVED);
	await inUse(world, page, commandId);
	assert.deepEqual(titles(page), ['ONE', OLD[1]]);
	// Also while the code of the command is still on its way.
	await page.close();
	let load;
	world.loads = () => new Promise((resolve) => (load = resolve));
	const next = opened(world);
	await world.advance(SAVED);
	await inUse(world, next, commandId);
	load(true);
	await world.advance(SAVED);
	assert.deepEqual(titles(next), ['ONE', OLD[1]]);
	await connected(world, next);
	assert.deepEqual(world.service.ran.map(({ input }) => input), [ONE]);

	const without = new CommandWorld();
	const plain = opened(without, { offline: false });
	await without.advance(SAVED);
	const first = plain.issue('todo.rename', ONE);
	await inUse(without, plain, first.commandId);
	assert.equal((await first).result.title, 'ONE');
});

/* 14. The same user in another organization. */

const NORTH = 'ada@north';
const SOUTH = 'ada@south';

/** In which session each command took effect. */
const ran = (world) => world.service.ran.map(({ user, input }) => [user, input.title]);

/** ada has seen her tasks in one organization, and has issued a command there without a network. */
async function north() {
	const world = new CommandWorld();
	world.session = NORTH;
	const page = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(titles(page), ['ada@north/todos/1', 'ada@north/todos/2']);
	world.online = false;
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	return { world, page };
}

const MOVES = {
	/** Nothing but the queue asks. */
	async 'the page stays open'(world, page) {
		page.leave('tasks');
		world.session = SOUTH;
		await connected(world, page);
		page.render('tasks');
		await world.advance(SAVED);
		assert.deepEqual([page.state.reason, [...page.outcomes.values()]], ['user-mismatch', [PENDING]]);
		return page;
	},
	async 'the page is loaded again'(world, page) {
		await page.close();
		world.session = SOUTH;
		world.online = true;
		const next = opened(world);
		await world.advance(SAVED);
		assert.deepEqual([next.state.status, next.state.reason], ['on', 'other-user']);
		return next;
	},
	/** Until the server answers nobody can know that it is another organization. */
	async 'the page is loaded again, without a network at first'(world, page) {
		await page.close();
		world.session = SOUTH;
		const next = opened(world);
		await world.advance(SAVED);
		assert.deepEqual(titles(next), ['ONE', 'ada@north/todos/2']);
		await connected(world, next);
		assert.equal(next.state.reason, 'user-mismatch');
		return next;
	},
	/** Both are ada, so it is the page that has to know in which organization it was. */
	async 'the page is told that its credential is another'(world, page) {
		page.replica.invalidateAuthorization();
		world.session = SOUTH;
		await connected(world, page);
		await page.refresh('tasks');
		await world.advance(SAVED);
		assert.deepEqual([page.state.reason, [...page.outcomes.values()]], ['user-mismatch', [PENDING]]);
		return page;
	},
	/** Without an answer this page goes by the copy, which is another one from then on. */
	async 'another tab is opened, while the first one shows the copy'(world, page) {
		await page.close();
		const copy = opened(world);
		await world.advance(SAVED);
		assert.deepEqual(titles(copy), ['ONE', 'ada@north/todos/2']);
		world.session = SOUTH;
		world.online = true;
		const next = opened(world);
		await world.advance(SAVED);
		assert.deepEqual([copy.state.status, copy.shown('tasks').data], ['on', {}]);
		await world.advance(MINUTE);
		assert.equal(copy.state.reason, 'user-mismatch');
		return next;
	},
	async 'another tab is opened'(world, page) {
		world.session = SOUTH;
		world.online = true;
		const next = opened(world);
		await world.advance(SAVED);
		await connected(world, page);
		assert.deepEqual([page.state.reason, [...page.outcomes.values()]], ['replaced', [PENDING]]);
		return next;
	},
	async 'another tab is opened, and the first one does not hear of it'(world, page) {
		page.tab.hears = () => false;
		world.session = SOUTH;
		world.online = true;
		const next = opened(world);
		await world.advance(SAVED);
		await connected(world, page);
		assert.deepEqual([page.state.status, [...page.outcomes.values()]], ['off', [PENDING]]);
		return next;
	}
};

for (const [what, move] of Object.entries(MOVES)) {
	test(`what a user issued in one organization is for no other: ${what}`, async () => {
		const { world, page } = await north();
		const here = await move(world, page);
		await world.advance(10 * MINUTE);
		assert.equal(sessionOf(here.replica.scope), SOUTH);
		assert.deepEqual(titles(here), ['ada@south/todos/1', 'ada@south/todos/2']);
		for (const open of world.pages) assert.deepEqual(commands(open), []);
		assert.deepEqual([ran(world), kept(world).map(sessionOf)], [[], [NORTH]]);

		// What she issues here is of here, and does not wait for it.
		if (here.state.status === 'off') here.openOffline('ada');
		await world.advance(MINUTE);
		assert.deepEqual([here.state.status, sessionOf(world.copy)], ['on', SOUTH]);
		world.online = false;
		here.issue('todo.rename', TWO);
		await world.advance(SAVED);
		assert.deepEqual(kept(world).map(sessionOf), [NORTH, SOUTH]);
		await connected(world, here);
		assert.deepEqual([ran(world), kept(world).map(sessionOf)], [[[SOUTH, 'TWO']], [NORTH]]);
		assert.deepEqual(titles(here), ['ada@south/todos/1', 'TWO']);
		for (const open of [...world.pages]) await open.close();
		assert.deepEqual(reports(), [], 'nobody is told of what stays');

		world.session = NORTH;
		const back = opened(world);
		await world.advance(SAVED);
		assert.deepEqual(ran(world), [[SOUTH, 'TWO'], [NORTH, 'ONE']]);
		converged(world, back);
	});
}

test('one that is not kept is told as it is for another user, and not sent again', async () => {
	for (const session of ['bob@north', SOUTH]) {
		for (const offline of [false, {}]) {
			const world = new CommandWorld();
			world.session = NORTH;
			const page = commandPage(world, { offline });
			page.render('external');
			await world.advance(SAVED);
			world.session = session;
			page.issue('secret.write', ONE);
			await world.advance(MINUTE);
			assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_SCOPE_INVALIDATED']);
			assert.deepEqual([ran(world), commands(page).length], [[], 1]);
			assert.equal(sessionOf(page.replica.scope), session);
			if (offline) assert.equal(page.state.reason, 'user-mismatch');
			page.issue('secret.write', TWO);
			await world.advance(SAVED);
			assert.deepEqual(ran(world), [[session, 'TWO']]);
		}
	}
});

test('other rights and a deployment leave a command in its organization, and it goes on', async () => {
	for (const change of [(service) => (service.role = 'owner'), (service) => service.deploy(2)]) {
		const { world, page } = await north();
		await page.close();
		reports();
		change(world.service);
		const next = opened(world);
		await connected(world, next);
		assert.deepEqual([ran(world), next.state.status], [[[NORTH, 'ONE']], 'on']);
		converged(world, next);
	}
	for (const offline of [false, {}]) {
		const { world, page } = await elsewhere(offline);
		world.session = NORTH;
		const inNorth = commandPage(world, { offline });
		inNorth.render('external');
		await world.advance(SAVED);
		await page.close();
		world.service.role = 'owner';
		for (const [name, input] of [['secret.write', ONE], ['todo.rename', TWO]]) inNorth.issue(name, input);
		await world.advance(MINUTE);
		assert.deepEqual(ran(world), [[NORTH, 'ONE'], [NORTH, 'TWO']]);
		assert.deepEqual([...inNorth.outcomes.values()].map(({ title }) => title), ['ONE', 'TWO']);
	}
});

test('where a server names nobody, other rights may be those of somebody else', async () => {
	for (const offline of [false, {}]) {
		const world = new CommandWorld();
		world.service.names = () => false;
		const page = commandPage(world, { offline });
		page.render('external');
		await world.advance(SAVED);
		world.service.role = 'owner';
		page.issue('secret.write', ONE);
		await world.advance(MINUTE);
		assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_SCOPE_INVALIDATED']);
		assert.deepEqual([ran(world), commands(page).length], [[], 1]);
	}
});

test('one that was refused is told of in its organization, and in no other', async () => {
	const { world, page } = await north();
	world.service.fails = () => 'FORBIDDEN';
	await connected(world, page);
	assert.equal(kept(world)[0].refused, 'FORBIDDEN');
	await page.close();
	world.session = SOUTH;
	const south = opened(world);
	await world.advance(SAVED);
	assert.equal(south.state.status, 'on');
	await south.close();
	assert.deepEqual(reports(), []);
	world.session = NORTH;
	opened(world);
	await world.advance(SAVED);
	assert.equal(reports().length, 1);
});

test('who signs out leaves nothing in any organization, and is told of each', async () => {
	const { world, page } = await north();
	await page.close();
	reports();
	world.session = SOUTH;
	world.online = true;
	const south = opened(world);
	await world.advance(SAVED);
	world.online = false;
	south.issue('todo.rename', TWO);
	await world.advance(SAVED);
	assert.deepEqual(kept(world).map(sessionOf), [NORTH, SOUTH]);
	await south.offline.signOut();
	await world.settle();
	assert.deepEqual(kept(world), []);
	assert.doesNotMatch(world.profile.rawText(), /ONE|TWO/);
	assert.equal(reports().length + south.outcomes.size, 2);
	assert.match([...south.outcomes.values()][0], /AMBIGUOUS|ABORTED/);
});

test('an id that is issued in two organizations is a command of each', async () => {
	const { world, page } = await north();
	const [commandId] = page.outcomes.keys();
	await page.close();
	reports();
	world.session = SOUTH;
	world.online = true;
	const [south, other] = [opened(world), opened(world)];
	await world.advance(SAVED);
	world.online = false;
	south.issue('todo.rename', TWO, { commandId });
	await world.advance(SAVED);
	assert.deepEqual(kept(world).map((one) => [sessionOf(one), one.input.title]), [[NORTH, 'ONE'], [SOUTH, 'TWO']]);
	// The other page sends it, and this one does not hear of that.
	south.tab.hears = () => false;
	await connected(world, other);
	assert.deepEqual([ran(world), kept(world).map(sessionOf)], [[[SOUTH, 'TWO']], [NORTH]]);
	assert.deepEqual([...south.outcomes.values()], ['pending']);
	south.offline.destroy();
	await world.advance(SAVED);
	assert.deepEqual([...south.outcomes.values()], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
});

test('what an earlier store has read, and could not tell whose it is, still comes first', async () => {
	const { world, page } = await north();
	await page.close();
	reports();
	world.online = true;
	world.transit = (way) => (way === 'there' ? 400 : 1);
	const next = opened(world);
	// The store has read the disk, and nobody has answered.
	for (let turns = 0; turns < 50; turns += 1) await macrotask();
	assert.deepEqual([next.state.status, next.replica.scope], ['on', undefined]);
	next.tab.dispatch('online');
	for (let turns = 0; turns < 50; turns += 1) await macrotask();
	next.tab.told = () => false;
	next.openOffline('ada');
	await world.advance(SAVED);
	assert.equal(sessionOf(next.replica.scope), NORTH);
	world.transit = () => 1;
	next.issue('todo.rename', { id: '1', title: 'later' });
	await world.advance(MINUTE);
	assert.equal(next.state.reason, 'storage-failed');
	assert.deepEqual([...next.outcomes.values()], ['REPLICA_COMMAND_ABORTED']);
	assert.deepEqual(ran(world), []);
});

/* 15. What is left on the disk, and who issues something else. */

/** Ada's page, whose store has ended with a command on the disk. */
async function abandoned(how) {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	world.failing = true;
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	await how(world, page);
	assert.deepEqual([page.state.status, kept(world).length], ['off', 1]);
	assert.deepEqual([...page.outcomes.values()], [PENDING]);
	world.failing = false;
	return { world, page };
}
const ends = {
	'whose disk has failed': async (world, page) => {
		page.tab.told = () => false;
		page.tab.dispatch('visibilitychange');
		await world.advance(MINUTE);
		page.tab.told = () => true;
	},
	'that was closed': async (world, page) => {
		page.offline.destroy();
		await world.advance(SAVED);
	}
};
/** Issues a command, and yields what its caller hears: the title, or a code. */
async function hears(world, page, name, input) {
	const { commandId } = page.issue(name, input);
	await world.advance(SAVED);
	const outcome = page.outcomes.get(commandId);
	return outcome.title ?? outcome;
}

for (const [kind, how] of Object.entries(ends)) {
	test(`what a store ${kind} has left is not overtaken on its rows, and holds up nothing else`, async () => {
		const { world, page } = await abandoned(how);
		const again = { id: '1', title: 'newer' };
		assert.equal(await hears(world, page, 'todo.rename', again), ABORTED);
		// Nor by one that is never kept.
		assert.equal(await hears(world, page, 'secret.write', again), ABORTED);
		assert.deepEqual(titles(page), OLD);
		assert.equal(await hears(world, page, 'todo.rename', TWO), 'TWO');
		// To somebody else it is another row.
		world.session = 'bob';
		void page.refresh('tasks');
		await world.advance(SAVED);
		assert.equal(await hears(world, page, 'todo.rename', { id: '1', title: 'his' }), 'his');
		world.session = 'ada';
		void page.refresh('tasks');
		await world.advance(SAVED);
		assert.equal(await hears(world, page, 'todo.rename', again), ABORTED);
		// A store that has read the disk sends it, and nothing is left then.
		page.openOffline('ada');
		await world.advance(MINUTE);
		page.offline.destroy();
		assert.equal(await hears(world, page, 'todo.rename', again), 'newer');
		assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['TWO', 'his', 'ONE', 'newer']);
	});
}

test('nor once somebody else has had a store on the page, and has signed out', async () => {
	const { world, page } = await abandoned(ends['that was closed']);
	const at = async (user) => {
		world.session = user;
		void page.refresh('tasks');
		await world.advance(SAVED);
	};
	const newer = () => hears(world, page, 'todo.rename', { id: '1', title: 'newer' });
	await at('bob');
	page.openOffline('bob');
	await world.advance(SAVED);
	page.offline.destroy();
	await at('ada');
	assert.equal(await newer(), ABORTED);
	await at('bob');
	page.openOffline('bob');
	await world.advance(SAVED);
	await page.offline.signOut();
	await at('ada');
	assert.equal(await newer(), ABORTED);
	// When she signs out, it is gone.
	page.openOffline('ada');
	await page.offline.signOut();
	assert.deepEqual([kept(world), reports()], [[], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']]);
	assert.equal(await newer(), 'newer');
	assert.deepEqual(world.service.ran.map(({ input }) => input.title), ['newer']);
});

test('nor is one overtaken of which this page does not know the rows', async () => {
	const { world } = await left(['todo.rename', ONE]);
	world.online = true;
	world.failing = true;
	const page = opened(world);
	await world.advance(SAVED);
	page.offline.destroy();
	world.failing = false;
	void page.refresh('tasks');
	await world.advance(SAVED);
	assert.equal(page.replica.scope.user, 'ada');
	assert.equal(await hears(world, page, 'todo.rename', TWO), ABORTED);
	page.openOffline('ada');
	await world.advance(MINUTE);
	assert.deepEqual(world.service.ran.map(({ input }) => input), [ONE]);
	converged(world, page);
});

test('what its user has to decide on is not in the way of anything', async () => {
	const { world } = await left(['todo.rename', ONE]);
	world.service.fails = (name) => (name === undefined ? undefined : 'FORBIDDEN');
	const page = opened(world);
	await connected(world, page);
	await world.advance(MINUTE);
	reports();
	world.service.fails = () => undefined;
	assert.equal(typeof kept(world)[0].refused, 'string');
	page.offline.destroy();
	assert.equal(await hears(world, page, 'todo.rename', { id: '1', title: 'newer' }), 'newer');
	// Nor if the page only had a look at the disk.
	world.failing = true;
	const next = opened(world);
	await world.advance(SAVED);
	next.offline.destroy();
	world.failing = false;
	void next.refresh('tasks');
	await world.advance(SAVED);
	assert.equal(await hears(world, next, 'todo.rename', ONE), 'ONE');
});

test('a sign-out leaves nothing that could be in the way', async () => {
	const { world, page } = await abandoned(ends['that was closed']);
	page.openOffline('ada');
	await page.offline.signOut();
	reports();
	assert.deepEqual(kept(world), []);
	// She signs in again, and the page has no store.
	page.client.invalidateAuthorization();
	void page.refresh('tasks');
	await world.advance(SAVED);
	assert.equal(await hears(world, page, 'todo.rename', { id: '1', title: 'newer' }), 'newer');
});

test('nor does one that the disk has never had', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	const other = opened(world);
	await world.advance(SAVED);
	page.tab.hears = () => false;
	await other.offline.signOut();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.deepEqual([page.state.status, [...page.outcomes.values()], kept(world)], ['off', [ABORTED], []]);
	assert.equal(await hears(world, page, 'todo.rename', ONE), 'ONE');
});

/* 16. A signal, and a disk that is not there yet. */

test('a signal ends at once what waits for a store to open, and it never runs', async () => {
	// The signal has aborted before, or as it waits, and then another store takes the place of that one.
	for (const when of ['before', 'while', 'and is replaced']) {
		const world = new CommandWorld();
		const page = opened(world, { offline: false });
		await world.advance(SAVED);
		page.openOffline('ada');
		const gives = new AbortController();
		if (when === 'before') gives.abort();
		const calls = [
			page.issue('todo.rename', ONE, { signal: gives.signal }),
			page.issue('todo.rename', TWO)
		];
		gives.abort();
		if (when === 'and is replaced') page.openOffline('ada');
		await Promise.resolve();
		await Promise.resolve();
		assert.equal(getEventListeners(gives.signal, 'abort').length, 0);
		await world.settle();
		assert.equal(page.outcomes.get(calls[0].commandId), ABORTED, when);
		await world.advance(MINUTE);
		assert.deepEqual(world.service.ran.map(({ input }) => input), [TWO]);
		converged(world, page);
	}
});

test('what waits for a disk that still has to write for the last store is taken back at once', async () => {
	const { world, page } = await silent();
	page.issue('todo.rename', ONE);
	await world.settle();
	page.openOffline('ada');
	const gives = new AbortController();
	const { commandId } = page.issue('todo.rename', TWO, { signal: gives.signal });
	// The store is open to commands by now, though not to the disk.
	await world.advance(1_000);
	assert.deepEqual(titles(page), ['ONE', 'TWO']);
	gives.abort();
	await world.settle();
	assert.equal(page.outcomes.get(commandId), ABORTED);
	assert.deepEqual(titles(page), ['ONE', OLD[1]]);
	page.tab.told = () => true;
	await world.advance(2 * MINUTE);
	assert.ok(kept(world).every((command) => command.commandId !== commandId));
	assert.ok(world.service.ran.every(({ input }) => input.title !== 'TWO'));
});

/* 17. What is told of a command, once. */

test('what the disk was given and has let go of is not told as pending', async () => {
	for (const before of [false, true]) {
		const { world, page } = await disconnected();
		if (before) page.issue('todo.rename', { id: '1', title: 'older' });
		await world.advance(SAVED);
		world.online = true;
		let goes;
		world.profile.writes = () => new Promise((resolve) => (goes = resolve));
		const { commandId } = page.issue('todo.rename', ONE);
		await world.advance(MINUTE);
		world.profile.writes = () => undefined;
		goes();
		await world.advance(SAVED);
		assert.equal(page.state.reason, 'storage-failed');
		const outcome = page.outcomes.get(commandId);
		// As without a store, or not at all if another one on its row comes first.
		assert.equal(outcome.title ?? outcome, before ? ABORTED : 'ONE');
		assert.ok(kept(world).every((command) => command.commandId !== commandId));
		await page.close();
		const next = opened(world);
		await world.advance(MINUTE);
		assert.deepEqual(world.service.ran.map(({ input }) => input.title), [before ? 'older' : 'ONE']);
		converged(world, next);
		reports();
	}
});

test('a store that ends as the disk has one as refused leaves that to the next store to tell', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	world.service.fails = (name) => (name === undefined ? undefined : 'FORBIDDEN');
	world.profile.committed = () => {
		if (kept(world)[0]?.refused !== undefined) page.offline.destroy();
	};
	page.issue('todo.rename', ONE);
	await world.advance(MINUTE);
	assert.equal(page.state.status, 'off');
	assert.deepEqual([[...page.outcomes.values()], reports()], [[PENDING], []]);
	world.profile.committed = () => undefined;
	opened(world);
	await world.advance(SAVED);
	assert.deepEqual(reports(), ['REPLICA_COMMAND_REJECTED']);
});

test('who issues a refused one again, as the store ends, does not hear that the old one waits', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	world.service.fails = (name) => (name === undefined ? undefined : 'BAD_REQUEST');
	const { commandId } = page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.equal(typeof kept(world)[0].refused, 'string');
	// Another tab signs somebody else in and out, which this one has not heard of.
	page.tab.hears = () => false;
	world.session = 'bob';
	const his = opened(world);
	await world.advance(SAVED);
	await his.close();
	world.session = 'ada';
	page.issue('todo.rename', ONE, { commandId });
	await world.advance(MINUTE);
	assert.equal(typeof kept(world)[0].refused, 'string');
	assert.deepEqual([page.state.status, page.outcomes.get(commandId)], ['off', ABORTED]);
	reports();
});

/* 18. Too many commands, of several tabs. */

test('the disk refuses what a page does not know to be one too many', async () => {
	const { world, page } = await disconnected();
	const other = opened(world);
	await world.advance(SAVED);
	other.tab.hears = () => false;
	for (let number = 1; number <= 256; number += 1) page.issue('todo.rename', { id: '1', title: `${number}` });
	await world.advance(SAVED);
	const { commandId } = other.issue('todo.rename', TWO);
	await world.settle();
	assert.equal(other.outcomes.get(commandId), 'REPLICA_COMMAND_QUEUE_FULL');
	assert.deepEqual([kept(world).length, titles(other)[1]], [256, OLD[1]]);
	// What its user has to decide on, and another's, do not count.
	const { rows } = world.profile.databases.get(DATABASE).stores.get('commands');
	const [first, second] = [...rows.values()];
	first.refused = 'no';
	second.user = 'bob';
	for (const title of ['one', 'two']) other.issue('todo.rename', { id: '2', title });
	await world.advance(SAVED);
	assert.equal(kept(world).length, 258);
	assert.equal(typeof [...other.outcomes.values()].at(-1), 'string');
});

test('one that is put back has its place there, however many wait by now', async () => {
	const { world, page } = await disconnected();
	page.tab.hears = () => false;
	const { commandId } = page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	// Another tab had its answer, and this page has not heard it.
	world.profile.databases.get(DATABASE).stores.get('commands').rows.clear();
	const other = opened(world);
	await world.advance(SAVED);
	for (let number = 1; number <= 256; number += 1) other.issue('todo.rename', { id: '2', title: `${number}` });
	await world.advance(MINUTE);
	assert.equal(kept(world).length, 257);
	await page.close();
	assert.equal(page.outcomes.get(commandId), PENDING);
});

/* 19. The order of issue on a page, whatever it has prepared by then. */

/** What took effect on the first row, in order. */
const first = (world) => world.service.ran.filter(({ input }) => input.id === '1').map(({ input }) => input.title);

test('one that is not kept stays behind what is, when both are prepared for other rights', async () => {
	// The page hears of these as it is connected, and the later command is issued before that, or meanwhile.
	for (let turns = -1; turns < 30; turns += 1) {
		const { world, page } = await disconnected();
		const later = () => page.issue('secret.write', { id: '1', title: 'later' });
		page.issue('todo.rename', ONE);
		await world.advance(SAVED);
		if (turns === -1) later();
		world.service.role = 'owner';
		world.online = true;
		page.tab.dispatch('online');
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		if (turns >= 0) later();
		await world.advance(MINUTE);
		assert.deepEqual(first(world), ['ONE', 'later'], `after ${turns} turns`);
		assert.equal([...page.outcomes.values()][1].title, 'later');
		assert.equal(page.replica.scope.authorizationGeneration, 'rights:owner');
		converged(world, page);
	}
});

test('also if another one waits between them, and if that gives up its turn', async () => {
	const ways = {
		'the caller': (_page, gives) => gives.abort(),
		'nobody': (page) => page.tab.dispatch('online'),
		'the end of the store': (page) => page.offline.destroy()
	};
	for (const [kind, ends] of Object.entries(ways)) {
		for (const turns of [undefined, 0, 1, 3]) {
			const { world, page } = await disconnected();
			const write = (title, options) => page.issue('secret.write', { id: '1', title }, options);
			page.issue('todo.rename', ONE);
			const gives = new AbortController();
			const issued = [write('between', { signal: gives.signal })];
			if (turns === undefined) issued.push(write('last'));
			await world.advance(SAVED);
			world.online = true;
			ends(page, gives);
			for (let turn = 0; turn < turns; turn += 1) await macrotask();
			if (turns !== undefined) issued.push(write('last'));
			await world.advance(MINUTE);
			if (kind === 'the end of the store') page.openOffline('ada');
			await world.advance(MINUTE);
			const outcomes = issued.map(({ commandId }) => page.outcomes.get(commandId));
			assert.equal(outcomes[0].title ?? outcomes[0], kind === 'nobody' ? 'between' : ABORTED, `${kind}, ${turns}`);
			// The last one goes, if at all, after the first.
			const ran = ['ONE', ...outcomes.filter((outcome) => outcome !== ABORTED).map(({ title }) => title)];
			assert.deepEqual(first(world), ran, `${kind}, ${turns}: ${outcomes[1]}`);
			converged(world, page);
		}
	}
});

test('but one that waits for no kept one goes as without a store, whatever the queue does', async () => {
	const { promise, resolve } = deferred();
	const world = new CommandWorld();
	const page = opened(world, {
		through: (transport) => ({
			...transport,
			dispatch: async (...of) => {
				await promise;
				return transport.dispatch(...of);
			}
		})
	});
	await world.advance(SAVED);
	const issued = ['ONE', 'then'].map((title) => page.issue('secret.write', { id: '1', title }));
	await world.settle();
	page.tab.dispatch('online');
	await world.settle();
	resolve();
	await world.advance(SAVED);
	assert.deepEqual(issued.map(({ commandId }) => page.outcomes.get(commandId).title), ['ONE', 'then']);
	assert.deepEqual(first(world), ['ONE', 'then']);
});

test('what the disk has not taken as another store is opened ends, and the next one goes', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	// The disk has something else to do, and never says that it has done it.
	page.tab.told = () => false;
	page.tab.dispatch('visibilitychange');
	page.issue('todo.finish', { id: '1', done: 'yes' });
	await world.settle();
	// It is prepared for other rights, whether the disk has answered or not.
	world.service.role = 'owner';
	void page.refresh('tasks');
	await world.settle();
	const waits = page.issue('todo.rename', ONE);
	await world.settle();
	page.openOffline('ada');
	const last = page.issue('todo.rename', { id: '1', title: 'last' });
	await world.advance(3 * MINUTE);
	assert.equal(page.state.reason, 'storage-failed');
	assert.equal(page.outcomes.get(waits.commandId), ABORTED);
	assert.equal(page.outcomes.get(last.commandId).title, 'last');
	assert.deepEqual(first(world), ['last']);
});

test('nor does one that is not kept overtake what an earlier store of its page has left', async () => {
	// When the store is replaced: before the other one is issued, or after. And how long the
	// disk says nothing from then on, if it is silent at all, or ever speaks again.
	for (const earlier of [true, false]) {
		for (const silent of ['never', 0, 50, 150, 20_000, 29_950, 30_050, 'ever']) {
			const world = new CommandWorld();
			const page = opened(world);
			await world.advance(SAVED);
			page.tab.told = () => silent === 'never';
			page.issue('todo.rename', ONE);
			if (silent !== 'never') await world.settle();
			if (earlier) page.openOffline('ada');
			const { commandId } = page.issue('secret.write', { id: '1', title: 'later' });
			if (silent !== 'never') await world.settle();
			if (!earlier) page.openOffline('ada');
			if (typeof silent === 'number') {
				await world.advance(silent);
				page.tab.told = () => true;
				page.tab.dispatch('online');
			}
			await world.advance(3 * MINUTE);
			const what = `${earlier}, ${silent}`;
			await page.close();
			const next = opened(world);
			await world.advance(MINUTE);
			const outcome = page.outcomes.get(commandId);
			assert.deepEqual(first(world), outcome === ABORTED ? ['ONE'] : ['ONE', 'later'], `${what}: ${outcome}`);
			converged(world, next);
		}
	}
	reports();
});

test('and behind one that could not be prepared until then', async () => {
	const { world } = await left(['todo.rename', ONE]);
	let loads = false;
	world.loads = () => loads;
	world.online = true;
	const page = opened(world);
	await world.advance(SAVED);
	loads = true;
	assert.deepEqual(world.service.ran, []);
	const { commandId } = page.issue('secret.write', { id: '1', title: 'later' });
	await world.settle();
	assert.deepEqual([first(world), page.outcomes.get(commandId)], [[], 'pending']);
	await world.advance(MINUTE);
	assert.deepEqual([first(world), page.outcomes.get(commandId).title], [['ONE', 'later'], 'later']);
	converged(world, page);
});

test('one that is not kept is prepared once more for other rights, and not a third time', async () => {
	for (const offline of [{}, false]) {
		const world = new CommandWorld();
		const page = opened(world, { offline });
		await world.advance(SAVED);
		world.transit = (to) => {
			if (to === 'there' && page.sent.length > 0) world.service.role = `rights ${page.sent.length}`;
			return 1;
		};
		const { commandId } = page.issue('secret.write', ONE);
		await world.advance(MINUTE);
		assert.deepEqual(ids(page.sent), [commandId, commandId]);
		// The page heard of the last rights before the answer that says it did not run.
		assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS');
		assert.deepEqual(world.service.ran, []);
	}
});

test('nor again under the same ones, if nobody knows what became of it', async () => {
	// Its caller hears what has happened to it, and not that there was no second attempt.
	const lost = async (call) => {
		const { code, cause } = await call.catch((error) => error);
		assert.deepEqual([code, cause.message], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS', 'Failed to fetch']);
	};
	for (const offline of [{}, false]) {
		const world = new CommandWorld();
		const page = opened(world, { offline });
		await world.advance(SAVED);
		world.silences = (query) => query === 'Client_secret_write';
		const call = page.issue('secret.write', ONE);
		await world.advance(MINUTE);
		assert.deepEqual(ids(page.sent), [call.commandId]);
		await lost(call);
	}
	// Nor if they were others as it was issued, and waited for a store to open.
	const world = new CommandWorld();
	const page = opened(world, { offline: false });
	await world.advance(SAVED);
	slowly(page, world.profile.clock);
	page.slow = 50;
	world.silences = (query) => query === 'Client_secret_write';
	world.service.role = 'owner';
	void page.refresh('tasks');
	page.openOffline('ada');
	const call = page.issue('secret.write', ONE);
	assert.equal(page.replica.scope.authorizationGeneration, 'rights:member');
	await world.settle();
	assert.deepEqual([page.replica.scope.authorizationGeneration, page.sent], ['rights:owner', []]);
	await world.advance(MINUTE);
	assert.deepEqual(ids(page.sent), [call.commandId]);
	await lost(call);
});

test('one that could not be prepared is prepared at once for other rights, if it was by then', async () => {
	const { world } = await left(['todo.rename', ONE]);
	let loads = false;
	world.loads = () => loads;
	world.online = true;
	const page = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(titles(page), OLD);
	loads = true;
	const stop = new AbortController();
	page.issue('secret.write', { id: '1', title: 'later' }, { signal: stop.signal });
	await world.settle();
	stop.abort();
	world.service.role = 'owner';
	void page.refresh('tasks');
	await world.settle();
	assert.equal(page.replica.scope.authorizationGeneration, 'rights:owner');
	assert.deepEqual([titles(page)[0], world.service.ran], ['ONE', []]);
	await world.advance(MINUTE);
	converged(world, page);
});

test('one that is not kept is over at once if nobody is signed in by then', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	world.transit = (to) => (to === 'there' ? 20 : 1);
	const { commandId } = page.issue('secret.write', ONE);
	await macrotask();
	page.client.invalidateAuthorization();
	world.loses = () => true;
	await world.settle();
	// It was on its way, and nobody can tell whether it has arrived.
	assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS');
	assert.deepEqual(world.service.ran, []);
});

test('a page that cannot send a command does not have the others send it again and again', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	const other = commandPage(world);
	other.render('undone');
	await world.advance(SAVED);
	world.online = false;
	const { commandId } = page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	// No answer tells this page whose session it is from now on.
	page.client.invalidateAuthorization();
	world.loses = (query) => query === 'tasks';
	await world.settle();
	await connected(world, other);
	await world.advance(10 * MINUTE);
	assert.deepEqual([commands(other).length, kept(world).length], [1, 0]);
	assert.equal(page.outcomes.get(commandId), 'pending');
	world.loses = () => false;
	await world.advance(MINUTE);
	assert.equal(page.outcomes.get(commandId).title, 'ONE');
	assert.equal(world.service.ran.length, 1);
	converged(world, page, other);
});

/* 20. A command that was issued before the server had named anybody. */

test('without a store nobody knows whose it is, and it never runs', async () => {
	const world = new CommandWorld();
	const page = opened(world, { offline: false });
	const { commandId } = page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.equal(page.replica.scope.user, 'ada');
	assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE');
	assert.deepEqual(world.service.ran, []);
	// Nor would it if it had waited, for whoever is named then.
	const generation = 1;
	const issued = commandSession({ generation, scope: undefined }, undefined);
	for (const scope of [{ user: 'ada' }, {}]) {
		assert.throws(() => assertCommandSession(new PageCommand(commandId, issued), { generation, scope }), {
			code: 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE'
		});
	}
});

test('with one it is for whom that was opened, and for another it ends as without', async () => {
	for (const user of ['ada', 'bob']) {
		const world = new CommandWorld();
		world.session = user;
		const page = commandPage(world, { user: 'ada', offline: false });
		page.render('tasks');
		page.openOffline('ada');
		const { commandId } = page.issue('todo.rename', ONE);
		await world.advance(SAVED);
		const outcome = page.outcomes.get(commandId);
		assert.equal(outcome.title ?? outcome, user === 'ada' ? 'ONE' : 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE');
		assert.equal(world.service.ran.length, Number(user === 'ada'));
	}
});

test('and it stays theirs once they are named, also under other rights', async () => {
	// On the disk, or sent as without a store, for the disk takes nothing.
	for (const disk of ['there', 'fails']) {
		const world = new CommandWorld();
		if (disk === 'fails') world.profile.fail.put = new DOMException('no', 'UnknownError');
		const page = commandPage(world, { user: 'ada', offline: false });
		page.render('tasks');
		page.openOffline('ada');
		const { commandId } = page.issue('todo.rename', ONE);
		// The user gets these as the command is on its way to the server.
		world.transit = (to) => {
			if (to === 'there' && commands(page).length === 1) world.service.role = 'owner';
			return 1;
		};
		await world.advance(MINUTE);
		assert.equal(page.state.status, disk === 'there' ? 'on' : 'off');
		assert.equal(page.replica.scope.authorizationGeneration, 'rights:owner');
		assert.equal(page.outcomes.get(commandId).title, 'ONE', disk);
		assert.deepEqual(ids(commands(page)), [commandId, commandId]);
		assert.equal(world.service.ran.length, 1);
	}
});

test('whose command it is was known as it was issued, and for another session it did not run', () => {
	const issued = { user: 'ada', tenant: 'north' };
	const prepared = (session, scope, generation = 2) =>
		assertCommandSession(new PageCommand('id', session), { generation, scope });
	prepared(issued, issued);
	// Nobody was named then, nor since.
	prepared({ generation: 2 }, {});
	for (const scope of [{ user: 'bob', tenant: 'north' }, { user: 'ada', tenant: 'south' }, { user: 'ada' }, {}, undefined]) {
		assert.throws(() => prepared(issued, scope), { code: 'REPLICA_COMMAND_SCOPE_INVALIDATED', commandId: 'id' });
	}
	assert.throws(() => prepared({ generation: 1 }, {}), { code: 'REPLICA_COMMAND_SCOPE_INVALIDATED' });
});

test('one that a sign-out deletes is not issued again, though its user has other rights by then', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	world.silences = (query) => query === 'Client_todo_rename';
	const { commandId } = page.issue('todo.rename', ONE);
	await world.settle();
	assert.deepEqual([ids(commands(page)), kept(world).length], [[commandId], 1]);
	slowly(page, world.profile.clock);
	page.slow = 150;
	const signsOut = page.offline.signOut();
	world.service.role = 'owner';
	void page.refresh('tasks');
	await world.settle();
	assert.equal(page.replica.scope.authorizationGeneration, 'rights:owner');
	assert.equal(page.outcomes.get(commandId), 'pending');
	await world.advance(MINUTE);
	await signsOut;
	assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS');
	assert.deepEqual([ids(commands(page)), kept(world)], [[commandId], []]);
});

/* 21. The order of a page's commands on one row, and what their callers hear. */

test('each waits for all before it that change a row of its own, in one session', () => {
	const order = new PageOrder();
	const issue = (commandId, rows, session = { user: 'ada' }) => {
		const command = order.enter(new PageCommand(commandId, session));
		command.rows = rows;
		return command;
	};
	const [a, b, c, bobs, both] = [
		issue('a', ['1']),
		issue('b', ['2']),
		issue('c', ['1']),
		issue('bobs', ['2'], { user: 'bob' }),
		issue('both', ['1', '2'])
	];
	const ahead = (command) => order.ahead(command)?.commandId;
	assert.deepEqual([a, b, c, bobs, both].map(ahead), [undefined, undefined, 'a', undefined, 'a']);
	order.leave((one) => one === a);
	assert.deepEqual([b, c, bobs, both].map(ahead), [undefined, undefined, undefined, 'b']);
	// It may be any row as long as it is not prepared, and anybody's as long as nobody was named.
	b.rows = undefined;
	assert.equal(ahead(c), 'b');
	b.rows = ['3'];
	bobs.session = { generation: 1 };
	assert.equal(ahead(both), 'c');
	order.leave((one) => one === c);
	assert.equal(ahead(both), 'bobs');
	assert.equal(ahead(c), undefined, 'it has ended');
});

test('what is found on the disk comes before all that the page has issued, in the order it has there', () => {
	const order = new PageOrder();
	const issue = (commandId) => order.enter(new PageCommand(commandId, { user: 'ada' }));
	const places = () => order.filter(() => true).map(({ commandId }) => commandId);
	const found = (commandId, place) => order.find({ commandId, order: place, user: 'ada' });
	const [first, last] = [issue('first'), issue('last')];
	const second = found('second', 2);
	found('fourth', 4);
	found('third', 3);
	assert.deepEqual(places(), ['second', 'third', 'fourth', 'first', 'last']);
	assert.equal(found('second', 2), second, 'it is known');
	// And what comes to the disk now stays where it is.
	Object.assign(first, { kept: true, order: 5 });
	found('fifth', 6);
	assert.deepEqual(places(), ['second', 'third', 'fourth', 'first', 'fifth', 'last']);
	// Another one may have its id, in another place.
	assert.notEqual(found('second', 7), second);
	assert.deepEqual(places(), ['second', 'third', 'fourth', 'first', 'fifth', 'second', 'last']);
});

test('what the disk has from before goes first, but for what was sent by then', async () => {
	const { world } = await left(['todo.rename', ONE]);
	world.online = true;
	const page = opened(world, { offline: false });
	await world.advance(SAVED);
	// It takes longer than a command waits for a store to open.
	slowly(page, world.profile.clock);
	page.slow = 150;
	page.openOffline('ada');
	world.transit = (way) => (way === 'there' ? 30 : 1);
	page.issue('secret.write', { id: '1', title: 'sent before' });
	page.issue('secret.write', { id: '2', title: 'elsewhere' });
	await world.advance(100);
	assert.deepEqual(commands(page).map(({ input }) => input.title), ['sent before', 'elsewhere']);
	assert.deepEqual(first(world), ['sent before']);
	world.transit = () => 1;
	world.online = false;
	await world.advance(100);
	page.issue('secret.write', { id: '1', title: 'issued after' });
	await world.advance(SAVED);
	await connected(world, page);
	await world.advance(MINUTE);
	assert.deepEqual(first(world), ['sent before', 'ONE', 'issued after']);
	converged(world, page);
});

test('a kept one waits for an older one that is not, whatever becomes of its store', async () => {
	const ways = {
		'nothing': () => undefined,
		'another store': (page) => page.openOffline('ada'),
		'a store for nobody, and another': (page) => {
			page.openOffline(null);
			page.openOffline('ada');
		},
		'other rights': (page, world) => {
			world.service.role = 'owner';
			void page.refresh('tasks');
		}
	};
	for (const [kind, happens] of Object.entries(ways)) {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		let sent = 0;
		world.transit = (way) => (way === 'there' && (sent += 1) === 1 ? 60 : 1);
		page.issue('secret.write', { id: '1', title: 'older' });
		await macrotask();
		const { commandId } = page.issue('todo.rename', { id: '1', title: 'newer' });
		for (let turn = 0; turn < 10; turn += 1) await macrotask();
		assert.deepEqual([first(world), kept(world).map((one) => one.commandId)], [[], [commandId]], kind);
		happens(page, world);
		await world.advance(MINUTE);
		assert.deepEqual(first(world), ['older', 'newer'], kind);
		converged(world, page);
	}
	reports();
});

test('only who issued a command of which nothing was sent hears that it did not run', () => {
	const command = new PageCommand('id', { user: 'ada' });
	const recovery = { commandId: 'id' };
	const failure = (code) => new ReplicaCommandRuntimeError(code, { commandId: 'id', recovery });
	const none = ['ABORTED', 'AUTHORITY_UNAVAILABLE', 'ID_IN_USE', 'QUEUE_FULL', 'RELOADING', 'SCOPE_INVALIDATED'].map(
		(code) => failure(`REPLICA_COMMAND_${code}`)
	);
	none.push(new ReplicaCommandContractError('REPLICA_COMMAND_INPUT_INVALID', 'input'), new TypeError('of its code'));
	const some = ['REJECTED', 'OUTCOME_PENDING', 'PROJECTION_FAILED', 'PROTOCOL_INVALID', 'DISPOSED', 'TRANSPORT_AMBIGUOUS'].map(
		(code) => failure(`REPLICA_COMMAND_${code}`)
	);
	for (const error of [...none, ...some]) assert.equal(commandFailure(command, error), error);
	command.sent = 1;
	for (const error of some) assert.equal(commandFailure(command, error), error);
	for (const error of none) {
		const told = commandFailure(command, error);
		assert.deepEqual([told.code, told.commandId, told.cause], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS', 'id', error]);
		assert.equal(told.recovery, error.recovery);
	}
});

test('whatever it gives way to, an attempt that was sent counts', async () => {
	// It is lost: the first attempt, or that one and the one after it gave way.
	for (const gives of [true, false]) {
		const { world } = await left(['todo.rename', ONE]);
		world.online = true;
		let credential = {};
		const page = opened(world, { offline: false, session: { getAuth: () => credential } });
		await world.advance(SAVED);
		const first = deferred();
		const second = deferred();
		world.loses = (query) => query === 'Client_secret_write' && ((credential = first.promise), true);
		const signal = new AbortController();
		const { commandId } = page.issue('secret.write', { id: '1', title: 'later' }, { transportRetries: 1, signal: signal.signal });
		await world.settle();
		page.openOffline('ada');
		await world.settle();
		credential = {};
		if (gives) {
			world.transit = () => {
				if (commands(page).at(-1).name === 'todo.rename') credential = second.promise;
				return 1;
			};
		}
		first.resolve({});
		await world.advance(SAVED);
		signal.abort();
		await world.advance(SAVED);
		assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS');
		assert.deepEqual(commands(page).filter((one) => one.commandId === commandId).length, gives ? 1 : 2);
	}
});

test('what becomes of one that is on its way is told as it is, whatever happens meanwhile', async () => {
	const AMBIGUOUS = 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS';
	const session = (name) => ({ world, page }, hears) => {
		world.session = name;
		if (hears) void page.refresh('tasks');
	};
	const rights = ({ world, page }, hears) => {
		world.service.role = 'owner';
		if (hears) void page.refresh('tasks');
	};
	// What it ends with, if that happens before it arrives and after it ran: without a store,
	// and with one that keeps it. What is hers on the disk goes on once she is back.
	const ways = [
		['her signal', ({ gives }) => gives.abort(), [AMBIGUOUS, AMBIGUOUS], [PENDING, PENDING]],
		['another token', ({ page }) => page.client.invalidateAuthorization(), [AMBIGUOUS, AMBIGUOUS], ['ONE', 'ONE']],
		['other rights', (all) => rights(all, false), ['ONE', 'ONE'], ['ONE', 'ONE']],
		['other rights, and the page hears', (all) => rights(all, true), ['ONE', 'ONE'], ['ONE', 'ONE']]
	];
	for (const name of ['bob', 'ada@south']) {
		const becomes = session(name);
		ways.push(
			[`${name}'s cookie`, (all) => becomes(all, false), ['REPLICA_COMMAND_SCOPE_INVALIDATED', 'ONE'], [PENDING, 'ONE'], name],
			[`${name}, and the page hears`, (all) => becomes(all, true), [AMBIGUOUS, AMBIGUOUS], [PENDING, PENDING], name]
		);
	}
	for (const [what, happens, without, within, other] of ways) {
		for (const [store, expected] of [[false, without], [true, within]]) {
			for (const after of [0, 1]) {
				const world = new CommandWorld();
				const page = opened(world, { offline: store });
				await world.advance(SAVED);
				const gives = new AbortController();
				const legs = new Set();
				const slow = (leg) => !legs.has(leg) && legs.add(leg) && 200;
				world.transit = (leg) => {
					const reached = leg === 'there' ? commands(page).length : world.service.ran.length;
					return (reached === 1 && slow(leg)) || 1;
				};
				const { commandId } = page.issue('todo.rename', ONE, { signal: gives.signal });
				const there = () => (after ? world.service.ran : commands(page)).length === 1;
				for (let turn = 0; turn < 40 || (!there() && turn < DAYS); turn += 1) await macrotask();
				assert.equal(world.service.ran.length, after);
				happens({ world, page, gives });
				await world.advance(MINUTE);
				const outcome = page.outcomes.get(commandId);
				const which = `${what}, ${store ? 'with' : 'without'} a store, ${after ? 'after it ran' : 'on the way'}`;
				assert.equal(outcome.title ?? outcome, expected[after], which);
				assert.deepEqual(ids(world.service.ran), other && !after ? [] : [commandId], which);
				assert.ok(world.service.ran.every(({ user }) => user === 'ada'), which);
				assert.equal(kept(world).length, Number(store && expected[after] === PENDING && other !== undefined), which);
			}
		}
	}
	reports();
});

test('a `fetch` of the application that gives up after some time has lost the answer', async () => {
	for (const name of ['TimeoutError', 'AbortError']) {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		world.answers = (query) => {
			if (query !== 'Client_todo_rename') return undefined;
			world.answers = () => undefined;
			throw new DOMException('', name);
		};
		const { commandId } = page.issue('todo.rename', ONE);
		await world.advance(MINUTE);
		assert.equal(page.outcomes.get(commandId).title, 'ONE');
		assert.deepEqual(ids(commands(page)), [commandId, commandId]);
		converged(world, page);
	}
});

test('a signal ends at once what waits for its turn', async () => {
	const gives = new AbortController();
	const issue = (page) => page.issue('secret.write', { id: '1', title: 'later' }, { signal: gives.signal }).commandId;
	// Behind one that is kept, and there is no network.
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	// Behind one that is on its way, without a store.
	const without = new CommandWorld();
	const plain = opened(without, { offline: false });
	await without.advance(SAVED);
	without.transit = () => 1_000;
	plain.issue('secret.write', ONE);
	const waits = [[page, issue(page)], [plain, issue(plain)]];
	for (let turn = 0; turn < 20; turn += 1) await macrotask();
	assert.deepEqual(waits.map(([on, id]) => on.outcomes.get(id)), ['pending', 'pending']);
	gives.abort();
	for (let turn = 0; turn < 5; turn += 1) await macrotask();
	assert.deepEqual(waits.map(([on, id]) => on.outcomes.get(id)), [ABORTED, ABORTED]);
	assert.deepEqual([first(without), kept(world).length], [[], 1]);
	// It may have aborted while the command waited for something else.
	const order = new PageOrder();
	const [before, after] = ['before', 'after'].map((id) => order.enter(new PageCommand(id, { user: 'ada' })));
	after.rows = [];
	await assert.rejects(order.turn(after, AbortSignal.abort(), () => true), { name: 'AbortError' });
	order.leave((one) => one === before);
	await order.turn(after, undefined, () => true);
});

test('a signal after the rights of its user have changed does not tell of one that ran that it did not', async () => {
	for (const offline of [{}, false]) {
		for (let turns = 0; turns < 25; turns += 1) {
			const world = new CommandWorld();
			const page = opened(world, { offline });
			await world.advance(SAVED);
			world.transit = (way) => (way === 'there' ? 1 : 12);
			const gives = new AbortController();
			const { commandId } = page.issue('secret.write', ONE, { signal: gives.signal });
			while (world.service.ran.length === 0) await macrotask();
			world.transit = () => 1;
			world.service.role = 'owner';
			void page.refresh('tasks');
			for (let turn = 0; turn < turns; turn += 1) await macrotask();
			gives.abort();
			await world.advance(MINUTE);
			const outcome = page.outcomes.get(commandId);
			const told = outcome.title ?? outcome;
			assert.ok(['ONE', 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS'].includes(told), `after ${turns} turns: ${told}`);
			assert.equal(world.service.ran.length, 1);
		}
	}
});

test('what is not kept waits for no disk, whatever has happened', async () => {
	const ways = {
		'nothing': () => undefined,
		'other rights': async (world, page) => {
			world.service.role = 'owner';
			await page.refresh('tasks');
		},
		'another token': async (_world, page) => {
			page.client.invalidateAuthorization();
			await page.refresh('tasks');
		},
		'its store ends': (_world, page) => page.offline.destroy(),
		'another store, once it has waited for that to open': async (world, page) => {
			page.openOffline('ada');
			await world.advance(100);
		}
	};
	for (const [kind, happens] of Object.entries(ways)) {
		for (const before of [true, false]) {
			const world = new CommandWorld();
			const page = opened(world);
			await world.advance(SAVED);
			page.tab.told = () => false;
			page.issue('todo.rename', ONE);
			const issue = () => page.issue('secret.write', TWO).commandId;
			await world.settle();
			// On its way as it happens, or issued after that.
			world.transit = (way) => (way === 'there' && before ? 10 : 1);
			let commandId = before && issue();
			await macrotask();
			await happens(world, page);
			commandId ||= issue();
			await world.advance(150);
			const outcome = page.outcomes.get(commandId);
			// Nobody is signed in for a moment, so what was on its way then is over.
			const over = before && kind === 'another token';
			assert.equal(outcome.title ?? outcome, over ? 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS' : 'TWO', `${kind}, ${before}`);
		}
	}
	reports();
});

test('a page tells how many commands its user has in another organization', async () => {
	const { world, page } = await north();
	assert.equal(page.state.elsewhere, undefined);
	await page.close();
	world.session = SOUTH;
	world.online = true;
	const next = opened(world);
	const states = [];
	next.offline.subscribe(({ elsewhere }) => states.push(elsewhere));
	await world.advance(SAVED);
	assert.deepEqual([next.state.status, next.state.elsewhere], ['on', 1]);
	// Nothing of another user counts, nor does what is kept here.
	world.online = false;
	next.issue('todo.rename', TWO);
	await world.advance(SAVED);
	assert.equal(next.state.elsewhere, 1);
	assert.deepEqual([...new Set(states)], [undefined, 1]);
	await next.close();
	const again = opened(world, { user: 'ada' });
	await world.advance(SAVED);
	world.online = true;
	again.tab.dispatch('online');
	await again.refresh('tasks');
	assert.deepEqual([again.state.elsewhere, kept(world).length], [1, 2]);
	await world.advance(MINUTE);
	assert.deepEqual([again.state.elsewhere, kept(world).length], [1, 1]);
	await again.close();
	world.session = 'bob@south';
	const his = commandPage(world, { user: 'bob' });
	his.render('tasks');
	await world.advance(SAVED);
	assert.deepEqual([his.state.status, his.state.elsewhere, kept(world).length], ['on', undefined, 1]);
	reports();
});

test('the next one on a row does not wait for what a caller does once it has its answer', async () => {
	for (const offline of [{}, false]) {
		for (const name of ['todo.rename', 'secret.write']) {
			const world = new CommandWorld();
			const page = opened(world, { offline });
			await world.advance(SAVED);
			// It issues another one, and waits for that.
			page.issue(name, ONE, { onSucceeded: () => page.issue(name, { id: '1', title: 'then' }) });
			await world.advance(SAVED);
			assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE', 'then']);
			assert.deepEqual(first(world), ['ONE', 'then']);
		}
	}
});

test('what another page has sent is in nobody\'s way any more', async () => {
	const { world, page } = await abandoned(ends['that was closed']);
	const other = opened(world);
	await world.advance(MINUTE);
	assert.deepEqual([first(world), kept(world)], [['ONE'], []]);
	page.openOffline('ada');
	await world.advance(SAVED);
	assert.equal(await hears(world, page, 'secret.write', { id: '1', title: 'newer' }), 'newer');
	converged(world, page);
	await other.close();
});

test('a store that ends as it tells of its copy tells nothing of the commands', async () => {
	const { world } = await left(['todo.rename', ONE]);
	world.service.deploy(3);
	world.online = true;
	const page = opened(world);
	await world.advance(SAVED);
	assert.deepEqual(reports(), ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
	await page.close();
	await world.advance(LIFETIME);
	const next = opened(world, { offline: false });
	next.openOffline('ada');
	next.offline.subscribe(({ reason }) => reason === 'expired' && next.offline.destroy());
	await world.advance(SAVED);
	assert.deepEqual([next.state.status, next.state.reason, reports()], ['off', 'closed', []]);
	next.openOffline('ada');
	await world.advance(SAVED);
	assert.deepEqual(reports(), ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
});

test('who has an answer gets that, though the store ends or the signal aborts before it is told', async () => {
	for (const way of ['the store ends', 'the signal aborts']) {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		const gives = new AbortController();
		const { commandId } = page.issue('todo.rename', ONE, {
			signal: gives.signal,
			onSucceeded: () => {
				if (way === 'the store ends') page.offline.destroy();
				else gives.abort();
				return world.profile.work(async () => {
					for (let turn = 0; turn < 20; turn += 1) await macrotask();
				});
			}
		});
		await world.advance(SAVED);
		assert.equal(page.outcomes.get(commandId).title, 'ONE', way);
		// The next store has the server repeat the answer, and deletes it.
		page.openOffline('ada');
		await world.advance(SAVED);
		assert.deepEqual([first(world), reports()], [['ONE'], []]);
		converged(world, page);
	}
});

test('what was answered is in nobody\'s way, though the disk then says nothing any more', async () => {
	for (const code of [undefined, 'COMMAND_EXPIRED']) {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		world.service.fails = () => code;
		await page.issue('todo.rename', ONE).catch(() => undefined);
		world.service.fails = () => undefined;
		page.tab.told = () => false;
		const { commandId } = page.issue('secret.write', { id: '1', title: 'later' });
		for (let turn = 0; turn < 20; turn += 1) await macrotask();
		assert.equal(page.outcomes.get(commandId).title, 'later', code);
		await world.advance(MINUTE);
		reports();
	}
});

test('nor does who takes one back wait for the disk, though the store ends right then', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	page.tab.told = () => false;
	page.issue('todo.rename', ONE);
	await world.settle();
	const gives = new AbortController();
	const { commandId } = page.issue('todo.rename', TWO, { signal: gives.signal });
	await world.settle();
	gives.abort();
	page.offline.destroy();
	await world.settle();
	assert.equal(page.outcomes.get(commandId), ABORTED);
	await world.advance(MINUTE);
	reports();
});

test('the end of the runtime of the commands ends what waits, and the next one goes on with what is kept', async () => {
	const { world } = await left(['todo.rename', ONE]);
	let create;
	const page = opened(world, { late: (creates) => (create = creates) });
	create();
	await world.advance(SAVED);
	page.issue('todo.rename', { id: '1', title: 'then' });
	await world.advance(SAVED);
	page.runtime().dispose();
	await world.settle();
	assert.deepEqual([[...page.outcomes.values()], kept(world).length], [['REPLICA_COMMAND_DISPOSED'], 2]);
	create();
	await connected(world, page);
	assert.deepEqual(first(world), ['ONE', 'then']);
	converged(world, page);
	// The one after that is not given once more what is done.
	const { length } = commands(page);
	page.runtime().dispose();
	create();
	for (let turn = 0; turn < 30; turn += 1) {
		await macrotask();
		assert.deepEqual(titles(page), ['then', OLD[1]], `after ${turn} turns`);
	}
	assert.equal(commands(page).length, length);
	assert.deepEqual(reports(), []);
});

test('what the disk takes as its store fails stays, though nobody prepares it then', async () => {
	for (let turns = 0; turns < 20; turns += 1) {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		world.service.write('ada', 'todos', '2', { title: 'new' });
		await page.refresh('tasks');
		// The copy cannot be written, and the command can.
		world.profile.failsOnce(new DOMException('no', 'QuotaExceededError'));
		world.online = false;
		page.tab.dispatch('visibilitychange');
		const { commandId } = page.issue('todo.rename', ONE);
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		page.replica.invalidateAuthorization();
		await world.advance(SAVED);
		assert.equal(page.state.reason, 'storage-failed');
		assert.equal(kept(world).length, 1);
		assert.equal(page.outcomes.get(commandId), PENDING, `after ${turns} turns`);
	}
});

test('and what it does not take is not told as if it waited there', async () => {
	for (let turns = 0; turns < 30; turns += 1) {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		world.service.write('ada', 'todos', '2', { title: 'new' });
		await page.refresh('tasks');
		// Neither the copy can be written nor the command.
		world.profile.fail.put = new DOMException('no', 'QuotaExceededError');
		world.online = false;
		page.tab.dispatch('visibilitychange');
		const { commandId } = page.issue('todo.rename', ONE);
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		page.replica.invalidateAuthorization();
		await world.advance(SAVED);
		assert.deepEqual([page.state.reason, kept(world), page.sent.length], ['storage-failed', [], 0]);
		assert.equal(page.outcomes.get(commandId), ABORTED, `after ${turns} turns`);
	}
});

test('one that waits for an older one on its row has not been sent, whoever asks', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	world.transit = () => 20;
	page.issue('secret.write', { id: '1', title: 'older' });
	const gives = new AbortController();
	const { commandId } = page.issue('todo.rename', ONE, { signal: gives.signal });
	while (kept(world).length === 0) await macrotask();
	for (let turn = 0; turn < 12; turn += 1) await macrotask();
	assert.deepEqual(kept(world).map(({ sent }) => sent), [false]);
	gives.abort();
	await world.advance(SAVED);
	assert.deepEqual([page.outcomes.get(commandId), first(world)], [ABORTED, ['older']]);
	converged(world, page);
});

test('what another page has run and deleted is in nobody\'s way once the store has ended', async () => {
	const { world, page } = await disconnected();
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	page.tab.hears = () => false;
	const other = opened(world);
	await world.advance(SAVED);
	await connected(world, other);
	page.offline.destroy();
	await world.settle();
	assert.deepEqual([...page.outcomes.values()], ['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']);
	assert.equal(await hears(world, page, 'secret.write', { id: '1', title: 'later' }), 'later');
});

test('a sign-out does not let one overtake what is on its way, and is not kept', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	world.transit = () => (page.sent.length === 1 ? 20 : 1);
	page.issue('secret.write', { id: '1', title: 'older' });
	await page.offline.signOut();
	page.issue('secret.write', { id: '1', title: 'later' });
	await world.advance(SAVED);
	assert.deepEqual(first(world), ['older', 'later']);
});

test('what the disk has not taken as another store is opened ends, also if its user has another token', async () => {
	const world = new CommandWorld();
	const page = opened(world);
	await world.advance(SAVED);
	slowly(page, world.profile.clock);
	page.slow = 5_000;
	page.openOffline('ada');
	await world.advance(200);
	page.issue('todo.rename', ONE);
	await world.settle();
	world.online = false;
	page.client.invalidateAuthorization();
	await world.settle();
	page.openOffline('ada');
	world.online = true;
	page.tab.dispatch('online');
	void page.refresh('tasks');
	await world.advance(200);
	// The next store has this one to write before the last one has told what it has written.
	page.issue('todo.rename', { id: '1', title: 'later' });
	await world.advance(MINUTE);
	assert.deepEqual([...page.outcomes.values()], [ABORTED, { id: '1', title: 'later' }]);
	assert.deepEqual(first(world), ['later']);
	converged(world, page);
});

test('nor is one issued again that a silent disk may have, whatever rights its user has by then', async () => {
	const { world, page } = await silent();
	const { commandId } = page.issue('todo.rename', ONE);
	await world.settle();
	world.service.role = 'owner';
	await page.refresh('tasks');
	await world.advance(31_000);
	assert.deepEqual([page.state.reason, kept(world).length], ['storage-failed', 1]);
	assert.deepEqual([page.outcomes.get(commandId), world.service.ran], [PENDING, []]);
	page.tab.told = () => true;
	page.openOffline('ada');
	await world.advance(SAVED);
	assert.deepEqual(ids(world.service.ran), [commandId]);
	converged(world, page);
});

test('one that was issued just before its user has other rights stays before those after it', async () => {
	for (let turns = 0; turns < 40; turns += 1) {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		world.service.role = 'owner';
		void page.refresh('tasks');
		for (let turn = 0; turn < turns; turn += 1) await (turn % 6 === 5 ? macrotask() : undefined);
		page.issue('todo.rename', ONE);
		// The next one comes as soon as the page knows of them.
		let later;
		page.offline.subscribe(() => {
			if (page.replica.scope?.authorizationGeneration !== 'rights:owner') return;
			later ??= page.issue('todo.rename', { id: '1', title: 'later' });
		});
		await world.advance(SAVED);
		assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE', 'later'], `after ${turns}`);
		assert.deepEqual(first(world), ['ONE', 'later'], `after ${turns}`);
	}
});

test('one from before there was a store stays before a later one that the disk has by then', async () => {
	for (const way of ['there', 'back', 'waits']) {
		const world = new CommandWorld();
		const page = opened(world, { offline: false });
		await world.advance(SAVED);
		world.transit = (to) => (to === way || way === 'waits' ? (page.sent.length === 1 ? 200 : 1) : 1);
		if (way === 'waits') page.issue('secret.write', { id: '1', title: 'first' });
		page.issue('todo.rename', ONE);
		while (page.sent.length === 0) await macrotask();
		page.openOffline('ada');
		page.issue('todo.rename', { id: '1', title: 'later' });
		while (kept(world).length === 0) await macrotask();
		world.transit = () => 1;
		world.service.role = 'owner';
		void page.refresh('tasks');
		await world.advance(MINUTE);
		assert.deepEqual([...page.outcomes.values()].slice(-2).map(({ title }) => title), ['ONE', 'later'], way);
		assert.deepEqual(first(world).slice(-2), ['ONE', 'later'], way);
		converged(world, page);
	}
});

test('but the disk takes it if it has no later one', async () => {
	for (const [name, id] of [['secret.write', '2'], ['secret.write', '1']]) {
		const world = new CommandWorld();
		const page = opened(world, { offline: false });
		await world.advance(SAVED);
		world.transit = () => 200;
		page.issue('todo.rename', ONE);
		while (page.sent.length === 0) await macrotask();
		page.openOffline('ada');
		page.issue(name, { id, title: 'later' });
		for (let turn = 0; turn < 60; turn += 1) await macrotask();
		world.transit = () => 1;
		world.service.role = 'owner';
		void page.refresh('tasks');
		let there = false;
		for (let turn = 0; turn < 60; turn += 1) {
			await macrotask();
			there ||= kept(world).some(({ input }) => input.title === 'ONE');
		}
		assert.ok(there, name);
		await world.advance(MINUTE);
		assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE', 'later'], name);
		converged(world, page);
	}
});

test('and it has its place behind what another tab has put there meanwhile', async () => {
	const world = new CommandWorld();
	const page = opened(world, { offline: false });
	const other = opened(world);
	await world.advance(SAVED);
	world.transit = () => 200;
	page.issue('todo.rename', ONE);
	while (page.sent.length === 0) await macrotask();
	page.openOffline('ada');
	world.answers = (query) => (query.startsWith('Client_') ? new Response('{}', { status: 503 }) : undefined);
	page.issue('secret.write', { id: '1', title: 'not kept' });
	other.issue('todo.rename', { id: '1', title: 'of another tab' });
	while (kept(world).length === 0) await macrotask();
	world.transit = () => 1;
	world.service.role = 'owner';
	void page.refresh('tasks');
	await world.advance(SAVED);
	assert.deepEqual(kept(world).map(({ input }) => input.title), ['of another tab', 'ONE']);
	world.answers = () => undefined;
	await world.advance(2 * MINUTE);
	assert.deepEqual(first(world), ['of another tab', 'ONE', 'not kept']);
	converged(world, page);
});

test('the predictions are in the order of the disk once its user has other rights', async () => {
	const world = new CommandWorld();
	const [page, other] = [opened(world), opened(world)];
	await world.advance(SAVED);
	world.answers = (query) => (query.startsWith('Client_') ? new Response('{}', { status: 503 }) : undefined);
	other.issue('todo.rename', { id: '1', title: 'of another tab' });
	page.issue('todo.rename', ONE);
	await world.advance(SAVED);
	assert.deepEqual(kept(world).map(({ input }) => input.title), ['of another tab', 'ONE']);
	world.service.role = 'owner';
	void page.refresh('tasks');
	await world.advance(SAVED);
	assert.deepEqual(titles(page), ['ONE', OLD[1]]);
});

test('nor if the page has read the disk once more before that', async () => {
	for (let says = 0; says < 40; says += 1) {
		const world = new CommandWorld();
		const page = opened(world);
		await world.advance(SAVED);
		const other = new page.tab.BroadcastChannel(DATABASE);
		let said = 0;
		const call = page.issue('todo.rename', ONE);
		void call.then(() => {
			other.postMessage('look');
			page.tab.told = () => (said += 1) <= says;
		});
		await world.advance(40_000);
		page.tab.told = () => true;
		page.issue('secret.write', { id: '1', title: 'later' });
		await world.advance(SAVED);
		assert.deepEqual(first(world), ['ONE', 'later'], `after ${says}, ${page.state.reason}`);
	}
});

test('nor is it put behind one that is not kept, for a later one of another row is on the disk', async () => {
	const world = new CommandWorld();
	const page = opened(world, { offline: false });
	await world.advance(SAVED);
	world.transit = () => 200;
	page.issue('todo.rename', ONE);
	while (page.sent.length === 0) await macrotask();
	page.openOffline('ada');
	page.issue('secret.write', { id: '1', title: 'not kept' });
	page.issue('todo.rename', TWO);
	while (kept(world).length === 0) await macrotask();
	world.transit = () => 1;
	world.service.role = 'owner';
	void page.refresh('tasks');
	await world.advance(MINUTE);
	assert.deepEqual(first(world), ['ONE', 'not kept']);
	assert.deepEqual([...page.outcomes.values()].map(({ title }) => title), ['ONE', 'not kept', 'TWO']);
	converged(world, page);
});

test('nothing is sent unasked once the session may be another\'s, also by a transport that does not say when it sends', async () => {
	const plain = ({ dispatch, status }) => ({ dispatch: (request) => dispatch(request), status });
	for (const through of [undefined, plain]) {
		const unasked = [];
		for (let turns = 0; turns < 60; turns += 1) {
			const { world } = await left();
			const page = opened(world, through && { through });
			await world.advance(SAVED);
			page.issue('todo.rename', ONE);
			await world.advance(SAVED);
			world.online = true;
			page.tab.dispatch('online');
			for (let turn = 0; turn < turns; turn += 1) await macrotask();
			const before = page.sent.length;
			if (commands(page).length > 0) break;
			// It may be somebody else's from here on, so the page asks before it sends.
			page.tab.dispatch('online');
			await world.advance(MINUTE);
			if (page.sent[before].name !== 'status') unasked.push(turns);
			assert.deepEqual(first(world), ['ONE']);
		}
		// But for the one moment in which the browser has it, and it has not left yet.
		assert.equal(unasked.length, 1, `${unasked}`);
	}
});
