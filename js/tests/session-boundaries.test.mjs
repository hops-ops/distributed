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

/** The list of {@link Todos}, as another query. */
const Other = {
	...Todos,
	id: 'query:other',
	document: 'query Other { todos { id title } }',
	protocol: { ...Todos.protocol, operation: 'query:other' }
};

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

/** A page whose session source answers with `getAuth`; `told` is what the application hears. */
function refusedPage(getAuth, { onAuthError, random = () => 0, ...session } = {}, status = 200) {
	const scheduler = new FakeScheduler();
	const told = [];
	const client = createDistributedClient({
		url: 'http://service/graphql',
		onAuthError: (error) => {
			told.push(error.message);
			onAuthError?.(client);
		},
		session: { getAuth, ...session },
		fetch: async () =>
			status === 200 ? Response.json(answerFor('ada')) : Response.json({ error: 'revoked' }, { status }),
		replica: { scheduler, random }
	});
	const watch = client.replica.watch(Todos, {}, { live: false });
	watch.subscribe(() => undefined);
	return { client, scheduler, told, watch };
}

/** A page at a server that refuses its token; `provider` answers once it is renewed. */
function revokedPage(provider) {
	let renewing = false;
	return refusedPage(
		async () => (renewing ? provider() : { accessToken: 'ada-1' }),
		{ renew: async () => void (renewing = true) },
		401
	);
}

test('a session source that rejects is not asked again at once, without end', async () => {
	const provider = refusing(100);
	revokedPage(provider);
	await arrive();
	assert.ok(provider.asked < 10, `asked ${provider.asked} times while no time passed`);
});

test('a request refused with a 401 fails as refused when its renewal cannot read the session', async () => {
	const provider = refusing(100);
	const { told, watch } = revokedPage(provider);
	await arrive();
	assert.equal(watch.get().errors[0]?.extensions?.code, 'UNAUTHENTICATED');
	assert.deepEqual(told, ['invalid_grant: the session was revoked']);
	assert.equal(provider.asked, 1);
});

test('a source that rejects is asked once after each of its growing delays, until it answers', async () => {
	let answers = false;
	let asked = 0;
	const { scheduler, told, watch } = refusedPage(async () => {
		asked += 1;
		if (!answers) throw new Error('the session service is down');
		return {};
	});
	await arrive();
	assert.equal(asked, 2, 'the client and the first request asked at once');
	assert.match(watch.get().errors[0].message, /the session service is down/);
	const pauses = [];
	for (let round = asked, since = 0; pauses.length < 7; ) {
		await scheduler.advance(500);
		if (asked === round) continue;
		assert.equal(asked, round + 1, 'one question a round');
		round = asked;
		pauses.push(scheduler.time - since);
		since = scheduler.time;
	}
	assert.deepEqual(pauses, [1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000]);
	assert.equal(told.length, 8, 'the application is told once a round');
	answers = true;
	await scheduler.advance(30_000);
	assert.equal(watch.get().data.todos[0].title, 'ada/todo');
	assert.deepEqual(watch.get().errors, []);
});

for (const cause of ['a notification', 'an explicit call']) {
	test(`${cause} asks a source that rejected at once`, async () => {
		let answers = false;
		let notify;
		const { client, watch } = refusedPage(
			async () => {
				if (!answers) throw new Error('signed out');
				return {};
			},
			{ subscribe: (listener) => ((notify = listener), () => undefined) }
		);
		await arrive();
		assert.equal(watch.get().data.todos, undefined);
		answers = true;
		if (cause === 'a notification') notify();
		else client.invalidateAuthorization();
		await arrive();
		assert.equal(watch.get().data.todos[0].title, 'ada/todo');
	});
}

test('a source that rejects every other time does not keep the page asking', async () => {
	let asked = 0;
	const { client } = refusedPage(async () => {
		asked += 1;
		if (asked > 100) return new Promise(() => undefined);
		if (asked % 2 === 0) throw new Error('flaky');
		return {};
	});
	// Of two queries one is always refused, which makes both ask again.
	client.replica.watch(Other, {}, { live: false }).subscribe(() => undefined);
	await arrive();
	assert.ok(asked < 10, `asked ${asked} times while no time passed`);
});

test('nor for ten minutes: it is asked less and less, and nothing is shown meanwhile', async () => {
	let asked = 0;
	let rejected = 0;
	const { client, scheduler, watch } = refusedPage(async () => {
		asked += 1;
		if (asked > 2_000) return new Promise(() => undefined);
		if (asked % 2 === 1) return {};
		rejected += 1;
		throw new Error('flaky');
	});
	client.replica.watch(Other, {}, { live: false }).subscribe(() => undefined);
	for (let second = 0; second < 600; second += 1) {
		await scheduler.advance(1_000);
		assert.equal(watch.get().data.todos, undefined, `after ${second} s`);
	}
	assert.ok(rejected >= 20, 'the control: it goes on being asked');
	assert.ok(asked <= 100, `asked ${asked} times`);
});

test('a source that rejects soon after it answered drops what is on screen again', async () => {
	let answers = false;
	const { scheduler, watch } = refusedPage(async () => {
		if (!answers) throw new Error('flaky');
		return {};
	});
	await scheduler.advance(500);
	answers = true;
	await scheduler.advance(500);
	assert.equal(watch.get().data.todos[0].title, 'ada/todo');
	answers = false;
	void watch.refresh().catch(() => undefined);
	await arrive();
	assert.equal(watch.get().data.todos, undefined);
});

test('a source that rejects drops what is on screen, and a destroyed client asks no more', async () => {
	let rejects = false;
	let asked = 0;
	const { client, scheduler, watch } = refusedPage(async () => {
		asked += 1;
		if (rejects) throw new Error('signed out');
		return {};
	});
	await arrive();
	assert.equal(watch.get().data.todos[0].title, 'ada/todo');
	rejects = true;
	await watch.refresh().catch(() => undefined);
	await arrive();
	assert.equal(watch.get().data.todos, undefined);
	client.destroy();
	const before = asked;
	await scheduler.advance(120_000);
	assert.equal(asked, before);
});

/*
 * An application that says the session may be another one each time it is told that the
 * source rejects. The source is asked at once for that, and after its own growing
 * delays: at most twice for each of them.
 */
const MOST_TOLD = 46;
const ANSWERS_TO_A_REJECTION = {
	'`onAuthError` calls `invalidateAuthorization`': () => ({
		onAuthError: (client) => client.invalidateAuthorization()
	}),
	'it does so once it has signed out': () => ({
		onAuthError: async (client) => {
			await new Promise((resolve) => setImmediate(resolve));
			client.invalidateAuthorization();
		}
	}),
	'the source notifies its subscribers': () => {
		let notify;
		return {
			onAuthError: () => setImmediate(() => notify()),
			subscribe: (listener) => ((notify = listener), () => undefined)
		};
	}
};

/** Sources of the jitter: none, as much as there can be, and both in turn. */
const JITTERS = {
	no: () => () => 0,
	full: () => () => 1 - Number.EPSILON,
	uneven: () => {
		let turn = 0;
		return () => ((turn += 1) % 2) * (1 - Number.EPSILON);
	}
};

for (const [what, session] of Object.entries(ANSWERS_TO_A_REJECTION)) {
	for (const [jitter, random] of Object.entries(JITTERS)) {
		test(`a source that rejects is not asked without end if ${what}, ${jitter} jitter`, async () => {
			let asked = 0;
			let answers = false;
			const { scheduler, told, watch } = refusedPage(
				async () => {
					asked += 1;
					// A page that asks without end is stopped here.
					if (asked > 2_000) return new Promise(() => undefined);
					if (!answers) throw new Error('signed out');
					return {};
				},
				{ ...session(), random: random() }
			);
			await arrive();
			await arrive();
			assert.ok(asked <= 6, `asked ${asked} times while no time passed`);
			await scheduler.advance(20_000);
			// What the page is shown: nothing of the session, and why.
			assert.equal(watch.get().data.todos, undefined);
			assert.equal(watch.get().errors[0].message, 'signed out');
			await scheduler.advance(10 * MINUTE - 20_000);
			assert.ok(told.length <= MOST_TOLD, `told ${told.length} times`);
			assert.ok(asked <= 2 * MOST_TOLD, `asked ${asked} times`);
			assert.ok(told.length >= 20, 'the control: it goes on being asked');
			answers = true;
			await scheduler.advance(30_000);
			assert.equal(watch.get().data.todos[0].title, 'ada/todo');
		});

		test(`nor one that rejects every other time, if ${what}, ${jitter} jitter`, async () => {
			let asked = 0;
			const { client, scheduler, told } = refusedPage(
				async () => {
					asked += 1;
					if (asked > 2_000) return new Promise(() => undefined);
					if (asked % 2 === 1) return {};
					throw new Error('flaky');
				},
				{ ...session(), random: random() }
			);
			client.replica.watch(Other, {}, { live: false }).subscribe(() => undefined);
			await scheduler.advance(10 * MINUTE);
			assert.ok(told.length <= 2 * MOST_TOLD, `told ${told.length} times`);
			assert.ok(told.length >= 20, 'the control: it goes on being asked');
			assert.ok(asked <= 6 * told.length, `asked ${asked} times, and told ${told.length} times`);
		});
	}

	test(`and who signs in is not made to wait, if ${what}`, async () => {
		let notify;
		let answers = false;
		const answer = session();
		const { scheduler, watch } = refusedPage(
			async () => {
				if (!answers) throw new Error('signed out');
				return {};
			},
			{ ...answer, subscribe: (listener) => ((notify = listener), answer.subscribe?.(listener)) }
		);
		await scheduler.advance(95_000);
		answers = true;
		notify();
		await arrive();
		assert.equal(watch.get().data.todos[0].title, 'ada/todo');
	});
}

test('a user who tries again is not made to wait, however often they do', async () => {
	let asked = 0;
	let answers = false;
	const { client, scheduler, told, watch } = refusedPage(async () => {
		asked += 1;
		if (!answers) throw new Error('signed out');
		return {};
	});
	// By now the source itself is asked every 30 seconds.
	await scheduler.advance(3 * MINUTE);
	const before = [asked, told.length];
	for (let turn = 1; turn <= 10; turn += 1) {
		client.invalidateAuthorization();
		await arrive();
		assert.deepEqual([asked, told.length], [before[0] + turn, before[1]]);
	}
	// Nor does it put off the next turn of the source, which is 181 s after the first.
	await scheduler.advance(2_000);
	assert.equal(told.length, before[1] + 1);
	answers = true;
	client.invalidateAuthorization();
	await arrive();
	assert.equal(watch.get().data.todos[0].title, 'ada/todo');
});

test('and what the page was given since then goes at once', async () => {
	let notify;
	const { client, watch } = refusedPage(
		async () => {
			throw new Error('signed out');
		},
		{ subscribe: (listener) => ((notify = listener), () => undefined) }
	);
	await arrive();
	for (const act of [() => client.invalidateAuthorization(), () => notify()]) {
		for (let turn = 0; turn < 4; turn += 1) {
			client.replica.writeResult(Todos, {}, answerFor('ada'), 'network');
			assert.equal(watch.get().data.todos[0].title, 'ada/todo');
			act();
			assert.equal(watch.get().data.todos, undefined);
			await arrive();
		}
	}
});

test('nor is a token renewed without end if each refusal ends the session', async () => {
	let renewed = 0;
	const { scheduler } = refusedPage(
		() => ({ accessToken: 'ada-1' }),
		{
			onAuthError: (client) => client.invalidateAuthorization(),
			renew: async () => {
				renewed += 1;
				if (renewed > 2_000) return new Promise(() => undefined);
				throw new Error('the session is over');
			}
		},
		401
	);
	await scheduler.advance(10 * MINUTE);
	assert.ok(renewed >= 20 && renewed <= MOST_REFUSED, `renewed ${renewed} times`);
});

/*
 * A credential that is renewed and refused each time. The first renewal is at once, and
 * so is the one after it, which tells whether the session is over. Between the others
 * are the delays of a source that rejects: 1, 2, 4, 8, 16 and then 30 seconds, each
 * shorter by up to a half at random. For each query that is at most this many requests
 * in ten minutes, one with the first credential and one with each that was renewed:
 */
const MOST_REFUSED = 46;
const MINUTE = 60_000;

/**
 * A page whose session source has another token after each renewal. `refuses` says
 * whether the server refuses a request, which it does so many milliseconds `late`; it
 * refuses every socket, if the page is not given another `webSocket`.
 */
function renewingPage(
	refuses,
	{ random = 0, late = 0, live = false, queries = [Todos], onAuthError, webSocket, ...session } = {}
) {
	const scheduler = new FakeScheduler(arrive);
	const page = { scheduler, token: 1, asked: 0, renewed: [], requests: [], sockets: [] };
	class RefusingSocket {
		constructor() {
			page.sockets.push(scheduler.time);
			setImmediate(() => this.onopen?.({}));
		}
		send() {
			setImmediate(() => this.onclose?.({ code: 4401, reason: 'unauthorized' }));
		}
		close() {}
	}
	page.client = createDistributedClient({
		url: 'http://service/graphql',
		...(onAuthError === undefined ? {} : { onAuthError }),
		session: {
			getAuth: () => {
				page.asked += 1;
				return { accessToken: `token-${page.token}` };
			},
			renew: async () => {
				page.renewed.push(scheduler.time);
				page.token += 1;
			},
			...session
		},
		webSocket: webSocket ?? RefusingSocket,
		fetch: async (_, { body, headers, signal }) => {
			// A browser does not send one that was given up before.
			signal?.throwIfAborted();
			const { query } = JSON.parse(body);
			const request = { query, token: Number(headers.authorization.split('-')[1]), at: scheduler.time };
			page.requests.push(request);
			// A page that never comes to rest is stopped here.
			if (page.requests.length > 500) return new Promise(() => undefined);
			if (late > 0) await new Promise((resolve) => scheduler.setTimeout(resolve, late));
			return (await refuses(request))
				? Response.json({ error: 'refused' }, { status: 401 })
				: Response.json(answerFor('ada', query === Other.document ? { operation: Other.id } : {}));
		},
		replica: { scheduler, random: () => random }
	});
	page.watches = queries.map((query) => page.client.replica.watch(query, {}, { live }));
	for (const watch of page.watches) watch.subscribe(() => undefined);
	return page;
}

/** What lay between the renewals, in seconds. */
const pausesOf = ({ renewed }) => renewed.slice(1).map((at, turn) => (at - renewed[turn]) / 1_000);

test('a token that is refused each time it was renewed is renewed after growing delays', async () => {
	const page = renewingPage(() => true);
	await arrive();
	assert.equal(page.requests.length, 3, 'requests while no time passed');
	await page.scheduler.advance(10 * MINUTE);
	assert.deepEqual(pausesOf(page).slice(0, 9), [0, 1, 2, 4, 8, 16, 30, 30, 30]);
	assert.equal(page.requests.length, page.renewed.length + 1, 'each token is tried once');
	assert.equal(page.requests.length, 26);
});

for (const random of [0, 0.5, 1 - Number.EPSILON]) {
	for (const late of [0, 1_100, 29_000, 31_000]) {
		test(`nor more often with ${random.toFixed(1)} of the jitter and refusals ${late} ms late`, async () => {
			const page = renewingPage(() => true, { random, late });
			await page.scheduler.advance(10 * MINUTE);
			assert.ok(page.requests.length <= MOST_REFUSED, `${page.requests.length} requests`);
			assert.ok(page.requests.length >= 10, 'the control: it goes on asking');
			assert.ok(page.asked <= 4 * MOST_REFUSED, `the source was asked ${page.asked} times`);
		});
	}
}

test('one query that is refused with each token does not keep the others asking', async () => {
	const page = renewingPage(({ query }) => query === Other.document, { queries: [Todos, Other], random: 1 - Number.EPSILON });
	await page.scheduler.advance(10 * MINUTE);
	for (const { document } of [Todos, Other]) {
		const sent = page.requests.filter(({ query }) => query === document).length;
		assert.ok(sent <= MOST_REFUSED, `${sent} requests for ${document}`);
	}
	// A token that is refused to one of them shows nothing of the other.
	for (const watch of page.watches) {
		const { data, errors, fetching } = watch.get();
		assert.deepEqual([data.todos, errors[0].extensions.code, fetching], [undefined, 'UNAUTHENTICATED', false]);
	}
});

test('nor do sockets that are refused with each token, while requests are answered', async () => {
	const page = renewingPage(() => false, { live: true, random: 1 - Number.EPSILON });
	await page.scheduler.advance(10 * MINUTE);
	assert.ok(page.sockets.length > 10, 'the control: they are opened again and again');
	assert.ok(page.sockets.length <= MOST_REFUSED, `${page.sockets.length} sockets`);
	assert.ok(page.requests.length <= MOST_REFUSED, `${page.requests.length} requests`);
});

test('a renewal whose token is accepted costs no pause, however many there are', async () => {
	let good = 1;
	const page = renewingPage(({ token }) => token < good, { queries: [Todos, Other] });
	await arrive();
	for (let turn = 1; turn <= 20; turn += 1) {
		// The token expires, and both queries are asked for at the same moment.
		good += 1;
		const before = page.requests.length;
		for (const watch of page.watches) void watch.refresh();
		await arrive();
		assert.equal(page.renewed.length, turn);
		assert.equal(page.requests.length, before + 4, 'each is refused once, and answered');
		for (const watch of page.watches) assert.equal(watch.get().status, 'ready');
		await page.scheduler.advance(30_000);
	}
});

test('a command whose token was replaced meanwhile is sent again at once', async () => {
	let refuse;
	const page = renewingPage(({ query, token }) =>
		query === 'mutation M { m }' && token === 1 ? new Promise((resolve) => (refuse = resolve)) : token < 3
	);
	const command = { operation: 'mutation', document: 'mutation M { m }', variables: {}, contractId: 'c' };
	void page.client.transport.dispatch(command).catch(() => undefined);
	await arrive();
	assert.equal(page.watches[0].get().status, 'ready');
	refuse(true);
	await arrive();
	const sent = page.requests.filter(({ query }) => query === command.document);
	assert.deepEqual(sent.map(({ token }) => token), [1, 3]);
	assert.equal(page.renewed.length, 2);
});

test('a request fails at once if renewals give nothing new, however often it is made', async () => {
	const page = renewingPage(() => true, { renew: async () => void page.renewed.push(page.scheduler.time) });
	await arrive();
	for (let turn = 2; turn <= 10; turn += 1) {
		void page.watches[0].refresh().catch(() => undefined);
		await arrive();
		assert.equal(page.watches[0].get().errors[0]?.extensions?.code, 'UNAUTHENTICATED');
		assert.deepEqual([page.watches[0].get().fetching, page.renewed.length], [false, turn]);
	}
	await page.scheduler.advance(10 * MINUTE);
	assert.equal(page.requests.length, 10, 'nobody asks but the user');
});

for (const [seconds, pauses] of [[89, [30, 30]], [90, [0, 1, 2, 4, 8, 16]]]) {
	test(`when no delay was needed for ${seconds} s, they are ${pauses.slice(0, 2)} s and so on`, async () => {
		let good = Infinity;
		const page = renewingPage(({ token }) => token < good);
		await page.scheduler.advance(2 * MINUTE);
		good = 0;
		// The next renewal is after 121 s, and would have been followed by one 30 s later.
		await page.scheduler.advance((31 + seconds) * 1_000);
		assert.equal(page.watches[0].get().status, 'ready');
		good = Infinity;
		page.renewed.length = 0;
		void page.watches[0].refresh();
		await page.scheduler.advance(65_000);
		assert.deepEqual(pausesOf(page).slice(0, 6), pauses);
	});
}

test('each delay is shorter by up to a half at random', async () => {
	for (const [random, pauses] of [[0.5, [0, 0.75, 1.5, 3, 6, 12, 22.5, 22.5]], [1 - Number.EPSILON, [0, 0.5, 1, 2, 4, 8, 15, 15]]]) {
		const page = renewingPage(() => true, { random });
		await page.scheduler.advance(2 * MINUTE);
		assert.deepEqual(pausesOf(page).slice(0, 8).map((s) => Math.round(s * 100) / 100), pauses);
	}
});

/*
 * Tokens that are accepted for a while. Then the delays do not add up to more, whatever
 * that while is, and if streams are lost too, what that costs comes on top.
 */
for (const [what, { loses = false, same = false, most }] of Object.entries({
	'whatever the tokens live for': { most: MOST_REFUSED },
	'also if every other renewal gives the same one': { same: true, most: MOST_REFUSED },
	'and streams that are lost add what they cost by themselves': { loses: true, most: 2 * MOST_REFUSED }
})) {
	test(`a query is asked for ${most} times at most, ${what}`, async () => {
		for (const lives of [1_000, 5_000, 10_000, 29_000, 37_500, 60_000, 89_000, 91_000]) {
			for (const refused of [1, 2, 5]) {
				let accepted;
				let inARow = 0;
				const tried = new Set();
				const open = new Set();
				const refuses = ({ token }) => {
					if (token === accepted) return false;
					if (tried.has(token)) return true;
					tried.add(token);
					if ((inARow += 1) <= refused) return true;
					inARow = 0;
					accepted = token;
					page.scheduler.setTimeout(() => {
						accepted = undefined;
						for (const socket of open) socket.onclose?.({ code: 4401 });
					}, lives);
					return false;
				};
				let renewals = 0;
				const page = renewingPage(refuses, {
					live: true,
					random: 1 - Number.EPSILON,
					renew: async () => {
						page.renewed.push(page.scheduler.time);
						if (!same || (renewals += 1) % 2) page.token += 1;
					},
					webSocket: class {
						constructor() {
							open.add(this);
							setImmediate(() => this.onopen?.({}));
						}
						send(text) {
							const { type, id, payload } = JSON.parse(text);
							const say = (message) => this.onmessage?.({ data: JSON.stringify(message) });
							setImmediate(() => {
								if (type === 'connection_init') {
									const token = Number(payload.accessToken.split('-')[1]);
									if (refuses({ token })) this.onclose?.({ code: 4401 });
									else say({ type: 'connection_ack' });
								}
								if (type !== 'subscribe') return;
								const live = { mode: 'resumable', reset: true };
								say({ type: 'next', id, payload: answerFor('ada', { operation: Todos.live.id, live }) });
								if (loses) setImmediate(() => this.onclose?.({ code: 1006 }));
							});
						}
						close() {
							open.delete(this);
						}
					}
				});
				await page.scheduler.advance(10 * MINUTE);
				const sent = `${page.requests.length} requests, tokens live ${lives} ms, ${refused} refused`;
				assert.ok(page.requests.length <= most, sent);
			}
		}
	});
}

/*
 * A source that gives another token each time it is asked. Each is taken for another
 * session, so the page drops everything and asks again, and for the token too. It is told
 * why it never comes to rest, and goes on after the delays of a source that rejects.
 */
const NEVER_SETTLES = /^getAuth gives another credential each time it is asked/;

/**
 * `getAuth` gives each token so many `times`, and takes so many milliseconds, until the
 * source has `settled` on one, which the server does not refuse.
 */
function unsettledPage({ times = 1, takes = 0, refuses = false, ...options } = {}) {
	const source = { asked: 0, told: [], settled: undefined };
	const page = renewingPage(() => refuses && source.settled === undefined, {
		onAuthError: (error) => source.told.push(error.message),
		getAuth: async () => {
			source.asked += 1;
			// A page that asks without end is stopped here.
			if (source.asked > 2_000) return new Promise(() => undefined);
			const accessToken = `token-${source.settled ?? Math.ceil(source.asked / times)}`;
			if (takes > 0) {
				// The client asks as it is made, before there is a page.
				await undefined;
				await new Promise((resolve) => page.scheduler.setTimeout(resolve, takes));
			}
			return { accessToken };
		},
		...options
	});
	return { page, source };
}

for (const [what, options] of Object.entries({
	'two queries': { queries: [Todos, Other] },
	'a live query': { live: true },
	'two live queries': { queries: [Todos, Other], live: true },
	'a slow source': { queries: [Todos, Other], takes: 300 },
	'a slow network': { live: true, times: 2, late: 4_000 },
	'one that gives each token twice': { queries: [Todos, Other], live: true, times: 2 },
	'a server that refuses each': { refuses: true },
	'a server that refuses each, and each token twice': { refuses: true, times: 2 },
	'a server that refuses each, and each token three times': { refuses: true, times: 3 }
})) {
	test(`a source that never settles is reported, and asked after growing delays: ${what}`, async () => {
		for (const random of [0, 1 - Number.EPSILON]) {
			const { page, source } = unsettledPage({ ...options, random });
			// After three credentials.
			await page.scheduler.advance(3 * (options.takes ?? 0) + 2 * (options.late ?? 0));
			assert.ok(source.asked <= 20, `asked ${source.asked} times while no time passed`);
			const { data, status, errors } = page.watches[0].get();
			assert.deepEqual([data.todos, status], [undefined, 'error']);
			assert.match(errors[0].message, NEVER_SETTLES);
			await page.scheduler.advance(10 * MINUTE);
			const { length } = source.told;
			assert.ok(length >= 15 && length <= MOST_TOLD, `told ${length} times`);
			assert.deepEqual(source.told.filter((message) => !NEVER_SETTLES.test(message)), []);
			assert.ok(source.asked <= 12 * length, `asked ${source.asked} times`);
			for (const { document } of page.watches.map(({ artifact }) => artifact)) {
				const sent = page.requests.filter(({ query }) => query === document).length;
				assert.ok(sent <= 3 * MOST_TOLD, `${sent} requests`);
			}
			// Once it does settle it is as good as any other.
			source.settled = 9_999;
			await page.scheduler.advance(31_000 + 2 * (options.late ?? 0));
			assert.equal(page.requests.at(-1).token, 9_999);
			assert.equal(page.watches[0].get().data.todos[0].title, 'ada/todo');
		}
	});
}

test('also if the application answers each report by having it asked', async () => {
	for (const how of ['notifies', 'invalidates']) {
		const sign = signingIn();
		const { page, source } = unsettledPage({
			queries: [Todos, Other],
			subscribe: sign.subscribe,
			random: 1 - Number.EPSILON,
			onAuthError: (error) => {
				source.told.push(error.message);
				setImmediate(() => how === 'notifies' ? sign.signIn(page, 0) : page.client.invalidateAuthorization());
			}
		});
		await page.scheduler.advance(10 * MINUTE);
		const { length } = source.told;
		assert.ok(length >= 20 && length <= 2 * MOST_TOLD, `told ${length} times`);
		assert.ok(source.asked <= 12 * length, `asked ${source.asked} times`);
	}
});

test('a token that is another one now and then is used at once', async () => {
	const source = signingIn();
	const told = [];
	const page = renewingPage(() => false, { ...source, onAuthError: (error) => told.push(error) });
	const [watch] = page.watches;
	const isShown = () =>
		assert.deepEqual([watch.get().status, page.requests.at(-1).token], ['ready', page.token]);
	const found = async () => {
		page.token += 1;
		void watch.refresh().catch(() => undefined);
		await arrive();
		isShown();
	};
	await arrive();
	// Nobody says so, and a request finds out.
	for (let turn = 1; turn <= 50; turn += 1) {
		await page.scheduler.advance(10_000);
		await found();
		// Another one right after that is no reason to doubt the source.
		if (turn % 2 === 0) await found();
		if (turn % 2 === 0) await page.scheduler.advance(10_000);
	}
	// Somebody does say so.
	for (let turn = 1; turn <= 10; turn += 1) {
		await source.signIn(page, page.token + 1);
		isShown();
	}
	assert.deepEqual(told, []);
});

test('tokens that `renew` obtains are not taken for those of a source that never settles', async () => {
	const told = [];
	const page = renewingPage(() => true, { onAuthError: (error) => told.push(error) });
	await page.scheduler.advance(10 * MINUTE);
	assert.ok(page.renewed.length > 20);
	assert.deepEqual(told, []);
	assert.equal(page.watches[0].get().errors[0].message, 'the service refuses each credential that is renewed');
});

/* What happens while the third renewal or a later one waits, and what does not. */

/** What a source is that notifies: `page.signIn(token)`, a number, and then it does. */
function signingIn(options = {}) {
	let notify;
	return {
		...options,
		subscribe: (listener) => ((notify = listener), () => undefined),
		signIn(page, token) {
			page.token = token;
			notify();
			return arrive();
		}
	};
}

test('nor is there a renewal without a delay if each gives two credentials, and says so', async () => {
	const source = signingIn();
	const page = renewingPage(() => true, {
		...source,
		late: 50,
		renew: async () => {
			page.renewed.push(page.scheduler.time);
			// Each is read, and the renewal is over before the answer to either.
			for (let turn = 0; turn < 2; turn += 1) {
				void source.signIn(page, page.token + 1);
				await new Promise((resolve) => setImmediate(resolve));
			}
		}
	});
	await page.scheduler.advance(10 * MINUTE);
	assert.ok(page.renewed.length > 20, 'the control: it goes on');
	assert.ok(page.renewed.length <= MOST_REFUSED, `renewed ${page.renewed.length} times`);
	assert.equal(page.requests.length, 2 * page.renewed.length + 1, 'each token is tried once');
});

test('what was shown goes with the refusal, not after the wait, and the page hears why', async () => {
	let blocked = false;
	// Two renewals have just been made, and the next one waits.
	const page = renewingPage(({ token }) => blocked || token < 3);
	await arrive();
	const [watch] = page.watches;
	assert.equal(watch.get().data.todos[0].title, 'ada/todo');
	blocked = true;
	void watch.refresh();
	await arrive();
	assert.equal(page.renewed.length, 2, 'the control: it waits');
	const { data, errors, status, fetching } = watch.get();
	assert.deepEqual([data.todos, status, fetching], [undefined, 'error', false]);
	assert.deepEqual(
		[errors[0].extensions.code, errors[0].extensions.status, errors[0].message],
		['UNAUTHENTICATED', 401, 'the service refuses each credential that is renewed']
	);
	blocked = false;
	await page.scheduler.advance(1_000);
	assert.deepEqual([watch.get().status, page.renewed.length], ['ready', 3]);
});

test('nothing is sent with the refused token, and commands fail at once', async () => {
	const page = renewingPage(() => true);
	await page.scheduler.advance(20_000);
	const { length } = page.requests;
	const command = { operation: 'mutation', document: 'mutation M { m }', variables: {}, contractId: 'c' };
	const failed = page.client.transport.dispatch(command).catch((error) => error.code);
	void page.watches[0].refresh();
	page.client.replica.watch(Other, {}, { live: false }).subscribe(() => undefined);
	await arrive();
	assert.equal(await Promise.race([failed, 'it waits']), 'UNAUTHENTICATED');
	assert.equal(page.requests.length, length);
});

test('a token from elsewhere is used at once, and what waited has nothing to renew', async () => {
	const source = signingIn();
	const page = renewingPage(({ token }) => token !== 100, source);
	await page.scheduler.advance(20_000);
	assert.equal(page.watches[0].get().status, 'error');
	const renewed = page.renewed.length;
	await source.signIn(page, 100);
	assert.equal(page.watches[0].get().status, 'ready');
	await page.scheduler.advance(10 * MINUTE);
	assert.equal(page.renewed.length, renewed);
	assert.equal(page.watches[0].get().status, 'ready');
});

for (const [when, renew] of [
	['while a renewal waits', undefined],
	// The provider ends the session after six of them.
	['after one failed', (page) => page.renewed.length > 6 && Promise.reject(new Error('over'))]
]) {
	test(`the renewals of who signs in ${when} begin without the delays of the one before`, async () => {
		const source = signingIn();
		const page = renewingPage(() => true, {
			...source,
			renew: async () => {
				page.renewed.push(page.scheduler.time);
				await renew?.(page);
				page.token += 1;
			}
		});
		await page.scheduler.advance(95_000);
		page.renewed.length = 0;
		await source.signIn(page, 100);
		await page.scheduler.advance(20_000);
		assert.deepEqual(pausesOf(page).slice(0, 5), [0, 1, 2, 4, 8]);
	});
}

test('a source that only says that it has changed, with the same token, renews nothing', async () => {
	const source = signingIn();
	const page = renewingPage(() => true, source);
	await page.scheduler.advance(20_000);
	const { length } = page.renewed;
	for (let turn = 0; turn < 5; turn += 1) await source.signIn(page, page.token);
	assert.equal(page.renewed.length, length);
});

test('who signs out meanwhile is told so at once', async () => {
	const told = [];
	const source = signingIn();
	const page = renewingPage(() => true, {
		...source,
		onAuthError: ({ message }) => told.push(message),
		getAuth: async () => {
			await undefined;
			if (page.token === undefined) throw new Error('signed out');
			return { accessToken: `token-${page.token}` };
		}
	});
	await page.scheduler.advance(20_000);
	const renewed = page.renewed.length;
	await source.signIn(page, undefined);
	assert.deepEqual(told, ['signed out']);
	assert.equal(page.watches[0].get().errors[0].message, 'signed out');
	await page.scheduler.advance(MINUTE);
	assert.equal(page.renewed.length, renewed);
});

test('`invalidateAuthorization` ends the wait', async () => {
	let blocked = true;
	const page = renewingPage(() => blocked);
	await page.scheduler.advance(20_000);
	const { length } = page.renewed;
	blocked = false;
	page.client.invalidateAuthorization();
	await arrive();
	assert.deepEqual([page.watches[0].get().status, page.renewed.length], ['ready', length]);
});

test('but not each time if it is called without end', async () => {
	for (const random of [0, 1 - Number.EPSILON]) {
		const page = renewingPage(() => true, { random });
		const [watch] = page.watches;
		// The application takes every refusal for a sign that the session is another one.
		watch.subscribe(({ status }) => {
			if (status === 'error') setImmediate(() => page.client.invalidateAuthorization());
		});
		for (let turn = 0; turn < 60; turn += 1) await page.scheduler.advance(10_000);
		page.client.destroy();
		assert.ok(page.renewed.length > 20, 'the control: it goes on');
		assert.ok(page.renewed.length <= 2 * MOST_REFUSED, `${page.renewed.length} renewals`);
		assert.ok(page.requests.length <= 3 * MOST_REFUSED, `${page.requests.length} requests`);
	}
});

test('a provider that returns before it has a new token is not asked more often', async () => {
	const source = signingIn();
	const page = renewingPage(() => true, {
		...source,
		random: 1 - Number.EPSILON,
		// Too early: `getAuth` still returns the one that was refused.
		renew: async () => {
			page.renewed.push(page.scheduler.time);
			page.scheduler.setTimeout(() => void source.signIn(page, page.token + 1), 200);
		}
	});
	await page.scheduler.advance(10 * MINUTE);
	assert.ok(page.renewed.length > 20, 'the control: it goes on');
	assert.ok(page.renewed.length <= MOST_REFUSED, `${page.renewed.length} renewals`);
});

test('a client that is destroyed while a renewal waits asks nobody any more', async () => {
	const page = renewingPage(() => true);
	await page.scheduler.advance(20_000);
	page.client.destroy();
	const { asked, token, requests } = page;
	const sent = requests.length;
	await page.scheduler.advance(10 * MINUTE);
	assert.deepEqual([page.asked, page.token, page.requests.length], [asked, token, sent]);
});
