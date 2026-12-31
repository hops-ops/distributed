/**
 * Who is signed in changes while a page stays open. The service here takes the
 * user from the cookie the browser sends with each request and with the upgrade
 * of a socket: the client sees no credential, and an open socket stays the
 * session of whoever was signed in when it was opened.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedClient } from '../dist/client.js';
import { FakeScheduler } from './fixtures/game-harness.mjs';
import { Todos, wireFrame } from './fixtures/replica-todos.mjs';

/** Let everything arrive that does not wait for a timer of the page. */
async function arrive() {
	for (let turn = 0; turn < 20; turn += 1) await new Promise((resolve) => setImmediate(resolve));
}

const answerFor = (user, options = {}) =>
	wireFrame({
		rows: [{ id: `${user}-1`, title: `${user}/todo` }],
		cacheScope: `cache:${user}`,
		...options
	});

/** A page of a client with a session cookie; `page.user` is who the cookie names. */
function cookiePage() {
	const scheduler = new FakeScheduler();
	const page = { user: 'ada', scheduler, sockets: [], requests: [] };
	class CookieSocket {
		user = page.user;
		closed = false;
		constructor() {
			page.sockets.push(this);
			setImmediate(() => this.onopen?.({}));
		}
		reply(message) {
			setImmediate(() => this.onmessage?.({ data: JSON.stringify(message) }));
		}
		send(text) {
			const { type, id } = JSON.parse(text);
			if (type === 'connection_init') this.reply({ type: 'connection_ack' });
			if (type === 'subscribe') this.push(id);
		}
		/** One frame, as the server computes it for the user of this socket. */
		push(id) {
			this.last = id;
			this.reply({
				type: 'next',
				id,
				payload: answerFor(this.user, {
					operation: 'live:todos',
					live: { mode: 'snapshot', reset: true },
					indexesComparable: false
				})
			});
		}
		close() {
			this.closed = true;
		}
	}
	page.client = createDistributedClient({
		url: 'http://service/graphql',
		session: { getAuth: () => ({}) },
		webSocket: CookieSocket,
		fetch: async (_, { body }) => {
			page.requests.push(JSON.parse(body).query);
			// A page that never comes to rest is stopped here.
			if (page.requests.length > 100) return new Promise(() => undefined);
			return Response.json(answerFor(page.user));
		},
		replica: { scheduler, random: () => 0 }
	});
	return page;
}

/** The titles a new live list shows, one entry for each time it changed. */
function look(page) {
	const shown = [];
	const watch = page.client.replica.watch(Todos, {}, { live: true });
	watch.subscribe(({ data }) => shown.push((data.todos ?? []).map(({ title }) => title).join()));
	return { shown, watch };
}

/** ada looks at a live list and signs out; bob signs in and looks at it. */
async function nextUserOfOnePage({ mounted }) {
	const page = cookiePage();
	const ada = look(page);
	await arrive();
	assert.equal(ada.shown.at(-1), 'ada/todo');
	assert.deepEqual(page.sockets.map(({ user }) => user), ['ada']);
	if (!mounted) {
		ada.watch.destroy();
		await page.scheduler.advance(2_000);
	}
	page.user = 'bob';
	page.client.invalidateAuthorization();
	const { shown } = look(page);
	await arrive();
	await page.scheduler.advance(2_000);
	await arrive();
	assert.ok(shown.includes('bob/todo'), 'bob sees rows of his own');
	return { page, shown };
}

test('the live query of the next user of a page is not answered for the user before', async () => {
	const { page, shown } = await nextUserOfOnePage({ mounted: true });
	assert.deepEqual(shown.filter((title) => title.includes('ada/')), [], "bob's screen shows ada's rows");
	assert.equal(shown.at(-1), 'bob/todo');
	assert.equal(page.client.replica.scope.cacheScope, 'cache:bob');
	assert.deepEqual(page.sockets.map(({ user, closed }) => [user, closed]), [['ada', true], ['bob', false]]);
});

test('a socket that closed in between is opened again for the next user', async () => {
	const { page, shown } = await nextUserOfOnePage({ mounted: false });
	assert.deepEqual(page.sockets.map(({ user }) => user), ['ada', 'bob']);
	assert.deepEqual(shown.filter((title) => title.includes('ada/')), []);
});

/** `getAuth` rejects, but only so often: a page that asks without end is stopped. */
function refusing(limit) {
	const provider = async () => {
		provider.asked += 1;
		if (provider.asked > limit) return new Promise(() => undefined);
		throw new Error('invalid_grant: the session was revoked');
	};
	provider.asked = 0;
	return provider;
}

/** A page at a server that refuses its token; `provider` answers once it is renewed. */
function revokedPage(provider) {
	const scheduler = new FakeScheduler();
	const told = [];
	let renewing = false;
	const client = createDistributedClient({
		url: 'http://service/graphql',
		onAuthError: ({ message }) => told.push(message),
		session: {
			getAuth: async () => (renewing ? provider() : { accessToken: 'ada-1' }),
			renew: async () => {
				renewing = true;
			}
		},
		fetch: async () => Response.json({ error: 'revoked' }, { status: 401 }),
		replica: { scheduler, random: () => 0 }
	});
	return { client, scheduler, told };
}

test('a session source that rejects is not asked again at once, without end', async () => {
	const provider = refusing(100);
	const { client } = revokedPage(provider);
	client.replica.watch(Todos, {}, { live: false }).subscribe(() => undefined);
	await arrive();
	assert.ok(provider.asked < 10, `asked ${provider.asked} times while no time passed`);
});
