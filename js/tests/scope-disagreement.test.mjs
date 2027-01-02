/**
 * While a new version is rolled out, two servers answer one page. If the change gives a
 * session another scope, each answer of the one contradicts those of the other, and a
 * client cannot make them agree. So the page asks with pauses, and shows data meanwhile.
 *
 * Four of them are from the review of #666 (K1, K3, K4 and K5 there).
 */
import assert from 'node:assert/strict';
import test from 'node:test';
import { clientPage } from './fixtures/offline-client.mjs';
import { SAVED, World } from './fixtures/offline-world.mjs';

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
			return Response.json(service.answer(world.session, query));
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

test('a page follows its user at once, there and back', async (t) => {
	for (const told of [true, false]) {
		const one = rollout(t, () => 'new');
		for (const query of ['all', 'secrets']) one.page.render(query);
		await one.after(SECOND);
		for (const user of ['bob', 'ada', 'bob']) {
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

