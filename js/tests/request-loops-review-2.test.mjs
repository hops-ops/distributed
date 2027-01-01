/**
 * What the second review of PR #664 found, at 9a5511b51. Each test states the rule it
 * expects, and is skipped with the name of its finding; `REVIEW=1` runs them all:
 *
 *     REVIEW=1 node --experimental-websocket --test tests/request-loops-review-2.test.mjs
 *
 * Findings that say "new" fail with the pull request and pass on the commit it began at
 * (534c44d78). The others fail on both. What is not skipped is a control.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedClient } from '../dist/client.js';
import { GraphqlHttpError } from '../dist/index.js';
import { createDistributedReplica } from '../dist/replica/index.js';
import { GraphqlWsError } from '../dist/websocket.js';
import { bounded, macrotask } from './fixtures/fake-browser.mjs';
import { FakeScheduler } from './fixtures/game-harness.mjs';
import { SAVED, World } from './fixtures/offline-world.mjs';
import { Todos, wireFrame } from './fixtures/replica-todos.mjs';

const finding = (name) => ({ skip: process.env.REVIEW ? false : name });

/** Let everything arrive that does not wait for a timer of the page. */
async function arrive() {
	for (let turn = 0; turn < 20; turn += 1) await new Promise((resolve) => setImmediate(resolve));
}

const SECOND = 1_000;
const MINUTE = 60 * SECOND;
const TEN_MINUTES = 10 * MINUTE;
const json = JSON.stringify;

/* A renewed credential that is refused each time: the incident itself. */

/**
 * Two queries whose answers come after 30 and 40 ms, and refuse every token. Each renewal
 * gives another one. Gives how many requests and renewals there are in ten minutes.
 */
async function refusedEachTime({ getAuth, renew }) {
	const scheduler = new FakeScheduler(arrive);
	const after = (ms) => new Promise((resolve) => scheduler.setTimeout(resolve, ms));
	const counts = { requests: 0, renewals: 0 };
	let number = 1;
	const client = createDistributedClient({
		url: 'http://service/graphql',
		onAuthError: () => undefined,
		session: {
			getAuth: async () => {
				const accessToken = `ada-${number}`;
				await after(getAuth);
				return { accessToken };
			},
			renew: async () => {
				counts.renewals += 1;
				await after(renew);
				number += 1;
			}
		},
		fetch: async (_, { body, signal }) => {
			signal?.throwIfAborted();
			counts.requests += 1;
			// A page that never comes to rest is stopped here.
			if (counts.requests > 1_000) return new Promise(() => undefined);
			await after(body.includes('query:one') ? 30 : 40);
			return Response.json({ error: 'refused' }, { status: 401 });
		},
		replica: { scheduler, random: () => 0 }
	});
	for (const name of ['one', 'two']) {
		const id = `query:${name}`;
		const watch = client.replica.watch(
			{
				...Todos,
				id,
				document: `${Todos.document} # ${id}`,
				protocol: { ...Todos.protocol, operation: id },
				roots: Todos.roots.map((root) => ({ ...root, field: `todos_${name}` }))
			},
			{},
			{ live: false }
		);
		watch.subscribe(() => undefined);
	}
	await scheduler.advance(TEN_MINUTES);
	client.destroy();
	return counts;
}

test('two queries are asked for 46 times each at most, if getAuth is quicker than renew', async () => {
	const counts = await refusedEachTime({ getAuth: 5, renew: 50 });
	assert.ok(counts.requests <= 2 * 46 && counts.renewals <= 46, json(counts));
});

test(
	'two queries are asked for 46 times each at most, if renew is quicker than getAuth',
	finding(
		'on the base too, and what the pull request is for: two renewals overlap, what the second gives counts as the credential of somebody else, and the delays begin again each time'
	),
	async () => {
		const counts = await refusedEachTime({ getAuth: 50, renew: 5 });
		assert.ok(counts.requests <= 2 * 46 && counts.renewals <= 46, json(counts));
	}
);

test(
	'a page whose socket is refused with every token goes on showing what its requests are answered',
	finding('new: each refusal of the socket clears the page and fails its requests for the whole wait, so it shows nothing for 99 % of the time'),
	async () => {
		const scheduler = new FakeScheduler(arrive);
		const after = (ms) => new Promise((resolve) => scheduler.setTimeout(resolve, ms));
		let number = 1;
		class Refusing {
			constructor() {
				void after(20).then(() => this.onopen?.({}));
			}
			send() {
				void after(20).then(() => this.onclose?.({ code: 4401, reason: 'unauthorized' }));
			}
			close() {}
		}
		const client = createDistributedClient({
			url: 'http://service/graphql',
			webSocket: Refusing,
			session: {
				getAuth: () => ({ accessToken: `ada-${number}` }),
				renew: async () => {
					await after(50);
					number += 1;
				}
			},
			fetch: async (_, { signal }) => {
				signal?.throwIfAborted();
				await after(50);
				return Response.json(wireFrame());
			},
			replica: { scheduler, random: () => 0 }
		});
		const watch = client.replica.watch(Todos, {}, { live: true });
		watch.subscribe(() => undefined);
		let shown = 0;
		for (let second = 0; second < 600; second += 1) {
			await scheduler.advance(SECOND);
			if (watch.get().data.todos !== undefined) shown += 1;
		}
		client.destroy();
		assert.ok(shown > 590, `the rows were on the screen for ${shown} of 600 s`);
	}
);

/* The copy of a user who is refused. */

/**
 * Ada has a copy on the disk, and a page at a service that takes `tokens.good(number)`
 * only. `tokens.renew()` is what the provider does: give the next token, or throw.
 */
async function pageWithTokens(tokens) {
	const world = new World();
	const before = world.open();
	for (const query of ['all', 'count']) before.render(query);
	await world.advance(SAVED);
	await before.close();

	let number = 1;
	const page = world.open({ offline: false });
	const { setTimeout, clearTimeout } = page.tab;
	const now = () => world.profile.clock.now();
	const client = createDistributedClient({
		url: 'http://service/graphql',
		onAuthError: () => undefined,
		session: {
			getAuth: () => ({ accessToken: `ada-${number}` }),
			renew: async () => {
				if (!world.online) throw new TypeError('Failed to fetch');
				tokens.renew(number + 1);
				number += 1;
			}
		},
		fetch: bounded(async (_, { body, headers }) => {
			await macrotask();
			if (!world.online) throw new TypeError('Failed to fetch');
			const token = Number(headers.authorization.slice('Bearer ada-'.length));
			if (!tokens.good(token)) return Response.json({ error: 'refused' }, { status: 401 });
			const [, query] = /^\w+ (\w+)/.exec(JSON.parse(body).query);
			return Response.json(world.service.answer('ada', query));
		}),
		replica: { scheduler: { now, setTimeout, clearTimeout }, random: () => 0 }
	});
	page.replica = client.replica;
	page.openOffline('ada');
	page.render('all');
	return { world, page, now };
}

/** What ada's next visit shows without a network. */
async function nextVisit(world) {
	world.online = false;
	const next = world.open({ user: 'ada' });
	next.render('all');
	await world.advance(SAVED);
	return json(next.shown('all').data);
}

for (const [when, closes] of [
	['at once', false],
	['also if the page is closed right after', true]
]) {
	test(
		`the copy of a user whose session is over is deleted ${when}: three tokens were refused and there is no fourth`,
		finding('new: the copy stays for the wait before the third renewal, and for good if the page closes'),
		async () => {
			const { world, page } = await pageWithTokens({
				good: () => false,
				renew(next) {
					if (next > 3) throw new Error('the session is over');
				}
			});
			await world.advance(SAVED);
			if (closes) await page.close();
			assert.equal(closes ? await nextVisit(world) : world.copy, closes ? '{}' : undefined);
		}
	);

	test(
		`the copy of a user whose session is over is deleted ${when}: each token was accepted, for 20 s`,
		finding('new: with tokens that live for less than 30 s the copy stays up to 30 s, and for good if the page closes'),
		async () => {
			let begun = 0;
			let over = false;
			let clock;
			const { world, page, now } = await pageWithTokens({
				good: () => !over && (clock === undefined || clock() - begun < 20 * SECOND),
				renew() {
					if (over) throw new Error('the session is over');
					begun = clock();
				}
			});
			clock = now;
			begun = now();
			for (let second = 0; second < 125; second += 1) {
				await world.advance(SECOND);
				void page.refresh('all');
			}
			// She is at work: what she sees is hers, and is stored.
			await world.advance(MINUTE);
			void page.refresh('all');
			await world.advance(SAVED);
			assert.match(json(page.shown('all').data), /ada\//);
			assert.equal(world.copy?.user, 'ada');

			over = true;
			void page.refresh('all');
			await world.advance(SAVED);
			if (closes) await page.close();
			assert.equal(closes ? await nextVisit(world) : world.copy, closes ? '{}' : undefined);
		}
	);
}

test(
	'a copy is not deleted because the network goes while a renewal waits',
	finding('new: the renewal is made when there is no network any more, and fails'),
	async () => {
		// The service is ill for a moment, and refuses two good tokens.
		const { world, page } = await pageWithTokens({ good: (token) => token > 3, renew: () => undefined });
		await arrive();
		world.online = false;
		await world.advance(MINUTE);
		world.online = true;
		page.tab.dispatch('online');
		await world.advance(MINUTE);
		assert.deepEqual([world.copy?.user, page.state.status], ['ada', 'on']);
	}
);

/* Who is signed in. */

/** A page of a list, at a service that names a user by the token that `takes` accepts. */
function accountPage({ session, takes = () => true }) {
	const scheduler = new FakeScheduler(arrive);
	const page = { scheduler, told: [], token: 'ada-1', renewals: 0, sent: 0 };
	page.client = createDistributedClient({
		url: 'http://service/graphql',
		onAuthError: (error) => void page.told.push(error.message),
		session: { getAuth: () => ({ accessToken: page.token }), ...session?.(page) },
		fetch: async (_, { headers, signal }) => {
			signal?.throwIfAborted();
			page.sent += 1;
			const token = headers.authorization.slice('Bearer '.length);
			if (!takes(token)) return Response.json({ error: 'refused' }, { status: 401 });
			const [user] = token.split('-');
			return Response.json(wireFrame({ rows: [{ id: user, title: user }], cacheScope: `cache:${user}` }));
		},
		replica: { scheduler, random: () => 0 }
	});
	page.watch = page.client.replica.watch(Todos, {}, { live: false });
	page.watch.subscribe(() => undefined);
	page.shown = () => page.watch.get().data.todos?.[0].title ?? page.watch.get().status;
	/** Seconds until `user` is shown, a minute at most. */
	page.until = async (user) => {
		await arrive();
		let seconds = 0;
		for (; page.shown() !== user && seconds < 60; seconds += 1) await scheduler.advance(SECOND);
		return seconds;
	};
	return page;
}

test(
	'who signs in, out and in again within seconds is not taken for a source that gives another credential each time',
	finding('new: the third user in a row sees an error, and onAuthError is told, if the client hears of them by invalidateAuthorization()'),
	async () => {
		const page = accountPage({});
		await page.scheduler.advance(MINUTE);
		const shown = [];
		for (const token of ['guest-1', 'ada-2', 'guest-2', 'bob-1']) {
			await page.scheduler.advance(3 * SECOND);
			page.token = token;
			page.client.invalidateAuthorization();
			await arrive();
			shown.push(page.shown());
		}
		assert.deepEqual([shown, page.told], [['guest', 'ada', 'guest', 'bob'], []]);
	}
);

test(
	'the next user does not wait for the renewals of the one before, which gave nothing new',
	finding('new: the first token of the next user counts as what the last renewal gave'),
	async () => {
		let notify;
		const page = accountPage({
			takes: (token) => token === 'bob-2',
			session: (own) => ({
				subscribe: (listener) => ((notify = listener), () => undefined),
				renew: async () => {
					own.renewals += 1;
					if (own.token === 'bob-1') own.token = 'bob-2';
				}
			})
		});
		await arrive();
		for (let times = 0; times < 5; times += 1) {
			void page.watch.refresh().catch(() => undefined);
			await arrive();
		}
		page.token = 'bob-1';
		notify();
		assert.equal(await page.until('bob'), 0);
	}
);

test(
	'who signs in is never kept waiting because others signed in and out before',
	finding('new: from the fifth sign-in within a minute the page waits up to 30 s with a good token'),
	async () => {
		let notify;
		const page = accountPage({
			session: (own) => ({
				getAuth: async () => {
					if (own.token === undefined) throw new Error('nobody is signed in');
					return { accessToken: own.token };
				},
				subscribe: (listener) => ((notify = listener), () => undefined)
			})
		});
		await arrive();
		const waited = [];
		for (let number = 0; number < 9; number += 1) {
			page.token = undefined;
			notify();
			await page.scheduler.advance(3 * SECOND);
			page.token = `user${number}-1`;
			notify();
			waited.push(await page.until(`user${number}`));
			await page.scheduler.advance(3 * SECOND);
		}
		assert.deepEqual(waited, Array(9).fill(0));
	}
);

test(
	'a source that gives another token each time, and tells of it, is not asked without end',
	finding('on the base too: a notification is not counted, so each one has the source asked again at once'),
	async () => {
		let notify;
		let asked = 0;
		accountPage({
			session: () => ({
				getAuth: async () => {
					asked += 1;
					if (asked > 2_000) return new Promise(() => undefined);
					if (asked > 1) queueMicrotask(() => notify());
					return { accessToken: `ada-${asked}` };
				},
				subscribe: (listener) => ((notify = listener), () => undefined)
			})
		});
		for (let turn = 0; turn < 200; turn += 1) await arrive();
		assert.ok(asked < 50, `asked ${asked} times while no time passed`);
	}
);

/* Streams that end or are lost, through the client and its socket. */

/**
 * A client with two live queries on one socket. `page.sockets` are those that were
 * opened; each has `end(operation, code)`, which ends a stream as the gateway does.
 */
function socketPage(names, { lasts } = {}) {
	const scheduler = new FakeScheduler(arrive);
	const page = { scheduler, version: 1, begun: [], sockets: [], requests: 0, late: 0 };
	const frame = (operationId, live) =>
		wireFrame({
			rows: [{ id: operationId, title: `v${page.version}` }],
			records: [
				{
					path: ['todos', '0'],
					model: 'TodoView',
					scopeToken: `record:${operationId}`,
					incarnation: '1',
					revision: String(page.version),
					tombstone: false
				}
			],
			operation: `${live ? 'live' : 'query'}:${operationId}`,
			position: String(page.version),
			snapshotScope: `snapshot:${operationId}`,
			...(live ? { live: { mode: 'resumable', reset: true } } : {})
		});
	class Socket {
		streams = new Map();
		constructor() {
			page.sockets.push(this);
			setImmediate(() => this.onopen?.({}));
			if (lasts) scheduler.setTimeout(() => this.lose(), lasts);
		}
		tell(message) {
			this.onmessage?.({ data: json(message) });
		}
		push(name) {
			for (const [id, other] of this.streams) {
				if (name === undefined || name === other) this.tell({ type: 'next', id, payload: frame(other, true) });
			}
		}
		lose() {
			this.streams.clear();
			this.onclose?.({ code: 1006 });
		}
		end(name, code) {
			for (const [id, other] of this.streams) {
				if (other !== name) continue;
				this.streams.delete(id);
				this.tell({ type: 'error', id, payload: [{ message: code, extensions: { code } }] });
			}
		}
		send(text) {
			const { type, id, payload } = JSON.parse(text);
			if (type === 'connection_init') setImmediate(() => this.tell({ type: 'connection_ack' }));
			if (type === 'complete') this.streams.delete(id);
			if (type !== 'subscribe') return;
			const name = /live:(\w+)/.exec(json(payload))[1];
			page.begun.push(name);
			this.streams.set(id, name);
			setImmediate(() => this.streams.has(id) && this.push(name));
		}
		close() {
			this.streams.clear();
		}
	}
	page.client = createDistributedClient({
		url: 'http://service/graphql',
		session: { getAuth: () => ({ accessToken: 'ada-1' }) },
		webSocket: Socket,
		fetch: async (_, { body }) => {
			page.requests += 1;
			if (page.late) await new Promise((resolve) => scheduler.setTimeout(resolve, page.late));
			return Response.json(frame(/query:(\w+)/.exec(body)[1], false));
		},
		replica: { scheduler, random: () => 0 }
	});
	page.watches = Object.fromEntries(
		names.map((name) => {
			const id = `query:${name}`;
			const live = `live:${name}`;
			const watch = page.client.replica.watch(
				{
					...Todos,
					id,
					document: `${Todos.document} # ${id}`,
					protocol: { ...Todos.protocol, operation: id },
					live: { ...Todos.live, id: live, document: `${Todos.live.document} # ${live}` },
					roots: Todos.roots.map((root) => ({ ...root, arguments: [], field: `todos_${name}` }))
				},
				{},
				{ live: true }
			);
			watch.subscribe(() => undefined);
			return [name, watch];
		})
	);
	page.shown = (name) => page.watches[name].get().data.todos?.[0].title;
	/** Something was committed: each open stream has a new frame. */
	page.commit = () => {
		page.version += 1;
		for (const socket of [...page.sockets]) socket.push();
	};
	return page;
}

// Both are codes with which the gateway ends one stream for a reason that passes
// (`LiveEnd::code()` in src/gateway/delivery/live_coordinator.rs).
for (const code of ['FRESHNESS_PENDING', 'AUTH_EXPIRED']) {
	test(
		`a stream that the gateway ended with ${code} is begun again while the page is at work`,
		finding('new: it is taken for refused for good, and only refresh(), another session or a new view begins it again'),
		async () => {
			const page = socketPage(['one', 'two']);
			await page.scheduler.advance(SECOND);
			assert.deepEqual(page.begun, ['one', 'two']);
			page.sockets[0].end('one', code);
			for (let seconds = 0; seconds < 600; seconds += 10) {
				page.commit();
				await page.scheduler.advance(10 * SECOND);
			}
			assert.equal(page.shown('two'), 'v61');
			assert.equal(page.shown('one'), 'v61');
		}
	);
}

test(
	'refresh() begins a refused stream again, also if the query is being asked for already',
	finding('new: the request it joins does not know of it, so the stream stays closed'),
	async () => {
		const page = socketPage(['one', 'two']);
		await page.scheduler.advance(SECOND);
		page.late = 300;
		void page.watches.one.refresh();
		await arrive();
		page.sockets[0].end('one', 'FORBIDDEN');
		await arrive();
		void page.watches.one.refresh();
		await page.scheduler.advance(MINUTE);
		assert.deepEqual(page.begun, ['one', 'two', 'one']);
	}
);

test(
	'a page whose socket is lost once a minute shows each change within five seconds',
	finding('new: a socket that was well for less than 90 s does not begin the delays again, so they grow to 30 s'),
	async () => {
		const page = socketPage(['one'], { lasts: MINUTE });
		let longest = 0;
		let behind = 0;
		for (let second = 0; second < 600; second += 1) {
			page.commit();
			await page.scheduler.advance(SECOND);
			behind = page.shown('one') === `v${page.version}` ? 0 : behind + 1;
			longest = Math.max(longest, behind);
		}
		assert.ok(longest <= 5, `what was shown was up to ${longest} s old`);
	}
);

/* Queries that stay incomplete, and queries that do not agree. */

const scalar = (field) => ({
	kind: 'scalar',
	responseKey: field,
	field,
	codec: field === 'id' ? 'ID' : 'String',
	nullable: false
});

/** Queries of one list. The last field of each is the one that can fail, in the first row. */
const FIELDS = { titles: ['id', 'title'], states: ['id', 'done'] };
const operation = (name) => ({
	...Todos,
	id: `query:${name}`,
	protocol: { ...Todos.protocol, operation: `query:${name}` },
	live: { ...Todos.live, id: `live:${name}` },
	roots: Todos.roots.map((root) => ({
		...root,
		selection: { ...root.selection, members: FIELDS[name].map(scalar) }
	}))
});

/**
 * A page at a server whose requests and streams answer as `page.http(name)` and
 * `page.stream(name)` say: `whole`, `partly` or, for a request, `503`. They list the rows
 * with the ids `page.members(name)`.
 */
function listPage(mode = 'snapshot') {
	const scheduler = new FakeScheduler(arrive);
	const page = {
		scheduler,
		position: 1,
		requests: [],
		streams: [],
		http: () => 'whole',
		stream: () => 'whole',
		/** How long a request takes, and a stream until its first frame, or until it comes `again`. */
		latency: { request: 100, stream: 10 }
	};
	page.members = () => ['1', '2'];
	page.rows = ['1', '2', '3'].map((id) => ({ id, title: `title ${id}`, done: 'no', revision: '1' }));
	const answer = (name, how, live) => {
		const fields = FIELDS[name];
		const rows = page.rows.filter(({ id }) => page.members(name).includes(id));
		const fails = (row, field) => how === 'partly' && row === 0 && field === fields.at(-1);
		const payload = wireFrame({
			rows: rows.map((row, at) =>
				Object.fromEntries(fields.map((field) => [field, fails(at, field) ? null : row[field]]))
			),
			records: rows.map(({ id, revision }, at) => ({
				path: ['todos', String(at)],
				model: 'TodoView',
				scopeToken: `record:${id}`,
				incarnation: '1',
				revision,
				tombstone: false
			})),
			operation: `${live ? 'live' : 'query'}:${name}`,
			position: String(page.position),
			snapshotScope: `snapshot:${name}`,
			indexesComparable: mode === 'resumable',
			...(live ? { live: { mode, reset: true } } : {})
		});
		if (how === 'partly') payload.errors = [{ message: 'it failed', path: ['todos', 0, fields.at(-1)] }];
		return payload;
	};
	page.replica = createDistributedReplica({
		scheduler,
		random: () => 0,
		transport: {
			async fetch({ artifact: { id } }) {
				const name = id.slice('query:'.length);
				page.requests.push(name);
				// A page that never comes to rest is stopped here.
				if (page.requests.length > 3000) return new Promise(() => undefined);
				await new Promise((resolve) => scheduler.setTimeout(resolve, page.latency.request));
				const how = page.http(name);
				if (how === '503') throw new GraphqlHttpError(503);
				return answer(name, how, false);
			},
			subscribe({ operationId }, observer) {
				const name = operationId.slice('live:'.length);
				const stream = { open: true, observer };
				stream.push = () => {
					if (stream.open) observer.next(answer(name, page.stream(name), true));
				};
				page.streams.push(stream);
				if (page.streams.length <= 3000) {
					scheduler.setTimeout(stream.push, page.latency.stream);
					if (page.latency.again) scheduler.setTimeout(stream.push, page.latency.again);
				}
				return () => (stream.open = false);
			}
		}
	});
	page.show = (name, live = true) => {
		const watch = page.replica.watch(operation(name), {}, { live });
		watch.subscribe(() => undefined);
		return watch;
	};
	/** Something was committed: every stream has a new frame. */
	page.commit = (change) => {
		page.position += 1;
		change(page.rows);
		for (const stream of [...page.streams]) stream.push();
	};
	page.state = (watch) => {
		const { status, complete, stale } = watch.get();
		return { status, complete, stale };
	};
	return page;
}

const WELL = { status: 'ready', complete: true, stale: false };

test(
	'a live query is asked for again if a frame that fails in part overtakes its first request',
	finding('on the base too: the answer is fenced by the frame, and nobody asks again'),
	async () => {
		const page = listPage();
		page.latency = { request: 3_000, stream: 200 };
		page.stream = () => 'partly';
		const watch = page.show('titles');
		await page.scheduler.advance(SECOND);
		page.stream = () => 'whole';
		await page.scheduler.advance(TEN_MINUTES);
		assert.deepEqual(page.state(watch), WELL);
	}
);

test(
	'a live query is asked for again if the request after a frame that fails in part gets a 503',
	finding('on the base too: only an answer that is not whole has it asked for again, not a request that fails'),
	async () => {
		const page = listPage();
		const watch = page.show('titles');
		await page.scheduler.advance(SECOND);
		page.stream = () => 'partly';
		page.http = () => '503';
		page.commit((rows) => Object.assign(rows[0], { title: 'edited', revision: '2' }));
		await page.scheduler.advance(3 * SECOND);
		page.stream = () => 'whole';
		page.http = () => 'whole';
		await page.scheduler.advance(TEN_MINUTES);
		assert.deepEqual(page.state(watch), WELL);
	}
);

test(
	'a live query and another one of its list do not ask for each other without end, if the service gives them other rows',
	finding('new: each stream that is begun anew has both asked for again, without a pause'),
	async () => {
		const page = listPage();
		page.latency = { request: 10, stream: 100 };
		page.members = (name) => (name === 'titles' ? ['1', '2'] : ['2', '3']);
		page.show('titles');
		await page.scheduler.advance(SECOND);
		page.show('states', false);
		await page.scheduler.advance(TEN_MINUTES);
		const counts = { requests: page.requests.length, streams: page.streams.length };
		assert.ok(counts.requests + counts.streams < 100, `in ten minutes, and nothing changed: ${json(counts)}`);
	}
);

test(
	'nor if the frames of the live one fail in part, and each stream begins with two of them',
	finding('new: the second frame has the stream begun anew at once, and the other query asked for again'),
	async () => {
		const page = listPage();
		page.latency = { request: 20, stream: 100, again: 150 };
		page.stream = () => 'partly';
		page.show('titles');
		await page.scheduler.advance(10);
		page.show('states', false);
		await page.scheduler.advance(TEN_MINUTES);
		const counts = { requests: page.requests.length, streams: page.streams.length };
		assert.ok(counts.requests + counts.streams < 200, `in ten minutes, and nothing changed: ${json(counts)}`);
	}
);

test(
	'who reads a live query hears that its stream was refused, also if that came before the first answer',
	finding('new: the answer clears the error, so the query is ready without one, and only `live` says that no change will come'),
	async () => {
		const page = listPage();
		page.latency = { request: 500, stream: MINUTE };
		const watch = page.show('titles');
		await page.scheduler.advance(100);
		page.streams[0].observer.error(new GraphqlWsError('FORBIDDEN', false));
		await page.scheduler.advance(5 * SECOND);
		// On the base the answer has it begun again, and refused again.
		for (const stream of page.streams.slice(1)) {
			if (stream.open) stream.observer.error(new GraphqlWsError('FORBIDDEN', false));
		}
		await arrive();
		assert.deepEqual([watch.get().live, watch.get().status], ['error', 'error']);
	}
);
