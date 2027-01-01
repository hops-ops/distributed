/**
 * The fifth look of the fifth review, at round nine: whether anything has the store ask
 * without a pause, and what it keeps of the queries that a page has left.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { replicaOffline } from '../dist/replica/offline-hook.js';
import { GraphqlWsError } from '../dist/websocket.js';
import { macrotask } from './fixtures/fake-browser.mjs';
import { clientPage } from './fixtures/offline-client.mjs';
import { walk } from './fixtures/offline-walk-5.mjs';
import { SAVED, World } from './fixtures/offline-world.mjs';

const SECOND = 1_000;
const MINUTE = 60;
/** In ten minutes, if jitter takes from each pause all it can (`offline-walk-5.mjs`). */
const MOST = 24;
/** And if it takes nothing. */
const LEAST = 14;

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
const unavailable = () => new Response('', { status: 503 });
/** `answer`, for the first `most` requests. What is sent without end stops there. */
function counted(answer, most = 900) {
	const requests = [];
	return {
		requests,
		of: (query) => requests.filter((asked) => asked === query).length,
		answer: (query) => {
			requests.push(query);
			return requests.length > most ? new Promise(() => undefined) : answer(query);
		}
	};
}
async function pass(world, seconds, each = () => undefined) {
	for (let at = 1; at <= seconds; at += 1) {
		await arrive(30);
		await world.advance(SECOND);
		await each(at);
	}
}
/** The same numbers in every run. */
function drawn(seed) {
	let state = seed;
	return () => (state = (state * 1_664_525 + 1_013_904_223) >>> 0) / 2 ** 32;
}

/*
 * Finding 1. Each store asks for what has no answer as it opens, and the schedule ends with
 * the store. So an application whose effect opens the store and also depends on
 * `unconfirmed` opens it, loses the request, is told of the copy, and opens it again: there
 * is nothing between two requests but their own time. With three queries and no network
 * 19,644 requests in ten seconds in Chromium 149, and 6,591 in WebKit 27.2.
 */
test('a page that opens the store anew with `unconfirmed` asks with pauses', {
	skip: 'finding 1 of round nine: it asks without a pause'
}, async () => {
	const world = await visited();
	const { requests, answer } = counted(lost, 200);
	const { page } = clientPage(world, { answer });
	const effect = () => {
		page.openOffline('ada');
		const store = page.offline;
		const seen = store.get().unconfirmed;
		let again = false;
		const stop = store.subscribe(({ unconfirmed }) => {
			if (unconfirmed === seen || again) return;
			again = true;
			queueMicrotask(() => {
				stop();
				store.destroy();
				effect();
			});
		});
	};
	page.render('all');
	effect();
	await pass(world, MINUTE);
	assert.ok(requests.length <= 7, `${requests.length} requests in a minute`);
});

/*
 * Finding 2. A refusal closes the store and deletes the copy. A transport of the
 * application's own that reads over a socket says so with a `GraphqlWsError`, and the page
 * is shown `UNAUTHENTICATED`. Up to round eight the store took that for a refusal too; now
 * everything that is no `GraphqlHttpError` counts as no answer.
 */
for (const code of [4401, 4403]) {
	test(`a query that a transport of its own has refused with ${code} closes the store`, {
		skip: 'finding 2 of round nine: it counts as no answer, and the copy stays on the disk'
	}, async () => {
		const world = await visited();
		const heard = new Set();
		const page = world.open({
			replica: {
				transport: {
					fetch: async () => {
						for (const hear of heard) hear();
						throw new GraphqlWsError('refused', false, code);
					},
					onAnswer: (hear) => {
						heard.add(hear);
						return () => heard.delete(hear);
					}
				}
			}
		});
		assert.equal(world.stored.length, 1, 'the control: there is a copy');
		page.render('all');
		await pass(world, 2);
		assert.match(page.shown('all').errors[0].extensions.code, /^(UNAUTHENTICATED|FORBIDDEN)$/);
		assert.equal(page.state.reason, 'refused');
		assert.equal(world.stored.length, 0);
	});
}

/*
 * Finding 3. The schedule of a query that the page has left ends two turns later. The copy
 * of another query, which waits longer, may keep the page away for more than that; then the
 * query begins at two seconds once more. It takes a server that answers something (a 503 for
 * one query) while it loses others. The README has it that a page with another view for
 * `unconfirmed` asks no sooner than one that stays.
 */
const beside = async (swaps, seed) => {
	const queries = ['open1', 'open2', 'open3', 'open4', 'open5', 'open6'];
	const world = await visited([...queries, 'external']);
	const { of, answer } = counted((query) => (query === 'external' ? unavailable() : lost()));
	const { page } = clientPage(world, { answer, random: drawn(seed) });
	page.openOffline('ada');
	for (const query of [...queries, 'external']) page.render(query);
	let was = false;
	let times = 0;
	if (swaps) {
		page.offline.subscribe(({ unconfirmed }) => {
			if (unconfirmed === was) return;
			was = unconfirmed;
			times += 1;
			queueMicrotask(() => {
				for (const query of [...queries, 'external']) {
					if (unconfirmed) page.leave(query);
					else page.render(query);
				}
			});
		});
	}
	await pass(world, 10 * MINUTE);
	page.kill();
	return { most: Math.max(...queries.map(of)), times };
};
const SEEDS = Array.from({ length: 12 }, (_, at) => (at + 1) * 7_919);

test('a page with a view without queries for `unconfirmed` asks no more often than one that stays', {
	skip: 'finding 3 of round nine: up to 41 times in ten minutes, and not 24'
}, async () => {
	for (const seed of SEEDS) {
		const { most, times } = await beside(true, seed);
		assert.ok(times > 2, 'the control: the views were swapped');
		assert.ok(most <= MOST, `seed ${seed}: ${most} requests for one query`);
	}
});

test('one that stays asks for none of them more often than its schedule says', async () => {
	for (const seed of SEEDS) {
		const { most } = await beside(false, seed);
		assert.ok(most >= LEAST && most <= MOST, `seed ${seed}: ${most} requests for one query`);
	}
});

/*
 * Finding 4. What the store knows of a query that was left goes with its next turn. Another
 * credential ends all turns, and nothing gives those queries a new one until the server has
 * answered. Without a network they stay, and each goes on reading the rows of its query
 * whenever they change.
 */
function held(page) {
	let count = 0;
	const door = page.replica[replicaOffline];
	page.replica[replicaOffline] = (observer) => {
		const host = door(observer);
		const engine = new Proxy(host.engine, {
			get(target, name) {
				if (name !== 'watch') {
					const value = target[name];
					return typeof value === 'function' ? value.bind(target) : value;
				}
				return (...given) => {
					const stop = target.watch(...given);
					count += 1;
					return () => {
						count -= 1;
						stop();
					};
				};
			}
		});
		return { ...host, engine };
	};
	return () => count;
}

async function browsing(each, answers = () => lost) {
	const world = await visited();
	const opened = clientPage(world, { answer: answers(world) });
	const { page } = opened;
	const count = held(page);
	page.openOffline('ada');
	let most = 0;
	await pass(world, 100, (at) => {
		for (let n = 1; n <= 4; n += 1) page.render(`open${at * 4 + n}`);
		for (let n = 1; n <= 4; n += 1) page.leave(`open${at * 4 + n}`);
		each?.(opened, at);
		most = Math.max(most, count());
	});
	await pass(world, 2 * MINUTE);
	return { most, left: count(), world, ...opened, count };
}

test('of 400 queries that a page without a network left nothing is kept', async () => {
	const { most, left, page } = await browsing();
	assert.ok(most > 0 && most <= 4 * 5, `${most} at once`);
	assert.equal(left, 0);
	assert.equal(page.tab.timerCount(), 0);
});

test('nor if its credential changed meanwhile', {
	skip: 'finding 4 of round nine: they stay until the server answers'
}, async () => {
	const { left } = await browsing(({ client }, at) => {
		if (at % 10 === 0) client.invalidateAuthorization();
	});
	assert.equal(left, 0, `${left} queries that nobody shows`);
});

test('they go once the server has answered', async () => {
	const { world, page, count } = await browsing(({ client }, at) => {
		if (at % 10 === 0) client.invalidateAuthorization();
	}, (world) => (query) => (world.back && query === 'all' ? undefined : lost()));
	world.back = true;
	page.render('all');
	await pass(world, 2 * MINUTE);
	assert.equal(page.shown('all').complete, true, 'the control: it has answered');
	assert.equal(count(), 1, 'the query on the screen');
});

/*
 * Finding 5. A live query is asked for anew in each of its turns, by a request and a new
 * stream, for as long as its frames may not write a list that it shares with another live
 * query, and no request is answered. Here the server does not tell the other stream that
 * the list changed. It is as rare as the schedule, but this walk, and the README, know of
 * no more than one new stream in half a lifetime.
 */
for (const lasting of ['requests', 'some']) {
	test(`walk 660241 with ${lasting} lost begins no stream anew in each turn`, {
		skip: 'finding 5 of round nine: 18 streams in ten minutes, and the walk allows 2'
	}, async () => assert.equal(await walk(660_241, { lasting }), undefined));
}

/* What holds. */

/** A live query whose requests are all lost, and whose socket is cut every so often. */
async function flapping({ offline, every, begins }) {
	const world = await visited();
	const { requests, answer } = counted(lost);
	const { page, sockets } = clientPage(world, { answer, begins, random: () => 1 - Number.EPSILON });
	if (offline) page.openOffline('ada');
	page.render('all', { live: true });
	await pass(world, 10 * MINUTE, (at) => {
		const socket = sockets.at(-1);
		if (at % every !== 0 || socket.closed) return;
		socket.closed = true;
		socket.subscriptions.clear();
		socket.onclose?.({ code: 1006 });
	});
	page.kill();
	return { requests: requests.length, sockets: sockets.length };
}
for (const [name, begins] of [
	['answers at once', undefined],
	['never answers', () => undefined]
]) {
	test(`a socket that ${name} and is lost again and again has no schedule begin anew`, async () => {
		for (const every of [3, 10, 60]) {
			const without = await flapping({ offline: false, every, begins });
			const stored = await flapping({ offline: true, every, begins });
			assert.ok(without.sockets >= 9, 'the control: it was lost');
			assert.ok(stored.sockets <= without.sockets + 1, `${stored.sockets} sockets`);
			const more = stored.requests - without.requests;
			assert.ok(more <= MOST, `cut each ${every} s: ${more} requests more than without a store`);
		}
	});
}

test('answers between two losses have the store ask at most once more for each of them', async () => {
	const world = await visited();
	let n = 0;
	const { requests, answer } = counted(() => ((n += 1) % 2 === 0 ? undefined : lost()));
	const { page } = clientPage(world, { answer });
	page.openOffline('ada');
	page.render('all');
	let refreshed = 0;
	await pass(world, 5 * MINUTE, (at) => {
		if (at % 5 !== 0) return;
		refreshed += 1;
		void page.refresh('all');
	});
	assert.ok(refreshed >= 50);
	assert.ok(requests.length <= 2 * (refreshed + 1), `${requests.length} for ${refreshed}`);
});

test('many queries with a 503 are asked for no more often than the lost ones beside them', async () => {
	const failed = ['states', 'notes', 'private'];
	for (const share of [0, 1 - Number.EPSILON]) {
		const world = await visited(['all', 'pins', ...failed]);
		const { of, answer } = counted((query) => (failed.includes(query) ? unavailable() : lost()));
		const { page } = clientPage(world, { answer, random: () => share });
		page.openOffline('ada');
		for (const query of ['all', 'pins', ...failed]) page.render(query);
		await pass(world, 10 * MINUTE);
		for (const query of failed) {
			assert.ok(of(query) <= of('all'), `${query}: ${of(query)}, and all: ${of('all')}`);
		}
		assert.ok(of('all') <= MOST);
		page.kill();
	}
});

test('what the store knows of a query that was left is nothing to who signs in next', async () => {
	const world = await visited();
	const { page, client } = clientPage(world, { answer: () => (world.session === 'ada' ? lost() : undefined) });
	page.openOffline('ada');
	page.render('all');
	await pass(world, 20);
	assert.equal(page.state.unconfirmed, true, 'the control: the copy is there');
	const adas = JSON.stringify(page.shown('all').data);
	page.leave('all');
	// Within the pause of the query that was left.
	page.offline.destroy();
	client.invalidateAuthorization();
	world.session = 'bob';
	world.online = false;
	page.openOffline('bob');
	page.render('all');
	await pass(world, 2 * MINUTE, () => {
		assert.notEqual(JSON.stringify(page.shown('all').data), adas);
		assert.equal(page.state.unconfirmed, false);
	});
	world.online = true;
	page.tab.dispatch('online');
	await pass(world, 5);
	assert.equal(page.shown('all').complete, true);
	assert.notEqual(JSON.stringify(page.shown('all').data), adas);
});
