/**
 * Who is signed in changes while a page stays open. The service here takes the
 * user from the cookie the browser sends with each request and with the upgrade
 * of a socket: the client sees no credential, and an open socket stays the
 * session of whoever was signed in when it was opened.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedClient } from '../dist/client.js';
import {
	createDistributedLeaderboardStore,
	createDistributedSvelteKit,
	createPageDataSessionSource
} from '../dist/sveltekit/index.js';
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

const BOARD = Object.freeze({
	leaderboard: 'xp',
	operation: 'top',
	document: 'query Board { board { member } }',
	liveDocument: 'subscription Board_Live { board { member } }'
});
const boardOf = (user) => ({ board: [{ member: user }] });

/** A page of a client with a session cookie; `page.user` is who the cookie names. */
function cookiePage({ create = createDistributedClient, session = { getAuth: () => ({}) } } = {}) {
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
			const { type, id, payload } = JSON.parse(text);
			if (type === 'connection_init') this.reply({ type: 'connection_ack' });
			if (type !== 'subscribe') return;
			this.last = id;
			if (payload.query === BOARD.liveDocument) {
				this.reply({ type: 'next', id, payload: { data: boardOf(this.user) } });
			} else {
				this.push(id);
			}
		}
		/** One frame, as the server computes it for the user of this socket. */
		push(id) {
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
	page.client = create({
		url: 'http://service/graphql',
		session,
		boundaries: [],
		webSocket: CookieSocket,
		fetch: async (_, { body }) => {
			const { query } = JSON.parse(body);
			page.requests.push(query);
			// A page that never comes to rest is stopped here.
			if (page.requests.length > 100) return new Promise(() => undefined);
			const { user } = page;
			await page.held;
			return Response.json(query === BOARD.document ? { data: boardOf(user) } : answerFor(user));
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

test('what was asked for the user before is not shown when it is answered late', async () => {
	const page = cookiePage();
	let answer;
	page.held = new Promise((resolve) => (answer = resolve));
	const { shown } = look(page);
	const board = page.client.transport.query(BOARD.document, {});
	await arrive();
	assert.equal(page.requests.length, 2, 'both wait for their answers');

	page.user = 'bob';
	page.client.invalidateAuthorization();
	const before = shown.length;
	answer();
	await assert.rejects(board, { name: 'AbortError' });
	const [adas] = page.sockets;
	adas.push(adas.last);
	await arrive();
	assert.deepEqual(shown.slice(before).filter((title) => title.includes('ada/')), []);
	assert.equal(shown.at(-1), 'bob/todo');
	assert.equal((await page.client.transport.query(BOARD.document, {})).data.board[0].member, 'bob');
});

test('an answer for another user ends the session of the socket too', async () => {
	const page = cookiePage();
	const { shown, watch } = look(page);
	await arrive();
	page.user = 'bob';
	// Nobody tells the client. It asks again, for whatever reason.
	await watch.refresh();
	await arrive();
	assert.deepEqual(page.sockets.map(({ user, closed }) => [user, closed]), [['ada', true], ['bob', false]]);
	assert.equal(shown.at(-1), 'bob/todo');
	assert.equal(page.client.replica.scope.cacheScope, 'cache:bob');
});

test('page data that names another user needs no call', async () => {
	const pageData = createPageDataSessionSource({ session: { user: { id: 'ada' } } });
	const page = cookiePage({ create: createDistributedSvelteKit, session: pageData.session });
	const { shown } = look(page);
	await arrive();
	assert.equal(shown.at(-1), 'ada/todo');
	page.user = 'bob';
	pageData.set({ session: { user: { id: 'bob' } } });
	const before = shown.length;
	await arrive();
	assert.deepEqual(shown.slice(before).filter((title) => title.includes('ada/')), []);
	assert.equal(shown.at(-1), 'bob/todo');
	assert.deepEqual(page.sockets.map(({ user, closed }) => [user, closed]), [['ada', true], ['bob', false]]);
});

test('a query store that nobody watches does not keep the rows of the user before', async () => {
	const page = cookiePage({ create: createDistributedSvelteKit });
	const store = page.client.operation(Todos).use({}, { live: false });
	store.subscribe(() => undefined)();
	const unsubscribe = store.subscribe(() => undefined);
	await arrive();
	assert.equal(store.data.todos[0].title, 'ada/todo');
	unsubscribe();
	page.client.invalidateAuthorization();
	assert.equal(store.data.todos, undefined);
});

for (const mounted of [true, false]) {
	test(`the next user is not shown the leaderboard of the user before (mounted: ${mounted})`, async () => {
		const page = cookiePage();
		const store = createDistributedLeaderboardStore(page.client.transport, BOARD, {}, {
			browser: true,
			initial: boardOf('ada'),
			scheduler: page.scheduler,
			random: () => 0
		});
		const shown = [];
		const show = ({ data }) => shown.push(data?.board[0].member);
		const unsubscribe = store.subscribe(show);
		await arrive();
		assert.ok(shown.every((member) => member === 'ada'));
		if (!mounted) unsubscribe();
		shown.length = 0;

		page.user = 'bob';
		page.client.invalidateAuthorization();
		if (!mounted) store.subscribe(show);
		await arrive();
		assert.ok(!shown.includes('ada'), `shown: ${shown}`);
		assert.equal(shown.at(-1), 'bob');
	});
}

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
