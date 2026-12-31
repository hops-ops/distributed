/**
 * What the second review of the offline copy (PR #623) found. Two defects are
 * older than the copy and still there: without its `skip` such a test fails for
 * the reason in its message.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createDistributedClient } from '../dist/client.js';
import { GraphqlHttpError } from '../dist/index.js';
import { replicaCommandReadRecord } from '../dist/replica/command-runtime/symbols.js';
import { HELD, SAVED, World } from './fixtures/offline-world.mjs';

const json = JSON.stringify;
const TODO = { id: 'Todo', identityFields: ['id'] };

/** Let answers and frames that do not wait for a timer of the page arrive. */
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

/** A page of a real client, which reaches the service with `options`. */
function clientPage(world, options) {
	const page = world.open({ offline: false });
	const { setTimeout, clearTimeout } = page.tab;
	const client = createDistributedClient({
		url: 'http://service/graphql',
		onAuthError: () => undefined,
		...options,
		replica: {
			scheduler: { now: () => world.profile.clock.now(), setTimeout, clearTimeout },
			random: () => 0
		}
	});
	page.replica = client.replica;
	return { page, client };
}

/* 1. A live query of the next user runs in the session of the user before. */

/**
 * An application with a session cookie. The browser sends the cookie with each
 * request and with the upgrade of a socket, so a socket stays the session of
 * whoever was signed in when it was opened. `oldSocket`: at a server of the
 * version before, which does not name the user.
 */
function cookiePage(world, { oldSocket = false } = {}) {
	const sockets = [];
	const requests = [];
	const named = (document) => /^\w+ (\w+)/.exec(document)[1];
	class CookieSocket {
		user = world.session;
		constructor() {
			sockets.push(this);
			setImmediate(() => this.onopen?.({}));
		}
		send(text) {
			const { type, id, payload: request } = JSON.parse(text);
			const reply = (message) =>
				setImmediate(() => this.onmessage?.({ data: json(message) }));
			if (type === 'connection_init') reply({ type: 'connection_ack' });
			if (type !== 'subscribe') return;
			const payload = world.service.answer(this.user, named(request.query));
			const { distributed } = payload.extensions;
			distributed.operation = `live:${named(request.query)}`;
			distributed.live = { mode: 'snapshot', reset: true, cursors: [] };
			Object.assign(distributed.snapshot, { indexesComparable: false, indexes: [] });
			if (oldSocket) delete distributed.user;
			reply({ type: 'next', id, payload });
		}
		close() {}
	}
	const { page, client } = clientPage(world, {
		session: { getAuth: () => ({}) },
		fetch: async (_, { body }) => {
			const query = named(JSON.parse(body).query);
			requests.push(query);
			// A page that never comes to rest is stopped here.
			if (requests.length > 200) return new Promise(() => undefined);
			return Response.json(world.service.answer(world.session, query));
		},
		webSocket: CookieSocket
	});
	return { page, client, sockets, requests };
}

/**
 * ada looks at a live list and signs out; bob signs in, as the README says to
 * do it. The list stays on the page, or is gone long enough to close the socket.
 */
async function nextUserOfOnePage({ mounted }) {
	const world = new World();
	const { page, client, sockets } = cookiePage(world);
	page.openOffline('ada');
	page.render('all', { live: true });
	await arrive();
	await world.advance(SAVED);
	assert.match(json(page.shown('all').data), /ada\//);

	await page.offline.signOut();
	if (!mounted) {
		page.leave('all');
		await world.advance(2_000);
	}
	world.session = 'bob';
	client.invalidateAuthorization();
	page.openOffline('bob');
	const shown = [];
	page.render('all', { live: true }).subscribe(({ data }) => shown.push(json(data)));
	await arrive();
	await world.advance(SAVED);
	await arrive();
	assert.ok(shown.some((data) => /bob\//.test(data)), 'bob sees rows of his own');
	return { world, page, sockets, shown };
}

test(
	'the live query of the next user of a page is not answered for the user before',
	{ skip: "review finding 1: the open socket of the session before carries the next user's subscriptions" },
	async () => {
		const { page, shown } = await nextUserOfOnePage({ mounted: true });
		assert.deepEqual(shown.filter((data) => /ada\//.test(data)), [], "bob's screen shows ada's rows");
		assert.equal(page.replica.scope.user, 'bob');
	}
);

test('a socket that closed in between is opened again for the next user', async () => {
	const { world, page, shown, sockets } = await nextUserOfOnePage({ mounted: false });
	assert.deepEqual(sockets.map(({ user }) => user), ['ada', 'bob']);
	assert.deepEqual(shown.filter((data) => /ada\//.test(data)), []);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.doesNotMatch(world.profile.rawText(), /ada\//);
});

test("rows of the user before that reach the next user's page are not stored", async () => {
	const { world, page, shown } = await nextUserOfOnePage({ mounted: true });
	// They do as long as the defect of the test above is there.
	const reached = shown.some((data) => /ada\//.test(data));
	assert.equal(page.state.reason, reached ? 'user-mismatch' : undefined);
	assert.doesNotMatch(world.profile.rawText(), /ada\//);
});

/* 2. Servers of two versions behind one address. */

test('a page whose live socket is still at a server that does not name the user comes to rest', async () => {
	const world = new World();
	// The socket was opened before the deployment; requests reach the new server.
	const { page, sockets, requests } = cookiePage(world, { oldSocket: true });
	page.render('all', { live: true });
	page.render('open');
	for (let turn = 0; turn < 20; turn += 1) await arrive();
	assert.equal(sockets.length, 1);
	assert.ok(requests.length < 10, `${requests.length} requests while no time passed`);
	assert.equal(page.shown('all').complete && page.shown('open').complete, true);
});

/* 3. A session that is over keeps its copy, or never stops asking. */

/** A server that refuses ada's token, and an identity provider that says no. */
function revoked(provider) {
	let renewing = false;
	return {
		session: {
			getAuth: async () => (renewing ? provider() : { accessToken: 'ada-1' }),
			renew: async () => {
				renewing = true;
			}
		},
		fetch: async () => Response.json({ error: 'revoked' }, { status: 401 })
	};
}

const revokedPage = (world, provider) => clientPage(world, revoked(provider));

/** `getAuth` rejects, but only so often: the replica asks again without end (see below). */
function refusing(limit) {
	const provider = async () => {
		provider.asked += 1;
		if (provider.asked > limit) return new Promise(() => undefined);
		throw new Error('invalid_grant: the session was revoked');
	};
	provider.asked = 0;
	return provider;
}

test('a refused credential that cannot be renewed because `getAuth` rejects deletes the copy', async () => {
	const world = await visited();
	const { page } = revokedPage(world, refusing(3));
	page.openOffline('ada');
	page.render('all');
	await arrive();
	await world.advance(SAVED);
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	assert.equal(page.state.reason, 'refused');
});

/** Send a command, whatever becomes of it. */
const send = (client) =>
	client.transport
		.dispatch({ operation: 'mutation', document: 'mutation M { m }', variables: {}, contractId: 'c' })
		.catch(() => undefined);

/** A server that opens sockets, but refuses the credential of each. */
class RefusingSocket {
	constructor() {
		setImmediate(() => this.onopen?.({}));
	}
	send() {
		setImmediate(() => this.onclose?.({ code: 4401, reason: 'unauthenticated', wasClean: true }));
	}
	close() {}
}

for (const [name, use] of [
	['a live query', (page) => page.render('all', { live: true })],
	['a command', (_, client) => send(client)]
]) {
	test(`so does that of ${name}, on a page that asks for nothing else`, async () => {
		const world = await visited();
		const { page, client } = clientPage(world, {
			...revoked(refusing(3)),
			webSocket: RefusingSocket
		});
		page.openOffline('ada');
		await world.settle();
		assert.equal(world.stored.length, 1);
		use(page, client);
		await arrive();
		await world.advance(SAVED);
		assert.equal(page.state.reason, 'refused');
		assert.deepEqual([world.copy, world.stored], [undefined, []]);
	});
}

test('a command that the user may not run says nothing about the copy', async () => {
	const world = await visited();
	const statuses = [];
	const { page, client } = clientPage(world, {
		session: { getAuth: () => ({ accessToken: 'ada-1' }) },
		fetch: async () => {
			statuses.push(403);
			return Response.json({ errors: [{ message: 'no' }] }, { status: 403 });
		}
	});
	page.openOffline('ada');
	await world.settle();
	await send(client);
	await world.advance(SAVED);
	assert.deepEqual(statuses, [403]);
	assert.equal(page.state.status, 'on');
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
});

test('an identity provider that cannot be reached says nothing about the copy', async () => {
	const world = await visited();
	const provider = refusing(3);
	const { page } = clientPage(world, {
		session: { getAuth: provider },
		fetch: async () => {
			throw new TypeError('fetch failed');
		}
	});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	await world.advance(SAVED);
	assert.equal(provider.asked > 0, true);
	assert.equal(page.state.status, 'on');
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
	// But nobody knows whose session it is, so it is not shown either.
	assert.equal(page.shown('all').complete, false);
});

test('a refused credential that is not renewed deletes the copy', async () => {
	const world = await visited();
	const { page } = revokedPage(world, async () => ({}));
	page.openOffline('ada');
	page.render('all');
	await arrive();
	await world.advance(SAVED);
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	assert.equal(page.state.reason, 'refused');
});

test(
	'a session source that rejects is not asked again at once, without end',
	{ skip: 'review finding 5 (older than the PR): the rejection purges, the purge asks, and so on' },
	async () => {
		const world = new World();
		const provider = refusing(100);
		const { page } = revokedPage(world, provider);
		page.render('all');
		await arrive();
		assert.ok(provider.asked < 10, `asked ${provider.asked} times while no time passed`);
	}
);

/* 4. A command computes from the copy. */

/** The server answered `all`; `done` of its rows is known from the copy of `states` alone. */
async function columnOfTheCopy() {
	const world = await visited(['states']);
	world.service.write('ada', 'todos', '1', { done: 'yes' });
	const answer = world.service.answer.bind(world.service);
	world.service.answer = (user, query) => {
		if (query === 'states') throw new TypeError('Failed to fetch');
		return answer(user, query);
	};
	const page = world.open();
	page.render('all');
	page.render('states');
	await world.advance(SAVED);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false }, 'commands are allowed');
	assert.equal(page.shown('states').data.todos[0].done, 'no');
	assert.equal(page.shown('states').stale, true);
	return { world, page };
}

test('a command does not compute its prediction from a value of the copy', async () => {
	const { page } = await columnOfTheCopy();
	// What `reduce_known_record` reduces: a record that lacks a field is not predicted.
	const record = page.replica[replicaCommandReadRecord](TODO, '1');
	assert.equal(record?.done, undefined, 'the server says "yes"');
});

/* 5. The copy that a mismatch leaves behind. */

test('a mismatch leaves the copy of the user the server names, to them alone', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	// The application misnames ada, or bob signs in and it forgets
	// `invalidateAuthorization`. The rows are ada's, as the server says, and the
	// next page that is theirs may need them.
	page.openOffline('bob');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.equal(world.copy.user, 'ada');
	world.online = false;
	const bob = world.open({ user: 'bob' });
	bob.render('all');
	await world.settle();
	assert.equal(bob.shown('all').complete, false);
	assert.doesNotMatch(json(bob.shown('all').data), /ada\//);
	// No server has said that it is his now.
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
});

/* 6. Signing out while another page opens. */

test('a page that was still opening the database when ada signed out does not bring the copy back', async () => {
	const world = await visited();
	const first = world.open();
	await world.settle();
	const second = world.open({ offline: false });
	const opened = Promise.withResolvers();
	const { indexedDB } = second.tab;
	second.tab.indexedDB = {
		// Chromium does it by itself when pages race: `browser/offline-race.mjs`.
		open(...args) {
			const request = indexedDB.open(...args);
			return new Proxy(request, {
				get: (target, name) => target[name],
				set(target, name, handler) {
					target[name] =
						name === 'onsuccess'
							? (event) => void opened.promise.then(() => handler(event))
							: handler;
					return true;
				}
			});
		}
	};
	second.openOffline('ada');
	second.render('all');
	await world.advance(HELD);
	assert.match(json(second.shown('all').data), /ada\//, 'it had its answer before');
	await first.offline.signOut();
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	opened.resolve();
	await world.advance(SAVED);
	assert.deepEqual([world.copy, world.stored], [undefined, []], 'ada signed out');
});
