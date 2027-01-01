/**
 * What the fourth review of the offline copy (PR #623) tried, against the rules
 * that came of it. A comment says where a test expects another thing than the
 * review did.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createDistributedClient } from '../dist/client.js';
import { GraphqlHttpError, GraphqlNetworkError } from '../dist/index.js';
import { DAYS, bounded, macrotask } from './fixtures/fake-browser.mjs';
import { ASKED, HELD, LIFETIME, SAVED, World } from './fixtures/offline-world.mjs';

const json = JSON.stringify;

/** Let answers that do not wait for a timer of the page arrive. */
async function arrive() {
	for (let turn = 0; turn < 20; turn += 1) await macrotask();
}

/** A world in which `user` saw `queries` and closed the page. */
async function visited(user, queries, world = new World()) {
	world.session = user;
	const page = world.open();
	for (const query of queries) page.render(query);
	await world.advance(SAVED);
	await page.close();
	return world;
}

/** Every query answers when, and as, the test says. */
function answerByHand(world) {
	const waiting = new Map();
	const { service } = world;
	const answer = service.answer.bind(service);
	service.answer = (user, query) => {
		const { promise, resolve, reject } = Promise.withResolvers();
		waiting.set(query, {
			answer: (as = user) => resolve(answer(as, query)),
			unreached: () => reject(new GraphqlNetworkError('Failed to fetch'))
		});
		// Not a reason for `advance` to wait.
		world.profile.busy -= 1;
		return promise.finally(() => (world.profile.busy += 1));
	};
	return waiting;
}

/* Finding 1: the copy of another user on the screen. */

test('a page never shows the copy of the user before, whichever of its requests fails', async () => {
	const seen = [];
	for (let turns = 0; turns < 30; turns += 1) {
		const world = await visited('bob', ['all', 'count']);
		assert.equal(world.copy.user, 'bob');

		// Ada is signed in now, and the application names her: everybody is right.
		world.session = 'ada';
		const page = world.open();
		const waiting = answerByHand(world);
		const watch = page.render('count');
		watch.subscribe(({ data }) => seen.push(json(data)));
		page.render('all');
		await arrive();
		assert.deepEqual([...waiting.keys()].sort(), ['all', 'count'], 'both are on their way');

		// She turns to the tab, so the page looks at the disk. Meanwhile one request
		// is lost, and the other is answered.
		page.tab.dispatch('visibilitychange');
		waiting.get('count').unreached();
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		waiting.get('all').answer();
		await arrive();
		await arrive();
	}
	assert.deepEqual(seen.filter((data) => data.includes('bob')), []);
});

for (const [who, stored, now] of [
	['another user', { user: 'bob', role: 'member' }, { user: 'ada', role: 'member' }],
	['other rights', { user: 'ada', role: 'member' }, { user: 'ada', role: 'guest' }]
]) test(`nor what the disk had for ${who}, if one is lost again after the answer to another`, async () => {
	const before = `${stored.user}#${stored.role}`;
	const seen = [];
	for (let turns = 0; turns < 30; turns += 1) {
		const world = new World();
		const { service } = world;
		service.role = stored.role;
		service.count = (user, todos) => `${user}#${service.role}/${todos}`;
		await visited(stored.user, ['all', 'count'], world);

		service.role = now.role;
		world.session = now.user;
		const page = world.open();
		const waiting = answerByHand(world);
		page.render('count').subscribe(({ data }) => {
			// Her own copy may be there until an answer has told of other rights.
			const early = page.replica.scope === undefined && stored.user === now.user;
			if (!early && json(data).includes(before)) seen.push([turns, json(data)]);
		});
		page.render('all');
		await arrive();
		// The answer ends the copy, and the loss after it asks for it once more: all
		// before, or while, the page reads the disk for the first loss.
		page.tab.dispatch('visibilitychange');
		waiting.get('count').unreached();
		waiting.delete('count');
		await macrotask();
		void page.refresh('count');
		for (let turn = 0; turn < turns || !waiting.has('count'); turn += 1) await macrotask();
		waiting.get('all').answer();
		waiting.get('count').unreached();
		await arrive();
		await arrive();
		assert.equal(page.shown('all').status, 'ready');
		const { status, complete } = page.shown('count');
		// Other rights than the copy had begin everything anew, this request too.
		if (stored.user === now.user) assert.equal(complete, false);
		else assert.equal(status, 'error');
	}
	assert.deepEqual(seen, []);
});

test('nor rows that the same user saw under other rights, once an answer has named the rights', async () => {
	const seen = [];
	for (let turns = 0; turns < 30; turns += 1) {
		const world = await visited('ada', ['all', 'count']);
		// Her rights were taken from her since.
		world.service.role = 'guest';
		const page = world.open();
		const waiting = answerByHand(world);
		const watch = page.render('count');
		page.render('all');
		await arrive();
		waiting.get('count').unreached();
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		waiting.get('all').answer();
		await arrive();
		await arrive();
		if (page.shown('all').status !== 'ready') continue;
		assert.equal(page.replica.scope.authorizationGeneration, 'rights:guest');
		if (watch.get().complete) seen.push([turns, json(watch.get().data), page.state]);
	}
	assert.deepEqual(seen, []);
});

/* Finding 2: a request that is sent after a sign-out, in the session from before it. */

/**
 * A page of a real client with a session cookie. The browser sends the cookie
 * with each request and with the upgrade of a socket, and the server resolves the
 * session of a socket then (`on_connection_init` in `src/graphql/http.rs`): a
 * socket stays the session of whoever was signed in when it was opened.
 * `signedOut` answers the requests of nobody.
 */
function cookiePage(world, signedOut) {
	const page = world.open({ offline: false });
	const { setTimeout, clearTimeout } = page.tab;
	const named = (document) => /^\w+ (\w+)/.exec(document)[1];
	const socketsOpen = new Set();
	class CookieSocket {
		user = world.session;
		constructor() {
			socketsOpen.add(this);
			macrotask().then(() => this.onopen?.({}));
		}
		send(text) {
			const { type, id, payload: request } = JSON.parse(text);
			const reply = (message) =>
				macrotask().then(() => this.onmessage?.({ data: json(message) }));
			if (type === 'connection_init') reply({ type: 'connection_ack' });
			if (type !== 'subscribe') return;
			const payload = world.service.answer(this.user, named(request.query));
			const { distributed } = payload.extensions;
			distributed.operation = `live:${named(request.query)}`;
			distributed.live = { mode: 'snapshot', reset: true, cursors: [] };
			Object.assign(distributed.snapshot, { indexesComparable: false, indexes: [] });
			reply({ type: 'next', id, payload });
		}
		close() {
			socketsOpen.delete(this);
		}
	}
	const client = createDistributedClient({
		url: 'http://service/graphql',
		onAuthError: () => undefined,
		session: { getAuth: () => ({}) },
		fetch: bounded(async (_, { body }) => {
			const query = named(JSON.parse(body).query);
			const { session } = world;
			await arrive();
			return session === null
				? signedOut(query)
				: Response.json(world.service.answer(session, query));
		}),
		webSocket: CookieSocket,
		replica: {
			scheduler: { now: () => world.profile.clock.now(), setTimeout, clearTimeout },
			random: () => 0
		}
	});
	page.replica = client.replica;
	return { page, client, socketsOpen };
}

/** What the server says to who is not signed in. */
const SIGNED_OUT = {
	'refuses them (401)': () => () => Response.json({ error: 'signed out' }, { status: 401 }),
	'serves them as anybody': (world) => (query) => {
		const answer = world.service.answer('nobody', query);
		delete answer.extensions.distributed.user;
		return Response.json(answer);
	},
	'fails (503)': () => () => Response.json({ error: 'no' }, { status: 503 }),
	'is not reached': () => () => {
		throw new TypeError('Failed to fetch');
	}
};

for (const [what, answers] of Object.entries(SIGNED_OUT)) {
	test(`a socket from before a sign-out does not bring the copy back, where the server ${what}`, async () => {
		const world = await visited('ada', ['all']);
		// A tab of ada's with a live list that is not stored: it saves nothing.
		const { page: tab, socketsOpen } = cookiePage(world, answers(world));
		tab.openOffline('ada');
		tab.render('secrets', { live: true });
		await arrive();
		await world.advance(SAVED);
		assert.deepEqual([...socketsOpen].map(({ user }) => user), ['ada']);

		// In another one she does what the README asks for: the server first.
		const other = world.open();
		other.render('all');
		await world.advance(SAVED);
		assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
		world.session = null;
		await other.offline.signOut();
		await world.advance(SAVED);
		assert.deepEqual([world.copy, world.stored], [undefined, []]);
		const { count } = world.head;

		// The tab that is still open goes to another page of the application.
		tab.render('all', { live: true });
		await arrive();
		await arrive();
		await arrive();
		await world.advance(ASKED);
		await tab.close();
		assert.deepEqual([world.copy?.user, world.stored.length], [undefined, 0]);
		assert.equal(world.head.count, count, 'nor for a while');
	});

	test(`nor does one of a tab that nobody touches, where the server ${what}`, async () => {
		const world = await visited('ada', ['all']);
		const other = world.open();
		await world.settle();

		// Her second tab is slow to open its database, and shows a live list.
		const { page: tab, socketsOpen } = cookiePage(world, answers(world));
		const { indexedDB } = tab.tab;
		const opened = Promise.withResolvers();
		tab.tab.indexedDB = {
			open: (...args) => {
				const request = indexedDB.open(...args);
				return new Proxy(request, {
					get: (_, name) => request[name],
					set: (_, name, handler) => {
						request[name] =
							name === 'onsuccess' ? () => void opened.promise.then(handler) : handler;
						return true;
					}
				});
			}
		};
		tab.openOffline('ada');
		tab.render('all', { live: true });
		await world.advance(HELD);
		await arrive();
		await arrive();
		await arrive();
		assert.match(json(tab.shown('all').data), /ada\//);
		assert.deepEqual([...socketsOpen].map(({ user }) => user), ['ada']);

		world.session = null;
		await other.offline.signOut();
		assert.deepEqual([world.copy, world.stored], [undefined, []]);
		// The review compared the epoch. The refusal of this tab raises it as well, for
		// it deletes; what counts is that there is no owner in between.
		let back = false;
		world.profile.committed = () => (back ||= world.copy !== undefined);
		opened.resolve();
		await world.advance(ASKED);
		await arrive();
		await arrive();
		await arrive();
		await world.advance(SAVED);
		assert.deepEqual([world.copy?.user, world.stored.length], [undefined, 0]);
		assert.equal(back, false, 'nor for a while');
	});
}

/* Findings 3 and 4: the copy on the screen of a page that has a network. */

/** A page of a real client whose requests `answer`, with a session cookie or `session`. */
function clientPage(world, answer, session = { getAuth: () => ({}) }) {
	const page = world.open({ offline: false });
	const { setTimeout, clearTimeout } = page.tab;
	const client = createDistributedClient({
		url: 'http://service/graphql',
		onAuthError: () => undefined,
		session,
		fetch: bounded(async (_, { body }) => answer(/^\w+ (\w+)/.exec(JSON.parse(body).query)[1])),
		replica: {
			scheduler: { now: () => world.profile.clock.now(), setTimeout, clearTimeout },
			random: () => 0
		}
	});
	page.replica = client.replica;
	return page;
}

const COPIED = /(?:ada|bob)\//;

// The review had nothing shown while the retry is on its way. It would flicker with
// every retry while there is no network, so the copy stays until something is answered.
test('a request that was lost is asked again, and the answer to it ends the copy', async () => {
	// Bob is signed in, and the application remembers ada.
	const world = await visited('ada', ['all']);
	world.session = 'bob';
	const page = world.open({ user: 'ada' });
	const waiting = answerByHand(world);
	page.render('all');
	await arrive();
	waiting.get('all').unreached();
	waiting.delete('all');
	await world.advance(ASKED);
	assert.ok(waiting.has('all'), 'the network is back, and the store has asked again');
	const shown = [];
	for (let second = 0; second < 30; second += 1) {
		await world.advance(1_000);
		shown.push(json(page.shown('all').data));
	}
	waiting.get('all').answer();
	await arrive();
	assert.match(json(page.shown('all').data), /bob\//);
	assert.equal(shown.filter((data) => COPIED.test(data)).length, 30, "seconds of ada's rows");
	assert.doesNotMatch(json(page.shown('all').data), /ada\//);
});

test('a page that has a network again does not go on showing the copy', async () => {
	const world = await visited('ada', ['all', 'count', 'open']);
	const page = world.open();
	page.render('count');
	await world.advance(SAVED);
	world.online = false;
	page.render('all');
	// A train ride: the browser is connected to its network all the while.
	await world.advance(5 * 60_000 + 20_000);
	assert.equal(page.shown('all').stale, true);
	world.online = true;
	let seconds = 0;
	for (; seconds < 120 && page.shown('all').stale; seconds += 1) {
		// What else is on the page the server answers at once, over and over.
		await page.refresh('count');
		await world.settle();
		assert.equal(page.shown('count').status, 'ready');
		await world.advance(1_000);
	}
	assert.ok(seconds <= 3, `the copy stays for ${seconds} s beside answers of the server`);
});

for (const status of [401, 403, 500]) {
	test(`an answer that says no (${status}, "errors" as text) is no missing network`, async () => {
		const world = await visited('ada', ['all']);
		const page = clientPage(world, () =>
			Response.json({ errors: 'session ended' }, { status })
		);
		page.openOffline('ada');
		page.render('all');
		await arrive();
		await arrive();
		assert.equal(json(page.shown('all').data), '{}');
		if (status < 500) assert.equal(world.copy, undefined, 'and a refusal deletes the copy');
	});
}

/* Finding 5: what is a refusal of the session in use. */

// The review had both the other way round. The code cannot tell these two from
// what is right (a token that was renewed in time, a cookie that was not), so the
// README says what happens.
test('a user whom the service refuses with every token the provider gives them keeps the copy', async () => {
	const world = await visited('ada', ['all']);
	let token = 1;
	const page = clientPage(world, () => Response.json({ error: 'blocked' }, { status: 401 }), {
		getAuth: () => ({ accessToken: `ada-${token}` }),
		renew: async () => {
			// It would go on for ever, also without an offline store: it is stopped here.
			if (token === 50) return new Promise(() => undefined);
			token += 1;
		}
	});
	page.openOffline('ada');
	page.render('all');
	await arrive();
	await arrive();
	assert.ok(token > 3, 'she was refused again and again');
	assert.deepEqual([world.copy?.user, world.stored.length], ['ada', 1]);
	assert.equal(json(page.shown('all').data), '{}', 'but does not see it');
});

test('a session cookie that is renewed after a 401 looks like the one that was refused', async () => {
	const world = await visited('ada', ['all']);
	let good = false;
	const page = clientPage(
		world,
		(query) =>
			good
				? Response.json(world.service.answer('ada', query))
				: Response.json({ error: 'expired' }, { status: 401 }),
		{
			getAuth: () => ({}),
			renew: async () => {
				good = true;
			}
		}
	);
	page.openOffline('ada');
	page.render('all');
	await arrive();
	await arrive();
	assert.equal(good, true, 'the cookie is as good as new');
	assert.deepEqual([world.copy?.user, world.stored.length], [undefined, 0]);
});

/* A walk with what the model test leaves out. */

/**
 * Random steps of a browser with up to three pages, in which single requests are
 * lost (`lossy`), and live queries run on a socket that stays the session it was
 * opened in (`sockets`). Every text says whose it is, and that of a row under
 * which rights it was given. Of the rules only these are checked:
 *
 * - what is shown of the copy is of the user whom the page names and, once a
 *   server has answered, of the user and rights that it named;
 * - after a sign-out that began at the server there is no copy until somebody
 *   signs in.
 */
async function walk(seed, { lossy, sockets }) {
	const [step, wait] = [random(seed), random(~seed)];
	const world = new World();
	const { profile, service } = world;
	profile.latency = () => (wait.chance(0.2) ? wait.below(20) : wait.below(3));
	service.text = (user, table, { id, incarnation, revision }) =>
		`${user}/${table}/${id}@${incarnation}.${revision}#${service.role}`;
	const pages = new Set();
	const trace = [];
	let signedOut = false;
	let broken;
	profile.committed = () => {
		if (signedOut && world.copy !== undefined) broken ??= `${world.copy.user}'s copy is back`;
	};
	const transit = async () => {
		for (let turns = wait.below(wait.chance(0.2) ? 40 : 4); turns >= 0; turns -= 1) await macrotask();
	};

	const open = (user) => {
		if (pages.size === 3) close(step.pick([...pages]));
		const known = { user, given: new Set() };
		const hear = (answer) => {
			for (const text of texts(answer.data)) known.given.add(text);
			return answer;
		};
		let socket;
		const hearing = new Set();
		const answered = () => hearing.forEach((heard) => heard());
		const transport = {
			onAnswer: (heard) => {
				hearing.add(heard);
				return () => hearing.delete(heard);
			},
			fetch: bounded(({ artifact }) =>
				profile.work(async () => {
					await transit();
					const { online, session } = world;
					const lost = !online || (lossy && wait.chance(0.25));
					const answer =
						lost || session === null ? undefined : service.answer(session, nameOf(artifact));
					await transit();
					if (lost) throw new GraphqlNetworkError('Failed to fetch');
					answered();
					if (session === null) throw new GraphqlHttpError(401);
					return hear(answer);
				}),
				DAYS
			),
			subscribe: ({ artifact }, observer) => {
				let closed = !sockets;
				void profile.work(async () => {
					if (closed) return;
					await transit();
					if (world.online && world.session !== null) socket ??= world.session;
					if (closed || socket === undefined || !world.online) return;
					const frame = liveFrame(service.answer(socket, nameOf(artifact)));
					await transit();
					if (closed || !known.page.tab.alive) return;
					answered();
					observer.next(hear(frame));
				});
				return () => (closed = true);
			},
			disconnect: () => (socket = undefined),
			newConnection: () => (socket = undefined)
		};
		known.page = world.open({ user, replica: { transport } });
		pages.add(known);
		return known;
	};
	const close = (known) => {
		known.page.kill();
		pages.delete(known);
	};
	const render = (known, query) =>
		known.page.render(query, { live: step.chance(0.5) }).subscribe(({ data }) => {
			const copied = texts(data).filter((text) => !known.given.has(text));
			const { scope } = known.page.replica;
			const rights = scope?.authorizationGeneration.slice('rights:'.length);
			for (const text of copied) {
				const users = [known.user, scope?.user ?? known.user];
				if (!users.every((user) => text.startsWith(`${user}/`))) {
					broken ??= `${query} shows ${text} to ${users}`;
				}
				if (rights !== undefined && text.includes('#') && !text.endsWith(`#${rights}`)) {
					broken ??= `${query} shows ${text} under the rights of a ${rights}`;
				}
			}
		});
	const some = () => step.pick([...pages]);
	const steps = {
		visit() {
			const known = open(step.chance(0.85) ? (world.session ?? 'ada') : step.pick(['ada', 'bob']));
			for (const query of WALKED) if (step.chance(0.5)) render(known, query);
		},
		show() {
			const known = some();
			if (known !== undefined) render(known, step.pick(WALKED));
		},
		focus() {
			for (const { page } of pages) if (step.chance(0.6)) page.tab.dispatch('visibilitychange');
		},
		refresh() {
			const known = some();
			for (const query of known?.page.queries ?? []) void known.page.refresh(query);
		},
		network: () => (world.online = step.chance(0.7)),
		edit: () => service.write(step.pick(['ada', 'bob']), 'todos', String(1 + step.below(3))),
		rights: () => (service.role = step.pick(['member', 'guest'])),
		signOut() {
			const known = some();
			if (known === undefined) return;
			world.session = null;
			void known.page.offline.signOut().then(() => (signedOut = world.session === null));
		},
		signIn() {
			world.session = step.pick(['ada', 'bob']);
			signedOut = false;
			const known = some();
			if (known === undefined || step.chance(0.5)) return;
			known.page.replica.invalidateAuthorization();
			known.user = world.session;
			known.page.openOffline(known.user);
		},
		kill() {
			const known = some();
			if (known !== undefined) close(known);
		},
		wait: () => world.advance(step.pick([500, ASKED, LIFETIME / 2 + 1]))
	};
	const often = { visit: 6, show: 6, focus: 6, refresh: 6, network: 3, edit: 3 };
	const deck = Object.entries({ ...often, rights: 1, signOut: 2, signIn: 4, kill: 2, wait: 4 });
	const names = deck.flatMap(([name, share]) => Array(share).fill(name));
	for (let count = 0; count < 60 && broken === undefined; count += 1) {
		trace.push(step.pick(names));
		await steps[trace.at(-1)]();
		if (step.chance(0.5)) await world.settle();
		else for (let turns = step.below(40); turns > 0; turns -= 1) await macrotask();
	}
	for (const known of [...pages]) close(known);
	return broken && `seed ${seed}: ${broken} (${trace.slice(-10).join(', ')})`;
}

const WALKED = ['all', 'count', 'notes', 'open', 'secrets'];
const texts = (data) => json(data ?? {}).match(/(?:ada|bob)\/[^"]+/g) ?? [];
const nameOf = ({ id }) => id.slice('query:'.length);

function liveFrame(answer) {
	const { distributed } = answer.extensions;
	distributed.operation = distributed.operation.replace('query:', 'live:');
	distributed.live = { mode: 'snapshot', reset: true, cursors: [] };
	Object.assign(distributed.snapshot, { indexesComparable: false, indexes: [] });
	return answer;
}

function random(seed) {
	let state = seed >>> 0;
	const next = () => {
		state = (state + 0x6d2b79f5) >>> 0;
		let value = Math.imul(state ^ (state >>> 15), 1 | state);
		value = (value + Math.imul(value ^ (value >>> 7), 61 | value)) ^ value;
		return ((value ^ (value >>> 14)) >>> 0) / 2 ** 32;
	};
	return {
		below: (limit) => Math.floor(next() * limit),
		chance: (probability) => next() < probability,
		pick: (values) => values[Math.floor(next() * values.length)]
	};
}

async function walks(first, count, options) {
	const broken = [];
	for (let seed = first; seed < first + count; seed += 1) {
		const found = await walk(seed, options);
		if (found !== undefined) broken.push(found);
	}
	assert.deepEqual(broken, []);
}

test('a random walk without lost requests and sockets keeps the rules', () =>
	walks(1, 200, { lossy: false, sockets: false }));

test('nor does one break them in which single requests are lost', () =>
	walks(1, 200, { lossy: true, sockets: false }));

test('nor does one break them in which live queries have a socket', () =>
	walks(1, 200, { lossy: false, sockets: true }));

test('nor does one with both', () => walks(1, 200, { lossy: true, sockets: true }));
