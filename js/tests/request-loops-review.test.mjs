/**
 * What the review of PR #664 (two request loops) found. Each test states the rule it
 * expects, and is skipped with the name of its finding; `REVIEW=1` runs them all:
 *
 *     REVIEW=1 node --experimental-websocket --test tests/request-loops-review.test.mjs
 *
 * Findings that say "new" or "wider" fail with the pull request (c1a954bce) and pass on
 * the commit it is based on (534c44d78). The others fail on both.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedClient } from '../dist/client.js';
import { createDistributedReplica, createReplicaCommandRuntime } from '../dist/replica/index.js';
import { FakeScheduler } from './fixtures/game-harness.mjs';
import { clientPage } from './fixtures/offline-client.mjs';
import { SAVED, World } from './fixtures/offline-world.mjs';
import {
	COMMAND_SCHEMA_HASH,
	TOKEN_CACHE_SCOPE,
	commandArtifact,
	commandId
} from './fixtures/replica-commands.mjs';
import { Todo, Todos, wireFrame } from './fixtures/replica-todos.mjs';

const finding = (name) => ({ skip: process.env.REVIEW ? false : name });

/** Let everything arrive that does not wait for a timer of the page. */
async function arrive() {
	for (let turn = 0; turn < 20; turn += 1) await new Promise((resolve) => setImmediate(resolve));
}

const MINUTE = 60_000;
const TEN_MINUTES = 10 * MINUTE;

/* The wait before a renewal. */

/**
 * A session source of a page on which nobody is signed in: `getAuth` rejects until
 * `signIn(token)`, which notifies the client. `renew` is the test's, or there is none.
 */
function signedOut(renew) {
	const source = { token: undefined, notify: () => undefined, renewals: 0 };
	source.signIn = (token) => {
		source.token = token;
		source.notify();
	};
	source.session = {
		getAuth: async () => {
			if (source.token === undefined) throw new Error('nobody is signed in');
			return { accessToken: source.token };
		},
		subscribe: (listener) => {
			source.notify = listener;
			return () => undefined;
		},
		...(renew === undefined
			? {}
			: {
					renew: async () => {
						source.renewals += 1;
						await renew(source);
					}
				})
	};
	return source;
}

/** A page of a list at a server that takes the token of `userOf(token)`, and no other. */
function bearerPage(session, userOf) {
	const scheduler = new FakeScheduler(arrive);
	const page = { scheduler, sent: [] };
	page.client = createDistributedClient({
		url: 'http://service/graphql',
		session,
		onAuthError: () => undefined,
		fetch: async (_, { body, headers, signal }) => {
			signal?.throwIfAborted();
			const { query } = JSON.parse(body);
			const token = headers.authorization.slice('Bearer '.length);
			page.sent.push({ query, token, at: scheduler.time });
			// A page that never comes to rest is stopped here, until somebody else signs in.
			const whose = token.split('-')[0];
			if (page.sent.filter((other) => other.token.startsWith(whose)).length > 200) {
				return new Promise(() => undefined);
			}
			const user = userOf(token);
			if (user === undefined) return Response.json({ error: 'refused' }, { status: 401 });
			if (query.startsWith('mutation')) return Response.json({ data: { ran: user } });
			const rows = [{ id: `${user}-1`, title: `${user}/todo` }];
			return Response.json(wireFrame({ rows, cacheScope: `cache:${user}` }));
		},
		replica: { scheduler, random: () => 0 }
	});
	page.watch = page.client.replica.watch(Todos, {}, { live: false });
	page.watch.subscribe(() => undefined);
	return page;
}

/** How long somebody was at the sign-in page: `getAuth` is asked less and less meanwhile. */
const AT_SIGN_IN = 95_000;

test(
	'who signs in with a token that is refused, where there is no renewal, is told at once',
	finding('new: the delays of getAuth hold up a renewal that does not exist'),
	async () => {
		const source = signedOut();
		const page = bearerPage(source.session, () => undefined);
		await page.scheduler.advance(AT_SIGN_IN);
		source.signIn('ada-1');
		await arrive();
		assert.equal(page.sent.length, 1);
		const { status, errors } = page.watch.get();
		assert.deepEqual([status, errors[0]?.extensions?.code], ['error', 'UNAUTHENTICATED']);
	}
);

test(
	'the first renewal after a sign-in is made at once',
	finding('new: the delays of getAuth hold up the first renewal'),
	async () => {
		const source = signedOut((own) => void (own.token = 'ada-2'));
		const page = bearerPage(source.session, (token) => (token === 'ada-2' ? 'ada' : undefined));
		await page.scheduler.advance(AT_SIGN_IN);
		source.signIn('ada-1');
		await arrive();
		assert.equal(source.renewals, 1);
		assert.equal(page.watch.get().status, 'ready');
	}
);

test(
	'nor does the next user of a page wait for the renewals of the one before',
	finding('new: the delays outlive the user they are about'),
	async () => {
		const source = signedOut((own) => {
			const [user, number] = own.token.split('-');
			own.token = `${user}-${Number(number) + 1}`;
		});
		// Every token of ada's is refused, and the first one of bob's has expired.
		const page = bearerPage(source.session, (token) => (token === 'bob-2' ? 'bob' : undefined));
		source.signIn('ada-1');
		await page.scheduler.advance(AT_SIGN_IN);
		source.signIn('bob-1');
		await arrive();
		assert.equal(page.watch.get().data.todos?.[0].title, 'bob/todo');
	}
);

test(
	'a command does not wait for a renewal once there is a good token',
	finding('new: a token from elsewhere does not end the wait'),
	async () => {
		const source = signedOut((own) => void (own.token = 'ada-2'));
		const page = bearerPage(source.session, (token) => (token === 'ada-1' ? undefined : 'ada'));
		await page.scheduler.advance(AT_SIGN_IN);
		source.signIn('ada-1');
		let ran;
		const command = { operation: 'mutation', document: 'mutation M { m }', variables: {}, contractId: 'c' };
		void page.client.transport.dispatch(command).then(({ data }) => (ran = data?.ran));
		await arrive();
		// Another tab of hers has renewed the token, and this one hears of it.
		source.signIn('ada-9');
		await arrive();
		assert.equal(page.watch.get().status, 'ready', 'the queries have it');
		assert.equal(ran, 'ada');
	}
);

for (const act of ['refresh()', 'invalidateAuthorization()']) {
	test(
		`${act} asks at once, also while a renewal waits`,
		finding('new: nothing that the application or the user does ends the wait'),
		async () => {
			const source = signedOut((own) => void (own.token = 'ada-2'));
			const page = bearerPage(source.session, (token) => (token === 'ada-2' ? 'ada' : undefined));
			await page.scheduler.advance(AT_SIGN_IN);
			source.signIn('ada-1');
			await arrive();
			if (act === 'refresh()') void page.watch.refresh();
			else page.client.invalidateAuthorization();
			await arrive();
			assert.equal(source.renewals, 1);
			assert.equal(page.watch.get().status, 'ready');
		}
	);
}

test(
	'a client that is destroyed while a renewal waits leaves no command open',
	finding('new: what waits is settled up to 30 s after destroy()'),
	async () => {
		const source = signedOut((own) => void (own.token = 'ada-2'));
		const page = bearerPage(source.session, () => undefined);
		await page.scheduler.advance(AT_SIGN_IN);
		source.signIn('ada-1');
		let settled = false;
		const command = { operation: 'mutation', document: 'mutation M { m }', variables: {}, contractId: 'c' };
		const settle = () => (settled = true);
		void page.client.transport.dispatch(command).then(settle, settle);
		await arrive();
		page.client.destroy();
		await arrive();
		assert.ok(settled);
	}
);

test(
	'a command that is refused is not shown as done for as long as a renewal waits',
	finding('new: a command that fails in the end is on the screen for up to 30 s'),
	async () => {
		const source = signedOut((own) => void (own.token = 'ada-2'));
		const scheduler = new FakeScheduler(arrive);
		const artifact = commandArtifact({ model: Todo });
		let good = 'ada-1';
		const client = createDistributedClient({
			url: 'http://service/graphql',
			session: source.session,
			onAuthError: () => undefined,
			fetch: async (_, { headers, signal }) => {
				signal?.throwIfAborted();
				return headers.authorization === `Bearer ${good}`
					? Response.json(wireFrame({ schemaHash: COMMAND_SCHEMA_HASH, cacheScope: TOKEN_CACHE_SCOPE }))
					: Response.json({ error: 'refused' }, { status: 401 });
			},
			createCommands: (replica, transport) =>
				createReplicaCommandRuntime(replica, transport, { run: artifact }),
			replica: { scheduler, random: () => 0 }
		});
		const query = { ...Todos, protocol: { ...Todos.protocol, schemaHash: COMMAND_SCHEMA_HASH } };
		const watch = client.replica.watch(query, {}, { live: false });
		watch.subscribe(() => undefined);
		const title = () => watch.get().data.todos?.[0].title;
		await scheduler.advance(AT_SIGN_IN);
		source.signIn('ada-1');
		await arrive();
		assert.equal(title(), 'one');

		// Her token expires, and she edits the row.
		good = 'ada-2';
		let code;
		client.commands
			.run({ id: 'todo-1', title: 'edited' }, { commandId: commandId(1) })
			.catch((error) => (code = error.code));
		await arrive();
		// Once the renewal is made the command fails in any case: its session is over.
		assert.equal(code, 'REPLICA_COMMAND_SCOPE_INVALIDATED');
		assert.equal(title(), 'one');
	}
);

test(
	'a command of the user before is not run as the next one',
	finding('wider with this: what waited is sent with whatever token there is; on the base while renew() runs'),
	async () => {
		const source = signedOut((own) => void (own.token = 'ada-2'));
		const page = bearerPage(source.session, (token) =>
			token === 'ada-1' ? undefined : token.split('-')[0]
		);
		await page.scheduler.advance(AT_SIGN_IN);
		source.signIn('ada-1');
		let ran;
		const command = { operation: 'mutation', document: 'mutation M { m }', variables: {}, contractId: 'c' };
		void page.client.transport.dispatch(command).then(({ data }) => (ran = data?.ran));
		await page.scheduler.advance(1_000);
		source.signIn('bob-1');
		await page.scheduler.advance(MINUTE);
		assert.notEqual(ran, 'bob', "ada's command");
	}
);

test(
	'the rows of a user whom the service refuses go at once, not after the wait',
	finding('new: what a refused credential showed stays for up to 30 s'),
	async () => {
		let blocked = false;
		const source = signedOut((own) => void (own.token = `ada-${Number(own.token.slice(4)) + 1}`));
		const page = bearerPage(source.session, () => (blocked ? undefined : 'ada'));
		await page.scheduler.advance(AT_SIGN_IN);
		source.signIn('ada-1');
		await arrive();
		assert.equal(page.watch.get().data.todos[0].title, 'ada/todo');
		blocked = true;
		void page.watch.refresh();
		await arrive();
		assert.equal(page.watch.get().data.todos, undefined);
	}
);

/**
 * Ada has a copy on the disk. She comes back to the page, signs in after a while, and
 * sees her list. Then her session is over: the service refuses her, and the provider
 * renews nothing.
 */
async function refusedWithCopy() {
	const world = new World();
	const before = world.open();
	for (const query of ['all', 'count']) before.render(query);
	await world.advance(SAVED);
	await before.close();

	const source = signedOut(() => {
		throw new Error('the session is over');
	});
	let blocked = false;
	const { page } = clientPage(world, {
		session: source.session,
		answer: () => (blocked ? Response.json({ error: 'blocked' }, { status: 401 }) : undefined)
	});
	page.openOffline('ada');
	page.render('all');
	await world.advance(AT_SIGN_IN);
	source.signIn('ada-1');
	await world.advance(SAVED);
	assert.match(JSON.stringify(page.shown('all').data), /ada\//);
	assert.deepEqual([world.copy?.user, world.stored.length], ['ada', 2]);

	blocked = true;
	void page.refresh('all');
	await world.advance(SAVED);
	return { world, page };
}

test(
	'the copy of a user who is refused, and has no other token, is deleted at once',
	finding('new: a refusal deletes the copy up to 30 s late'),
	async () => {
		const { world, page } = await refusedWithCopy();
		assert.deepEqual([world.copy, world.stored.length], [undefined, 0]);
		assert.deepEqual([page.state.status, page.state.reason], ['off', 'refused']);
	}
);

test(
	'nor is it there for the next visit if the page is closed meanwhile',
	finding('new: a page that is closed in the wait never deletes the copy'),
	async () => {
		const { world, page } = await refusedWithCopy();
		await page.close();
		world.online = false;
		const next = world.open({ user: 'ada' });
		next.render('all');
		await world.advance(SAVED);
		assert.equal(JSON.stringify(next.shown('all').data), '{}');
	}
);

test(
	'nor does it come on the screen after the refusal, when the network goes',
	finding('new: the copy is shown to a refused user during the wait'),
	async () => {
		const { world, page } = await refusedWithCopy();
		world.online = false;
		page.render('count');
		await world.advance(SAVED);
		assert.equal(JSON.stringify(page.shown('count').data), '{}');
	}
);

/* A live query of which a part fails. */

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
 * `page.stream(name)` say: `whole`, `partly`, `invalid` or, for a stream, `silent`.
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
		/** How long a request takes, and a stream until its first frame. */
		latency: { request: 100, stream: 10 }
	};
	page.rows = ['1', '2'].map((id) => ({ id, title: `title ${id}`, done: 'no', revision: '1' }));
	const answer = (name, how, live) => {
		const fields = FIELDS[name];
		const fails = (row, field) => how === 'partly' && row === 0 && field === fields.at(-1);
		const payload = wireFrame({
			rows: page.rows.map((row, at) =>
				Object.fromEntries(fields.map((field) => [field, fails(at, field) ? null : row[field]]))
			),
			records: page.rows.map(({ id, revision }, at) => ({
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
		if (how === 'invalid') payload.errors = [{ message: 'it failed' }];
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
				if (page.requests.length > 300) return new Promise(() => undefined);
				await new Promise((resolve) => scheduler.setTimeout(resolve, page.latency.request));
				return answer(name, page.http(name), false);
			},
			subscribe({ operationId }, observer) {
				const name = operationId.slice('live:'.length);
				const stream = { open: true };
				stream.push = () => {
					for (const how of [page.stream(name)].flat()) {
						if (stream.open && how !== 'silent') observer.next(answer(name, how, true));
					}
				};
				page.streams.push(stream);
				if (page.streams.length <= 300) scheduler.setTimeout(stream.push, page.latency.stream);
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
	page.ids = (watch) => watch.get().data.todos?.map(({ id }) => id).join();
	return page;
}

test(
	'a row whose frame partly failed for a moment does not stay as it was before',
	finding('new: a momentary failure of a frame leaves an old value on the screen'),
	async () => {
		const page = listPage('resumable');
		const watch = page.show('titles');
		await page.scheduler.advance(1_000);
		page.stream = () => 'partly';
		page.commit((rows) => Object.assign(rows[0], { title: 'edited', revision: '2' }));
		// The server is well again, and nothing else is committed: there is no other frame.
		page.stream = () => 'whole';
		await page.scheduler.advance(TEN_MINUTES);
		const { data, status } = watch.get();
		assert.deepEqual([status, data.todos[0]?.title], ['ready', 'edited']);
	}
);

test(
	'rows that come after a partial failure are shown, beside another query of the list',
	finding('new: a live query misses every later row, and says it is ready'),
	async () => {
		const page = listPage('snapshot');
		page.stream = () => 'partly';
		const live = page.show('titles');
		await page.scheduler.advance(1_000);
		page.show('states', false);
		await page.scheduler.advance(1_000);
		const add = (id) =>
			page.commit((rows) => rows.push({ id, title: `title ${id}`, done: 'no', revision: '1' }));
		add('3');
		await page.scheduler.advance(MINUTE);
		// The failure is over, and each frame is whole from now on.
		page.stream = () => 'whole';
		add('4');
		await page.scheduler.advance(TEN_MINUTES);
		assert.equal(live.get().status, 'ready');
		assert.equal(page.ids(live), '1,2,3,4');
	}
);

test(
	'a query whose stream has gone silent is asked for when another shows that it lacks a row',
	finding('new: a flawed frame has its query trust a stream that is dead'),
	async () => {
		const page = listPage('resumable');
		page.stream = () => 'partly';
		const live = page.show('states');
		await page.scheduler.advance(1_000);
		page.stream = () => 'silent';
		page.commit((rows) => rows.push({ id: '3', title: 'title 3', done: 'no', revision: '1' }));
		const other = page.show('titles', false);
		await page.scheduler.advance(1_000);
		void other.refresh();
		await page.scheduler.advance(TEN_MINUTES);
		assert.equal(page.ids(other), '1,2,3');
		assert.equal(page.ids(live), '1,2,3');
	}
);

/* What was there before, and still is. */

test(
	'a live query shows a new row beside another query of the list that was shown later',
	finding('on the base too: a live query misses every later row, and says it is ready'),
	async () => {
		const page = listPage('snapshot');
		const live = page.show('titles');
		await page.scheduler.advance(1_000);
		page.show('states', false);
		await page.scheduler.advance(1_000);
		page.commit((rows) => rows.push({ id: '3', title: 'title 3', done: 'no', revision: '1' }));
		await page.scheduler.advance(TEN_MINUTES);
		assert.equal(live.get().status, 'ready');
		assert.equal(page.ids(live), '1,2,3');
	}
);

for (const live of [false, true]) {
	test(
		'two queries of a list of which one partly fails are not asked for without end ' +
			(live ? '(live, and no socket is answered)' : '(not live)'),
		finding('on the base too: a partial answer to one query has the other ask, and so on'),
		async () => {
			const page = listPage('snapshot');
			page.stream = () => 'silent';
			page.http = (name) => (name === 'states' ? 'partly' : 'whole');
			for (const name of ['titles', 'states']) page.show(name, live);
			await page.scheduler.advance(TEN_MINUTES);
			assert.ok(page.requests.length <= 2 * 24, `${page.requests.length} requests`);
		}
	);
}

for (const first of ['partly', 'whole']) {
	test(
		`a stream of which the first frame is ${first === 'whole' ? 'whole' : 'partly failed'} ` +
			'and the second invalid does not begin without end',
		finding(
			first === 'whole'
				? 'on the base too: only a first frame that is invalid is told apart'
				: 'on the base too, and not fixed: an invalid frame clears what a partly failed one set'
		),
		async () => {
			const page = listPage('resumable');
			page.latency = { request: 10, stream: 100 };
			page.stream = () => [first, 'invalid'];
			page.show('titles');
			await page.scheduler.advance(TEN_MINUTES);
			assert.ok(page.streams.length <= 46, `${page.streams.length} streams`);
		}
	);
}

test(
	'a query is asked for 46 times in ten minutes at most, whatever the service refuses',
	finding('the stated bound: 76 requests if tokens are accepted for 37 s and then five are refused'),
	async () => {
		const scheduler = new FakeScheduler(arrive);
		const frame = wireFrame({ operation: 'live:todos', live: { mode: 'resumable', reset: true } });
		const open = new Set();
		let token = 1;
		let accepted;
		let requests = 0;
		const refused = new Set();
		let inARow = 0;
		/** Five tokens in a row are refused, the one that expired among them. */
		const refuses = (bearer) => {
			if (bearer === accepted) return false;
			if (refused.has(bearer)) return true;
			if (inARow < 5) {
				inARow += 1;
				refused.add(bearer);
				return true;
			}
			accepted = bearer;
			scheduler.setTimeout(() => {
				refused.add(accepted);
				accepted = undefined;
				inARow = 1;
				for (const socket of [...open]) socket.onclose?.({ code: 4401 });
			}, 37_500);
			return false;
		};
		class Socket {
			constructor() {
				open.add(this);
				setImmediate(() => this.onopen?.({}));
			}
			send(text) {
				const { type, id, payload } = JSON.parse(text);
				const say = (message) => this.onmessage?.({ data: JSON.stringify(message) });
				setImmediate(() => {
					if (type === 'subscribe') say({ type: 'next', id, payload: frame });
					if (type !== 'connection_init') return;
					if (refuses(Number(payload.accessToken))) this.onclose?.({ code: 4401 });
					else say({ type: 'connection_ack' });
				});
			}
			close() {
				open.delete(this);
			}
		}
		const client = createDistributedClient({
			url: 'http://service/graphql',
			webSocket: Socket,
			onAuthError: () => undefined,
			session: {
				getAuth: () => ({ accessToken: String(token) }),
				renew: async () => void (token += 1)
			},
			fetch: async (_, { headers, signal }) => {
				signal?.throwIfAborted();
				requests += 1;
				return refuses(Number(headers.authorization.slice('Bearer '.length)))
					? Response.json({ error: 'refused' }, { status: 401 })
					: Response.json(wireFrame());
			},
			replica: { scheduler, random: () => 1 - Number.EPSILON }
		});
		client.replica.watch(Todos, {}, { live: true }).subscribe(() => undefined);
		await scheduler.advance(TEN_MINUTES);
		client.destroy();
		assert.ok(requests <= 46, `${requests} requests`);
	}
);

test(
	'with an offline store too a query is asked for 46 times in ten minutes at most',
	finding('on the base too, without a bound there: each renewal begins the schedule of the store anew'),
	async () => {
		const world = new World();
		const now = () => world.profile.clock.time;
		let token = 1;
		let renewed = now();
		let sent = 0;
		const { page } = clientPage(world, {
			random: () => 1 - Number.EPSILON,
			session: {
				getAuth: () => ({ accessToken: `ada-${token}` }),
				renew: async () => {
					token += 1;
					renewed = now();
				}
			},
			answer: async () => {
				sent += 1;
				if (sent > 300) return new Promise(() => undefined);
				// Most requests are lost, and one in a while is refused.
				if (now() - renewed < 7_900) throw new TypeError('Failed to fetch');
				return Response.json({ error: 'refused' }, { status: 401 });
			}
		});
		page.openOffline('ada');
		page.render('all');
		await world.advance(TEN_MINUTES);
		// What is sent for a session that is over is given up, and not counted.
		assert.ok(sent - token <= 46, `${sent - token} requests`);
	}
);
