/**
 * The rules of `src/offline/index.ts` about sessions and the network, with the
 * real client: over HTTP, and over sockets that stay in the session in which
 * they were opened.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { macrotask } from './fixtures/fake-browser.mjs';
import { clientPage, redirect } from './fixtures/offline-client.mjs';
import { ASKED, HOUR, SAVED, World } from './fixtures/offline-world.mjs';

const json = JSON.stringify;
const MINUTE = 60_000;

/** Let what does not wait for a timer of the page arrive. */
async function arrive() {
	for (let turn = 0; turn < 30; turn += 1) await macrotask();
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

const subscribed = ({ subscriptions }) => [...subscriptions.values()].map(({ query }) => query);

/* An answer counts only if its session began after the page read the epoch. */

test('live queries from before the store was open begin anew, on a socket of their own', async () => {
	const world = new World();
	const { page, client, sockets } = clientPage(world);
	const board = [];
	client.transport.live('subscription board { board }', {}, {
		next: ({ data }) => board.push(data.board),
		error: (error) => board.push(error),
		complete: () => board.push('complete')
	});
	page.render('all', { live: true });
	const lives = [];
	page.render('open', { live: true }).subscribe(({ live, data }) => lives.push([live, data]));
	await arrive();
	assert.deepEqual(sockets.map(subscribed), [['board', 'all', 'open']]);
	assert.equal(page.shown('all').live, 'active');
	const { length } = lives;

	page.openOffline('ada');
	await arrive();
	assert.deepEqual(sockets.map(subscribed), [['board'], ['all', 'open']]);
	assert.ok(lives.slice(length).every(([live, data]) => live !== 'error' && data.todos), 'no blank');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 2, 'their first frames count');
	// What is not of the replica goes on, and so does a page without the store.
	sockets[0].push();
	await arrive();
	assert.deepEqual(board, [1, 2]);
	assert.equal(sockets[0].closed, false);
});

test('a page that opens its store first has one socket', async () => {
	const world = new World();
	const { page, sockets } = clientPage(world);
	page.openOffline('ada');
	page.render('all', { live: true });
	page.render('open', { live: true });
	await world.advance(ASKED + SAVED);
	assert.deepEqual(sockets.map(subscribed), [['all', 'open']]);
	assert.equal(world.stored.length, 2);
});

test('a stream that is over does not begin again with the others', async () => {
	const world = new World();
	const { page, sockets } = clientPage(world);
	page.render('all', { live: true });
	page.render('open', { live: true });
	await arrive();
	const [[id]] = sockets[0].subscriptions;
	sockets[0].subscriptions.delete(id);
	sockets[0].reply({ type: 'complete', id });
	await arrive();
	page.openOffline('ada');
	await world.advance(SAVED);
	assert.deepEqual(sockets.map(subscribed), [[], ['open']]);
});

test('a page of the user before does not take the copy back on its old socket', async () => {
	const world = await visited();
	const { page, sockets } = clientPage(world);
	page.openOffline('ada');
	// It saves nothing, so it does not know yet that it was left behind.
	page.render('secrets', { live: true });
	await world.advance(SAVED);
	world.session = 'bob';
	const next = world.open();
	next.render('all');
	await world.advance(SAVED);
	assert.equal(world.copy.user, 'bob');
	page.render('all', { live: true });
	for (let turn = 0; turn < 5; turn += 1) {
		for (const socket of sockets) socket.push();
		await world.advance(ASKED);
	}
	const [first, ...others] = sockets.map(({ user }) => user);
	assert.equal(first, 'ada');
	assert.ok(others.length > 0 && others.every((user) => user === 'bob'), `${others}`);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.equal(world.copy.user, 'bob');
	assert.doesNotMatch(world.profile.rawText(), /ada\//);
});

/* A deletion is one for the whole origin. */

test('a page that finds the copy deleted stores nothing until its store is opened again', async () => {
	const world = await visited();
	// It has read the epoch, and written nothing.
	const page = world.open();
	page.render('secrets');
	await world.advance(SAVED);
	assert.equal(page.state.status, 'on');
	await world.open().offline.signOut();
	await world.settle();
	assert.deepEqual([page.state.status, page.state.reason], ['off', 'replaced']);
	// She is signed in all the while, as far as the server knows.
	page.render('all');
	await world.advance(ASKED + SAVED);
	assert.equal(page.shown('all').status, 'ready');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	page.openOffline('ada');
	await world.advance(ASKED + SAVED);
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
});

test('also if it was told of nothing, and somebody has a copy again', async () => {
	const world = await visited();
	const page = world.open();
	await world.settle();
	page.tab.hears = () => false;
	await world.open().offline.signOut();
	const next = world.open();
	next.render('all');
	await world.advance(SAVED);
	assert.equal(world.copy.user, 'ada');
	const { head } = world;
	page.render('open');
	await world.advance(ASKED + SAVED);
	assert.deepEqual([page.state.reason, world.head.count], ['replaced', head.count]);
	assert.equal(world.stored.length, 1);
	assert.equal(next.state.status, 'on');
});

test('where nothing was deleted, a page that has not written goes on under the new owner', async () => {
	const world = await visited();
	const page = world.open();
	await world.settle();
	world.service.role = 'guest';
	const next = world.open();
	next.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.status, 'on');
	page.render('open');
	await world.advance(ASKED + SAVED);
	assert.deepEqual([page.state.status, world.stored.length], ['on', 2]);
});

/* The copy is on the screen for want of a network alone. */

/** Ada's page: `count` is answered, and `all` was lost and is shown from the copy. */
async function halfOffline() {
	const world = await visited(['all', 'count']);
	let answers = {};
	const opened = clientPage(world, { answer: (query) => answers[query]?.() });
	const { page } = opened;
	page.openOffline('ada');
	page.render('count');
	await world.advance(SAVED);
	world.online = false;
	page.render('all');
	// Long enough for the store to ask only once a minute.
	await world.advance(HOUR / 4);
	assert.match(json(page.shown('all').data), /ada\//);
	world.online = true;
	answers = { all: () => new Promise(() => undefined) };
	page.requests.length = 0;
	return { world, answers, ...opened };
}

const command = {
	operation: 'mutation',
	document: 'mutation save { save }',
	variables: {},
	contractId: 'contract',
	extensions: {}
};
const ANSWERS = {
	'an answer to another query': ({ page }) => page.refresh('count'),
	'an answer without a name': ({ page, world }) => {
		world.service.names = () => false;
		return page.refresh('count');
	},
	'an error of the server': ({ page, answers }) => {
		answers.count = () => new Response('down', { status: 503 });
		return page.refresh('count');
	},
	'an answer that is no GraphQL': ({ page, answers }) => {
		answers.count = () => new Response('hello');
		return page.refresh('count');
	},
	'a frame of a live query': ({ page, answers }) => {
		answers.secrets = () => new Promise(() => undefined);
		page.render('secrets', { live: true });
	},
	'an answer to a command': ({ client, answers }) => {
		answers.save = () => Response.json({ errors: [{ message: 'no' }] });
		return client.transport.dispatch(command);
	},
	'a refusal of a command': ({ client, answers }) => {
		answers.save = () => new Response('no', { status: 403 });
		return client.transport.dispatch(command);
	},
	'a document that is not of the replica': ({ client, answers }) => {
		answers.board = () => Response.json({ data: { board: 1 } });
		return client.transport.query('query board { board }', {});
	},
	'a stream that is not of the replica': ({ client }) =>
		void client.transport.live('subscription board { board }', {}, {
			next: () => undefined,
			error: assert.fail,
			complete: assert.fail
		})
};
for (const [what, happen] of Object.entries(ANSWERS)) {
	test(`the copy leaves the screen with ${what}, and what it stood for is asked for in its turn`, async () => {
		const half = await halfOffline();
		const { world, page } = half;
		const { copy, stored } = world;
		await happen(half);
		await arrive();
		assert.equal(json(page.shown('all').data), '{}');
		assert.deepEqual([page.shown('all').status, page.state.unconfirmed], ['error', false]);
		const asked = () => page.requests.filter((query) => query === 'all').length;
		assert.equal(asked(), 0, 'not because it left the screen');
		assert.equal(world.copy, copy, 'it stays on the disk');
		assert.ok(stored.every(({ key }) => world.stored.some((query) => query.key === key)));
		await world.advance(MINUTE);
		assert.deepEqual([page.shown('all').fetching, asked()], [true, 1]);
	});
}

test('another request that is lost, or a page out of a cache, leaves the copy where it is', async () => {
	const { world, page, client } = await halfOffline();
	const state = client.replica.dehydrate();
	world.online = false;
	await page.refresh('count');
	await client.transport.query('query board { board }', {}).catch(() => undefined);
	client.replica.hydrate(state, client.replica.scope);
	await arrive();
	assert.match(json(page.shown('all').data), /ada\//);
});

test('a request that is lost afterwards brings back its own query, and no other', async () => {
	const { page, answers } = await halfOffline();
	await page.refresh('count');
	answers.open = () => {
		throw new TypeError('Failed to fetch');
	};
	page.render('open');
	await arrive();
	assert.equal(page.shown('open').status, 'error');
	assert.deepEqual([page.shown('all').status, json(page.shown('all').data)], ['error', '{}']);
});

test('what the copy stood for is asked for a minute later, if it is lost once more', async () => {
	const { world, page, answers } = await halfOffline();
	let lost = 0;
	answers.all = () => {
		if ((lost += 1) === 1) throw new TypeError('Failed to fetch');
	};
	await page.refresh('count');
	await world.advance(MINUTE);
	assert.deepEqual([page.shown('all').status, lost], ['error', 1]);
	await world.advance(MINUTE);
	assert.deepEqual([page.shown('all').status, lost], ['ready', 2]);
});

test('what is old is asked for again, also while an answer to what the copy stood for hangs', async () => {
	const { world, page } = await halfOffline();
	world.online = false;
	// `count` was answered more than half a lifetime ago.
	await world.advance(HOUR / 3);
	world.online = true;
	page.requests.length = 0;
	page.render('secrets');
	await world.advance(ASKED);
	assert.equal(page.shown('all').fetching, true);
	assert.equal(page.requests.filter((query) => query === 'count').length, 1);
});

test('a query that is lost though others are answered is asked for as seldom as before', async () => {
	const { world, page, answers } = await halfOffline();
	answers.all = () => {
		throw new TypeError('Failed to fetch');
	};
	const counts = [];
	const shown = new Set();
	page.watch('all').subscribe(({ data }) => shown.add(json(data)));
	await page.refresh('count');
	await arrive();
	shown.clear();
	for (let minute = 0; minute < 4; minute += 1) {
		page.requests.length = 0;
		for (let second = 0; second < 60; second += 1) {
			await page.refresh('count');
			await world.advance(1_000);
		}
		counts.push(page.requests.filter((query) => query === 'all').length);
	}
	assert.deepEqual(counts, [1, 1, 1, 1]);
	// Nor does it come and go: it shows its error, until the others are lost too.
	assert.deepEqual([...shown], ['{}']);
	assert.equal(page.shown('all').status, 'error');
	world.online = false;
	await world.advance(2 * MINUTE);
	assert.match(json(page.shown('all').data), /ada\//);
});

test('once it was answered, one that is lost shows the copy at once again', async () => {
	const { world, page, answers } = await halfOffline();
	delete answers.all;
	await page.refresh('count');
	await world.advance(MINUTE);
	assert.equal(page.shown('all').status, 'ready');
	answers.all = () => {
		throw new TypeError('Failed to fetch');
	};
	// The token was renewed: the page has to ask for everything again.
	page.replica.invalidateAuthorization();
	await arrive();
	assert.equal(page.shown('count').status, 'ready');
	assert.equal(page.shown('all').stale, true);
	assert.match(json(page.shown('all').data), /ada\//);
});

test('with its answer the schedule of a query ends, and the next loss begins one', async () => {
	const { world, page, answers } = await halfOffline();
	delete answers.all;
	while (page.shown('all').status !== 'ready') await world.advance(1_000);
	world.online = false;
	page.requests.length = 0;
	await page.refresh('all');
	await world.advance(ASKED);
	assert.deepEqual(page.requests, ['all', 'all']);
});

test('under another credential a lost query is asked for at once, whatever its turn was', async () => {
	const { page, answers } = await halfOffline();
	delete answers.all;
	page.replica.invalidateAuthorization();
	await arrive();
	assert.equal(page.shown('all').status, 'ready');
});

test('a redirect to a sign-in page refuses the session: it shows no copy, and deletes it', async () => {
	const { world, page, answers } = await halfOffline();
	answers.all = () => redirect('https://sign.in');
	await page.refresh('all');
	await arrive();
	assert.equal(json(page.shown('all').data), '{}');
	const [{ message, extensions }] = page.shown('all').errors;
	assert.match(message, /GraphQL URL redirected.*not followed while offline use is on/);
	assert.deepEqual([extensions.code, extensions.status], ['UNAUTHENTICATED', 401]);
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'refused');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('so does one of a request from before the store was open', async () => {
	const world = await visited();
	let answer;
	const { page } = clientPage(world, { answer: () => answer });
	const first = Promise.withResolvers();
	answer = first.promise;
	page.render('all');
	await arrive();
	page.openOffline('ada');
	await world.advance(SAVED);
	const seen = [];
	page.watch('all').subscribe(({ data }) => seen.push(json(data)));
	answer = redirect('https://sign.in');
	first.resolve(answer);
	await world.advance(SAVED);
	assert.deepEqual(new Set(seen), new Set(['{}']), 'it was followed, and fails as without a network');
	assert.deepEqual([page.state.reason, world.copy], ['refused', undefined]);
	assert.deepEqual(page.requests, ['all', 'all']);
});

test('without a network such a request brings the copy like any other', async () => {
	const world = await visited();
	const first = Promise.withResolvers();
	const { page } = clientPage(world, { answer: () => first.promise });
	page.render('all');
	await arrive();
	page.openOffline('ada');
	await world.advance(SAVED);
	world.online = false;
	first.reject(new TypeError('Failed to fetch'));
	await arrive();
	assert.match(json(page.shown('all').data), /ada\//);
	assert.equal(page.state.unconfirmed, true);
});

test('the page hears of what is sent once more as it did of the first', async () => {
	const world = await visited();
	let lose;
	const { page } = clientPage(world, {
		answer: () => new Promise((_, reject) => (lose = () => reject(new TypeError('Failed to fetch'))))
	});
	// It asked for this one itself, and there is no copy of it.
	page.render('secrets');
	await arrive();
	page.openOffline('ada');
	await arrive();
	lose();
	await arrive();
	assert.deepEqual([page.shown('secrets').status, page.shown('secrets').fetching], ['loading', true]);
	lose();
	await arrive();
	assert.deepEqual([page.shown('secrets').status, page.shown('secrets').fetching], ['error', false]);
});

test('and not at all if only the store had asked', async () => {
	const world = new World();
	let answer;
	const { page } = clientPage(world, { answer: () => answer });
	page.render('all');
	await arrive();
	page.openOffline('ada');
	const under = Promise.withResolvers();
	answer = under.promise;
	await world.advance(ASKED);
	assert.equal(page.requests.length, 2);
	const states = [];
	page.watch('all').subscribe(({ status, fetching }) => states.push(`${status} ${fetching}`));
	page.openOffline('ada');
	await arrive();
	under.reject(new TypeError('Failed to fetch'));
	await arrive();
	assert.equal(page.requests.length, 3);
	assert.deepEqual([...new Set(states)], ['ready false']);
});

test('one that is answered with an error is not sent once more', async () => {
	const world = await visited();
	const first = Promise.withResolvers();
	const { page } = clientPage(world, { answer: () => first.promise });
	page.render('all');
	await arrive();
	page.openOffline('ada');
	await arrive();
	first.resolve(Response.json({}, { status: 503 }));
	await arrive();
	assert.equal(page.shown('all').errors[0].extensions.code, 'UNAVAILABLE');
	assert.deepEqual(page.requests, ['all']);
});

test('one that the page took back is not sent once more', async () => {
	const world = await visited();
	const first = Promise.withResolvers();
	const { page } = clientPage(world, { answer: () => first.promise });
	page.render('all');
	await arrive();
	page.openOffline('ada');
	page.replica.invalidateAuthorization();
	page.leave('all');
	await arrive();
	const { length } = page.requests;
	first.reject(new TypeError('Failed to fetch'));
	await arrive();
	assert.equal(page.requests.length, length);
});

test('what was lost before the store was open is asked for when it opens, and only that', async () => {
	const world = await visited(['all', 'open']);
	const lost = new Set(['all']);
	const { page } = clientPage(world, {
		answer: (query) => {
			if (lost.has(query)) throw new TypeError('Failed to fetch');
		}
	});
	page.render('all');
	page.render('open');
	await arrive();
	assert.deepEqual([page.shown('all').status, page.shown('open').status], ['error', 'ready']);
	page.requests.length = 0;
	page.openOffline('ada');
	await arrive();
	assert.deepEqual([...new Set(page.requests)], ['all']);
	assert.match(json(page.shown('all').data), /ada\//, 'it is lost again');
	lost.clear();
	await world.advance(ASKED);
	assert.equal(page.shown('all').status, 'ready');
	assert.equal(page.state.unconfirmed, false);
});

test('a socket that is refused has answered, also while the credential is renewed', async () => {
	const world = await visited();
	world.online = false;
	const { page, sockets } = clientPage(world, {
		// It asks the person to sign in again, for example.
		session: { getAuth: () => ({}), renew: () => new Promise(() => undefined) }
	});
	page.openOffline('ada');
	page.render('all', { live: true });
	await arrive();
	assert.match(json(page.shown('all').data), /ada\//);
	sockets.at(-1).onclose({ code: 1006 });
	await arrive();
	assert.match(json(page.shown('all').data), /ada\//, 'one that is lost has not');
	await world.advance(MINUTE);
	assert.equal(sockets.at(-1).closed, false);
	sockets.at(-1).onclose({ code: 4401, reason: 'token expired' });
	await arrive();
	assert.equal(json(page.shown('all').data), '{}');
});

/* What is neither an answer nor a missing network. */

const late = () => {
	throw new DOMException('it takes too long', 'TimeoutError');
};
const lost = () => {
	throw new TypeError('Failed to fetch');
};
/** A successful answer whose body breaks off. */
const cut = (error = new TypeError('network error')) =>
	new Response(new ReadableStream({ pull: (body) => body.error(error) }, { highWaterMark: 0 }));

test('a request that the application gives up on shows no copy, and takes none away', async () => {
	const world = await visited();
	let answer = late;
	const { page } = clientPage(world, { answer: () => answer() });
	page.openOffline('ada');
	page.render('all');
	await world.advance(MINUTE);
	assert.equal(json(page.shown('all').data), '{}');
	assert.ok(page.requests.length > 2, 'it is asked for again');
	answer = lost;
	await world.advance(MINUTE);
	assert.match(json(page.shown('all').data), /ada\//);
	answer = late;
	page.requests.length = 0;
	await world.advance(5 * MINUTE);
	assert.ok(page.requests.length > 1);
	assert.match(json(page.shown('all').data), /ada\//);
});

test('what got no answer is asked for again, and what got one of no use as long as there is no other', async () => {
	const requests = async (answer, answered = false) => {
		const world = await visited();
		const { page } = clientPage(world, {
			answer: (query) => (query === 'all' ? answer() : undefined)
		});
		page.openOffline('ada');
		if (answered) page.render('secrets');
		await world.advance(SAVED);
		page.render('all');
		await world.advance(10 * MINUTE);
		assert.equal(json(page.shown('all').data), '{}');
		return page.requests.filter((query) => query === 'all').length;
	};
	for (const answer of [
		() => new Response('', { status: 503 }),
		() => new Response('<html>'),
		() => Response.json({ errors: [{ message: 'no' }] })
	]) {
		assert.equal(await requests(answer, true), 1);
		// Nobody has told this page whose it is, and nothing else would ask.
		const asked = await requests(answer);
		assert.ok(asked > 5 && asked < 20, `${asked} requests in ten minutes`);
	}
	assert.ok((await requests(late)) > 5);
	assert.ok((await requests(() => cut(new DOMException('it takes too long', 'TimeoutError')))) > 5);
	// A stated limit: one that was lost before is asked for until it is answered.
	const lost = [late];
	assert.ok((await requests(() => (lost.pop() ?? (() => new Response('', { status: 503 })))())) > 5);
});

test('of an answer that breaks off the page is shown what it was without a store', async () => {
	const seen = async (user) => {
		const world = await visited();
		const { page, client } = clientPage(world, { answer: () => cut() });
		if (user !== undefined) page.openOffline(user);
		page.render('all');
		await arrive();
		assert.equal(page.requests.length, 1);
		const { transport } = client;
		const command = { operation: 'mutation', document: 'mutation Run { run }', variables: {}, contractId: 'c' };
		return {
			errors: page.shown('all').errors,
			query: await transport.query('query board { board }', {}),
			command: await transport.dispatch(command)
		};
	};
	const without = await seen();
	assert.deepEqual(await seen('ada'), without);
	assert.deepEqual([without.command, without.query], [{ status: 200 }, {}]);
	assert.match(without.errors[0].message, /^Invalid Distributed GraphQL protocol envelope/);
});

test('an answer that breaks off is a missing network at once, not when it is asked for again', async () => {
	const world = await visited();
	const answers = [cut()];
	const { page } = clientPage(world, { answer: () => answers.pop() ?? new Promise(() => undefined) });
	page.openOffline('ada');
	page.render('all');
	await arrive();
	assert.match(json(page.shown('all').data), /ada\//);
	assert.equal(page.state.unconfirmed, true);
});

test('a query that never showed its copy does so when it is lost, whatever took that of another away', async () => {
	const world = await visited(['all', 'open']);
	const under = Promise.withResolvers();
	let slow = false;
	const { page } = clientPage(world, {
		answer: (query) => {
			if (query === 'open') return under.promise;
			if (query === 'all') return slow ? new Promise(() => undefined) : lost();
		}
	});
	page.openOffline('ada');
	page.render('all');
	page.render('open');
	await arrive();
	assert.equal(page.shown('all').complete, true);
	slow = true;
	page.render('secrets');
	await arrive();
	assert.equal(page.shown('all').complete, false);
	under.reject(new TypeError('Failed to fetch'));
	await arrive();
	assert.equal(page.shown('open').complete, true);
});

test('one that breaks off and was asked for before there was a store is sent once more', async () => {
	// It may have been the sign-in page of a redirect that was followed.
	const world = await visited();
	let breakOff;
	const body = new ReadableStream({
		start: (controller) => (breakOff = () => controller.error(new TypeError('network error')))
	});
	const answers = [new Response(body)];
	const { page } = clientPage(world, { answer: () => answers.pop() ?? new Promise(() => undefined) });
	page.render('all');
	await arrive();
	page.openOffline('ada');
	await arrive();
	breakOff();
	await arrive();
	assert.deepEqual(page.requests, ['all', 'all']);
	assert.equal(json(page.shown('all').data), '{}');
});

test('a refusal is one also if its body breaks off', async () => {
	const world = await visited();
	const { page } = clientPage(world, { answer: () => new Response(cut().body, { status: 403 }) });
	page.openOffline('ada');
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'refused');
	assert.equal(world.copy, undefined);
});

test('while the page is being left, a request that is lost says nothing of the network', async () => {
	const world = await visited(['all', 'open']);
	const { page } = clientPage(world, { answer: lost });
	page.openOffline('ada');
	page.render('open');
	await arrive();
	assert.match(json(page.shown('open').data), /ada\//);
	page.tab.dispatch('beforeunload');
	page.render('all');
	await world.advance(29_000);
	assert.equal(page.shown('all').complete, false);
	assert.match(json(page.shown('open').data), /ada\//, 'what was there stays');
	// It was a download, for example: the page is still there.
	await world.advance(MINUTE);
	assert.match(json(page.shown('all').data), /ada\/todos/);
});

test('each navigation counts from its own beginning', async () => {
	const world = await visited();
	const { page } = clientPage(world, { answer: lost });
	page.openOffline('ada');
	page.tab.dispatch('beforeunload');
	await world.advance(20_000);
	page.tab.dispatch('beforeunload');
	page.render('all');
	await world.advance(25_000);
	assert.equal(json(page.shown('all').data), '{}');
	page.offline.destroy();
	assert.deepEqual([page.tab.listenerCount(), page.tab.timerCount()], [0, 0]);
});

test('a store that could not be opened does not go on refusing redirects', async () => {
	const world = new World();
	const { page } = clientPage(world, { answer: () => redirect('/v2/graphql', 307) });
	const { addEventListener } = page.tab;
	page.tab.addEventListener = () => {
		throw new Error('no');
	};
	assert.throws(() => page.openOffline('ada'), { message: 'no' });
	page.tab.addEventListener = addEventListener;
	page.render('all');
	await arrive();
	assert.equal(page.shown('all').status, 'ready');
	assert.equal(page.tab.listenerCount(), 0);
});

test('a store needs a transport that tells of answers', async () => {
	const world = new World();
	const page = world.open({ offline: false, replica: { transport: { fetch: lost } } });
	assert.throws(() => page.openOffline('ada'), /requires a transport with onAnswer/);
});

test('without a store a redirect of the GraphQL URL is followed', async () => {
	for (const status of [307, 308]) {
		const world = new World();
		const { page } = clientPage(world, { answer: () => redirect('/v2/graphql', status) });
		page.render('all');
		await arrive();
		assert.equal(page.shown('all').status, 'ready');
		assert.match(json(page.shown('all').data), /ada\//);
		assert.deepEqual(page.requests, ['all']);
	}
});

test('and it is again when the store is closed, however that comes', async () => {
	const ends = {
		closed: (page) => page.offline.destroy(),
		'signed-out': (page) => page.offline.signOut(),
		'no-user': (page) => page.openOffline(null),
		'user-mismatch': (page, world) => {
			world.session = 'bob';
			return page.refresh('all');
		}
	};
	for (const [reason, end] of Object.entries(ends)) {
		const world = new World();
		let answer;
		const { page } = clientPage(world, { answer: () => answer });
		page.render('all');
		page.openOffline('ada');
		await world.advance(SAVED);
		assert.equal(page.state.status, 'on');
		await end(page, world);
		await arrive();
		assert.equal(page.state.reason, reason);
		answer = redirect('/v2/graphql', 307);
		page.requests.length = 0;
		await page.refresh('all');
		assert.deepEqual([page.shown('all').status, page.requests], ['ready', ['all']], reason);
	}
});

test('a store that takes the place of another goes on refusing redirects', async () => {
	const world = new World();
	let answer;
	const { page } = clientPage(world, { answer: () => answer });
	page.render('all');
	page.openOffline('ada');
	await world.advance(SAVED);
	const before = page.offline;
	page.openOffline('ada');
	before.destroy();
	await world.advance(SAVED);
	answer = redirect('/v2/graphql', 307);
	await page.refresh('all');
	assert.match(page.shown('all').errors[0].message, /redirected/);
	assert.equal(page.state.reason, 'refused');
});

test('a replica has one store, also if one is opened while another takes its place', async () => {
	const world = await visited();
	let answer;
	const { page } = clientPage(world, { answer: () => answer });
	page.render('all');
	page.openOffline('ada');
	await world.advance(SAVED);
	const [first, listeners] = [page.offline, page.tab.listenerCount()];
	let last;
	first.subscribe(({ status }) => {
		if (status !== 'off' || last !== undefined) return;
		page.openOffline('ada');
		last = page.offline;
	});
	page.openOffline('ada');
	const between = page.offline;
	assert.notEqual(between, last);
	await world.advance(SAVED);
	assert.deepEqual(
		[first, between, last].map((store) => [store.get().status, store.get().reason]),
		[['off', 'replaced'], ['off', 'replaced'], ['on', undefined]]
	);
	assert.equal(page.tab.listenerCount(), listeners);
	assert.equal(page.tab.connections.size, 1);
	// Nothing of the others holds the transport.
	last.destroy();
	await arrive();
	answer = redirect('/v2/graphql', 307);
	await page.refresh('all');
	assert.equal(page.shown('all').status, 'ready');
});

/* A difference is an answer too. */

/** What a page of ada's with a live list has stored after each change of it. */
async function storedLive(differences) {
	const world = new World();
	const { service } = world;
	const { page, sockets } = clientPage(world, { differences });
	page.openOffline('ada');
	page.render('all', { live: true });
	const opened = world.profile.now();
	await world.advance(SAVED);
	const steps = [];
	const step = async (...changes) => {
		for (const change of changes) change();
		sockets.at(-1).push();
		await world.advance(SAVED);
		steps.push(world.stored.map(({ page: _, ...query }) => query));
	};
	await step(() => service.write('ada', 'todos', '1'));
	await step(() => service.delete('ada', 'todos', '2'), () => service.write('ada', 'todos', '3'));
	await step(() => service.write('ada', 'todos', '2'));
	await step();
	await step(...['1', '2', '3'].map((id) => () => service.delete('ada', 'todos', id)));
	return { steps, opened, world, page, sockets };
}

test('what a live query stores of differences is what complete frames would have stored', async () => {
	const [complete, differences] = [await storedLive(false), await storedLive(true)];
	assert.equal(complete.steps.length, 5);
	assert.deepEqual(differences.steps, complete.steps);
	assert.match(json(complete.steps), /ada\/todos\/3@1\.1.*ada\/todos\/2@2\.1/);
	// Each of them is dated by the request for the stream, not by its frame.
	const dates = differences.steps.flat().map(({ confirmedAt }) => confirmedAt);
	assert.deepEqual(new Set(dates), new Set([differences.opened]));
});

for (const offline of [true, false]) {
	test(`a live query ${offline ? 'with' : 'without'} a store goes on being sent differences`, async () => {
		const world = new World();
		const { page, sockets } = clientPage(world, { differences: true });
		if (offline) page.openOffline('ada');
		page.render('all', { live: true });
		await world.advance(SAVED);
		const socket = sockets.at(-1);
		const before = [sockets.length, [...socket.subscriptions.keys()]];
		const sent = [];
		const { reply } = socket;
		socket.reply = (message) => {
			sent.push(message.payload);
			reply.call(socket, message);
		};
		for (const id of ['1', '2', '3', '4', '5']) {
			world.service.write('ada', 'todos', id);
			socket.push();
			await world.advance(SAVED);
			assert.ok(page.shown('all').data.todos.some((row) => row.id === id));
		}
		// They name nobody (`upstream.rs` has what the server sends), and a client that
		// refuses one subscribes again, and at last without them.
		assert.equal(sent.length, 5);
		for (const { extensions } of sent) {
			assert.deepEqual(Object.keys(extensions.distributed), ['protocolVersion', 'difference']);
		}
		assert.deepEqual([sockets.length, [...socket.subscriptions.keys()]], before);
		assert.equal(page.replica.scope.user, 'ada');
		if (offline) assert.match(json(world.stored), /ada\/todos\/5/);
	});
}

test('differences on a stream from before the store was open do not count', async () => {
	const world = await visited();
	const { page, sockets } = clientPage(world, { differences: true });
	page.render('all', { live: true });
	await arrive();
	world.service.write('ada', 'todos', '1');
	page.openOffline('ada');
	const [before] = sockets;
	before.push();
	await arrive();
	await world.advance(SAVED);
	assert.equal(sockets.length, 2);
	const [{ confirmedAt }] = world.stored;
	assert.equal(confirmedAt, world.profile.now() - SAVED);
	// Nor does one that is lost: the stream begins anew, and counts from then.
	const [last] = sockets[1].subscriptions.values();
	last.number += 1;
	sockets[1].push();
	await world.advance(MINUTE);
	assert.ok(world.stored[0].confirmedAt > confirmedAt, 'a stream that begins anew asks anew');
	assert.equal(page.state.status, 'on');
});
