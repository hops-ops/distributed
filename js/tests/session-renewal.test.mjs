import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedSvelteKit } from '../dist/sveltekit/index.js';
import { FakeScheduler, flush } from './fixtures/game-harness.mjs';
import { createWaiter, startGraphqlServer } from './fixtures/graphql-ws-server.mjs';
import { Todos, wireFrame } from './fixtures/replica-todos.mjs';

/** A session source whose credential the test (or its `renew`) replaces. */
function session(token, renew) {
	const listeners = new Set();
	const source = {
		token,
		renewals: 0,
		set(next) {
			source.token = next;
			for (const listener of [...listeners]) listener();
		},
		session: {
			getAuth: () => ({ accessToken: source.token }),
			subscribe(listener) {
				listeners.add(listener);
				return () => listeners.delete(listener);
			},
			renew: async () => {
				source.renewals += 1;
				await renew?.(source);
			}
		}
	};
	return source;
}

const bearer = (socket) => socket.received[0]?.payload?.accessToken;

test('a socket refused for an expired credential reconnects with the renewed one, without the user', { timeout: 60_000 }, async (t) => {
	const { wake, until } = createWaiter();
	const scheduler = new FakeScheduler();
	const server = await startGraphqlServer({
		http: () => wireFrame({ position: '1', rows: [{ id: 'todo-1', title: 'one' }] }),
		notify: wake
	});
	t.after(() => server.stop());
	const source = session('expired', async (s) => s.set('fresh'));
	const client = createDistributedSvelteKit({
		boundaries: [],
		session: source.session,
		url: `http://127.0.0.1:${server.port}/graphql`,
		replica: { scheduler, random: () => 0 }
	});
	t.after(() => client.destroy());
	const watch = client.replica.watch(Todos, {}, { live: true });
	watch.subscribe(() => wake());
	t.after(() => watch.destroy());

	await until(() => bearer(server.sockets[0] ?? { received: [] }) === 'expired');
	server.sockets[0].close(4401, 'unauthorized');
	await until(() => source.renewals === 1 && server.sockets[0].closed);

	// Renewed once; after the redial delay a new socket carries the new credential.
	await scheduler.advance(1_000);
	await until(() => server.sockets.some((socket) => bearer(socket) === 'fresh'));
	assert.equal(source.renewals, 1);
	const renewed = server.sockets.find((socket) => bearer(socket) === 'fresh');
	renewed.send({ type: 'connection_ack' });
	await until(() => renewed.subscriptions.length === 1);
	renewed.send({
		type: 'next',
		id: renewed.subscriptions[0].id,
		payload: wireFrame({
			operation: 'live:todos',
			position: '2',
			rows: [{ id: 'todo-1', title: 'two' }],
			live: { mode: 'resumable', reset: true }
		})
	});
	await until(() => watch.get().data.todos?.[0]?.title === 'two');
	assert.equal(watch.get().live, 'active');
	assert.deepEqual(watch.get().errors, [], 'the refusal never reached the watch');
	assert.equal(
		server.sockets.filter((socket) => bearer(socket) === 'expired').length,
		1,
		'the refused credential is not tried again'
	);
});

test('a session that cannot be renewed ends the live query once, without reconnecting', { timeout: 60_000 }, async (t) => {
	const outcomes = [
		// Renewal left the refused credential in place.
		[async () => undefined, 0],
		// Renewal failed; the session source hears why.
		[async () => { throw new Error('session ended'); }, 1]
	];
	for (const [renew, reported] of outcomes) {
		const { wake, until } = createWaiter();
		const scheduler = new FakeScheduler();
		const server = await startGraphqlServer({ http: () => wireFrame(), notify: wake });
		t.after(() => server.stop());
		const source = session('revoked', renew);
		const errors = [];
		const client = createDistributedSvelteKit({
			boundaries: [],
			session: source.session,
			url: `http://127.0.0.1:${server.port}/graphql`,
			replica: { scheduler, random: () => 0 },
			onAuthError: (error) => errors.push(error)
		});
		const watch = client.replica.watch(Todos, {}, { live: true });
		watch.subscribe(() => wake());

		await until(() => server.sockets[0]?.received.length > 0);
		server.sockets[0].close(4401, 'unauthorized');
		await until(() => watch.get().live === 'error');
		assert.equal(source.renewals, 1);
		assert.match(watch.get().errors[0].message, /4401: unauthorized/);
		assert.equal(watch.get().errors[0].extensions.code, 'UNAUTHENTICATED');
		await scheduler.advance(120_000);
		await flush();
		assert.equal(server.sockets.length, 1, 'no reconnect with a credential the server refused');
		assert.equal(errors.length, reported);
		watch.destroy();
		client.destroy();
	}
});

test('requests refused together share one renewal and are each sent again once', async () => {
	let release;
	const source = session('expired', (s) =>
		new Promise((resolve) => {
			release = () => {
				s.set('fresh');
				resolve();
			};
		})
	);
	const sent = [];
	const client = createDistributedSvelteKit({
		boundaries: [],
		session: source.session,
		fetch: async (_url, init) => {
			sent.push(init.headers.authorization);
			const refused = init.headers.authorization === 'Bearer expired';
			return {
				status: refused ? 401 : 200,
				statusText: '',
				text: async () =>
					JSON.stringify(refused ? { errors: [{ message: 'unauthorized' }] } : { data: { ok: true } })
			};
		}
	});
	const results = Promise.all([
		client.transport.query('query A { ok }', {}),
		client.transport.query('query B { ok }', {}),
		client.transport.query('query C { ok }', {})
	]);
	await flush();
	assert.equal(source.renewals, 1, 'one renewal while it runs');
	release();
	for (const result of await results) assert.deepEqual(result.data, { ok: true });
	assert.equal(source.renewals, 1);
	assert.deepEqual(sent.sort(), [
		'Bearer expired',
		'Bearer expired',
		'Bearer expired',
		'Bearer fresh',
		'Bearer fresh',
		'Bearer fresh'
	]);
	client.destroy();
});

test('a refused or failed HTTP read reaches the watch as what it is, not as a protocol error', async () => {
	const cases = [
		[401, 'Unauthorized', '', 'UNAUTHENTICATED'],
		[403, 'Forbidden', '', 'FORBIDDEN'],
		[503, 'Service Unavailable', '<html>down</html>', 'UNAVAILABLE']
	];
	for (const [status, statusText, body, code] of cases) {
		const source = session('expired');
		delete source.session.renew;
		const client = createDistributedSvelteKit({
			boundaries: [],
			session: source.session,
			fetch: async () => ({ status, statusText, text: async () => body })
		});
		const watch = client.replica.watch(Todos, {}, { live: false });
		await watch.refresh();
		const [error] = watch.get().errors;
		assert.equal(error.extensions.code, code, `HTTP ${status}`);
		assert.equal(error.extensions.status, status);
		assert.doesNotMatch(error.message, /protocol envelope/);
		watch.destroy();
		client.destroy();
	}
});
