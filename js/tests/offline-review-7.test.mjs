/**
 * The third look of the fifth review, at round seven: what is asked for again,
 * how often, and what a page believes while it is being left.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { macrotask } from './fixtures/fake-browser.mjs';
import { clientPage } from './fixtures/offline-client.mjs';
import { walk } from './fixtures/offline-walk-5.mjs';
import { LIFETIME, SAVED, World } from './fixtures/offline-world.mjs';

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

test('a page whose answers all break off does not ask without a pause', async () => {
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
	assert.ok(requests.length <= 10 * queries.length, `${requests.length} requests in a minute`);
});

test('nor one whose requests are lost while its live query is answered', async () => {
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

/* The bound on requests, whatever is on the screen: 0, 2, 6, 14 and 30 seconds. */

const NETWORKS = {
	'cuts every answer off': {
		answer: (query, number) =>
			new Response(
				new ReadableStream(
					{
						pull: async (body) => {
							await arrive(2 + (number % 7));
							body.error(new TypeError('network error'));
						}
					},
					{ highWaterMark: 0 }
				)
			)
	},
	'loses every request': { answer: lost },
	'loses every request while a socket answers': { answer: lost, live: true }
};
for (const [what, { answer, live = false }] of Object.entries(NETWORKS)) {
	for (const many of [2, 5, 50]) {
		test(`a network that ${what} gets five requests for each of ${many} queries in a minute`, async () => {
			const queries = Array.from({ length: many }, (_, at) => `open${at + 1}`);
			const world = await visited([...queries, 'count']);
			const asked = new Map(queries.map((query) => [query, []]));
			const start = world.profile.clock.now();
			const { page, sockets } = clientPage(world, {
				answer: (query) => {
					asked.get(query)?.push(Math.round((world.profile.clock.now() - start) / SECOND));
					return answer(query, queries.indexOf(query));
				}
			});
			page.openOffline('ada');
			if (live) page.render('count', { live });
			const changes = new Map();
			for (const query of queries) {
				let was;
				page.render(query).subscribe(({ complete }) => {
					if (complete !== was) changes.set(query, (changes.get(query) ?? -1) + 1);
					was = complete;
				});
			}
			for (let at = 0; at < 60; at += 1) {
				for (const socket of sockets) if (!socket.closed) socket.push();
				await arrive();
				await world.advance(SECOND);
			}
			for (const [query, at] of asked) assert.deepEqual(at, [0, 2, 6, 14, 30], query);
			const most = Math.max(...changes.values());
			assert.ok(most <= 2, `the copy came or went ${most} times`);
			if (live) assert.equal(page.shown('count').status, 'ready', 'the control: there is a network');
		});
	}
}

test('nor does an answer that may not be stored begin the schedule again', async () => {
	const world = new World();
	let answer = () => undefined;
	const { page, sockets } = clientPage(world, { answer: (query) => answer(query) });
	page.openOffline('ada');
	page.render('all', { live: true });
	await world.advance(SAVED);
	// The page is open for so long that the store asks for the query anew. Requests are
	// lost, and what the socket brings has failed in part.
	await world.advance(LIFETIME / 2);
	answer = lost;
	const whole = world.service.answer.bind(world.service);
	world.service.answer = (user, query) => {
		const { extensions } = whole(user, query);
		extensions.distributed.snapshot.records = [];
		return { data: {}, errors: [{ message: 'the list failed', path: ['todos'] }], extensions };
	};
	page.requests.length = 0;
	for (let at = 0; at < 10 * 60; at += 1) {
		for (const socket of sockets) if (!socket.closed) socket.push();
		await arrive(5);
		await world.advance(SECOND);
	}
	assert.match(page.shown('all').errors[0].message, /the list failed/, 'the control: it is answered');
	assert.equal(page.shown('all').complete, true, 'the control: it keeps what it had');
	const { length } = page.requests;
	assert.ok(length >= 5 && length <= 14, `${length} requests in ten minutes`);
	// Once one could be stored the answer to a request does.
	world.service.answer = whole;
	for (const socket of sockets) if (!socket.closed) socket.push();
	await arrive(5);
	answer = () => undefined;
	await page.refresh('all');
	await arrive();
	answer = lost;
	page.requests.length = 0;
	await page.refresh('all');
	await world.advance(2.1 * SECOND);
	assert.deepEqual(page.requests, ['all', 'all']);
});

/* Finding 2, which is a stated limit. */

test('a store that opens while the page is being left was not told, and believes a loss', async () => {
	const world = await visited();
	const { page } = clientPage(world, { answer: lost });
	page.openOffline('ada');
	page.tab.dispatch('beforeunload');
	page.openOffline('ada');
	page.render('all');
	await arrive();
	assert.equal(page.shown('all').complete, true);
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
