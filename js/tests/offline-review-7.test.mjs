/**
 * The third look of the fifth review, at round seven: what is asked for again,
 * how often, and what a page believes while it is being left.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { macrotask } from './fixtures/fake-browser.mjs';
import { clientPage } from './fixtures/offline-client.mjs';
import { walk } from './fixtures/offline-walk-5.mjs';
import { SAVED, World } from './fixtures/offline-world.mjs';

const SECOND = 1_000;
const MINUTE = 60 * SECOND;

async function arrive(turns = 40) {
	for (let turn = 0; turn < turns; turn += 1) await macrotask();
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

const lost = () => {
	throw new TypeError('Failed to fetch');
};
/** `answer`, for the first `most` requests. What is sent without end stops there. */
function counted(answer, most = 300) {
	const requests = [];
	return {
		requests,
		answer: (query) => {
			requests.push(query);
			return requests.length > most ? new Promise(() => undefined) : answer(query);
		}
	};
}

/* Finding 1. `browser/offline-cut.mjs` shows it in a real browser. */

const LOOP = {
	skip: 'finding 1: as one query is lost, the next that is shows its copy, though the server has just answered; that asks at once, and so on without a pause'
};

test('a page whose answers all break off does not ask without a pause', LOOP, async () => {
	const queries = ['all', 'notes'];
	const world = await visited(queries);
	const after = { all: 2, notes: 10 };
	const { requests, answer } = counted(
		(query) =>
			new Response(
				new ReadableStream(
					{
						// The one breaks off after the other.
						pull: async (body) => {
							await arrive(after[query]);
							body.error(new TypeError('network error'));
						}
					},
					{ highWaterMark: 0 }
				)
			)
	);
	const { page } = clientPage(world, { answer });
	page.openOffline('ada');
	for (const query of queries) page.render(query);
	for (let at = 0; at < 60; at += 1) {
		await world.advance(SECOND);
		await arrive();
	}
	// At once, as the copy comes, and after 2, 6, 14, 30 and 62 seconds.
	assert.ok(requests.length <= 10 * queries.length, `${requests.length} requests in a minute`);
});

test('nor one whose requests are lost while its live query is answered', LOOP, async () => {
	const queries = ['all', 'notes'];
	const world = await visited([...queries, 'count']);
	const { requests, answer } = counted(lost);
	const { page, sockets } = clientPage(world, { answer });
	page.openOffline('ada');
	page.render('count', { live: true });
	for (const query of queries) page.render(query);
	let shown = 0;
	for (let at = 0; at < 60; at += 1) {
		for (const socket of sockets) if (!socket.closed) socket.push();
		await arrive();
		await world.advance(SECOND);
		if (page.shown('all').complete) shown += 1;
	}
	assert.equal(page.shown('count').status, 'ready', 'the control: there is a network');
	assert.ok(shown <= 2, `the copy was on the screen for ${shown} of 60 seconds`);
	assert.ok(requests.length <= 10 * queries.length, `${requests.length} requests in a minute`);
});

/* Finding 2. */

const TOLD = {
	skip: 'finding 2: a store that opens after `beforeunload` does not know that the page is being left'
};

test('a store that opens while the page is being left does not believe a loss either', TOLD, async () => {
	const world = await visited();
	const { page } = clientPage(world, { answer: lost });
	page.openOffline('ada');
	page.tab.dispatch('beforeunload');
	page.openOffline('ada');
	page.render('all');
	await arrive();
	assert.equal(page.shown('all').complete, false);
});

/* What holds. */

test('a page is being left for 30 seconds, and not longer', async () => {
	const world = await visited();
	const { page } = clientPage(world, { answer: lost });
	page.openOffline('ada');
	await arrive();
	page.tab.dispatch('beforeunload');
	page.render('all');
	await world.advance(30 * SECOND - 100);
	// It asks at once, whenever it would have the next time.
	page.tab.dispatch('online');
	await arrive();
	assert.equal(page.shown('all').complete, false);
	await world.advance(200);
	page.tab.dispatch('online');
	await arrive();
	assert.equal(page.shown('all').complete, true);
});

test('without a network every query is asked for once a minute in the end, and no command', async () => {
	const queries = ['all', 'open', 'count', 'notes', 'secrets'];
	const world = await visited(queries);
	const { requests, answer } = counted(lost);
	const { page, client } = clientPage(world, { answer });
	page.openOffline('ada');
	for (const query of queries) page.render(query);
	await arrive();
	const command = { operation: 'mutation', document: 'mutation Run { run }', variables: {}, contractId: 'c' };
	await assert.rejects(client.transport.dispatch(command));
	await world.advance(3 * MINUTE);
	requests.splice(0);
	await world.advance(10 * MINUTE);
	assert.equal(requests.length, 10 * queries.length);
	assert.ok(!requests.includes('Run'));
});

for (const [name, end] of [
	['is signed out', (page) => page.offline.signOut()],
	['is destroyed', (page) => page.offline.destroy()],
	['finds another user', (page, world, now) => {
		world.session = 'bob';
		now.answer = () => undefined;
		return world.advance(5 * SECOND);
	}]
]) {
	test(`nothing is asked for again after the store ${name}`, async () => {
		const world = await visited();
		const now = { answer: lost };
		const { requests, answer } = counted((query) => now.answer(query));
		const { page } = clientPage(world, { answer });
		page.openOffline('ada');
		page.render('all');
		await arrive();
		page.tab.dispatch('beforeunload');
		await end(page, world, now);
		now.answer = lost;
		assert.equal(page.state.status, 'off');
		// What lost its copy with the store asks for itself, once.
		await arrive();
		requests.splice(0);
		await world.advance(10 * MINUTE);
		page.tab.dispatch('online');
		await arrive();
		assert.deepEqual(requests, []);
		assert.deepEqual([page.tab.listenerCount(), page.tab.timerCount()], [0, 0]);
	});
}

test('without a store nothing is asked for again, and nothing listens', async () => {
	const world = await visited();
	const { requests, answer } = counted(lost);
	const { page } = clientPage(world, { answer });
	page.render('all');
	await world.advance(10 * MINUTE);
	assert.deepEqual(requests, ['all']);
	assert.deepEqual([page.tab.listenerCount(), page.tab.timerCount()], [0, 0]);
});

/** `OFFLINE_SEED` walks one seed, `OFFLINE_SEEDS` how many. */
const seeds =
	process.env.OFFLINE_SEED === undefined
		? Array.from({ length: Number(process.env.OFFLINE_SEEDS ?? 60) }, (_, at) => at + 1)
		: [Number(process.env.OFFLINE_SEED)];

for (const [name, bearer] of [
	['a cookie', false],
	['tokens', true]
]) {
	test(`pages that begin to be left, and stay, with ${name}`, async () => {
		const options = { bearer, nested: true, bodies: true, timeouts: true, leaves: true };
		for (const seed of seeds) assert.equal(await walk(seed, options), undefined);
	});
}
