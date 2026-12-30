/**
 * The rules `src/offline/index.ts` states, one by one. `offline-model.test.mjs`
 * checks that they hold together in any order.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { GraphqlHttpError } from '../dist/index.js';
import { openOffline } from '../dist/offline/index.js';
import { createDistributedReplica } from '../dist/replica/index.js';
import {
	DATABASE,
	HOUR,
	LIFETIME,
	NOT_STORED,
	OPTED_IN,
	SAVED,
	STORED,
	World,
	artifact
} from './fixtures/offline-world.mjs';
import { COMMAND_SCHEMA_HASH, commandArtifact, commandRuntime } from './fixtures/replica-commands.mjs';

const json = JSON.stringify;

/** A world in which `user` saw `queries` and closed the page. */
async function visited(queries = ['all'], options = {}) {
	const world = new World();
	const page = world.open(options);
	for (const query of queries) page.render(query);
	await world.advance(SAVED);
	const seen = Object.fromEntries(queries.map((query) => [query, json(page.shown(query).data)]));
	await page.close();
	return { world, seen };
}

/** Open a page without a network and show `queries`. */
async function reopened(world, queries = ['all'], options = {}) {
	world.online = false;
	const page = world.open(options);
	for (const query of queries) page.render(query);
	await world.settle();
	return page;
}

function assertUnavailable(page, query) {
	const { complete, status, data } = page.shown(query);
	assert.equal(complete, false, `${query} must not be complete`);
	assert.notEqual(status, 'ready');
	assert.deepEqual(data, {}, `${query} must have no data, not even an empty list`);
}

test('a page that was open before shows what its user saw, marked unconfirmed', async () => {
	const { world, seen } = await visited(STORED);
	const page = await reopened(world, STORED);
	for (const query of STORED) {
		assert.equal(page.shown(query).complete, true, query);
		assert.equal(page.shown(query).stale, true, query);
		assert.equal(json(page.shown(query).data), seen[query], query);
	}
	assert.deepEqual(page.states, [
		{ status: 'opening', unconfirmed: false },
		{ status: 'on', unconfirmed: false },
		{ status: 'on', unconfirmed: true }
	]);
});

/* Opting in. */

test('an application that does not opt in touches no storage', async () => {
	const { world } = await visited(STORED, { offline: false });
	assert.equal(world.profile.databases.size, 0);
	assert.equal(world.profile.locks.size, 0);
	const page = await reopened(world, ['all'], { offline: false });
	assertUnavailable(page, 'all');
});

test('a query is stored only if every table it reads, at any depth, is opted in', async () => {
	const { world } = await visited([...STORED, ...NOT_STORED]);
	assert.deepEqual(
		world.stored.map(({ key }) => STORED.find((query) => key.includes(`query:${query}`))).sort(),
		[...STORED].sort()
	);
	assert.doesNotMatch(world.profile.rawText(), /secrets/);
	const page = await reopened(world, NOT_STORED);
	for (const query of NOT_STORED) assertUnavailable(page, query);
});

test('a table that is no longer opted in is deleted from the disk', async () => {
	const { world } = await visited(['all', 'notes']);
	assert.match(world.profile.rawText(), /ada\/notes/);
	const page = await reopened(world, ['all', 'notes'], { models: ['todos'] });
	assert.equal(page.state.reason, 'models-changed');
	assert.deepEqual(world.stored, []);
	assertUnavailable(page, 'all');
});

test('opting in one more table keeps the copy', async () => {
	const { world, seen } = await visited(['all'], { models: ['todos'] });
	const page = await reopened(world, ['all'], { models: ['todos', 'notes'] });
	assert.equal(json(page.shown('all').data), seen.all);
	assert.equal(page.state.reason, undefined);
});

test('the user and the lifetime must be named', () => {
	const replica = createDistributedReplica();
	const options = { user: 'ada', models: ['todos'], lifetimeMs: HOUR };
	for (const wrong of [
		{ user: undefined },
		{ user: '' },
		{ user: 7 },
		{ models: undefined },
		{ models: 'todos' },
		{ models: [''] },
		{ lifetimeMs: undefined },
		{ lifetimeMs: 0 },
		{ lifetimeMs: Infinity },
		{ lifetimeMs: NaN }
	]) {
		assert.throws(() => openOffline(replica, { ...options, ...wrong }), TypeError, json(wrong));
	}
});

test('on the server it is off and does nothing', () => {
	const offline = openOffline(createDistributedReplica(), {
		user: 'ada',
		models: ['todos'],
		lifetimeMs: HOUR
	});
	const states = [];
	offline.subscribe((state) => states.push(state))();
	assert.deepEqual(states, [{ status: 'off', unconfirmed: false, reason: 'unsupported' }]);
	offline.destroy();
});

/* Whose copy it is. */

test('another user of the browser finds nothing, and the copy is gone', async () => {
	const { world } = await visited(STORED);
	world.session = 'bob';
	const page = await reopened(world, STORED);
	for (const query of STORED) assertUnavailable(page, query);
	assert.equal(page.state.reason, 'other-user');
	assert.doesNotMatch(world.profile.rawText(), /ada/);
	await page.close();
	world.session = 'ada';
	assertUnavailable(await reopened(world), 'all');
});

test('nobody signed in deletes the copy', async () => {
	const { world } = await visited();
	const page = await reopened(world, ['all'], { user: null });
	assertUnavailable(page, 'all');
	assert.equal(page.state.reason, 'signed-out');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('signing out deletes the copy, in every tab and for good', async () => {
	const world = new World();
	const [first, second] = [world.open(), world.open()];
	first.render('all');
	second.render('notes');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 2);

	world.service.write('ada', 'todos', '1');
	second.refresh('notes');
	await first.offline.signOut();
	assert.equal(first.state.reason, 'signed-out');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	await world.advance(SAVED);
	assert.equal(second.state.reason, 'replaced');
	assert.deepEqual([world.copy, world.stored], [undefined, []], 'a tab left behind saved again');
});

test('signing out in one tab takes an unconfirmed copy off the screen of another', async () => {
	const { world } = await visited();
	const shown = await reopened(world);
	assert.equal(shown.shown('all').complete, true);
	const other = await reopened(world, []);
	await other.offline.signOut();
	await world.settle();
	assertUnavailable(shown, 'all');
	assert.equal(shown.state.unconfirmed, false);
});

test('signing out reports a copy it could not delete', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	world.profile.fail.open = new DOMException('no', 'UnknownError');
	await assert.rejects(page.offline.signOut(), { name: 'UnknownError' });
	assert.equal(page.state.error.name, 'UnknownError');
	assertUnavailable(page, 'all');
});

test('a refused copy that could not be deleted is reported', async () => {
	const { world } = await visited();
	world.session = null;
	const page = world.open({ user: 'ada' });
	await world.settle();
	world.profile.fail.open = new DOMException('no', 'UnknownError');
	page.render('all');
	await world.settle();
	assert.equal(page.state.reason, 'refused');
	assert.equal(page.state.error.name, 'UnknownError');
});

test('after the credential changed in the page, the old copy is not shown again', async () => {
	const { world } = await visited(['all', 'open']);
	const page = await reopened(world);
	page.replica.invalidateAuthorization();
	await world.settle();
	assertUnavailable(page, 'all');
	assert.equal(page.state.unconfirmed, false);
	page.render('open');
	await world.settle();
	assertUnavailable(page, 'open');
	// The next answer may be anybody's: the application named `ada` before.
	world.session = 'bob';
	world.online = true;
	await page.refresh('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'scope-changed');
	assert.doesNotMatch(world.profile.rawText(), /ada|bob/);
});

test('rows of a session another tab switched are never saved under the old user', async () => {
	const { world } = await visited();
	world.online = true;
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	world.session = 'bob';
	page.refresh('all');
	await world.advance(SAVED);
	assert.match(json(page.shown('all').data), /bob/, 'the replica itself follows the session');
	assert.equal(page.state.reason, 'scope-changed');
	assert.doesNotMatch(world.profile.rawText(), /ada|bob/);
});

test('rows are not saved under another name while the page has the old session', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	// The application names the next user too early, and does so twice.
	for (const attempt of ['first', 'second']) {
		page.offline.destroy();
		page.openOffline('bob');
		await world.advance(SAVED);
		assert.equal(page.state.reason, 'replaced', attempt);
		assert.equal(world.copy.user, 'ada', attempt);
	}
	// With the new session it is the usual change of user.
	world.session = 'bob';
	await page.refresh('all');
	page.offline.destroy();
	page.openOffline('bob');
	await world.advance(SAVED);
	assert.equal(page.state.status, 'on');
	assert.equal(world.copy.user, 'bob');
	assert.equal(world.stored.length, 1);
	assert.doesNotMatch(world.profile.rawText(), /ada\//);
});

test('a frozen page neither saves into the copy of the next user nor shows it', async () => {
	const { world } = await visited(['open']);
	const page = await reopened(world, ['open']);
	world.online = true;
	page.render('all');
	await world.settle();
	assert.equal(page.state.unconfirmed, false);
	// Before it saves, the browser freezes it and another user signs in.
	assert.equal(world.stored.length, 1);
	page.tab.hears = () => false;
	world.session = 'bob';
	const next = world.open();
	next.render('open');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'replaced');
	assert.equal(world.copy.user, 'bob');
	assert.equal(world.stored.length, 1);
	assert.doesNotMatch(world.profile.rawText(), /ada\//);
});

test('a page that was left behind cannot read the copy of the next user', async () => {
	const { world } = await visited(['open']);
	const page = await reopened(world, []);
	page.tab.hears = ({ kind }) => kind !== 'look';
	world.online = true;
	world.session = 'bob';
	const next = world.open();
	next.render('all');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 1);
	await next.close();
	world.online = false;
	page.render('all');
	await world.settle();
	assert.equal(page.state.status, 'on', 'it has not heard yet');
	assertUnavailable(page, 'all');
});

/* The lifetime. */

test('a copy opens until its lifetime ends, and is deleted then', async () => {
	const { world, seen } = await visited();
	const { confirmedAt } = world.stored[0];
	await world.advance(confirmedAt + LIFETIME - 1 - world.profile.clock.now());
	let page = await reopened(world);
	assert.equal(json(page.shown('all').data), seen.all);
	page.kill();
	await world.advance(1);
	page = await reopened(world);
	assertUnavailable(page, 'all');
	assert.equal(page.state.reason, 'expired');
	assert.deepEqual(world.stored, []);
});

test('a copy on the screen is taken away when its lifetime ends', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	await world.advance(LIFETIME);
	assertUnavailable(page, 'all');
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false, reason: 'expired' });
	assert.deepEqual(world.stored, []);
});

test('a page that is open all the while does not show a copy past its lifetime', async () => {
	const { world } = await visited();
	const page = await reopened(world, []);
	await world.advance(LIFETIME);
	page.render('all');
	await world.settle();
	assertUnavailable(page, 'all');
});

test('a column that only the copy has is not saved as confirmed', async () => {
	const { world } = await visited(['all', 'states']);
	const saved = (query) => world.stored.find(({ key }) => key.includes(`query:${query}`));
	const before = saved('states').confirmedAt;
	const page = await reopened(world, ['all', 'states']);
	world.online = true;
	await page.refresh('all');
	world.online = false;
	await world.advance(SAVED);
	assert.ok(saved('all').confirmedAt > before);
	assert.equal(page.shown('states').complete, true);
	assert.equal(saved('states').confirmedAt, before);
});

test('being offline does not extend a lifetime', async () => {
	const { world } = await visited();
	for (let visit = 0; visit < 3; visit += 1) {
		const page = await reopened(world);
		assert.equal(page.shown('all').complete, true);
		page.leave('all');
		page.render('all');
		await world.advance(LIFETIME / 4);
		await page.close();
	}
	await world.advance(LIFETIME / 4);
	assertUnavailable(await reopened(world), 'all');
});

test('each query has the lifetime of its own last answer', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	page.render('open');
	await world.advance(LIFETIME / 2);
	await page.refresh('open');
	await world.advance(SAVED);
	await page.close();
	await world.advance(LIFETIME / 2);
	const later = await reopened(world, ['all', 'open']);
	assert.equal(later.shown('open').complete, true);
	assert.equal(later.state.reason, 'expired');
	assert.equal(world.stored.length, 1);
});

test('a clock set back ends a lifetime instead of extending it', async () => {
	const { world } = await visited();
	world.profile.clock.time -= HOUR / 2;
	assertUnavailable(await reopened(world), 'all');
	assert.deepEqual(world.stored, []);
});

test('a lifetime longer than a timer can wait is no lifetime of zero', async () => {
	const lifetimeMs = 90 * 24 * HOUR;
	const { world, seen } = await visited(['count', 'all'], { lifetimeMs });
	const page = await reopened(world, ['count', 'all'], { lifetimeMs });
	// One answer confirms the copy, so that nothing asks the server any more.
	world.online = true;
	await page.refresh('all');
	world.online = false;
	await world.advance(30 * 24 * HOUR);
	assert.equal(json(page.shown('count').data), seen.count);
	await world.advance(60 * 24 * HOUR);
	assertUnavailable(page, 'count');
	assert.equal(page.shown('all').complete, true);
});

/* The server's word. */

test('the first answer under the same scope confirms the copy', async () => {
	const { world } = await visited(['all', 'open']);
	const page = await reopened(world, ['all', 'open']);
	world.online = true;
	world.service.write('ada', 'todos', '3');
	await page.refresh('all');
	await world.settle();
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.match(json(page.shown('all').data), /todos\/3@1\.1/);
	assert.equal(page.shown('open').complete, true, 'the other query is not yet asked again');
	await world.advance(SAVED);
	assert.match(world.profile.rawText(), /todos\/3@1\.1/);
});

test('the first answer under another scope deletes the copy, and nothing of it stays', async () => {
	const { world } = await visited(['all', 'notes']);
	const page = await reopened(world, ['all', 'notes']);
	const seen = [];
	page.replica
		.watch(artifact('notes', page.schema), {}, { live: false })
		.subscribe(({ complete }) => seen.push([complete, page.state.unconfirmed]));
	world.online = true;
	world.service.role = 'guest';
	await page.refresh('all');
	await world.settle();
	assert.equal(page.state.status, 'off');
	assert.equal(page.state.reason, 'scope-changed');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	assert.equal(page.shown('all').complete, true, 'the answer itself is shown');
	assert.ok(
		!seen.some(([complete, unconfirmed]) => complete && !unconfirmed && page.shown('notes').stale),
		'rows of the deleted copy were shown as confirmed'
	);
});

for (const [name, refusal] of [
	['401', new GraphqlHttpError(401)],
	['403', new GraphqlHttpError(403)]
]) {
	test(`a refused credential (${name}) deletes the copy`, async () => {
		const { world } = await visited();
		const page = await reopened(world);
		const { service } = world;
		world.online = true;
		service.answer = () => {
			throw refusal;
		};
		await page.refresh('all');
		await world.settle();
		assert.equal(page.state.reason, 'refused');
		assertUnavailable(page, 'all');
		assert.deepEqual([world.copy, world.stored], [undefined, []]);
	});
}

test('a credential refused before the copy was read deletes it too', async () => {
	const { world } = await visited();
	world.session = null;
	const page = world.open({ user: 'ada' });
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'refused');
	assertUnavailable(page, 'all');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('a server that fails says nothing about the copy', async () => {
	const { world, seen } = await visited();
	const page = await reopened(world);
	world.online = true;
	world.service.answer = () => {
		throw new GraphqlHttpError(503);
	};
	await page.refresh('all');
	await world.settle();
	assert.equal(json(page.shown('all').data), seen.all);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: true });
});

test('an unconfirmed copy asks until the server answers, and no longer', async () => {
	const { world } = await visited();
	const page = world.open();
	world.online = false;
	page.render('all');
	await world.settle();
	assert.equal(page.state.unconfirmed, true);
	const asked = page.requests.length;
	await world.advance(10_000);
	assert.ok(page.requests.length > asked, 'nobody asked again');
	world.online = true;
	page.tab.dispatch('online');
	await world.settle();
	assert.equal(page.state.unconfirmed, false);
	const answered = page.requests.length;
	await world.advance(10 * 60_000);
	assert.equal(page.requests.length, answered, 'it kept asking');
});

test('one answer confirms the copy, and the rest of it is asked for too', async () => {
	const { world } = await visited(['all', 'count']);
	const page = await reopened(world, ['all', 'count']);
	world.online = true;
	await page.refresh('all');
	await world.settle();
	assert.equal(page.state.unconfirmed, false);
	assert.equal(page.shown('count').stale, true);
	await world.advance(10_000);
	assert.equal(page.shown('count').stale, false);
	assert.equal(page.shown('count').status, 'ready');
	const asked = page.requests.length;
	await world.advance(HOUR / 2);
	assert.equal(page.requests.length, asked, 'a page that is up to date still asks');
});

test('an unconfirmed copy is no authority', async () => {
	const world = new World();
	world.service.schema = COMMAND_SCHEMA_HASH;
	const before = world.open();
	before.render('all');
	await world.advance(SAVED);
	await before.close();
	const page = await reopened(world);
	assert.equal(page.shown('all').complete, true);
	assert.equal(page.replica.scope, undefined);
	assert.throws(() => page.replica.dehydrate(), /before the server establishes/);
	await page.refresh('all');
	for (const { extensions } of page.requests) {
		assert.doesNotMatch(json(extensions ?? {}), /cacheScope|cache:ada|resume:/);
	}
	const { run, requests } = commandRuntime(
		page.replica,
		commandArtifact({ model: { id: 'Todo', identityFields: ['id'] } })
	);
	await assert.rejects(run({ id: '1', title: 'PREDICTED' }), {
		code: 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE'
	});
	assert.deepEqual(requests, []);
	assert.doesNotMatch(json(page.shown('all').data), /PREDICTED/);
});

test('the server\'s first word wins over a stored row that claims to be newer', async () => {
	const world = new World();
	for (let edit = 0; edit < 5; edit += 1) world.service.write('ada', 'todos', '1');
	world.service.delete('ada', 'todos', '2');
	world.service.write('ada', 'todos', '2');
	const before = world.open();
	before.render('all');
	before.render('open');
	await world.advance(SAVED);
	assert.match(world.profile.rawText(), /todos\/1@1\.6/);
	await before.close();

	const page = await reopened(world, ['all', 'open']);
	// The database was restored: the same rows, at earlier lives and revisions.
	const restored = new World().service;
	world.service.answer = (...query) => restored.answer(...query);
	world.online = true;
	await page.refresh('all');
	await world.settle();
	assert.match(json(page.shown('all').data), /todos\/1@1\.1.*todos\/2@1\.1/);
	await page.refresh('open');
	assert.equal(page.shown('open').complete, true);
	assert.doesNotThrow(() => page.replica.dehydrate());
});

test('what the server rendered or answered is not replaced by an older copy', async () => {
	const { world } = await visited(['all', 'open']);
	world.service.write('ada', 'todos', '1');
	const page = world.open();
	page.render('all');
	await world.settle();
	world.online = false;
	page.render('open');
	await world.settle();
	assert.match(json(page.shown('all').data), /todos\/1@1\.2/);
	assert.match(json(page.shown('open').data), /todos\/1@1\.2/, 'the shared row is the newer one');
	assert.equal(page.shown('open').stale, true);
});

test('state of another scope that arrives while the disk is read keeps the copy away', async () => {
	for (let tasks = 0; tasks < 20; tasks += 1) {
		const { world } = await visited();
		world.service.role = 'guest';
		const server = world.open({ offline: false });
		server.render('count');
		await world.settle();
		const state = server.replica.dehydrate();
		const page = await reopened(world, []);
		page.render('all');
		for (let task = 0; task < tasks; task += 1) await new Promise((done) => setImmediate(done));
		if (page.shown('all').complete) return assert.ok(tasks > 1, 'the disk was read at once');
		page.replica.hydrate(state, state.scope);
		await world.settle();
		assertUnavailable(page, 'all');
	}
	assert.fail('the disk was never read');
});

test('a dehydrated state carries nothing that came from the copy', async () => {
	const { world } = await visited(['all', 'open']);
	const page = await reopened(world, ['all', 'open']);
	world.online = true;
	await page.refresh('all');
	const state = page.replica.dehydrate();
	assert.equal(state.payload.cache.indexes.length, 1);
	const other = createDistributedReplica();
	assert.equal(other.hydrate(state, page.replica.scope), true);
	assert.equal(other.read(artifact('all', page.schema), {}).complete, true);
	assert.equal(other.read(artifact('open', page.schema), {}).complete, false);
});

/* What is saved. */

test('a prediction is never saved', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	page.predict('1', 'PREDICTED');
	assert.match(json(page.shown('all').data), /PREDICTED/);
	const before = world.profile.rawText();
	await world.advance(SAVED);
	assert.equal(world.profile.rawText(), before);
	world.service.write('ada', 'todos', '2');
	page.refresh('all');
	await world.advance(SAVED);
	assert.match(world.profile.rawText(), /todos\/2@1\.2/);
	assert.doesNotMatch(world.profile.rawText(), /PREDICTED/);
});

test('a list left at once is saved', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.settle();
	page.leave('all');
	await world.settle();
	assert.equal(world.stored.length, 1);
});

test('an empty list is empty, a list never loaded is unavailable', async () => {
	const world = new World();
	for (const id of ['1', '2']) world.service.write('ada', 'todos', id, { done: 'yes' });
	const before = world.open();
	before.render('open');
	await world.advance(SAVED);
	await before.close();
	const page = await reopened(world, ['open', 'all']);
	assert.deepEqual(page.shown('open').data, { todos: [] });
	assert.equal(page.shown('open').complete, true);
	assertUnavailable(page, 'all');
	assert.equal(page.shown('all').status, 'error');
});

test('a query that shares a stored list but was never loaded is not complete', async () => {
	const { world } = await visited(['all']);
	const page = await reopened(world, ['all', 'notes']);
	assert.equal(page.shown('all').complete, true);
	assert.equal(page.shown('notes').complete, false);
	assert.equal(page.shown('notes').status, 'error');
});

test('of two stored queries with one list the newer is shown, whichever comes first', async () => {
	const { world } = await visited(['notes']);
	world.service.delete('ada', 'todos', '1');
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	const seen = json(page.shown('all').data);
	await page.close();
	for (const queries of [['all', 'notes'], ['notes', 'all']]) {
		const again = await reopened(world, queries);
		assert.equal(json(again.shown('all').data), seen);
		await again.close();
	}
});

/* Several tabs. */

test('one tab saves, and what another tab sees reaches the disk through it', async () => {
	const world = new World();
	const [writer, reader] = [world.open(), world.open()];
	writer.render('all');
	await world.advance(SAVED);
	const saves = [];
	for (const page of [writer, reader]) {
		for (const connection of page.tab.connections) {
			const { transaction } = connection;
			connection.transaction = function (names, mode) {
				if (mode === 'readwrite') saves.push(page === writer ? 'writer' : 'reader');
				return transaction.call(this, names, mode);
			};
		}
	}
	reader.render('open');
	world.service.write('ada', 'todos', '1');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 2);
	assert.match(world.profile.rawText(), /todos\/1@1\.2/);
	assert.deepEqual(saves.filter((page) => page === 'reader').length, 1, 'it only claimed the copy');
});

test('when the tab that saves dies, the next one saves what it still holds', async () => {
	const world = new World();
	const [writer, reader] = [world.open(), world.open()];
	await world.settle();
	reader.render('all');
	await world.settle();
	writer.kill();
	reader.leave('all');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 1);
	assert.equal(reader.state.status, 'on');
});

test('a tab that was behind does not replace what a newer one saw', async () => {
	const world = new World();
	const [writer, behind] = [world.open(), world.open()];
	await world.settle();
	behind.render('all');
	await world.settle();
	await world.profile.clock.advance(1);
	world.service.write('ada', 'todos', '1');
	writer.render('all');
	await world.settle();
	writer.leave('all');
	await world.advance(SAVED);
	assert.match(world.profile.rawText(), /todos\/1@1\.2/);
});

/* A deployment. */

test('a changed schema deletes the copy and says so, and a new copy begins', async () => {
	const { world } = await visited(['all', 'open']);
	world.service.schema = 'schema-2';
	const page = await reopened(world);
	assertUnavailable(page, 'all');
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false, reason: 'schema-changed' });
	assert.deepEqual(world.stored, []);
	world.online = true;
	await page.refresh('all');
	await world.advance(SAVED);
	const seen = json(page.shown('all').data);
	await page.close();
	const later = await reopened(world);
	assert.equal(json(later.shown('all').data), seen);
	assert.equal(later.state.reason, undefined);
});

test('a page of the old version cannot add to the copy of the new one', async () => {
	const world = new World();
	const old = world.open();
	old.render('all');
	await world.advance(SAVED);
	world.service.schema = 'schema-2';
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'schema-changed');
	old.leave('all');
	old.render('all');
	await world.advance(SAVED);
	assert.equal(old.state.reason, 'replaced');
	assert.equal(world.copy.scope.schemaHash, 'schema-2');
	assert.ok(world.stored.every(({ key }) => key.includes('schema-2')));
});

/* Where the browser cannot store. */

for (const missing of ['indexedDB', 'locks', 'BroadcastChannel']) {
	test(`without ${missing} offline use is off and nothing else changes`, async () => {
		const world = new World();
		const page = world.open({ missing: [missing] });
		page.render('all');
		await world.advance(SAVED);
		assert.deepEqual(page.states, [{ status: 'off', unconfirmed: false, reason: 'unsupported' }]);
		assert.equal(page.shown('all').status, 'ready');
		assert.equal(world.profile.databases.size, 0);
		await page.offline.signOut();
		page.offline.destroy();
	});
}

for (const [operation, error] of [
	['open', new DOMException('private window', 'InvalidStateError')],
	['put', new DOMException('disk full', 'QuotaExceededError')],
	['locks', new DOMException('denied', 'SecurityError')]
]) {
	test(`${error.name} (${operation}) turns offline use off and tells why`, async () => {
		const world = new World();
		world.profile.fail[operation] = error;
		const page = world.open();
		page.render('all');
		await world.advance(SAVED);
		assert.equal(page.state.status, 'off');
		assert.equal(page.state.reason, 'storage-failed');
		assert.equal(page.state.error, error);
		assert.equal(page.shown('all').status, 'ready');
		await page.refresh('all');
		assert.equal(page.shown('all').status, 'ready');
		assert.equal(page.tab.listenerCount(), 0);
	});
}

test('a copy that can no longer be updated is deleted rather than left to age', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	world.service.write('ada', 'todos', '1');
	page.refresh('all');
	await world.settle();
	const quota = new DOMException('disk full', 'QuotaExceededError');
	world.profile.fail.put = quota;
	await world.advance(SAVED);
	assert.equal(page.state.error, quota);
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('an upgrade that an older tab blocks turns offline use off', async () => {
	const world = new World();
	await new Promise((resolve) => {
		const request = world.profile.tab().indexedDB.open(DATABASE, 0.5);
		request.onupgradeneeded = () => request.result.createObjectStore('old');
		request.onsuccess = resolve;
	});
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'storage-failed');
	assert.match(page.state.error.message, /older version/);
	assert.equal(page.shown('all').status, 'ready');
});

test('a tab makes way for a newer version', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	const request = world.profile.tab().indexedDB.open(DATABASE, 99);
	let blocked = false;
	request.onblocked = () => (blocked = true);
	await world.settle();
	assert.equal(blocked, false);
	assert.equal(page.state.reason, 'replaced');
	assertUnavailable(page, 'all');
});

test('a copy that was tampered with is dropped, not shown in part', async () => {
	for (const damage of [
		(row) => (row.cache.records[0].fields = {}),
		(row) => (row.cache.records = []),
		(row) => (row.cache.indexes = [])
	]) {
		const { world } = await visited();
		damage(world.stored[0]);
		assertUnavailable(await reopened(world), 'all');
	}
	const { world } = await visited();
	world.stored[0].cache = 'nonsense';
	const page = await reopened(world);
	assertUnavailable(page, 'all');
	assert.equal(page.state.reason, 'storage-failed');
	await world.settle();
	assert.deepEqual(world.stored, []);
});

test('destroying it leaves the copy, no listener and no lock behind', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.settle();
	page.offline.destroy();
	await world.settle();
	assert.equal(world.stored.length, 1, 'what was seen last is saved on the way out');
	assert.equal(page.state.reason, 'closed');
	assert.equal(page.tab.listenerCount(), 0);
	assert.equal(page.tab.connections.size, 0);
	assert.deepEqual([...world.profile.locks.values()], [[]]);
	assert.equal(world.profile.channels.size, 0);
	assert.deepEqual([...OPTED_IN], world.copy.models);
});
