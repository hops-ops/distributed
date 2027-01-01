/**
 * How often the live queries of a page begin their streams. A stream that is lost is
 * begun anew, as a change may have been missed, but less and less often if that does
 * not last. One that the server refused for good is begun anew only if the page asks
 * for that query, or the session is another one.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedClient } from '../dist/client.js';
import { createDistributedReplica } from '../dist/replica/index.js';
import { createDistributedLeaderboardStore } from '../dist/sveltekit/index.js';
import { FakeScheduler } from './fixtures/game-harness.mjs';
import { Todos, wireFrame } from './fixtures/replica-todos.mjs';

const SECOND = 1_000;
const TEN_MINUTES = 600 * SECOND;
/**
 * The delays are 1, 2, 4, 8, 16 and then 30 seconds, each shorter by up to a half at
 * random. A stream that is lost at once each time begins at most this often in ten
 * minutes, the first time included.
 */
const MOST = 44;
/** They begin again 90 s after the last one, and no pattern of losses costs more than this. */
const MOST_OF_ALL = 46;

async function arrive() {
	for (let turn = 0; turn < 20; turn += 1) await new Promise((resolve) => setImmediate(resolve));
}

const operation = (name) => ({
	...Todos,
	id: `query:${name}`,
	document: `query ${name} { todos { id title } }`,
	protocol: { ...Todos.protocol, operation: `query:${name}` },
	live: { id: `live:${name}`, document: `subscription ${name} { todos { id title } }` }
});

/**
 * A page at a server that has one list. `stream` says what becomes of each subscription
 * there: it may give a `frame()`, `refuse()` it, for good unless the `code` says that it
 * may begin anew, or `lose()` the socket it came on.
 * Requests are answered so many milliseconds `late`.
 */
function pageAt(stream, { random = 0, late = 0, ...session } = {}) {
	const scheduler = new FakeScheduler(arrive);
	const page = { scheduler, title: 'one', position: 1, token: 'ada', sockets: 0, streams: [], requests: [] };
	const answer = (id, live) =>
		wireFrame({
			operation: id,
			position: String(page.position),
			snapshotScope: `snapshot:${id.split(':')[1]}`,
			indexesComparable: false,
			rows: [{ id: 'todo-1', title: page.title }],
			...(live ? { live: { mode: 'snapshot', reset: true } } : {})
		});
	class Socket {
		constructor() {
			page.sockets += 1;
			setImmediate(() => this.onopen?.({}));
		}
		reply(message) {
			setImmediate(() => this.onmessage?.({ data: JSON.stringify(message) }));
		}
		send(text) {
			const { type, id, payload } = JSON.parse(text);
			if (type === 'connection_init') this.reply({ type: 'connection_ack' });
			if (type !== 'subscribe') return;
			const name = /^subscription (\w+)/.exec(payload.query)[1];
			const begun = {
				name,
				at: scheduler.time,
				frame: () => this.reply({ type: 'next', id, payload: answer(`live:${name}`, true) }),
				refuse: (code = 'NO') =>
					this.reply({ type: 'error', id, payload: [{ message: 'not allowed', extensions: { code } }] }),
				lose: (code = 1006) => setImmediate(() => this.onclose?.({ code }))
			};
			page.streams.push(begun);
			// A page that never comes to rest is stopped here.
			if (page.streams.length < 2_000) stream(begun, page);
		}
		close() {}
	}
	page.client = createDistributedClient({
		url: 'http://service/graphql',
		session: { getAuth: () => ({ accessToken: page.token }), ...session },
		webSocket: Socket,
		fetch: async (_, { body, signal }) => {
			signal?.throwIfAborted();
			const name = /^query (\w+)/.exec(JSON.parse(body).query)[1];
			page.requests.push(name);
			if (late > 0) await new Promise((resolve) => scheduler.setTimeout(resolve, late));
			return Response.json(answer(`query:${name}`));
		},
		replica: { scheduler, random: () => random }
	});
	page.show = (name) => {
		const watch = page.client.replica.watch(operation(name), {}, { live: true });
		watch.subscribe(() => undefined);
		return watch;
	};
	page.of = (name) => page.streams.filter((stream) => stream.name === name);
	return page;
}

/** One good frame, and the socket is lost `ms` later. */
const lasting = (ms) => (stream, { scheduler }) => {
	stream.frame();
	scheduler.setTimeout(stream.lose, ms);
};

/* A stream that is lost after a good frame, each time. */

test('a stream that is lost after each good frame is begun anew after growing delays', async () => {
	const page = pageAt(lasting(0));
	const watch = page.show('a');
	await page.scheduler.advance(20 * SECOND);
	// What the page is shown while it waits.
	const { data, errors, status, live } = watch.get();
	assert.deepEqual([data.todos[0].title, status, live, errors], ['one', 'ready', 'reconnecting', []]);
	assert.equal(page.client.replica.liveConnection, 'reconnecting');
	await page.scheduler.advance(TEN_MINUTES - 20 * SECOND);
	const pauses = page.streams.slice(1).map(({ at }, turn) => (at - page.streams[turn].at) / SECOND);
	assert.deepEqual(pauses.slice(0, 8), [1, 2, 4, 8, 16, 30, 30, 30]);
	assert.equal(page.streams.length, 24);
	assert.equal(page.requests.length, 24, 'each time it asks over HTTP too');
});

for (const random of [0, 0.5, 1 - Number.EPSILON]) {
	for (const ms of [0, 5 * SECOND, 29 * SECOND, 31 * SECOND]) {
		test(`at most ${MOST} times, with ${random.toFixed(1)} of the jitter and ${ms} ms later`, async () => {
			const page = pageAt(lasting(ms), { random });
			page.show('a');
			await page.scheduler.advance(TEN_MINUTES);
			assert.ok(page.streams.length <= MOST, `${page.streams.length} streams`);
			assert.ok(page.requests.length <= MOST, `${page.requests.length} requests`);
			// An answer that comes before the new socket is open costs one more.
			assert.ok(page.sockets <= 2 * MOST, `${page.sockets} sockets`);
			assert.ok(page.streams.length >= 10, 'the control: it is begun anew each time');
		});
	}
}

test('and at most twice as often if answers to requests come just before its frames', async () => {
	// Such an answer has the stream that was just begun replaced, once.
	const page = pageAt(
		(stream, { scheduler }) =>
			void scheduler.setTimeout(() => {
				stream.frame();
				stream.lose();
			}, 100),
		{ random: 1 - Number.EPSILON, late: 50 }
	);
	page.show('a');
	await page.scheduler.advance(TEN_MINUTES);
	assert.ok(page.streams.length <= 2 * MOST, `${page.streams.length} streams`);
	assert.ok(page.streams.length > MOST, 'the control: some are replaced');
	assert.ok(page.sockets <= 2 * MOST, `${page.sockets} sockets`);
	assert.ok(page.requests.length <= MOST, `${page.requests.length} requests`);
});

test('a request for its query does not have it begin before its delay is over', async () => {
	const page = pageAt(lasting(0));
	const watch = page.show('a');
	// The next one is due 61 s after the first.
	await page.scheduler.advance(32 * SECOND);
	const { length } = page.streams;
	for (let turn = 1; turn <= 10; turn += 1) {
		page.position += 1;
		page.title = `change ${turn}`;
		await watch.refresh();
		await page.scheduler.advance(SECOND);
		assert.equal(watch.get().data.todos[0].title, page.title);
		assert.equal(watch.get().live, 'reconnecting');
	}
	assert.equal(page.streams.length, length);
	await page.scheduler.advance(20 * SECOND);
	assert.equal(page.streams.length, length + 1);
});

test('nor does any pattern of losses have it begin much more often', async () => {
	for (const seconds of [15, 30, 60, 90]) {
		for (const quick of [1, 2, 4, 7]) {
			// So many are lost at once, and the next one when the delays may begin again.
			const page = pageAt(
				(stream, { streams }) => lasting(streams.length % (quick + 1) ? 0 : seconds * SECOND)(stream, page),
				{ random: 1 - Number.EPSILON }
			);
			page.show('a');
			await page.scheduler.advance(TEN_MINUTES);
			const what = `${quick} lost at once, and one after ${seconds} s`;
			assert.ok(page.streams.length <= MOST_OF_ALL, `${page.streams.length} streams: ${what}`);
		}
	}
});

test('several live queries of a page do not add up to more sockets', async () => {
	const page = pageAt(lasting(0), { random: 1 - Number.EPSILON });
	for (const name of ['a', 'b', 'c', 'd', 'e']) page.show(name);
	await page.scheduler.advance(TEN_MINUTES);
	assert.ok(page.sockets <= 2 * MOST, `${page.sockets} sockets`);
});

test('what changed while it was lost is shown once it is back', async () => {
	const page = pageAt(lasting(0));
	const watch = page.show('a');
	for (let turn = 2; turn <= 15; turn += 1) {
		page.position = turn;
		page.title = `change ${turn}`;
		await page.scheduler.advance(30 * SECOND);
		assert.equal(watch.get().data.todos[0].title, page.title);
	}
});

for (const [seconds, next] of [[89, 30], [90, 1], [600, 1]]) {
	test(`a stream that lasts costs nothing, and after ${seconds} s the next delay is ${next} s`, async () => {
		let lasts = false;
		const page = pageAt((stream) => (lasts ? stream.frame() : lasting(0)(stream, page)));
		const watch = page.show('a');
		// The fifth delay is over after 31 s.
		await page.scheduler.advance(20 * SECOND);
		lasts = true;
		await page.scheduler.advance(11 * SECOND);
		assert.equal(watch.get().live, 'active');
		const cost = () => [page.streams.length, page.requests.length, page.sockets];
		const before = cost();
		await page.scheduler.advance(seconds * SECOND);
		assert.deepEqual(cost(), before);
		page.streams.at(-1).lose();
		const at = page.scheduler.time;
		await page.scheduler.advance(40 * SECOND);
		assert.equal(page.streams.at(-1).at - at, next * SECOND);
		assert.equal(watch.get().live, 'active');
	});
}

test('the streams of who signs in begin without the delays of the one before', async () => {
	for (const how of ['signs in', 'loses what is on the screen']) {
		let notify;
		const ends = (stream) => stream.refuse('LIVE_RESET_REQUIRED');
		const page = pageAt(ends, { subscribe: (listener) => ((notify = listener), () => undefined) });
		page.show('a');
		await page.scheduler.advance(100 * SECOND);
		const { length } = page.streams;
		if (how === 'signs in') {
			page.token = 'bob';
			notify();
		} else page.client.replica.invalidateAuthorization();
		const at = page.scheduler.time;
		await page.scheduler.advance(20 * SECOND);
		const begun = page.streams.slice(length).map((stream) => (stream.at - at) / SECOND);
		assert.deepEqual(begun, how === 'signs in' ? [0, 1, 3, 7, 15] : [0], how);
	}
});

test('a stream whose token has expired goes on with the next one, without a delay', async () => {
	const renewed = [];
	const page = pageAt(
		(stream, { scheduler }) => {
			stream.frame();
			scheduler.setTimeout(() => stream.lose(4401), 40 * SECOND);
		},
		{
			renew: async () => {
				renewed.push(page.scheduler.time);
				page.token = `ada-${renewed.length}`;
			}
		}
	);
	page.show('a');
	await page.scheduler.advance(TEN_MINUTES);
	assert.equal(renewed.length, 15);
	assert.deepEqual([...new Set(page.streams.slice(1).map(({ at }) => at))], renewed);
});

test('a leaderboard that is lost after each frame is begun anew after growing delays', async () => {
	for (const random of [0, 1 - Number.EPSILON]) {
		const scheduler = new FakeScheduler();
		const begun = [];
		const board = createDistributedLeaderboardStore(
			{
				session: new AbortController().signal,
				live(_document, _variables, { next, error }) {
					begun.push(scheduler.time);
					if (begun.length < 2_000) {
						next({ data: { board: begun.length } });
						setImmediate(() => error(Object.assign(new Error('lost'), { retryable: true })));
					}
					return () => undefined;
				}
			},
			{ leaderboard: 'xp', operation: 'top', document: 'query Q { board }', liveDocument: 'subscription S { board }' },
			{},
			{ initial: { board: 0 }, browser: true, scheduler, random: () => random }
		);
		let shown;
		const leave = board.subscribe((value) => (shown = value));
		await scheduler.advance(TEN_MINUTES);
		assert.ok(begun.length >= 20 && begun.length <= MOST, `${begun.length} streams`);
		if (random === 0) {
			const pauses = begun.slice(1, 9).map((at, turn) => (at - begun[turn]) / SECOND);
			assert.deepEqual(pauses, [1, 2, 4, 8, 16, 30, 30, 30]);
		}
		assert.deepEqual(shown.data, { board: begun.length }, 'the last board stays');
		leave();
	}
});

/* A stream that the server refused for good. */

/** `b` is refused each time, unless `allowed`. */
const refusingB = (stream, page) => (stream.name === 'b' && !page.allowed ? stream.refuse() : stream.frame());

test('a stream refused for good is not begun anew with what comes for other queries', async () => {
	const page = pageAt(refusingB);
	const a = page.show('a');
	const b = page.show('b');
	await arrive();
	for (let second = 1; second <= 600; second += 1) {
		page.position += 1;
		page.title = `change ${second}`;
		page.of('a')[0].frame();
		if (second % 10 === 0) void a.refresh();
		await page.scheduler.advance(SECOND);
	}
	assert.equal(page.of('b').length, 1);
	assert.equal(a.get().data.todos[0].title, 'change 600');
	// The page is told, and has what it was answered over HTTP.
	const { data, errors, live } = b.get();
	assert.equal(live, 'error');
	assert.equal(errors[0].message, 'not allowed');
	assert.equal(data.todos.length, 1);
});

test('nor with a request that nobody made, if it was refused after a good frame', async () => {
	const page = pageAt((stream) => {
		stream.frame();
		stream.refuse();
	});
	const b = page.show('b');
	await arrive();
	assert.equal(b.get().live, 'error');
	for (let turn = 1; turn <= 5; turn += 1) {
		// Part of another query fails, so `b` lacks a title and asks for it.
		page.position += 1;
		const partly = wireFrame({
			operation: 'query:c',
			position: String(page.position),
			snapshotScope: 'snapshot:c',
			indexesComparable: false,
			rows: [{ id: 'todo-1', title: null }]
		});
		page.client.replica.writeResult(
			operation('c'),
			{},
			{ ...partly, errors: [{ message: 'the title failed', path: ['todos', 0, 'title'] }] },
			'network'
		);
		await page.scheduler.advance(SECOND);
		assert.equal(b.get().data.todos[0].title, 'one');
	}
	assert.equal(page.requests.length, 6, 'the control: it asks each time');
	assert.equal(page.streams.length, 1);
});

test('but once for each refresh of its own query, and it goes on once it is allowed', async () => {
	const page = pageAt(refusingB);
	page.show('a');
	const b = page.show('b');
	await arrive();
	for (const turn of [2, 3, 4]) {
		await b.refresh();
		await page.scheduler.advance(TEN_MINUTES);
		assert.equal(page.of('b').length, turn);
		assert.equal(b.get().live, 'error');
	}
	page.allowed = true;
	await b.refresh();
	await arrive();
	assert.deepEqual([b.get().live, b.get().errors], ['active', []]);
	await b.refresh();
	page.of('b').at(-1).frame();
	await arrive();
	assert.equal(b.get().live, 'active');
});

test('and for another session, or another view after the last one was left', async () => {
	let notify;
	const page = pageAt(refusingB, { subscribe: (listener) => ((notify = listener), () => undefined) });
	page.show('a');
	const b = page.show('b');
	await arrive();
	assert.equal(page.of('b').length, 1);
	page.token = 'bob';
	notify();
	await arrive();
	assert.equal(page.of('b').length, 2);
	b.destroy();
	page.allowed = true;
	const again = page.show('b');
	await arrive();
	assert.equal(page.of('b').length, 3);
	assert.equal(again.get().live, 'active');
});

test('a stream that cannot be made is not tried again with each answer', async () => {
	let tried = 0;
	const replica = createDistributedReplica({
		scheduler: new FakeScheduler(),
		transport: {
			fetch: async () => wireFrame(),
			subscribe() {
				tried += 1;
				throw new Error('no WebSocket here');
			}
		}
	});
	const live = replica.watch(Todos, {}, { live: true });
	live.subscribe(() => undefined);
	const other = replica.watch({ ...operation('b'), live: undefined }, {}, { live: false });
	other.subscribe(() => undefined);
	await arrive();
	for (let turn = 0; turn < 20; turn += 1) {
		await replica.writeResult(Todos, {}, wireFrame({ position: String(turn + 2) }), 'network');
	}
	assert.equal(tried, 1);
	assert.equal(live.get().live, 'error');
});
