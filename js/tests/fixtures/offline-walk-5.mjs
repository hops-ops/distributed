/**
 * Random walks over what the walks before leave out, with the real client:
 *
 * - redirects of the GraphQL URL, to it and to a sign-in page of another origin,
 *   followed or not, and the request that is sent once more;
 * - stores that open, close, sign out and take one another's place while
 *   requests, sockets and the disk are under way;
 * - credentials that are refused and renewed, soon, late, never, or for
 *   somebody else; rights that change within a session;
 * - commands, which are never sent twice.
 *
 * Every text says whose it is and under which rights it was given. The judge
 * knows what reached each page, and when. It checks:
 *
 * - what is shown of the copy is of the user whom the application names, was
 *   given under the rights that the server has told, and while a store is open;
 * - a query that shows such a row was lost itself, not because it was redirected,
 *   and nothing was answered since;
 * - a query that got no answer is asked for again after a pause, which doubles each
 *   time, also when it gets a 503 then, or the page left it meanwhile and shows it again;
 * - while nothing is answered over HTTP, a query is asked for in ten minutes as often
 *   as its schedule allows, a live one once more for each time its socket is lost, and
 *   its stream is hardly ever begun anew on a socket that is there;
 * - the disk holds the rows of its owner alone, given under the owner's rights;
 * - after a sign-out that began at the server there is no copy until somebody
 *   signs in;
 * - a command is sent once, and once more after a 401 only;
 * - with no store open a redirect is followed.
 */
import { createDistributedClient } from '../../dist/client.js';
import { DAYS, bounded, macrotask } from './fake-browser.mjs';
import { ASKED, LIFETIME, World } from './offline-world.mjs';

const json = JSON.stringify;
const ENDPOINT = 'http://service/graphql';
const WALKED = ['all', 'count', 'notes', 'open', 'secrets'];
/** The pause after so many requests in a row that got no answer; jitter may halve it. */
const pauseAfter = (tries) => Math.min(60_000, 2_000 * 2 ** (tries - 1));
/** At 0, 1, 3, 7, 15, 31 and 61 seconds and then every 30: with the most jitter there is. */
const MOST_IN_TEN_MINUTES = 24;
/** Once for the network that is there again, and once for the date of the copy. */
const MOST_STREAMS = 2;
/** It comes with a lost request, and goes as the next store opens. */
const STORES_FOR_EACH_LOSS = 2;
const texts = (data) => json(data ?? {}).match(/(?:ada|bob)\/[^"]+/g) ?? [];
const nameIn = (document) => /^\w+ (\w+)/.exec(document)[1];

export function random(seed) {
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

/** How often something happened to each query. */
class Tally {
	#times = new Map();
	add(what, query = '') {
		this.#times.set(`${what} ${query}`, this.of(what, query) + 1);
	}
	of(what, query = '') {
		return this.#times.get(`${what} ${query}`) ?? 0;
	}
}

function liveFrame(answer) {
	const { distributed } = answer.extensions;
	distributed.operation = distributed.operation.replace('query:', 'live:');
	distributed.live = { mode: 'snapshot', reset: true, cursors: [] };
	Object.assign(distributed.snapshot, { indexesComparable: false, indexes: [] });
	return answer;
}

/**
 * Whether a list that `stored` reads has a row on this page that `stored` does not
 * know, or knows from an earlier life. A replica has one state of a list, so what
 * the query reads of that row is nowhere, and the query cannot be complete.
 */
export function outgrown({ records, indexes }, replica) {
	const known = new Map(records.map(({ key, incarnation }) => [key, BigInt(incarnation)]));
	return indexes.some(({ metadata }) =>
		replica.inspectIndex(metadata)?.records.some((row) => {
			const [, id, identity] = /^record:(\w+):(.*)$/.exec(row) ?? [];
			const now = id && replica.inspectRecord({ id, identityFields: ['id'] }, JSON.parse(identity)[0]);
			return !known.has(row) || known.get(row) < BigInt(now?.incarnation ?? 0);
		})
	);
}

/**
 * `bearer`: sessions are of tokens, else of the cookie. `bodies`: an answer may
 * end some time after its status, or break off. `timeouts`: the `fetch` of the
 * application gives up by itself. `nested`: a store may be opened while another
 * takes the place of one. `leaves`: pages begin to be left, and stay: what is
 * lost in the 30 seconds after that is no reason to show the copy. `views`: pages with
 * another view for the copy may have one without any query of theirs. `anew`: pages may
 * open their store anew each time that `unconfirmed` changes. `lasting`: in the
 * end all requests are lost for a long time, but sockets are answered, if it is
 * `requests`, and some queries get a 503 each time, if it is `some`.
 * If it is `network`, every page has to show what the disk had for it when it opened
 * its store, unless the last word of the server on it was a failure, a list of it has
 * {@link outgrown} what was stored, its view was away while the copy was there and it
 * was not lost since, or the page has another token than before: whose that is nobody
 * knows until a server answers.
 */
export async function walk(
	seed,
	{
		bearer = false,
		bodies = false,
		timeouts = false,
		nested = false,
		leaves = false,
		views = false,
		anew = false,
		lasting,
		stats = {}
	} = {}
) {
	const [step, wait, jitter] = [random(seed), random(~seed), random(seed ^ 0x5bd1e995)];
	const world = new World();
	const { profile, service } = world;
	const count = (name) => (stats[name] = (stats[name] ?? 0) + 1);
	profile.latency = () => (wait.chance(0.2) ? wait.below(20) : wait.below(3));
	for (const name of ['text', 'count']) {
		const plain = service[name];
		service[name] = (...row) => `${plain.apply(service, row)}#${service.role}`;
	}
	const pages = new Set();
	const trace = [];
	let broken;
	const fail = (what) => (broken ??= what);
	let signedOut = false;
	/** How the proxy answers a session that is over, and whether it moves the URL. */
	let proxy = 'refuses';
	let moved = false;
	/** Tokens that the service takes, and whose they are. */
	const tokens = new Map();
	let minted = 0;
	const mint = (user) => {
		const token = `token-${(minted += 1)}`;
		tokens.set(token, user);
		return token;
	};

	profile.committed = () => {
		const { copy, stored } = world;
		if (copy === undefined) {
			if (stored.length > 0) fail('rows without an owner');
			return;
		}
		if (signedOut) fail(`${copy.user}'s copy is back`);
		const role = copy.scope.authorizationGeneration.slice('rights:'.length);
		for (const text of stored.flatMap(({ cache }) => texts(cache))) {
			if (!text.startsWith(`${copy.user}/`)) fail(`${text} is stored under ${copy.user}`);
			if (!text.endsWith(`#${role}`)) fail(`${text} is stored under the rights of a ${role}`);
		}
	};
	const transit = async () => {
		for (let turns = wait.below(wait.chance(0.2) ? 40 : 4); turns >= 0; turns -= 1) await macrotask();
	};

	let order = 0;
	const judge = (known) => {
		const { page, given, user } = known;
		if (!page.tab.alive) return;
		const { scope } = page.replica;
		const rights = scope?.authorizationGeneration.slice('rights:'.length);
		for (const query of page.queries) {
			for (const text of texts(page.shown(query)?.data)) {
				const what = `${query} shows ${text}`;
				if (scope?.user !== undefined && !text.startsWith(`${scope.user}/`)) {
					fail(`${what} to ${scope.user}, whom the server named`);
				}
				if (rights !== undefined && !text.endsWith(`#${rights}`)) fail(`${what} to a ${rights}`);
				if (given.has(text)) continue;
				count('copied');
				const state = page.offline?.get();
				if (state?.status !== 'on') fail(`${what}, and the store is ${state?.status}`);
				if (!text.startsWith(`${user}/`)) fail(`${what} to ${user}`);
				// These two read one list, so the copy of either shows in both.
				const readers = query === 'all' || query === 'notes' ? ['all', 'notes'] : [query];
				if (!readers.some((reader) => known.lost.get(reader) > known.heard)) {
					fail(`${what}, and the last thing heard is ${known.last}`);
				}
			}
		}
	};
	const later = async (known) => {
		for (let turns = 0; turns < 3; turns += 1) await macrotask();
		judge(known);
	};
	const hear = (known, last) => {
		Object.assign(known, { heard: (order += 1), last });
		count(last);
		void profile.work(() => later(known));
	};
	const lose = (known, query) => {
		known.tally?.add('losses');
		if (profile.clock.now() - known.left >= 30_000) known.lost.set(query, (order += 1));
	};
	/** Something else than the store has the page ask again. */
	const nudge = (known) => {
		known.asked.clear();
		// What it asks for may come just before the next turn.
		for (const [query, left] of known.spare) if (left === 0) known.spare.delete(query);
	};
	/** Nothing but time, or a nudge, has a query without an answer asked for again. */
	const pace = (known, query) => {
		const { page, asked, spare, tally } = known;
		tally?.add('requests', query);
		const now = profile.clock.now();
		const rights = json(page.replica.scope);
		let before = asked.get(query);
		if (before?.rights !== rights) before = undefined;
		const { tries, at } = before ?? { tries: 0, at: -Infinity };
		const pause = pauseAfter(tries);
		if (now - at >= pause / 2 - 100) {
			const goesOn = now - at <= pause + 100;
			const missed = goesOn && before.missed;
			asked.set(query, { rights, tries: goesOn ? tries + 1 : 1, at: now, missed });
			return;
		}
		const left = spare.get(query) ?? 1;
		if (left === 0) return fail(`${query} is asked for again ${now - at} ms after try ${tries}`);
		spare.set(query, left - 1);
	};
	/** It waits for its turns from now on, also once it gets a 503. */
	const missed = (known, query) => {
		known.unanswered.add(query);
		const last = known.asked.get(query);
		if (last !== undefined) last.missed = true;
	};
	/** Its last request was answered, or its stream. */
	const answered = (known, query) => void known.asked.delete(query);
	/** The socket is gone, so each live query is read once more as it opens again. */
	const severed = (known) => {
		for (const query of known.live) {
			known.tally?.add('severed', query);
			known.spare.set(query, (known.spare.get(query) ?? 1) + 1);
		}
	};
	/** `answer` after its status, whole or not. */
	const reply = (known, query, answer, status = 200) => {
		known.unanswered.delete(query);
		if (!bodies) {
			answered(known, query);
			return Response.json(answer, { status });
		}
		const breaks = wait.chance(0.25);
		const text = new TextEncoder().encode(json(answer));
		return new Response(
			new ReadableStream({
				pull: (controller) =>
					profile.work(async () => {
						await transit();
						if (!breaks && world.online) {
							answered(known, query);
							controller.enqueue(text);
							return controller.close();
						}
						count('broken off');
						lose(known, query);
						missed(known, query);
						controller.error(new TypeError('network error'));
					})
			}, { highWaterMark: 0 }),
			{ status }
		);
	};
	/** An answer of no use. What was not lost may ask again as without a store: it is shown anew, or its rows change. */
	const refuse = (known, query) => {
		known.unanswered.delete(query);
		if (!known.asked.get(query)?.missed) answered(known, query);
		return new Response('', { status: 503 });
	};
	const give = (known, answer) => {
		for (const text of texts(answer.data)) known.given.add(text);
		return answer;
	};

	const open = (user) => {
		if (pages.size === 3) close(step.pick([...pages]));
		const page = world.open({ offline: false });
		const known = { page, user: null, given: new Set(), heard: 0, left: -Infinity, sent: new Map() };
		/** When each query was lost last, and when it was asked for. */
		Object.assign(known, { lost: new Map(), asked: new Map(), live: new Set() });
		/** How often it may be asked for besides, if not once. */
		known.spare = new Map();
		/** When a view was shown again that the page does not show beside the copy. */
		known.back = new Map();
		/** The queries whose last request got no whole answer. */
		known.unanswered = new Set();
		known.token = bearer && world.session !== null ? mint(world.session) : 'none';
		const sessionOf = (headers) =>
			bearer ? (tokens.get(/token-\d+/.exec(json(headers))?.[0]) ?? null) : world.session;
		const { setTimeout, clearTimeout } = page.tab;
		class Socket {
			subscriptions = new Map();
			constructor() {
				void this.#open();
			}
			#lost(code = 1006) {
				if (!this.closed) severed(known);
				this.onclose?.({ code });
			}
			async #open() {
				await profile.work(transit);
				if (!world.online || !page.tab.alive) return this.#lost();
				if (!bearer) this.user = world.session;
				this.onopen?.({});
			}
			#reply(message) {
				void profile.work(async () => {
					await transit();
					if (!page.tab.alive || this.closed) return;
					if (!world.online) return this.#lost();
					if (message.type === 'next' && this.subscriptions.has(message.id)) {
						answered(known, this.subscriptions.get(message.id));
						hear(known, 'a frame');
						give(known, message.payload);
					}
					this.onmessage?.({ data: json(message) });
				});
			}
			send(text) {
				const { type, id, payload } = JSON.parse(text);
				if (type === 'connection_init') {
					if (bearer) this.user = sessionOf(payload);
					if (this.user === null) {
						return void profile.work(async () => {
							await transit();
							if (!page.tab.alive || this.closed) return;
							if (world.online) hear(known, 'a 4401');
							this.#lost(world.online ? 4401 : 1006);
						});
					}
					this.#reply({ type: 'connection_ack' });
				}
				if (type === 'complete') this.subscriptions.delete(id);
				if (type !== 'subscribe') return;
				this.subscriptions.set(id, nameIn(payload.query));
				known.tally?.add('streams', this.subscriptions.get(id));
				this.push(id);
			}
			push(id) {
				const query = this.subscriptions.get(id);
				this.#reply({ type: 'next', id, payload: liveFrame(service.answer(this.user, query)) });
			}
			close() {
				this.closed = true;
			}
		}
		const fetch = bounded((_, { body, redirect, headers, signal }) =>
			profile.work(async () => {
				const { query: document, variables } = JSON.parse(body);
				const query = nameIn(document);
				const id = document.startsWith('mutation') ? document : undefined;
				if (id !== undefined) known.sent.set(id, (known.sent.get(id) ?? 0) + 1);
				const watched = page.offline !== undefined && page.state.status !== 'off';
				if (!watched && redirect === 'manual') fail(`${query} refuses redirects without a store`);
				if (watched && redirect !== 'manual') fail(`${query} follows redirects though a store is open`);
				if (!watched) nudge(known);
				// A browser does not send one that was given up already.
				else if (id === undefined && !signal?.aborted) pace(known, query);
				await transit();
				const fails = async () => {
					await transit();
					if (!signal?.aborted) {
						lose(known, query);
						if (id === undefined) missed(known, query);
					}
					count('lost');
					throw new TypeError('Failed to fetch');
				};
				if (timeouts && wait.chance(0.15)) {
					await transit();
					count('timed out');
					if (id === undefined && !signal?.aborted) missed(known, query);
					throw new DOMException('it takes too long', 'TimeoutError');
				}
				if (world.refuses?.has(query)) {
					await transit();
					if (!signal?.aborted) hear(known, 'a 503');
					return refuse(known, query);
				}
				if (!world.online || world.dead || wait.chance(0.15)) return fails();
				const session = sessionOf(headers);
				const away = session === null && proxy === 'redirects';
				if ((away || moved) && redirect === 'manual') {
					await transit();
					if (!signal?.aborted) hear(known, 'a redirect');
					return { type: 'opaqueredirect', status: 0, text: async () => '' };
				}
				if (away) {
					await transit();
					// It was followed: the page has a network, though it cannot tell.
					if (!signal?.aborted) hear(known, 'a redirect that was followed');
					throw new TypeError('Failed to fetch');
				}
				if (session === null) {
					await transit();
					if (!signal?.aborted) hear(known, 'a 401');
					return reply(known, query, { error: 'signed out' }, 401);
				}
				if (world.failing) {
					await transit();
					if (!signal?.aborted) hear(known, 'a 503');
					return refuse(known, query);
				}
				const answer = id === undefined ? service.answer(session, query) : { data: { done: true } };
				await transit();
				if (!signal?.aborted && page.tab.alive) {
					hear(known, 'an answer');
					if (id === undefined) give(known, answer);
				}
				return reply(known, query, answer);
			}),
			DAYS
		);
		const client = createDistributedClient({
			url: ENDPOINT,
			onAuthError: () => undefined,
			session: {
				getAuth: () => (bearer ? { accessToken: known.token } : {}),
				...(bearer
					? {
							renew: () =>
								profile.work(async () => {
									await transit();
									count('renewal');
									if (wait.chance(0.3)) throw new Error('the provider is not there');
									if (world.session === null) return;
									known.token = mint(world.session);
									known.changed = true;
									nudge(known);
								})
						}
					: {})
			},
			fetch,
			webSocket: Socket,
			replica: {
				scheduler: { now: () => profile.clock.now(), setTimeout, clearTimeout },
				random: () => jitter.below(1_000) / 1_000
			}
		});
		page.replica = client.replica;
		Object.assign(known, { client });
		pages.add(known);
		if (user !== undefined) store(known, user);
		return known;
	};
	const store = (known, user) => {
		const { page } = known;
		if (page.offline === undefined || page.state.status === 'off') nudge(known);
		let within;
		if (nested && page.offline !== undefined && page.state.status !== 'off' && step.chance(0.3)) {
			// Whoever hears that the store has ended opens another at once.
			page.offline.subscribe(({ status }) => {
				if (status !== 'off' || within !== undefined || known.user !== user) return;
				within = 'opening';
				nudge(known);
				page.openOffline(user);
				within = page.offline;
			});
		}
		known.user = user;
		// A store that opens later was not told that the page is being left.
		known.left = -Infinity;
		known.disk = new Map(world.stored.map(({ key, confirmedAt }) => [key, confirmedAt]));
		page.openOffline(user);
		if (within !== undefined) {
			count('nested');
			page.offline = within;
		}
		if (step.chance(0.5)) swap(known);
		known.anew = anew && step.chance(0.5);
		if (known.anew) effect(known, user);
	};
	/** An application whose effect opens the store and reads `unconfirmed` too. */
	const effect = (known, user) => {
		const { page } = known;
		const store = page.offline;
		const { unconfirmed: was } = store.get();
		let again = false;
		store.subscribe(({ unconfirmed }) => {
			if (unconfirmed === was || again) return;
			again = true;
			queueMicrotask(() => {
				if (!page.tab.alive || page.offline !== store || store.get().status === 'off') return;
				count('opened anew');
				known.tally?.add('stores');
				store.destroy();
				page.openOffline(user);
				effect(known, user);
			});
		});
	};
	/**
	 * A page that shows something else while the copy is on the screen: another view of
	 * the same query, or one without it, or one without all of them. The view before
	 * ends first, as effects do.
	 */
	const swap = ({ page, back, live }) => {
		const [query, stays] = [step.pick(WALKED), step.chance(0.5)];
		if (views && step.chance(0.5)) return part({ page, back, live });
		let was = page.state.unconfirmed;
		page.offline.subscribe(({ unconfirmed }) => {
			if (unconfirmed === was) return;
			was = unconfirmed;
			queueMicrotask(() => {
				if (!page.tab.alive || (unconfirmed && !page.queries.includes(query))) return;
				count('swapped');
				page.leave(query);
				if (stays || !unconfirmed) page.render(query);
				if (!stays && !unconfirmed) back.set(query, (order += 1));
			});
		});
	};
	const part = ({ page, back, live }) => {
		let was = page.state.unconfirmed;
		const away = new Set();
		page.offline.subscribe(({ unconfirmed }) => {
			if (unconfirmed === was) return;
			was = unconfirmed;
			queueMicrotask(() => {
				if (!page.tab.alive) return;
				count('parted');
				for (const query of unconfirmed ? page.queries : away) {
					if (unconfirmed) {
						away.add(query);
						page.leave(query);
					} else {
						page.render(query, { live: live.has(query) });
						back.set(query, (order += 1));
					}
				}
				if (!unconfirmed) away.clear();
			});
		});
	};
	const show = (known, query, live) => {
		known.live[live ? 'add' : 'delete'](query);
		known.page.render(query, { live });
	};
	const close = (known) => {
		known.page.kill();
		pages.delete(known);
	};
	const some = () => step.pick([...pages]);
	const who = () => (step.chance(0.85) ? (world.session ?? 'ada') : step.pick(['ada', 'bob']));
	const steps = {
		/** Some open the store before their queries, some after, some later, some never. */
		async visit() {
			const early = step.chance(0.5);
			const known = open(early ? who() : undefined);
			for (const query of WALKED) {
				if (step.chance(0.5)) show(known, query, step.chance(0.4));
			}
			if (early || step.chance(0.2)) return;
			for (let turns = step.below(60); turns > 0; turns -= 1) await macrotask();
			if (known.page.tab.alive) store(known, who());
		},
		/** A page is opened without a network, and has one again at some moment. */
		async reopen() {
			await world.advance(700);
			world.online = false;
			const known = open(step.chance(0.7) ? (world.copy?.user ?? who()) : who());
			for (const query of WALKED) {
				if (step.chance(0.7)) show(known, query, step.chance(0.3));
			}
			await world.settle();
			judge(known);
			world.online = step.chance(0.7);
			for (const each of pages) {
				if (step.chance(0.4)) continue;
				nudge(each);
				each.page.tab.dispatch('online');
			}
		},
		show() {
			const known = some();
			if (known !== undefined) show(known, step.pick(WALKED), step.chance(0.4));
		},
		/** Another view, without a query of this one. */
		turn() {
			const known = some();
			if (known !== undefined) known.page.leave(step.pick(WALKED));
		},
		focus() {
			for (const { page } of pages) if (step.chance(0.6)) page.tab.dispatch('visibilitychange');
		},
		refresh() {
			const known = some();
			if (known === undefined) return;
			nudge(known);
			for (const query of known.page.queries) void known.page.refresh(query);
		},
		open() {
			const known = some();
			if (known !== undefined) store(known, step.chance(0.1) ? null : who());
		},
		close() {
			const known = some();
			if (known?.page.offline === undefined) return;
			nudge(known);
			known.page.offline.destroy();
		},
		command() {
			const known = some();
			if (known === undefined) return;
			const document = `mutation run${(order += 1)}`;
			const refusable = bearer;
			void known.client.transport
				.dispatch({ operation: 'mutation', document, variables: {}, contractId: 'contract' })
				.catch(() => undefined)
				.then(() => {
					count('commands');
					if (known.sent.get(document) > (refusable ? 2 : 1)) fail(`${document} was sent twice`);
				});
		},
		network: () => (world.online = step.chance(0.7)),
		edit: () => service.write(step.pick(['ada', 'bob']), 'todos', String(1 + step.below(3))),
		rights: () => (service.role = step.pick(['member', 'guest'])),
		proxy: () => (proxy = step.pick(['refuses', 'redirects'])),
		move: () => (moved = step.chance(0.3)),
		failing: () => (world.failing = step.chance(0.4)),
		expire() {
			for (const token of [...tokens.keys()]) if (step.chance(0.5)) tokens.delete(token);
		},
		/** At the server first, as the README says. */
		signOut() {
			const known = some();
			if (known?.page.offline === undefined) return;
			world.session = null;
			tokens.clear();
			nudge(known);
			void known.page.offline.signOut().then(() => {
				signedOut = world.session === null;
				count('signedOut');
			}, () => undefined);
		},
		signIn() {
			world.session = step.pick(['ada', 'bob']);
			signedOut = false;
			const known = some();
			if (known === undefined || step.chance(0.5)) return;
			if (bearer) Object.assign(known, { token: mint(world.session), changed: true });
			nudge(known);
			known.client.invalidateAuthorization();
			known.given = new Set();
			store(known, world.session);
		},
		kill() {
			const known = some();
			if (known !== undefined) close(known);
		},
		leave() {
			const known = some();
			if (known === undefined) return;
			count('left');
			known.left = profile.clock.now();
			known.page.tab.dispatch('beforeunload');
		},
		wait: () => world.advance(step.pick([500, ASKED, ASKED, LIFETIME / 2 + 1]))
	};
	const often = { visit: 6, reopen: 8, show: 6, turn: 5, focus: 4, refresh: 6, open: 4, close: 2, command: 3, network: 4, edit: 3 };
	const deck = Object.entries({
		...often, rights: 1, proxy: 2, move: 1, failing: 1, signOut: 2, signIn: 4, kill: 2, wait: 5,
		...(bearer ? { expire: 3 } : {}),
		...(leaves ? { leave: 5 } : {})
	});
	const names = deck.flatMap(([name, share]) => Array(share).fill(name));
	for (let at = 0; at < 60 && broken === undefined; at += 1) {
		trace.push(step.pick(names));
		await steps[trace.at(-1)]();
		if (step.chance(0.5)) {
			await world.settle();
			for (const known of pages) judge(known);
		} else for (let turns = step.below(40); turns > 0; turns -= 1) await macrotask();
	}
	if (lasting !== undefined && broken === undefined) {
		world.online = lasting !== 'network';
		world.dead = true;
		if (lasting === 'some') world.refuses = new Set(WALKED.filter(() => step.chance(0.4)));
		for (const known of pages) known.tally = new Tally();
		await world.advance(10 * 60_000);
		for (const known of pages) {
			judge(known);
			const { page, user, tally } = known;
			const within = page.offline?.get().status === 'on';
			const stores = tally.of('stores');
			// One may have been lost just before.
			const losses = 1 + tally.of('losses');
			if (stores > losses * STORES_FOR_EACH_LOSS) fail(`${stores} stores for ${losses} lost requests`);
			for (const query of within ? WALKED : []) {
				if (world.refuses?.has(query)) {
					stats.refused = Math.max(stats.refused ?? 0, tally.of('requests', query));
				}
				const [requests, streams, severed] = ['requests', 'streams', 'severed'].map((what) => tally.of(what, query));
				for (const [what, times, most] of [
					['requests', requests, MOST_IN_TEN_MINUTES],
					// A store may count only what was asked for after it opened.
					['streams', streams, MOST_STREAMS + stores]
				]) {
					stats[what] = Math.max(stats[what] ?? 0, times - severed);
					if (times > most + severed) {
						fail(`${times} ${what} for ${query} in ten minutes, and its socket was lost ${severed} times`);
					}
				}
			}
			if (world.online) continue;
			const { copy, stored } = world;
			if (page.offline?.get().status !== 'on' || copy?.user !== user || known.anew) continue;
			const { scope } = page.replica;
			if (scope === undefined && known.changed) continue;
			if (scope !== undefined && scope.authorizationGeneration !== copy.scope.authorizationGeneration) continue;
			for (const query of page.queries) {
				const entry = stored.find(({ key }) => key.includes(`query:${query}`));
				if (entry === undefined || world.profile.clock.now() - entry.confirmedAt > LIFETIME / 2) continue;
				// What another page stored since is not read again.
				if (known.disk.get(entry.key) !== entry.confirmedAt) continue;
				// Nor is asked for again what the server has answered with a failure.
				if (!known.unanswered.has(query)) continue;
				// The store forgot the copy while its view was away, and a timeout is no loss.
				if (known.back.get(query) > (known.lost.get(query) ?? 0)) continue;
				count('lasting');
				const { complete, errors, status } = page.shown(query);
				if (complete) continue;
				if (outgrown(entry.cache, page.replica)) {
					count('outgrown');
				} else {
					count('missing');
					fail(`${query} is on the disk, and is not shown after 10 minutes (${status} ${errors[0]?.message}); scope ${scope?.user}, last heard ${known.last}`);
				}
			}
		}
	}
	for (const known of [...pages]) close(known);
	await world.settle();
	return broken && `seed ${seed}: ${broken} (${trace.slice(-10).join(', ')})`;
}
