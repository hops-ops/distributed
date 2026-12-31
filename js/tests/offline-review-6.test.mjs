/**
 * The second look of the fifth review, at round six: when an answer has arrived,
 * what is a missing network, and what is asked for again.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createReplicaGraphqlTransport } from '../dist/replica/index.js';
import { macrotask } from './fixtures/fake-browser.mjs';
import { clientPage } from './fixtures/offline-client.mjs';
import { walk } from './fixtures/offline-walk-5.mjs';
import { SAVED, World } from './fixtures/offline-world.mjs';

const MINUTE = 60_000;
const shown = (page, query = 'all') => JSON.stringify(page.shown(query).data ?? {});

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

/** The status 200, and a body that ends as `ends` does: by breaking off, or never. */
const halfway = (ends) =>
	new Response(new ReadableStream({ pull: ends }, { highWaterMark: 0 }), { status: 200 });
const breaksOff = (controller) => controller.error(new TypeError('network error'));

/* Finding 1. */

const THROWN = {
	skip: 'finding 1: what the fetch of the application throws, such as a timeout, takes the copy off the screen as an answer does'
};

test('a timeout of the application is no answer: without a network the copy stays', THROWN, async () => {
	const world = await visited();
	let times = 0;
	const { page } = clientPage(world, {
		answer: () => {
			times += 1;
			if (times === 1) throw new TypeError('Failed to fetch');
			// Nothing came from anywhere: the connection hangs, and the application gives up.
			throw new DOMException('signal timed out', 'TimeoutError');
		}
	});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	await world.advance(10 * MINUTE);
	assert.ok(times > 1, 'it was asked for again');
	assert.match(shown(page), /ada\/todos/);
});

/* Finding 2. */

const BROKEN = {
	skip: 'finding 2: a query whose answer breaks off after its status is not asked for again, and its copy never shows'
};

test('an answer that breaks off is none: without a network the copy shows after it', BROKEN, async () => {
	const world = await visited();
	const { page } = clientPage(world, {
		answer: () => {
			world.online = false;
			return halfway(breaksOff);
		}
	});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	await world.advance(10 * MINUTE);
	page.tab.dispatch('online');
	await arrive();
	await world.advance(10 * MINUTE);
	assert.match(shown(page), /ada\/todos/);
});

test('one that had shown its copy shows it again after such an answer', async () => {
	const world = await visited();
	const answers = [() => { throw new TypeError('Failed to fetch'); }, () => halfway(breaksOff)];
	const { page } = clientPage(world, {
		answer: () => (answers.shift() ?? (() => { throw new TypeError('Failed to fetch'); }))()
	});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	await world.advance(MINUTE);
	assert.equal(answers.length, 0);
	assert.match(shown(page), /ada\/todos/);
	assert.equal(page.state.unconfirmed, true);
});

const STALLED = {
	skip: 'finding 2: an answer that stops after its status keeps the copy away, and every further request, for as long as it lasts'
};

test('an answer that stops after its status does not keep the copy away for ever', STALLED, async () => {
	const world = await visited();
	let stops = false;
	let times = 0;
	const { page } = clientPage(world, {
		answer: () => {
			times += 1;
			if (stops) {
				stops = false;
				return halfway(() => new Promise(() => undefined));
			}
			throw new TypeError('Failed to fetch');
		}
	});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	assert.match(shown(page), /ada\/todos/, 'the control: it was there');
	stops = true;
	await world.advance(10 * MINUTE);
	assert.equal(stops, false, 'the control: it was asked for again');
	page.tab.dispatch('online');
	await world.advance(10 * MINUTE);
	assert.match(shown(page), /ada\/todos/, `${times} requests`);
});

const OVERTAKEN = {
	skip: 'finding 2: a loss that another answer overtakes, before the disk is read, is forgotten too'
};

test('a query lost just before another is answered shows its copy once there is no network', OVERTAKEN, async () => {
	const world = await visited(['all', 'secrets', 'count']);
	const answered = Promise.withResolvers();
	const { page } = clientPage(world, {
		answer: (query) => {
			if (query === 'count') throw new TypeError('Failed to fetch');
			return answered.promise;
		}
	});
	page.openOffline('ada');
	page.render('count');
	page.render('secrets');
	// The answer is there in the turn in which the other request is lost.
	const stop = page.watch('count').subscribe(({ errors }) => {
		if (errors.length > 0) answered.resolve(Response.json(world.service.answer('ada', 'secrets')));
	});
	await arrive();
	stop();
	world.online = false;
	await world.advance(10 * MINUTE);
	assert.match(shown(page, 'count'), /ada\/count/);
});

/* Finding 3: `browser/offline-navigation.mjs`. */

/* Finding 4. */

const MISTAKE = {
	skip: 'finding 4: a TypeError that says nothing of the network, such as that of a header that cannot be sent, shows the copy'
};

test('a request that cannot be made is no missing network', MISTAKE, async () => {
	const world = await visited();
	let token = 'one\u2026';
	const { page } = clientPage(world, {
		answer: () => void new Headers({ authorization: `Bearer ${token}` })
	});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	assert.doesNotMatch(shown(page), /ada\/todos/);
});

/* Finding 5. */

const LISTENER = {
	skip: 'finding 5: a listener of `onAnswer` that throws makes a command that has run look as if it had failed'
};

test('a listener that throws does not change what becomes of a command', LISTENER, async () => {
	let ran = 0;
	const transport = createReplicaGraphqlTransport({
		getUrl: () => 'http://service/graphql',
		getAuth: () => ({}),
		webSocket: class {},
		fetch: async () => {
			ran += 1;
			return Response.json({ data: { done: true } });
		}
	});
	transport.onAnswer(() => {
		throw new Error('of the application');
	});
	const command = { operation: 'mutation', document: 'mutation Run { run }', variables: {}, contractId: 'c' };
	assert.deepEqual((await transport.dispatch(command)).data, { done: true });
	assert.equal(ran, 1);
});

/* What holds. */

test('a request that is sent once more is sent once, however often a store opens', async () => {
	const world = await visited();
	let sent = 0;
	const { page } = clientPage(world, {
		answer: async () => {
			// Whatever sends it without end stops here, and this test with it.
			if ((sent += 1) > 20) return new Promise(() => undefined);
			await macrotask();
			throw new TypeError('Failed to fetch');
		}
	});
	page.render('all');
	page.openOffline('ada');
	page.openOffline('ada');
	await arrive();
	page.openOffline('ada');
	await arrive();
	assert.ok(sent <= 6, `${sent} requests`);
	assert.match(shown(page), /ada\/todos/);
});

test('a request that the page itself takes back is neither an answer nor a loss', async () => {
	const world = await visited();
	let sent = 0;
	const { page, client } = clientPage(world, {
		answer: () => {
			if ((sent += 1) > 20) return new Promise(() => undefined);
			throw new TypeError('Failed to fetch');
		}
	});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	assert.match(shown(page), /ada\/todos/);
	const aborted = new AbortController();
	const query = client.transport.query('query All { a }', {}, { signal: aborted.signal });
	aborted.abort(new DOMException('gone', 'AbortError'));
	await assert.rejects(query);
	await arrive();
	assert.match(shown(page), /ada\/todos/);
	assert.equal(page.state.unconfirmed, true);
});

test('whoever asked waits for the request that is sent once more', async () => {
	const world = await visited();
	const first = Promise.withResolvers();
	const second = Promise.withResolvers();
	const answers = [first.promise, second.promise];
	const { page } = clientPage(world, { answer: () => answers.shift() });
	page.render('all');
	await arrive();
	let ended = false;
	const asked = page.refresh('all').then(() => (ended = true));
	page.openOffline('ada');
	first.reject(new TypeError('Failed to fetch'));
	await arrive();
	assert.deepEqual([answers.length, ended], [0, false]);
	second.resolve(Response.json(world.service.answer('ada', 'all')));
	await asked;
	assert.match(shown(page), /ada\/todos/);
	assert.equal(page.state.unconfirmed, false);
});

test('a listener that is there twice ends once at a time, and redirects are refused until then', async () => {
	const modes = [];
	const transport = createReplicaGraphqlTransport({
		getUrl: () => 'http://service/graphql',
		getAuth: () => ({}),
		webSocket: class {},
		fetch: async (_, { redirect }) => {
			modes.push(redirect ?? 'follow');
			return Response.json({ data: {} });
		}
	});
	let heard = 0;
	const listener = () => void (heard += 1);
	const ask = () => transport.query('query All { all }', {});
	const [one, other] = [transport.onAnswer(listener), transport.onAnswer(listener)];
	await ask();
	one();
	one();
	await ask();
	other();
	await ask();
	assert.equal(heard, 3, 'twice, once, and not at all');
	assert.deepEqual(modes, ['manual', 'manual', 'follow']);
});

test('what comes from a socket that was left is not an answer', async () => {
	const sockets = [];
	class Socket {
		constructor() {
			sockets.push(this);
		}
		send() {}
		close() {}
	}
	const transport = createReplicaGraphqlTransport({
		getUrl: () => 'http://service/graphql',
		getAuth: () => ({}),
		webSocket: Socket,
		fetch: async () => Response.json({ data: {} })
	});
	let heard = 0;
	transport.onAnswer(() => (heard += 1));
	const observer = { next: () => undefined, error: () => undefined, complete: () => undefined };
	const stop = transport.subscribe(
		{ document: 'subscription All { all }', variables: {} },
		observer
	);
	await arrive();
	const [left] = sockets;
	const { onmessage, onclose } = left;
	left.onopen?.({});
	await arrive();
	onmessage({ data: JSON.stringify({ type: 'connection_ack' }) });
	assert.equal(heard, 1, 'the control: that of its socket is one');
	transport.disconnect();
	await arrive();
	onmessage({ data: JSON.stringify({ type: 'ping' }) });
	onclose({ code: 4401 });
	assert.equal(heard, 1);
	stop();
});

/** `OFFLINE_SEED` walks one seed, `OFFLINE_SEEDS` how many. */
const seeds =
	process.env.OFFLINE_SEED === undefined
		? Array.from({ length: Number(process.env.OFFLINE_SEEDS ?? 60) }, (_, at) => at + 1)
		: [Number(process.env.OFFLINE_SEED)];
const all = { nested: true, bodies: true, timeouts: true };

for (const [name, options, more] of [
	['a cookie', all, {}],
	['tokens', { ...all, bearer: true }, {}],
	['a cookie, and no network in the end', { lasting: true }, {
		skip: 'finding 2: what was lost, and had no copy on the screen, is never asked for again'
	}]
]) {
	test(`answers that break off, timeouts, and stores opened by listeners, with ${name}`, more, async () => {
		for (const seed of seeds) assert.equal(await walk(seed, options), undefined);
	});
}
