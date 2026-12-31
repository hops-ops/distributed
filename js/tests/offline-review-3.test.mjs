/**
 * What the third review of the offline copy (PR #623) tried. A test without
 * `skip` holds; one with it fails for the reason in its message.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createDistributedClient } from '../dist/client.js';
import { SAVED, World } from './fixtures/offline-world.mjs';

const json = JSON.stringify;
const MINUTE = 60_000;

/** Let answers that do not wait for a timer of the page arrive. */
async function arrive() {
	for (let turn = 0; turn < 20; turn += 1) await new Promise((resolve) => setImmediate(resolve));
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
		fetch: async (_, { headers, body }) => {
			const user = server[new Headers(headers).get('authorization').slice('Bearer '.length)];
			if (user === undefined) return Response.json({ error: 'expired' }, { status: 401 });
			return Response.json(world.service.answer(user, /^\w+ (\w+)/.exec(JSON.parse(body).query)[1]));
		},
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

test('an expired token leaves the copy alone while the identity provider cannot be reached', async () => {
	const world = await visited();
	const { page, provider } = tokenPage(world, {});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	provider.reject(new TypeError('fetch failed'));
	await arrive();
	await world.advance(SAVED);
	assert.equal(page.state.status, 'on', `the store is ${page.state.reason}`);
	assert.deepEqual([world.copy?.user, world.stored.length], ['ada', 1]);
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
	await first.offline.signOut();
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	opened();
	await world.advance(SAVED);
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
	await first.offline.signOut();
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	opened();
	await world.advance(SAVED);
	assert.deepEqual([world.copy?.user, world.stored.length], [undefined, 0], 'ada signed out');
});

test("a page that named bob before does not take the copy from ada, who was named after him", async () => {
	const world = await visited();
	world.session = 'bob';
	const { page: late, opened } = opening(world, 'bob');
	late.render('all');
	await world.settle();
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
	await world.settle();
	world.profile.fail.put = new DOMException('disk full', 'QuotaExceededError');
	await first.offline.signOut();
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	// Deleting it made room again.
	world.profile.fail.put = undefined;
	opened();
	await world.advance(SAVED);
	assert.deepEqual([world.copy?.user, world.stored.length], [undefined, 0], 'ada signed out');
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
