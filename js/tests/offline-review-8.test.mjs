/**
 * The fourth look of the fifth review, at round eight: whether a query is asked for
 * in its turns and at no other time, and whether a copy comes back after a refusal.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { macrotask } from './fixtures/fake-browser.mjs';
import { clientPage } from './fixtures/offline-client.mjs';
import { SAVED, World } from './fixtures/offline-world.mjs';

const SECOND = 1_000;
const MINUTE = 60;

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
/** Lost, but later than a socket answers. */
const lostLate = async () => {
	await arrive(20);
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
async function pass(world, seconds, each = () => undefined) {
	for (let at = 0; at < seconds; at += 1) {
		await arrive(60);
		await each(at);
		await world.advance(SECOND);
	}
}

/*
 * Finding 1. The store asks for a live query anew by a request and by a new stream. The
 * first frame of that stream is an answer to the query and ends its schedule; then the
 * request is lost, which begins the schedule again, at two seconds. So it never becomes
 * rarer. It takes a request that is lost later than a socket answers, as nearly every one
 * is that a proxy drops or that times out. `browser/offline-review-8.mjs` shows it.
 */

const loop = 'finding 1 of round eight: a live query is asked for every two seconds, for ever';

test('a live query whose requests are lost is asked for ever more rarely', { skip: loop }, async () => {
	const world = await visited();
	const { requests, answer } = counted(lostLate);
	const { page } = clientPage(world, { answer });
	page.openOffline('ada');
	page.render('all', { live: true });
	await pass(world, 2 * MINUTE);
	assert.equal(page.shown('all').live, 'active', 'the control: the stream answers');
	assert.ok(requests.length <= 7, `${requests.length} requests in two minutes`);
});

test('nor does its stream begin anew all the time', { skip: loop }, async () => {
	const world = await visited();
	const { page, sockets } = clientPage(world, { answer: counted(lostLate).answer });
	let streams = 0;
	page.openOffline('ada');
	page.render('all', { live: true });
	const seen = new Set();
	await pass(world, 2 * MINUTE, () => {
		for (const [at, socket] of sockets.entries()) {
			for (const id of socket.subscriptions.keys()) {
				if (!seen.has(`${at}/${id}`)) streams += 1;
				seen.add(`${at}/${id}`);
			}
		}
	});
	assert.ok(streams <= 7, `${streams} streams in two minutes`);
});

test('the control: without a store it is asked for once', async () => {
	const world = await visited();
	const { requests, answer } = counted(lostLate);
	const { page } = clientPage(world, { answer });
	page.render('all', { live: true });
	await pass(world, 2 * MINUTE);
	assert.equal(page.shown('all').live, 'active');
	assert.deepEqual(requests, ['all']);
});

/*
 * Finding 2, older than round eight. A page shows another view while `unconfirmed`, and
 * the old view ends before the new one begins, as effects do. With the last watch of the
 * query its schedule ends and the copy goes, so `unconfirmed` is false, so the page shows
 * the first view again, and so on, with a request each time.
 */

for (const [when, ends, skip] of [
	['begins before the old one ends', false, false],
	['begins after the old one ended', true, 'finding 2 of round eight: a view that depends on `unconfirmed` asks without a pause']
]) {
	test(`a view for the copy that ${when} does not ask without a pause`, { skip }, async () => {
		const world = await visited();
		const { requests, answer } = counted(lost);
		const { page } = clientPage(world, { answer });
		page.openOffline('ada');
		page.render('all');
		let was = false;
		page.offline.subscribe(({ unconfirmed }) => {
			if (unconfirmed === was) return;
			was = unconfirmed;
			queueMicrotask(() => {
				if (ends) page.leave('all');
				page.render('all');
			});
		});
		await pass(world, MINUTE);
		assert.ok(requests.length <= 10, `${requests.length} requests in a minute`);
		assert.equal(page.shown('all').complete, true, 'the control: there is a copy');
	});
}

/* What holds. */

test('a stream that is lost again and again has a query read as often as without a store', async () => {
	const counts = [];
	for (const offline of [false, true]) {
		const world = await visited(['all', 'notes']);
		const { requests, answer } = counted(lostLate);
		const { page, sockets } = clientPage(world, { answer });
		if (offline) page.openOffline('ada');
		for (const query of ['all', 'notes']) page.render(query, { live: true });
		await pass(world, 2 * MINUTE, () => {
			for (const socket of sockets) {
				if (socket.closed || socket.over || socket.subscriptions.size === 0) continue;
				socket.over = true;
				socket.onclose?.({ code: 1006 });
			}
		});
		counts.push(requests.length);
	}
	const [without, within] = counts;
	assert.ok(without > 20, 'the control: it is read each time');
	assert.ok(within <= without + 2 * 7, `${within} requests, and ${without} without a store`);
});

test('listeners that throw have nothing asked for sooner or later', async (context) => {
	const reported = [];
	globalThis.reportError = (error) => reported.push(error);
	context.after(() => delete globalThis.reportError);
	const queries = ['all', 'notes', 'count'];
	const world = await visited(queries);
	const asked = new Map(queries.map((query) => [query, []]));
	const start = world.profile.clock.now();
	const { page, client } = clientPage(world, {
		answer: (query) => {
			asked.get(query).push(Math.round((world.profile.clock.now() - start) / SECOND));
			lost();
		}
	});
	const refuse = () => {
		throw new Error('a listener throws');
	};
	page.openOffline('ada');
	let begun = false;
	page.offline.subscribe(() => begun && refuse());
	client.transport.onAnswer(refuse);
	for (const query of queries) page.render(query).subscribe(() => begun && refuse());
	begun = true;
	await pass(world, MINUTE);
	for (const [query, at] of asked) assert.deepEqual(at, [0, 2, 6, 14, 30], query);
	assert.ok(reported.length > 0, 'the control: they threw');
});

test('each `online` has a query asked for once', async () => {
	const world = await visited();
	const { requests, answer } = counted(lost);
	const { page } = clientPage(world, { answer });
	page.openOffline('ada');
	page.render('all');
	await pass(world, 10);
	requests.length = 0;
	await pass(world, 20, () => page.tab.dispatch('online'));
	assert.ok(requests.length <= 20 + 1, `${requests.length} requests for 20 events`);
});

for (const [name, before] of [
	['a query that was never lost', []],
	['a query that showed the copy', [lost]]
]) {
	test(`after a 401 and another token, ${name} shows no copy, however often it is lost`, async () => {
		const world = await visited();
		const script = [...before, () => Response.json({ error: 'over' }, { status: 401 })];
		const requests = [];
		let token = 1;
		const { page } = clientPage(world, {
			session: { getAuth: () => ({ accessToken: `token-${token}` }), renew: async () => void (token += 1) },
			answer: (query) => {
				requests.push(query);
				return (script.shift() ?? lost)();
			}
		});
		page.openOffline('ada');
		page.render('all');
		await arrive();
		assert.equal(page.shown('all').complete, before.length > 0, 'the control');
		const shown = [];
		await pass(world, 10 * MINUTE, (at) => at > 2 && shown.push(page.shown('all').complete));
		assert.ok(requests.length > 10, 'the control: it is lost many times');
		assert.ok(!shown.includes(true));
		assert.equal(page.state.status, 'on');
		assert.equal(world.copy.user, 'ada', 'the control: there is a copy');
	});
}
