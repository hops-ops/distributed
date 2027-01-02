/**
 * While a new version is rolled out, two servers answer one page. If the change gives a
 * session another scope, each answer of the one contradicts those of the other, and a
 * client cannot make them agree. So the page asks with pauses, and shows data meanwhile.
 *
 * Four of them are from the review of #666 (K1, K3, K4 and K5 there).
 */
import assert from 'node:assert/strict';
import test from 'node:test';
import { random } from './fixtures/cache-engine-random.mjs';
import { macrotask } from './fixtures/fake-browser.mjs';
import { clientPage } from './fixtures/offline-client.mjs';
import { NOT_STORED, SAVED, STORED, World, artifact } from './fixtures/offline-world.mjs';
import { Todos, scripted, wireFrame } from './fixtures/replica-todos.mjs';

/** How long an answer takes. */
const TRIP = 20;
const SECOND = 1_000;
const MINUTE = 60 * SECOND;

/**
 * A page before an old and a new server. `route(query)` names the one that answers a
 * request, and `streams` the one that a socket is with. `asked` has each request: when it
 * was sent, for what, and by whom it was answered.
 */
function rollout(t, route, { streams = () => 'new', ...options } = {}) {
	const world = new World();
	const { service } = world;
	const { clock } = world.profile;
	const { scope } = service;
	const asked = [];
	const opened = [];
	let server;
	service.scope = (user) => {
		const now = scope.call(service, user);
		return { ...now, cacheScope: `${now.cacheScope}:${server}` };
	};
	const { page, client, sockets } = clientPage(world, {
		answer: async (query, body) => {
			const one = { at: clock.now(), query, named: body.extensions?.gatewayFreshness?.cacheScope };
			asked.push(one);
			await new Promise((resolve) => clock.setTimeout(resolve, TRIP));
			one.server = server = route(query, one);
			if (world.session === null) return undefined;
			return service.refuses?.(one) ?? Response.json(service.answer(world.session, query));
		},
		begins: (push) => {
			opened.push(clock.now());
			server = streams();
			push();
		},
		...options
	});
	t.after(() => page.kill());
	return {
		world,
		page,
		client,
		asked,
		/** What the page asks for in this time. */
		async after(ms) {
			const before = [asked.length, opened.length];
			await world.advance(ms);
			return [asked.length - before[0], opened.length - before[1]];
		},
		/** The socket is lost, and the page opens another one. */
		lose: () => sockets.at(-1).onclose({ code: 1006 }),
		/** Whether each query on screen has all its rows. */
		get complete() {
			return page.queries.map((query) => page.shown(query).complete);
		},
		get scope() {
			return page.replica.scope?.cacheScope.split(':').at(-1);
		}
	};
}

/** Each request gets to the other server than the one before. */
const inTurn = () => {
	let count = 0;
	return () => ((count += 1) % 2 === 1 ? 'old' : 'new');
};

test('a page with one query asks once if it is asked to, whatever server answers', async (t) => {
	const one = rollout(t, inTurn());
	one.page.render('all');
	await one.after(SAVED);
	void one.page.refresh('all');
	assert.deepEqual(await one.after(10 * MINUTE), [1, 0]);
	assert.deepEqual(one.complete, [true]);
	assert.equal(one.scope, 'new');
});

test('a page with two queries has both soon, and asks no more, if two servers answer in turn', async (t) => {
	const one = rollout(t, inTurn());
	one.page.render('all');
	one.page.render('secrets');
	await one.after(2 * SECOND);
	assert.deepEqual(one.complete, [true, true]);
	assert.ok(one.asked.length <= 5, `${one.asked.length} requests`);
	assert.deepEqual(await one.after(10 * MINUTE), [0, 0]);
});

test('a page whose sockets get to another server than its requests has all rows, and asks a few times a minute', async (t) => {
	let server = 'old';
	const one = rollout(t, () => server);
	one.page.render('all', { live: true });
	one.page.render('secrets');
	await one.after(SECOND);
	const shown = [];
	for (const query of one.page.queries) {
		one.page.watch(query).subscribe(({ complete }) => shown.push(complete));
	}
	const [requests, streams] = await one.after(10 * MINUTE);
	assert.ok(requests <= 30 && streams <= 30, `${requests} requests and ${streams} streams`);
	assert.ok(shown.every(Boolean), 'rows went away');
	assert.equal(one.scope, 'old');
	// It says that it hears of no change.
	assert.equal(one.page.shown('all').live, 'reconnecting');

	server = 'new';
	await one.after(2 * MINUTE);
	assert.deepEqual(one.complete, [true, true]);
	assert.equal(one.scope, 'new');
	assert.equal(one.page.shown('all').live, 'active');
	assert.deepEqual(await one.after(10 * MINUTE), [0, 0]);
});

test('and that has all rows again soon if only its sockets get to the other one, from now on', async (t) => {
	let sockets = 'old';
	const one = rollout(t, () => 'old', { streams: () => sockets });
	one.page.render('all', { live: true });
	one.page.render('secrets');
	await one.after(SECOND);
	assert.equal(one.page.shown('all').live, 'active');
	sockets = 'new';
	one.lose();
	await one.after(2 * SECOND);
	assert.deepEqual([one.scope, ...one.complete], ['old', true, true]);
	assert.equal(one.page.shown('all').live, 'reconnecting');
});

/*
 * A service that is built with the gateway reads the scope that a page names with each
 * request, and refuses another one, without saying which it is now
 * (`GraphqlEngine::prepare_read`, `DeliveryError::ScopeChanged`).
 */
const SCOPE_CHANGED = { message: 'ScopeChanged', extensions: { code: 'FRESHNESS_SCOPE_CHANGED' } };
const gateway = (one) => {
	const { service } = one.world;
	service.refuses = ({ named, server }) =>
		named === undefined || named.endsWith(`:${server}`)
			? undefined
			: Response.json({ data: null, errors: [SCOPE_CHANGED] });
	/** Generated for such a service, a query has the protocol that the page names too. */
	return (query, live = false) => {
		const plain = artifact(query, one.page.schema);
		const protocol = { ...plain.protocol, protocolHash: `sha256:${'5'.repeat(64)}` };
		return one.page.replica.watch({ ...plain, protocol }, {}, { live });
	};
};

test('a page is answered again after its session has got another scope, if the service reads what the page names with a request', async (t) => {
	let server = 'old';
	const one = rollout(t, () => server);
	const watches = ['all', 'secrets'].map((query) => gateway(one)(query));
	await one.after(SAVED);
	assert.ok(watches.every((watch) => watch.get().complete));

	server = 'new';
	const before = one.asked.length;
	void watches[0].refresh();
	await one.after(SAVED);
	for (const watch of watches) assert.deepEqual([watch.get().complete, watch.get().errors], [true, []]);
	assert.equal(one.scope, 'new');
	// The one that was refused, the same without a name, and the other query.
	assert.deepEqual(
		one.asked.slice(before).map(({ query, named }) => [query, named?.split(':').at(-1)]),
		[['all', 'old'], ['all', undefined], ['secrets', 'new']]
	);
	assert.deepEqual(await one.after(10 * MINUTE), [0, 0]);
});

test('a request that names no scope, and is refused all the same, is not sent again', async (t) => {
	const one = rollout(t, () => 'new');
	const watch = gateway(one)('all');
	await one.after(SAVED);
	one.world.service.refuses = () => Response.json({ data: null, errors: [SCOPE_CHANGED] });
	void watch.refresh();
	assert.deepEqual(await one.after(10 * MINUTE), [2, 0]);
	assert.deepEqual([watch.get().complete, watch.get().errors.length], [true, 1]);
});

test('and so is a live query, whether a request or its stream is refused first', async () => {
	for (const first of ['request', 'stream']) {
		const { replica, scheduler, fetches, subscriptions } = scripted();
		const protocol = { ...Todos.protocol, protocolHash: `sha256:${'5'.repeat(64)}` };
		const watch = replica.watch({ ...Todos, protocol }, {}, { live: true });
		const names = ({ request }) => request.extensions.gatewayFreshness?.cacheScope;
		await macrotask();
		fetches[0].resolve(wireFrame({ cacheScope: 'cache:a' }));
		await macrotask();
		subscriptions[0].observer.error(Object.assign(new Error(), { retryable: true }));
		await scheduler.advance(SECOND);
		assert.deepEqual([fetches[1], subscriptions[1]].map(names), ['cache:a', 'cache:a']);
		if (first === 'request') {
			fetches[1].resolve({ data: null, errors: [SCOPE_CHANGED] });
			await macrotask();
		} else {
			fetches[1].resolve(wireFrame({ cacheScope: 'cache:a' }));
			await macrotask();
			// As the service does: a frame, and then the stream is complete.
			subscriptions[1].observer.next({ data: null, errors: [SCOPE_CHANGED] });
			subscriptions[1].observer.complete();
			assert.deepEqual([watch.get().live, watch.get().errors], ['reconnecting', []]);
			assert.deepEqual([fetches.length, subscriptions.length], [2, 2], 'not without a pause');
			await scheduler.advance(2 * SECOND);
			assert.equal(names(subscriptions[2]), undefined);
		}
		assert.equal(names(fetches[2]), undefined);
		fetches.at(-1).resolve(wireFrame({ cacheScope: 'cache:b' }));
		await macrotask();
		assert.equal(names(subscriptions.at(-1)), 'cache:b');
		assert.deepEqual([watch.get().complete, watch.get().live], [true, 'active']);
	}
});

test('a page with many queries has all of them soon, and asks no more, if any server answers', async (t) => {
	const queries = [...STORED, ...NOT_STORED];
	for (let seed = 1; seed <= 30; seed += 1) {
		const next = random(seed);
		const one = rollout(t, () => (next() < 0.5 ? 'old' : 'new'));
		for (const query of queries) one.page.render(query);
		await one.after(2 * MINUTE);
		assert.ok(one.complete.every(Boolean), `seed ${seed}: ${one.complete}`);
		assert.ok(one.asked.length <= 60, `seed ${seed}: ${one.asked.length} requests`);
		assert.deepEqual(await one.after(10 * MINUTE), [0, 0]);
	}
});

test('an answer that a page leaves is asked for again after 1, 2, 4, 8, 16 and then 30 seconds', async (t) => {
	const one = rollout(t, (query) => (query === 'secrets' ? 'old' : 'new'));
	one.page.render('secrets');
	await one.after(SECOND);
	one.page.render('all');
	// Somebody asks the other server all the time.
	for (let second = 0; second < 150; second += 1) {
		await one.after(SECOND);
		void one.page.refresh('all');
	}
	const asked = one.asked.filter(({ query }) => query === 'secrets').map(({ at }) => at);
	const pauses = asked.slice(2).map((at, turn) => (at - asked[turn + 1] - TRIP) / SECOND);
	assert.deepEqual(pauses, [1, 2, 4, 8, 16, 30, 30, 30]);
	assert.equal(one.scope, 'new');
});

test('a page follows its session back to a scope once the other one has not answered for half a minute', async (t) => {
	let server = 'old';
	const one = rollout(t, () => server);
	for (const query of ['all', 'secrets']) one.page.render(query);
	await one.after(MINUTE);
	server = 'new';
	void one.page.refresh('all');
	await one.after(SECOND);
	assert.deepEqual([one.scope, ...one.complete], ['new', true, true]);

	// The rollout is taken back.
	server = 'old';
	void one.page.refresh('all');
	await one.after(25 * SECOND);
	assert.deepEqual([one.scope, ...one.complete], ['new', true, true]);
	await one.after(10 * SECOND);
	assert.deepEqual([one.scope, ...one.complete], ['old', true, true]);
	assert.deepEqual(await one.after(10 * MINUTE), [0, 0]);

	// Nothing has been asked for a while, so there is nothing to wait for.
	server = 'new';
	void one.page.refresh('all');
	await one.after(3 * TRIP);
	assert.deepEqual([one.scope, ...one.complete], ['new', true, true]);
});

test('a page follows its user and their organization at once, there and back', async (t) => {
	for (const told of [true, false]) {
		const one = rollout(t, () => 'new');
		for (const query of ['all', 'secrets']) one.page.render(query);
		await one.after(SECOND);
		for (const user of ['bob', 'ada', 'bob', 'ada@north', 'ada@south', 'ada@north']) {
			one.world.session = user;
			// The page knows, or it learns it from the first answer.
			if (told) one.client.invalidateAuthorization();
			else void one.page.refresh('all');
			assert.deepEqual(await one.after(told ? TRIP : 2 * TRIP), [2, 0]);
			const rows = [one.page.shown('all').data.todos[0].title, one.page.shown('secrets').data.secrets[0].text];
			assert.deepEqual(rows, [`${user}/todos/1@1.1`, `${user}/secrets/1s@1.1`]);
		}
	}
});

test('a page that begins another session goes back to a scope at once', async (t) => {
	let server = 'old';
	const one = rollout(t, () => server);
	for (const query of ['all', 'secrets']) one.page.render(query);
	await one.after(SECOND);
	for (const now of ['new', 'old', 'new', 'old']) {
		server = now;
		one.client.invalidateAuthorization();
		assert.deepEqual(await one.after(TRIP), [2, 0]);
		assert.deepEqual([one.scope, ...one.complete], [now, true, true]);
	}
	// Also before the first answer, and while a request waits to be repeated.
	const other = rollout(t, () => 'new');
	other.page.render('all');
	await other.after(TRIP / 2);
	other.client.invalidateAuthorization();
	await other.after(TRIP);
	assert.deepEqual(other.complete, [true]);
	server = 'new';
	void one.page.refresh('all');
	await one.after(SECOND);
	server = 'old';
	let refreshed = false;
	void one.page.refresh('all').then(() => (refreshed = true));
	await one.after(2 * SECOND);
	assert.deepEqual([one.scope, refreshed], ['new', false]);
	one.client.invalidateAuthorization();
	assert.deepEqual(await one.after(TRIP), [2, 0]);
	assert.ok(refreshed);
	assert.deepEqual([one.scope, ...one.complete], ['old', true, true]);
	assert.deepEqual(await one.after(10 * MINUTE), [0, 0]);
});

/* The client of a page is generated for one schema, and no answer of another fits it. */

test('a page whose service has got another schema says so, and does not ask without end', async (t) => {
	const one = rollout(t, () => 'new');
	for (const query of ['all', 'secrets']) one.page.render(query);
	await one.after(SECOND);
	one.world.service.schema = 'schema-2';
	void one.page.refresh('all');
	const [requests] = await one.after(10 * MINUTE);
	assert.ok(requests <= 10, `${requests} requests`);
	assert.equal(one.page.shown('all').errors.length, 1);
	assert.equal(one.page.shown('secrets').errors.length, 1);

	const other = rollout(t, () => 'new');
	other.world.service.schema = 'schema-2';
	other.page.render('all');
	assert.deepEqual(await other.after(10 * MINUTE), [1, 0]);
	assert.equal(other.page.shown('all').errors.length, 1);
});

test('a page has all rows if two servers with another schema each answer in turn', async (t) => {
	const turn = inTurn();
	const one = rollout(t, () => {
		const server = turn();
		one.world.service.schema = server === 'old' ? 'schema-1' : 'schema-2';
		return server;
	});
	for (const query of ['all', 'secrets', 'count']) one.page.render(query);
	await one.after(MINUTE);
	assert.deepEqual(one.complete, [true, true, true]);
	assert.ok(one.asked.length <= 15, `${one.asked.length} requests`);
	assert.deepEqual(await one.after(10 * MINUTE), [0, 0]);
});

test('what a command asked for is that still when it is asked for again', async () => {
	const { replica, scheduler, fetches, subscriptions } = scripted();
	const rows = (...ids) => ids.map((id) => ({ id, title: id }));
	const said = (cacheScope, ids, live) =>
		wireFrame({ cacheScope, rows: rows(...ids), indexesComparable: false, ...live });
	const watch = replica.watch(Todos, {}, { live: true });
	await macrotask();
	fetches[0].resolve(said('cache:a', ['1']));
	await macrotask();
	void watch.refresh();
	await macrotask();
	fetches[1].resolve(said('cache:b', ['1']));
	await macrotask();
	subscriptions
		.at(-1)
		.observer.next(said('cache:b', ['1'], { operation: 'live:todos', live: { mode: 'snapshot', reset: true } }));

	// The stream does not tell of the new row, or not yet: see `LiveCoordinator.brings`.
	const done = replica.revalidate({ dependencies: ['todos'], models: [], relationships: [] });
	await macrotask();
	fetches[2].resolve(said('cache:a', ['1']));
	await scheduler.advance(SECOND);
	fetches[3].resolve(said('cache:b', ['1', '2']));
	await done;
	assert.deepEqual(watch.get().data.todos, rows('1', '2'));
});

test('a request that the page does not know of stays one when it is repeated', async (t) => {
	const servers = ['old', 'new'];
	const one = rollout(t, () => servers.shift());
	one.page.render('all');
	await one.after(SECOND);
	void one.page.refresh('all');
	await one.after(SECOND);
	const fetching = [];
	one.page.watch('all').subscribe((state) => fetching.push(state.fetching));

	// A store asks once more, quietly, for what the page had before it was opened.
	servers.push('old', 'new');
	one.page.openOffline('ada');
	await one.after(MINUTE);
	assert.deepEqual(servers, []);
	assert.ok(!fetching.includes(true));
});
