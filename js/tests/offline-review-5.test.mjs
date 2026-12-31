/**
 * The fifth review of offline use: the redirects, the resend, the renewal of a
 * credential, and stores that open and close while requests are under way.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createDistributedClient } from '../dist/client.js';
import { createQueryTransport } from '../dist/query/index.js';
import { createDistributedReplica, createReplicaGraphqlTransport } from '../dist/replica/index.js';
import { macrotask } from './fixtures/fake-browser.mjs';
import { walk } from './fixtures/offline-walk-5.mjs';
import { ASKED, SAVED, World } from './fixtures/offline-world.mjs';

const named = (document) => /^\w+ (\w+)/.exec(document)[1];
const ENDPOINT = 'http://service/graphql';

async function arrive() {
	for (let turn = 0; turn < 40; turn += 1) await macrotask();
}

/** A world in which ada saw `queries` and closed the page. */
async function visited(queries = ['all']) {
	const world = new World();
	const page = world.open();
	for (const query of queries) page.render(query);
	await world.advance(SAVED);
	await page.close();
	return world;
}

/** The `fetch` of a browser: `answer(query, init)` stands for the service and what is before it. */
const fetching = (world, answer) => async (_, init) => {
	const query = named(JSON.parse(init.body).query);
	await macrotask();
	if (!world.online) throw new TypeError('Failed to fetch');
	const own = await answer?.(query, init);
	const location = own?.headers?.get?.('location');
	if (location && init.redirect === 'manual') {
		return { type: 'opaqueredirect', status: 0, text: async () => '' };
	}
	if (location) throw new TypeError('Failed to fetch');
	if (own !== undefined) return own;
	return Response.json(world.service.answer(world.session, query));
};

/** A page of the real client with a credential of its own. */
function tokenPage(world, { answer, session }) {
	const page = world.open({ offline: false });
	const { setTimeout, clearTimeout } = page.tab;
	const client = createDistributedClient({
		url: ENDPOINT,
		onAuthError: () => undefined,
		session,
		fetch: fetching(world, answer),
		webSocket: class {},
		replica: {
			scheduler: { now: () => world.profile.clock.now(), setTimeout, clearTimeout },
			random: () => 0
		}
	});
	page.replica = client.replica;
	return { page, client };
}

const RENEWAL = {
	skip: 'finding 1: the store hears of a 401 or 4401 only once the credential has been renewed, however long that takes'
};

test('a 401 is an answer: the copy leaves the screen, also while the credential is renewed', RENEWAL, async () => {
	const world = await visited();
	world.online = false;
	let refusals = 0;
	const { page } = tokenPage(world, {
		answer: (_, { headers }) => {
			assert.equal(headers.authorization ?? headers.Authorization, 'Bearer first');
			refusals += 1;
			return Response.json({ error: 'expired' }, { status: 401 });
		},
		session: {
			getAuth: () => ({ accessToken: 'first' }),
			// It asks the person to sign in again, for example.
			renew: () => new Promise(() => undefined)
		}
	});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	assert.match(JSON.stringify(page.shown('all').data), /ada\/todos/, 'without a network it is shown');

	world.online = true;
	await world.advance(ASKED);
	await arrive();
	assert.equal(refusals, 1, 'the service has answered, and refused the credential');
	await world.advance(10 * 60_000);
	assert.doesNotMatch(JSON.stringify(page.shown('all').data ?? {}), /ada\/todos/);
});

test('nor does the copy come onto the screen, or stay there, after such an answer', async () => {
	const world = await visited();
	world.online = false;
	const { page } = tokenPage(world, {
		answer: (_, { headers }) => {
			if (/first/.test(JSON.stringify(headers))) return Response.json({}, { status: 401 });
			// The request that is sent again with the new token is lost.
			throw new TypeError('Failed to fetch');
		},
		session: ((token) => ({
			getAuth: () => ({ accessToken: token }),
			renew: async () => void (token = 'second')
		}))('first')
	});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	world.online = true;
	await world.advance(ASKED);
	await arrive();
	assert.doesNotMatch(JSON.stringify(page.shown('all').data ?? {}), /ada\/todos/);
});

/** A replica of its own on a transport that others use too, with its watches. */
function sharing(world, transport) {
	const page = world.open({ offline: false });
	const { setTimeout, clearTimeout } = page.tab;
	page.replica = createDistributedReplica({
		transport,
		scheduler: { now: () => world.profile.clock.now(), setTimeout, clearTimeout },
		random: () => 0
	});
	return page;
}

const SHARED = {
	skip: 'finding 2: the transport has one mark for refusing redirects, which any of its stores takes away'
};

test('a store that closes does not let the redirects of another store on its transport through', SHARED, async () => {
	const world = await visited();
	const transport = createReplicaGraphqlTransport({
		getUrl: () => ENDPOINT,
		getAuth: () => ({}),
		webSocket: class {},
		fetch: fetching(world, () =>
			world.session === null
				? new Response(null, { status: 302, headers: { location: 'http://sign-in/' } })
				: undefined
		)
	});
	const [one, other] = [sharing(world, transport), sharing(world, transport)];
	one.openOffline('ada');
	other.openOffline('ada', { name: 'other' });
	await arrive();
	other.offline.destroy();
	world.session = null;
	one.render('all');
	await world.advance(ASKED);
	assert.equal(one.state.reason, 'refused', JSON.stringify(one.shown('all').data));
});

const LATE = {
	skip: 'finding 4: what was lost before the store opened is not asked for again, and the copy never shows'
};

test('a page that opens its store after its first request was lost shows the copy', LATE, async () => {
	const world = await visited();
	world.online = false;
	const { page } = tokenPage(world, { session: { getAuth: () => ({}) } });
	page.render('all');
	await arrive();
	page.openOffline('ada');
	await world.advance(5 * 60_000);
	page.tab.dispatch('visibilitychange');
	await world.advance(5 * 60_000);
	assert.match(JSON.stringify(page.shown('all').data ?? {}), /ada\/todos/);
});

const THROWN = {
	skip: 'finding 3: what a SvelteKit `handleFetch` throws reaches `load` as a GraphqlNetworkError, also without a store'
};

test('without a store, a redirect that the fetch of the application throws arrives as it is', THROWN, async () => {
	// The classes of SvelteKit's `redirect()` and `error()` are no errors either.
	const redirect = { status: 302, location: '/sign-in' };
	const transport = createQueryTransport({
		url: ENDPOINT,
		fetch: async () => {
			throw redirect;
		}
	});
	const { signal } = new AbortController();
	await assert.rejects(
		transport({ document: 'query All { a }', variables: {}, extensions: {}, signal }),
		(error) => error === redirect
	);
});

test('a refusal ends the epoch too when nobody has a copy: no answer from before it is stored', async () => {
	const world = new World();
	let release;
	const slow = new Promise((resolve) => (release = resolve));
	const session = { getAuth: () => ({}) };
	const answered = tokenPage(world, {
		answer: async (query) => {
			const answer = Response.json(world.service.answer('ada', query));
			await slow;
			return answer;
		},
		session
	});
	answered.page.openOffline('ada');
	answered.page.render('all');
	await arrive();
	// Her session ends, which another tab hears first.
	const refused = tokenPage(world, { answer: () => Response.json({}, { status: 401 }), session });
	refused.page.openOffline('ada');
	refused.page.render('all');
	await arrive();
	assert.equal(refused.page.state.reason, 'refused');
	release();
	await world.advance(SAVED);
	assert.match(JSON.stringify(answered.page.shown('all').data), /ada\/todos/);
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

/**
 * `OFFLINE_SEED` walks one seed, `OFFLINE_SEEDS` how many. Of the walks with
 * tokens one leaves out what finding 1 breaks: an answer that begins a renewal.
 */
const seeds =
	process.env.OFFLINE_SEED === undefined
		? Array.from({ length: Number(process.env.OFFLINE_SEEDS ?? 60) }, (_, at) => at + 1)
		: [Number(process.env.OFFLINE_SEED)];

for (const [name, options, more] of [
	['a cookie', {}, {}],
	['tokens', { bearer: true, pending: false }, {}],
	['tokens, whose refusal is an answer', { bearer: true }, RENEWAL]
]) {
	test(`redirects, renewals, and stores that come and go, with ${name}`, more, async () => {
		for (const seed of seeds) assert.equal(await walk(seed, options), undefined);
	});
}
