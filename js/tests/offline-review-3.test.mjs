/**
 * What the third review of the offline copy (PR #623) tried. Each test proved a
 * defect, or (at the end) holds. A comment in a test says where the rules that
 * answered it expect something else than the review did.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createDistributedClient } from '../dist/client.js';
import { GraphqlNetworkError } from '../dist/index.js';
import { replicaCommandAwaitsFetch } from '../dist/replica/command-runtime/symbols.js';
import { bounded, macrotask } from './fixtures/fake-browser.mjs';
import { ASKED, HELD, SAVED, World, artifact } from './fixtures/offline-world.mjs';
import { COMMAND_SCHEMA_HASH, commandArtifact, commandRuntime } from './fixtures/replica-commands.mjs';

const json = JSON.stringify;
const MINUTE = 60_000;

/** Let answers that do not wait for a timer of the page arrive. */
async function arrive() {
	for (let turn = 0; turn < 20; turn += 1) await macrotask();
}

/** A world in which ada saw `queries` and closed the page. */
async function visited(queries = ['all'], world = new World()) {
	const page = world.open();
	for (const query of queries) page.render(query);
	await world.advance(SAVED);
	await page.close();
	return world;
}

/** Hold back what the disk tells `tab` about opening it, until the returned call. */
function slowToOpen(tab) {
	const { indexedDB } = tab;
	const opened = Promise.withResolvers();
	tab.indexedDB = {
		open: (...args) => {
			const request = indexedDB.open(...args);
			return new Proxy(request, {
				get: (_, name) => request[name],
				set: (_, name, handler) => {
					request[name] =
						name === 'onsuccess' ? () => void opened.promise.then(handler) : handler;
					return true;
				}
			});
		}
	};
	return opened.resolve;
}

/** A page that names `user` now, and whose database opens at the returned call. */
function opening(world, user) {
	const page = world.open({ offline: false });
	const opened = slowToOpen(page.tab);
	page.openOffline(user);
	return { page, opened };
}

/** What the README asks for: end the session at the server, then sign out of the copy. */
async function signOut(world, page) {
	world.session = null;
	await page.offline.signOut();
}

/* 1. A refusal of one credential ends the store of the next. */

/**
 * An application with tokens and an identity provider that takes its time.
 * `server` says which token is still good, and whose it is.
 */
function tokenPage(world, server) {
	const page = world.open({ offline: false });
	const { setTimeout, clearTimeout } = page.tab;
	const session = { token: 'ada-1', changed: () => undefined };
	const provider = Promise.withResolvers();
	provider.asked = 0;
	const client = createDistributedClient({
		url: 'http://service/graphql',
		onAuthError: () => undefined,
		session: {
			getAuth: () => ({ accessToken: session.token }),
			subscribe: (listener) => {
				session.changed = listener;
				return () => undefined;
			},
			renew: () => {
				provider.asked += 1;
				return provider.promise;
			}
		},
		fetch: bounded(async (_, { headers, body }) => {
			const user = server[new Headers(headers).get('authorization').slice('Bearer '.length)];
			if (user === undefined) return Response.json({ error: 'expired' }, { status: 401 });
			return Response.json(world.service.answer(user, /^\w+ (\w+)/.exec(JSON.parse(body).query)[1]));
		}),
		replica: {
			scheduler: { now: () => world.profile.clock.now(), setTimeout, clearTimeout },
			random: () => 0
		}
	});
	page.replica = client.replica;
	const signIn = async (token) => {
		session.token = token;
		session.changed();
		await arrive();
	};
	return { page, client, provider, signIn };
}

test("a refusal of ada's credential that is settled late does not cost bob his copy", async () => {
	const world = new World();
	const { page, provider, signIn } = tokenPage(world, { 'bob-1': 'bob' });
	page.openOffline('ada');
	page.render('all');
	await arrive();
	assert.equal(provider.asked, 1, "ada's token has expired, and is being renewed");

	// She does not wait for it: bob signs in on the page.
	await signIn('bob-1');
	page.openOffline('bob');
	await arrive();
	await world.advance(3_000);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.deepEqual([world.copy.user, world.stored.length], ['bob', 1]);

	// Now the provider says that her session is over.
	provider.reject(new Error('invalid_grant'));
	await arrive();
	await world.advance(SAVED);
	assert.equal(page.shown('all').status, 'ready', "bob's session is as good as before");
	assert.equal(page.state.status, 'on', `his store is ${page.state.reason}`);
	assert.deepEqual([world.copy?.user, world.stored.length], ['bob', 1]);
});

test('nor does it cost ada hers if she has a new credential meanwhile', async () => {
	const world = await visited();
	const { page, provider, signIn } = tokenPage(world, { 'ada-2': 'ada' });
	page.openOffline('ada');
	page.render('all');
	await arrive();
	// Another tab renewed the session first: the page is given the new token,
	// and the refresh token it is itself sending has been used up.
	await signIn('ada-2');
	await world.advance(SAVED);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	provider.reject(new Error('invalid_grant: the refresh token was used before'));
	await arrive();
	await world.advance(SAVED);
	assert.equal(page.state.status, 'on', `the store is ${page.state.reason}`);
	assert.deepEqual([world.copy?.user, world.stored.length], ['ada', 1]);
});

test('nor does one that a destroyed client does not try to renew', async () => {
	const world = await visited();
	const { page, client, provider } = tokenPage(world, {});
	page.openOffline('ada');
	await world.settle();
	client.destroy();
	// As a command that was under way: the replica does not hear of its failure.
	const { id: operationId, document } = artifact('all', page.schema);
	const request = { operation: 'query', operationId, document, variables: {} };
	await assert.rejects(client.transport.fetch(request), { status: 401 });
	await world.advance(SAVED);
	assert.equal(provider.asked, 0);
	assert.equal(page.state.status, 'on');
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
});

test('an expired token that is not renewed ends the store, whatever kept it from being so', async () => {
	const world = await visited();
	const { page, provider } = tokenPage(world, {});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	// The review asked for the copy to stay if the provider cannot be reached.
	// Nothing tells that from a refusal, and deleting is the safe side of it.
	provider.reject(new TypeError('fetch failed'));
	await arrive();
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'refused');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

/* 2. Whose word is the last is read off a clock. */

test('a clock that is corrected by a moment does not let an opening page undo a sign-out', async () => {
	const world = await visited();
	const first = world.open();
	await world.settle();
	const { page: late, opened } = opening(world, 'ada');
	late.render('all');
	await world.settle();
	// The device hears from its time server, and then ada signs out.
	world.profile.shifted -= 500;
	await world.advance(100);
	await signOut(world, first);
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	opened();
	await world.advance(ASKED + SAVED);
	assert.deepEqual([world.copy?.user, world.stored.length], [undefined, 0], 'ada signed out');
});

test('nor does one that is set back while the page that signs out is open', async () => {
	const world = await visited();
	const first = world.open();
	await world.settle();
	world.profile.shifted -= 60 * MINUTE;
	await world.advance(MINUTE);
	const { page: late, opened } = opening(world, 'ada');
	late.render('all');
	await world.advance(1_000);
	await signOut(world, first);
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	opened();
	await world.advance(ASKED + SAVED);
	assert.deepEqual([world.copy?.user, world.stored.length], [undefined, 0], 'ada signed out');
});

test("a page that named bob before does not take the copy from ada, who was named after him", async () => {
	const world = await visited();
	world.session = 'bob';
	const { page: late, opened } = opening(world, 'bob');
	late.render('all');
	// A request waits for the disk, but not for long.
	await world.advance(HELD);
	assert.match(json(late.shown('all').data), /bob\//);
	// bob's session ends, and ada signs in. Her copy is still there.
	world.session = 'ada';
	const next = world.open();
	next.render('all');
	await world.advance(SAVED);
	assert.deepEqual([next.state.status, world.copy.user, world.stored.length], ['on', 'ada', 1]);
	opened();
	await world.advance(SAVED);
	assert.equal(next.state.status, 'on', `the store of who was named last is ${next.state.reason}`);
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
});

test("what a tab of ada's hears of bob's session does not keep bob's page from opening", async () => {
	const world = await visited();
	const left = world.open();
	left.render('all');
	await world.advance(SAVED);
	world.session = 'bob';
	const { page: next, opened } = opening(world, 'bob');
	next.render('all');
	await world.advance(100);
	await left.refresh('all');
	await world.settle();
	assert.equal(left.state.reason, 'user-mismatch');
	opened();
	await world.advance(SAVED);
	assert.equal(next.replica.scope.user, 'bob');
	assert.equal(next.state.status, 'on', `bob, whom the server names too, is ${next.state.reason}`);
	// His answer came before the page had read the epoch, so it asks once more.
	assert.deepEqual([world.copy?.user, world.stored.length], ['bob', 0]);
	await world.advance(ASKED);
	assert.deepEqual([world.copy?.user, world.stored.length], ['bob', 1]);
});

/* 3. Who the server names. */

/** Servers of the version before, which name nobody, until the returned call. */
function unnamed(world) {
	const scope = world.service.scope.bind(world.service);
	world.service.scope = (user) => {
		const { user: _, ...rest } = scope(user);
		return rest;
	};
	return () => (world.service.scope = scope);
}

test('a page learns who the user is also if an older server answered first', async () => {
	const world = new World();
	const old = unnamed(world);
	const page = world.open({ offline: false });
	page.render('all');
	await world.settle();
	old();
	await page.refresh('all');
	await world.settle();
	assert.equal(page.replica.scope.user, 'ada', 'the server has said it');
	page.openOffline('ada');
	await world.advance(3_000);
	assert.equal(page.state.status, 'on', `the store is ${page.state.reason}`);
});

test("rows that a server without names sends for another user are not stored as ada's", async () => {
	const world = await visited();
	// A scope that is a tenant's or a role's, not a user's. No server has issued
	// one so far (`claim_keys` always holds the user id): the rule rests on it.
	const scope = world.service.scope.bind(world.service);
	world.service.scope = () => scope('ada');
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	unnamed(world);
	world.session = 'bob';
	// The client was told of the new credential, and emptied the replica.
	page.replica.invalidateAuthorization();
	await world.advance(SAVED);
	assert.match(json(page.shown('all').data), /bob\//);
	assert.doesNotMatch(json(world.stored), /bob\//, `in the copy of ${world.copy?.user}`);
});

test('a copy of the user the server names outlives a page that names somebody else', async () => {
	const world = await visited();
	// The network is slower than the disk, as it always is.
	const page = world.open({ user: 'bob' });
	await world.settle();
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.deepEqual([world.copy?.user, world.stored.length], ['ada', 1]);
});

/* 4. Crash, quota, and answers that come late. */

test('a disk that is full until the copy is deleted does not forget the sign-out', async () => {
	const world = await visited();
	const first = world.open();
	await world.settle();
	const { page: late, opened } = opening(world, 'ada');
	late.render('all');
	await world.advance(HELD);
	assert.equal(late.shown('all').status, 'ready');
	world.profile.fail.put = new DOMException('disk full', 'QuotaExceededError');
	// The review expected the rows to be gone and the sign-out to be forgotten.
	// Now both happen or neither, and the application is told.
	await assert.rejects(signOut(world, first), { name: 'QuotaExceededError' });
	assert.equal(first.state.error.name, 'QuotaExceededError');
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
	world.profile.fail.put = undefined;
	await signOut(world, first);
	opened();
	await world.advance(ASKED + SAVED);
	assert.deepEqual([world.copy?.user, world.stored.length], [undefined, 0], 'ada signed out');
	assert.equal(late.state.reason, 'refused', 'her session is over');
});

test('a page that slept while its answer was under way does not count it from when it woke', async () => {
	const world = new World();
	const page = world.open();
	const { answer } = world.service;
	const woke = Promise.withResolvers();
	let said;
	world.service.answer = async function (...query) {
		const result = answer.apply(world.service, query);
		said = world.profile.now();
		// Do not keep the world from settling meanwhile.
		world.profile.busy -= 1;
		await woke.promise;
		world.profile.busy += 1;
		return result;
	};
	page.render('all');
	await world.settle();
	world.profile.shifted += 40 * MINUTE;
	woke.resolve();
	await world.advance(SAVED);
	assert.equal(world.stored.length, 1);
	assert.ok(
		world.stored[0].confirmedAt - said < MINUTE,
		`counts from ${(world.stored[0].confirmedAt - said) / MINUTE} minutes after the server answered`
	);
});

/* 5. What is asked for once more. */

test('a page the server rendered is stored also if the network fails once', async () => {
	const world = new World();
	const server = world.open({ offline: false });
	server.render('all');
	await world.settle();
	const state = server.replica.dehydrate();
	const page = world.open();
	page.replica.hydrate(state, state.scope);
	page.render('all');
	await world.settle();
	world.online = false;
	await world.advance(3_000);
	world.online = true;
	page.tab.dispatch('online');
	await world.advance(10 * MINUTE);
	assert.equal(world.stored.length, 1, `after ${page.requests.length} request`);
	assert.equal(page.shown('all').status, 'ready');
});

/* 6. What the copy still reaches. */

test("a page that names ada while bob is signed in does not show him her rows", async () => {
	const world = await visited();
	world.session = 'bob';
	const page = world.open({ user: 'ada' });
	// The server can be reached, and answers a moment later than the disk.
	const { answer } = world.service;
	const answered = Promise.withResolvers();
	world.service.answer = async (...query) => {
		world.profile.busy -= 1;
		await answered.promise;
		world.profile.busy += 1;
		return answer.apply(world.service, query);
	};
	const shown = [];
	page.render('all').subscribe(({ data }) => shown.push(json(data)));
	await world.settle();
	answered.resolve();
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.match(shown.at(-1), /bob\//);
	assert.deepEqual(shown.filter((data) => /ada\//.test(data)), []);
});

test('whether a command has to wait for a row is not read off the copy', async () => {
	const plan = { required: false, dependencies: [], models: ['Todo'], relationships: [] };
	const awaits = [];
	for (const offline of [false, true]) {
		const world = await visited(['states']);
		const answer = world.service.answer.bind(world.service);
		world.service.answer = (user, query) => {
			// Only for want of a network is the copy shown.
			if (query === 'states') throw new GraphqlNetworkError('Failed to fetch');
			return answer(user, query);
		};
		const page = world.open({ offline });
		page.render('count');
		page.render('states');
		await world.advance(SAVED);
		assert.equal(page.shown('states').complete, offline);
		assert.equal(page.replica.scope.user, 'ada', 'commands are allowed');
		page.replica.createOptimisticLayer('command', (writer) =>
			writer.writeRecord({ id: 'Todo', identityFields: ['id'] }, '1', { fields: { title: 'mine' } })
		);
		// The base holds no todo: only a fetch can bring the row.
		awaits.push(page.replica[replicaCommandAwaitsFetch]('command', plan));
	}
	assert.deepEqual(awaits, [true, true], 'without and with offline use');
});

test('the page of a new server is one that the client of the version before takes', async () => {
	const world = new World();
	const server = world.open({ offline: false });
	server.render('all');
	await world.settle();
	// `parseAuthoritativeScope` of v5.19.0 refuses a scope with any other member,
	// and a client whose hydration is refused empties its replica.
	assert.deepEqual(Object.keys(server.replica.dehydrate().scope).sort(), [
		'authorizationGeneration',
		'cacheScope',
		'protocolVersion',
		'schemaHash'
	]);
});

/* What was tried and holds. */

test('a page that ends at any moment while the copy changes hands leaves one user on the disk', async () => {
	let moments = 0;
	for (let turns = 0; turns < 60; turns += 1) {
		const world = await visited(['all', 'open']);
		world.session = 'bob';
		const page = world.open();
		page.render('all');
		page.render('open');
		// Long enough for the answers; the save is under way when the time is up.
		if (turns % 2 === 1) await world.settle().then(() => page.tab.dispatch('visibilitychange'));
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		page.kill();
		await world.settle();
		const rows = json(world.stored);
		const { user } = world.copy;
		assert.doesNotMatch(rows, user === 'ada' ? /bob\// : /ada\//, `after ${turns} turns`);
		if (user === 'bob' && world.stored.length > 0) moments += 1;
		// Whoever comes next finds a copy that works, or none.
		const next = world.open();
		next.render('all');
		await world.advance(SAVED);
		assert.deepEqual([next.state.status, world.copy.user], ['on', 'bob'], `after ${turns} turns`);
		assert.doesNotMatch(world.profile.rawText(), /ada\//);
	}
	assert.ok(moments > 0, 'none of them was past the change');
});

test('a store that was replaced neither reads, writes nor asks any more', async () => {
	const world = await visited(['all', 'open']);
	const first = world.open();
	first.render('all');
	await world.advance(SAVED);
	// The same application in another tab, with one more table.
	const second = world.open({ offline: false });
	second.models = [...second.models, 'secrets'];
	second.openOffline('ada');
	second.render('all');
	await world.advance(SAVED);
	assert.equal(first.state.reason, 'replaced');
	const { gets, puts } = world.traffic;
	const [read, written, asked] = [gets.length, puts.length, first.requests.length];
	first.tab.dispatch('visibilitychange');
	first.tab.dispatch('online');
	first.render('states', { live: false });
	world.service.write('ada', 'todos', '1');
	await first.refresh('all');
	await world.advance(10 * MINUTE);
	first.offline.destroy();
	await world.advance(MINUTE);
	assert.deepEqual([gets.length, puts.length], [read, written]);
	assert.equal(first.requests.length, asked + 2, 'the new query, and what the test refreshed');
	assert.equal(first.shown('all').stale, false);
	assert.equal(second.state.status, 'on');
	assert.equal(first.tab.timerCount(), 0);
});

test('every tab asks once per query when the network is back, however often it hears so', async () => {
	const queries = ['all', 'states', 'open', 'notes', 'count'];
	const world = await visited(queries);
	world.online = false;
	const pages = [world.open(), world.open(), world.open()];
	for (const page of pages) for (const query of queries) page.render(query);
	const asked = () => pages.reduce((sum, page) => sum + page.requests.length, 0);
	await world.advance(5 * MINUTE);
	const before = asked();
	await world.advance(5 * MINUTE);
	assert.ok(asked() - before <= 6 * queries.length * pages.length, 'at most once a minute');
	const offline = asked();
	world.online = true;
	for (let times = 0; times < 5; times += 1) for (const page of pages) page.tab.dispatch('online');
	await world.settle();
	for (const page of pages) page.tab.dispatch('online');
	await world.advance(10 * MINUTE);
	assert.equal(asked() - offline, queries.length * pages.length);
	// Nor does one that signs out, or is closed by the application.
	for (const page of pages) {
		page.refresh('all');
		await page.offline.signOut();
		assert.equal(page.tab.timerCount(), 0);
	}
});

test('commands that were bound before the store was opened are refused until a server answers', async () => {
	const world = new World();
	world.service.schema = COMMAND_SCHEMA_HASH;
	await visited(['all'], world);
	world.online = false;
	const page = world.open({ offline: false });
	const { run, requests } = commandRuntime(
		page.replica,
		commandArtifact({ model: { id: 'Todo', identityFields: ['id'] } })
	);
	page.openOffline('ada');
	page.render('all');
	await world.settle();
	assert.deepEqual([page.shown('all').complete, page.state.unconfirmed], [true, true]);
	const refused = () =>
		assert.rejects(run({ id: '1', title: 'PREDICTED' }), {
			code: 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE'
		});
	await refused();
	page.replica.invalidateAuthorization();
	await refused();
	await page.offline.signOut();
	await refused();
	assert.deepEqual(requests, []);
	assert.doesNotMatch(json(page.shown('all').data), /PREDICTED/);
});
