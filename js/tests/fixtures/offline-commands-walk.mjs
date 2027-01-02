/**
 * Random sequences of what happens to clients that issue commands with an offline
 * store open. Each client is one browser with up to four pages, maybe one without locks,
 * and maybe of builds that ask in other words; some pages hear nothing of the others, some
 * open a store only later, load the code of commands late, wait for their credential, or
 * have a disk that stops answering. The server loses attempts,
 * refuses some, gives the users other rights, answers with a 503 for a while, and projects
 * some commands later than it answers. At the end there is a network, and everybody is
 * signed in and may do all. Some minutes later nothing waits on a
 * page that can send it. Then every page is opened anew, of the latest version, and:
 *
 * - the clients have converged: no command is kept but those that wait for their user,
 *   no prediction is left, and every query of every page is, in canonical JSON, what
 *   the server answers now, and so is the copy, once the page is closed and opened
 *   without a network;
 * - each command took effect at most once, and never after somebody was told that it did
 *   not run, unless it was issued again, those of one client in the order of their
 *   issue, and each in the session it was issued in, whenever that has changed between
 *   the call and the answer;
 * - whatever has become of the stores of a page, its user has the last word on a row: none
 *   of its commands undoes what a later one did. (But one that the server called a reuse
 *   of its id has left the queue, and may run yet, as was told.)
 * - of each command that had no effect somebody was told: who issued it, or whoever
 *   hears of an error that nobody waited for. Or it is still there, and refused. (One
 *   whose page ended before the disk had it is gone with the page, and so may be one
 *   that was given up just before.)
 *
 * While it goes on no page shows a row of another session's than the one the server names
 * to it, or, while the server has not, of another user's than it names itself. A session is
 * that of a user in one organization: in another one it is not theirs.
 */
import assert from 'node:assert/strict';
import { canonicalJson } from '../../dist/lib/canonical-json.js';
import { replicaCommandLayerHeld } from '../../dist/replica/command-runtime/symbols.js';
import { DAYS, deferred, macrotask } from './fake-browser.mjs';
import { CommandService, CommandWorld, REPLAYS_MS, commandPage, kept, slowly } from './offline-commands.mjs';
import { commandId as commandIdOf } from './replica-commands.mjs';
import { SAVED, sessionOf, userOf } from './offline-world.mjs';

const MINUTE = 60_000;
const MAX_PAGES = 4;
const QUERIES = ['tasks', 'undone'];
/** What tells that a command has had no effect; the last, that it was never taken. */
const DID_NOT_RUN = [
	'REPLICA_COMMAND_REJECTED',
	'REPLICA_COMMAND_ABORTED',
	'REPLICA_COMMAND_INPUT_INVALID',
	'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE',
	'REPLICA_COMMAND_ID_IN_USE'
];
/** And what tells that nothing will come of it any more, or that its user has to act. */
const FINAL = [...DID_NOT_RUN, 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS'];

/**
 * Every title begins with the session it is of. Before the server has named anybody to a
 * page nobody knows that: `ada?` is of her, in whichever organization.
 */
const whose = (title) => /^[^:/]+/.exec(title)[0];
const unsure = (owner) => owner.endsWith('?');
const belongs = (owner, session) =>
	unsure(owner) ? userOf(session) === owner.slice(0, -1) : owner === session;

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

/**
 * Runs with the timers of the command runtime, which watches over what the server projects
 * later, on the clock of `profile`.
 */
async function timed(profile, run) {
	const { setTimeout, clearTimeout } = globalThis;
	globalThis.setTimeout = (callback, ms) => profile.clock.setTimeout(callback, ms);
	globalThis.clearTimeout = (id) => profile.clock.clearTimeout(id);
	try {
		await run();
	} finally {
		Object.assign(globalThis, { setTimeout, clearTimeout });
	}
}

/** `seen` counts what the walks have met, so that a test can tell that they do. */
export async function walk(seed, steps, reported, seen = {}, trace = () => undefined) {
	const worlds = Array.from({ length: 3 }, () => new CommandWorld());
	await timed(worlds[0].profile, () => walkIn(worlds, seed, steps, reported, seen, trace));
}

async function walkIn(worlds, seed, steps, reported, seen, trace) {
	// The copies that the last walk opened have told once more of what waits for its user.
	reported.length = 0;
	const dice = random(seed);
	const met = (what) => (seen[what] = (seen[what] ?? 0) + 1);
	/** Every command that was issued, by its id, and those that the disk has had. */
	const issued = new Map();
	const saved = new Set();
	/** Those that were refused, and that their user has issued again. */
	const retried = new Set();
	let skew = 0;
	let number = 0;

	const clients = ['ada', 'ada', 'bob'].map((user, at) => {
		const world = worlds[at];
		world.session = user;
		// Some browsers have no locks: each of their pages sends what comes first.
		const missing = dice.chance(0.2) ? ['navigator'] : [];
		if (missing.length > 0) met('without locks');
		return { world, user, trouble: 0, pages: [], opened: [], missing };
	});
	const [{ world: first }] = clients;
	const service = new CommandService(() => first.profile.now() + skew);
	const write = service.write.bind(service);
	service.write = (...change) => {
		write(...change);
		push();
	};
	const push = () => {
		for (const { pages } of clients) {
			for (const { sockets } of pages) {
				for (const socket of sockets) if (!socket.closed) socket.push();
			}
		}
	};
	/** How often an attempt of a command ends without one of its answers. */
	let unwell = 0;
	/** And how often it is refused before it runs, or cannot be told of. */
	let strict = 0;
	/** Those of which it has said that their id is taken, which says nothing of whether they run later. */
	const reused = new Set();
	service.fails = (_name, _input, commandId) => {
		if (dice.chance(unwell)) {
			met('ended without an answer');
			return dice.pick(['INTERNAL', 'INTERNAL', 'crash']);
		}
		if (!dice.chance(strict)) return undefined;
		met('refused');
		const code = dice.pick(['FORBIDDEN', 'BAD_REQUEST', 'NOT_FOUND', 'UNAUTHORIZED', 'COMMAND_IN_PROGRESS', 'COMMAND_ID_REUSE']);
		if (code === 'COMMAND_ID_REUSE') reused.add(commandId);
		return code;
	};
	service.lags = true;
	const project = () => {
		if (service.backlog.length > 0) met('projected later');
		service.project();
		push();
	};
	for (const client of clients) {
		const { world } = client;
		world.service = service;
		world.loses = () => dice.chance(client.trouble);
		world.silences = () => dice.chance(client.trouble);
		world.transit = () => dice.below(3);
		world.profile.latency = () => 1 + dice.below(3);
		world.profile.committed = () => {
			// One that is issued again under its id is not there yet if the one before it is.
			for (const { commandId, refused } of kept(world)) if (refused === undefined) saved.add(commandId);
		};
	}

	const settle = async () => {
		for (const { world } of clients) await world.settle();
	};
	const after = (ms) => new Promise((resolve) => void worlds[0].profile.clock.setTimeout(resolve, ms));
	const open = (client, user = userOf(client.world.session) ?? client.user, late = false) => {
		const build = dice.pick(['', '', 'other']);
		if (build !== '') met('another build');
		const eager = dice.chance(0.3);
		if (eager) met('code that is there from the start');
		const page = commandPage(client.world, {
			user,
			missing: client.missing,
			enough: DAYS,
			build,
			eager,
			session: {
				getAuth: () => {
					if (!dice.chance(client.slow ?? 0)) return {};
					met('a slow credential');
					return after(dice.pick([1, 50, 300])).then(() => ({}));
				}
			},
			...(late ? { offline: false } : {})
		});
		for (const query of QUERIES) page.render(query, { live: dice.chance(0.5) });
		client.pages.push(page);
		client.opened.push(page);
		return page;
	};
	const end = async (client, page, how) => {
		client.pages = client.pages.filter((other) => other !== page);
		for (const socket of page.sockets) socket.close();
		await page[how]();
	};
	const off = (page) => page.offline === undefined || page.state.status === 'off';
	const connect = (client, online) => {
		client.world.online = online;
		for (const page of client.pages) {
			if (online) page.tab.dispatch('online');
			else for (const socket of page.sockets) if (!socket.closed) socket.onclose?.({ code: 1006 });
		}
	};
	/** Whatever is on its way then arrives in this `session`. */
	const signedIn = async (client, session) => {
		if (dice.chance(0.5)) await settle();
		client.world.session = session;
	};
	/** An id that was issued before, of a command that did not run, or that its user has to decide on. */
	const again = (client, page, session) => {
		// Without a store, or a disk, nobody tells that of it, which may have it as refused.
		if (off(page) || client.hung) return undefined;
		const refused = new Set(kept(client.world).filter((one) => one.refused !== undefined).map(({ commandId }) => commandId));
		const free = [...issued].filter(
			([commandId, { client: by, page: on, session: of, name }]) =>
				by === client &&
				of === session &&
				name !== 'secret.write' &&
				// Whoever issues it again does not wait for it.
				!(on.tab.alive && on.outcomes.get(commandId) === 'pending') &&
				(refused.has(commandId) || on.outcomes.get(commandId) === 'REPLICA_COMMAND_ABORTED')
		);
		if (free.length === 0) return undefined;
		const [commandId] = dice.pick(free);
		// What was told of it then was of the one before.
		for (let at = reported.length - 1; at >= 0; at -= 1) {
			if (reported[at].commandId === commandId) reported.splice(at, 1);
		}
		// Another page may be about to tell of that one too.
		if (refused.has(commandId)) retried.add(commandId);
		saved.delete(commandId);
		met('issued again');
		return commandId;
	};

	const does = {
		edit(client, page) {
			// Who sits there sees rows, and whose they are, or the page has just begun.
			const rows = page?.shown('tasks').data?.todos ?? [];
			const blank = page?.replica.scope === undefined && page?.offline !== undefined && !off(page);
			if (page === undefined || (rows.length === 0 && !blank)) return;
			if (!blank && client.world.session !== null && userOf(client.world.session) !== page.user) return;
			const owner = rows.map(({ title }) => whose(title)).find((one) => !unsure(one));
			const session = owner ?? sessionOf(page.replica.scope ?? {}) ?? `${page.user}?`;
			const { id } = rows.length === 0 ? { id: '1' } : dice.pick(rows);
			if (unsure(session)) met('issued before anybody was named');
			if (page.offline !== undefined && off(page)) met('issued after the store has ended');
			const title = `${session}:${dice.pick(['', '', '', '', 'refuse ', 'unfit: BAD_REQUEST ', 'unfit: FORBIDDEN '])}${(number += 1)}`;
			const [name, input] = dice.pick([
				['todo.rename', { id, title }],
				['todo.finish', { id, done: dice.pick(['yes', 'no']), ...(service.contract < 3 ? {} : { title }) }],
				['todo.create', { id: `n${number}`, title, done: 'no' }],
				['todo.add', { id: `n${number}`, title, done: 'no' }],
				// It is not kept, and waits for what is, if that is of the same row.
				...(dice.chance(0.3) ? [['secret.write', { id, title }]] : [])
			]);
			if (name === 'todo.rename' && page.contract > 2) return;
			const repeats = name !== 'secret.write' && !unsure(session) && dice.chance(0.2);
			const commandId = (repeats ? again(client, page, session) : undefined) ?? commandIdOf(number);
			const gives = new AbortController();
			const call = page.issue(name, input, { commandId, signal: gives.signal });
			// What the disk has by now comes before it, whichever page had it written.
			const had = new Set(saved);
			issued.set(commandId, { client, page, session, number, had, name, input, gives, alone: off(page) });
			// Some applications load the page anew as they hear that something has failed.
			if (dice.chance(0.2)) {
				call.catch(() => {
					if (!page.tab.alive) return;
					met('left as it heard of a failure');
					void end(client, page, 'kill');
				});
			}
			met(client.world.online ? 'issued' : 'issued offline');
		},
		/** Who waits for a command does so no longer. */
		async giveUp(client, page) {
			const waits = [...(page?.outcomes ?? [])].filter(([, outcome]) => outcome === 'pending');
			if (waits.length === 0) return;
			const [commandId] = dice.pick(waits);
			issued.get(commandId).gives.abort();
			met('given up');
			if (dice.chance(0.5)) return;
			await settle();
			// Whether the disk is there or not: who waits for it is told, unless that has it.
			const told = page.outcomes.get(commandId) !== 'pending' || saved.has(commandId);
			// But one that says nothing may not have taken it either.
			const silent = client.faulty && !page.tab.told();
			assert.ok(told || silent || !page.tab.alive, 'who gives up what the disk never had still waits');
		},
		disconnect: (client) => connect(client, false),
		connect: (client) => connect(client, true),
		trouble: (client) => void (client.trouble = client.trouble > 0 ? 0 : 0.3),
		async reload(client, page) {
			if (page !== undefined) await end(client, page, dice.pick(['close', 'kill']));
			open(client);
		},
		async close(client, page) {
			if (page !== undefined) await end(client, page, dice.pick(['close', 'kill']));
		},
		open(client) {
			if (client.pages.length === MAX_PAGES) return;
			const late = dice.chance(0.2);
			if (late) met('a store that is opened later');
			open(client, undefined, late);
		},
		/** A page that begins, and uses its commands before it has their code. */
		async begin(client) {
			if (client.pages.length === MAX_PAGES) return;
			const { loads } = client.world;
			const { promise, resolve } = deferred();
			client.world.loads = () => promise;
			const page = open(client);
			for (let steps = 1 + dice.below(5); steps > 0 && page.tab.alive; steps -= 1) {
				for (let turns = dice.pick([0, 5, 40, 80]); turns > 0; turns -= 1) await macrotask();
				await does[dice.pick(['edit', 'edit', 'edit', 'replace', 'replace', 'nobody', 'reopen', 'giveUp', 'renew', 'rights'])](client, page);
			}
			client.world.loads = loads;
			resolve(true);
			met('code that loads late');
		},
		/** It takes its time to say who is signed in. */
		slow: (client) => void (client.slow = client.slow > 0 ? 0 : 0.5),
		/** The application notices that its store is off, and opens one for who is signed in. */
		reopen(client, page) {
			if (page === undefined || !off(page)) return;
			page.tab.told = () => true;
			page.openOffline((page.user = userOf(client.world.session) ?? page.user));
		},
		/** It does so while a command is on its way, and then its user has other rights. */
		async reopenLate(client, page) {
			if (page === undefined || !off(page)) return;
			const { transit } = client.world;
			client.world.transit = () => dice.below(80);
			for (const next of ['reopen', 'rights']) {
				does.edit(client, page);
				for (let turns = dice.below(30); turns > 0; turns -= 1) await macrotask();
				does[next](client, page);
			}
			client.world.transit = transit;
			void page.refresh('tasks').catch(() => undefined);
			met('a store that opens as a command is on its way');
		},
		/** Or an effect runs again, and opens another one in its place, whose disk may be slow. */
		replace(client, page) {
			if (page === undefined || off(page)) return;
			if (page.slow === undefined) slowly(page, client.world.profile.clock);
			page.slow = dice.pick([0, 0, 50, 150, 5_000]);
			if (page.slow > 100) met('a disk that is slow to open');
			page.openOffline(page.user);
			met('replaced');
		},
		/** The application does not know who is signed in, for a while. */
		nobody(_client, page) {
			if (page === undefined || off(page)) return;
			page.openOffline(null);
			met('a store for nobody');
		},
		/** The application has another token for the same session. */
		renew(_client, page) {
			if (page === undefined) return;
			page.client.invalidateAuthorization();
			if (dice.chance(0.5)) void page.refresh('tasks').catch(() => undefined);
			met('another token');
		},
		project,
		unwell: () => void (unwell = unwell > 0 ? 0 : 0.4),
		strict: () => void (strict = strict > 0 ? 0 : 0.3),
		/** All users have other rights from now on, or none to issue a command. */
		rights() {
			service.role = dice.pick(['member', 'owner', 'guest']);
			met('other rights');
		},
		/** The server is up, and answers nobody for a while. */
		failing(client) {
			client.world.failing = !client.world.failing;
			if (client.world.failing) met('a 503');
		},
		/** A page that the browser froze hears nothing of the others. */
		deaf(_client, page) {
			if (page === undefined) return;
			const hears = page.tab.hears();
			page.tab.hears = () => !hears;
			if (hears) met('deaf');
		},
		/** Its disk takes what it is given, and says nothing any more. */
		hang(client, page) {
			if (page === undefined) return;
			page.tab.told = () => false;
			client.hung = true;
			met('a disk that hangs');
		},
		/** Or it does not take one thing, and takes what comes after that. */
		fault(client) {
			client.world.profile.failsOnce(new DOMException('no', 'QuotaExceededError'));
			client.hung = client.faulty = true;
			met('a write that fails');
		},
		async expire(client) {
			await signedIn(client, null);
			met('expired');
		},
		signIn: (client) => signedIn(client, client.user),
		/** Somebody else signs in, and no page is told: the browser sends the cookie. */
		async handOver(client) {
			await signedIn(client, client.user === 'ada' ? 'bob' : 'ada');
			met('handed over');
		},
		/** Or the same user goes on in another organization. */
		async move(client) {
			const { session } = client.world;
			if (session === null) return;
			const user = userOf(session);
			await signedIn(client, session === user ? `${user}@south` : user);
			met('in another organization');
		},
		/** At any moment between the call of a command and its answer. */
		async overtake(client, page) {
			const before = number;
			does.edit(client, page);
			if (number === before) return;
			for (let turns = dice.below(45); turns > 0; turns -= 1) await macrotask();
			client.world.session = dice.pick(['ada', 'bob', 'ada@south', 'bob@south', null]);
			if (dice.chance(0.3)) page.client.invalidateAuthorization();
			met('overtaken');
		},
		async signOut(client, page) {
			if (page?.offline === undefined || !page.tab.told()) return;
			let ended;
			page.offline.signOut().then(() => (ended = 'done'), (error) => (ended = error));
			// Who hears that a command is deleted may leave before the sign-out is done.
			for (let turns = 1; ended === undefined && page.tab.alive; turns += 1) {
				await macrotask();
				// Its disk may be slow to open.
				if (turns % 200 === 0) await client.world.advance(1_000);
			}
			// It says so if the disk did not take that.
			if (page.tab.alive && ended?.name !== 'QuotaExceededError') assert.equal(ended, 'done');
			met('signed out');
		},
		async sleep(client) {
			await client.world.advance(dice.pick([100, 3_000, MINUTE]));
		},
		deploy() {
			if (service.contract === 3) return;
			service.deploy(service.contract + 1);
			met('deployed');
		},
		async month() {
			skew += REPLAYS_MS + 1;
			met('a month');
		}
	};
	const often = { edit: 14, sleep: 6, connect: 3, disconnect: 3, trouble: 2, reload: 2, reopen: 2, giveUp: 2, project: 2 };
	const rarely = {
		open: 2, close: 1, expire: 1, signIn: 2, handOver: 1, move: 1, overtake: 2, signOut: 0.6, deploy: 0.4, month: 0.2, replace: 2, nobody: 1, renew: 1,
		unwell: 1, strict: 1, rights: 1, failing: 1, deaf: 1, hang: 0.2, fault: 0.4, reopenLate: 1, begin: 2, slow: 1
	};
	const bag = Object.entries({ ...often, ...rarely }).flatMap(([name, weight]) =>
		Array.from({ length: weight * 5 }, () => name)
	);

	/** What a page shows is of the session that the server names, or else of the user it named itself. */
	const strangers = () => {
		for (const page of clients.flatMap(({ pages }) => pages)) {
			const session = sessionOf(page.replica.scope ?? {});
			for (const query of QUERIES) {
				for (const { title } of page.shown(query).data?.todos ?? []) {
					const theirs = belongs(whose(title), session ?? page.user) || (session === undefined && userOf(whose(title)) === page.user);
					assert.ok(theirs, `a page of ${session ?? page.user} shows ${title}`);
				}
			}
		}
	};

	for (const client of clients) open(client);
	await settle();
	for (let step = 0; step < steps; step += 1) {
		const client = dice.pick(clients);
		const what = dice.pick(bag);
		const page = client.pages.length > 0 ? dice.pick(client.pages) : undefined;
		await does[what](client, page);
		trace(step, clients.indexOf(client), what, page?.user, page?.offline?.get(), client.world.session, number);
		if (dice.chance(0.3)) await settle();
		else for (let turns = dice.below(12); turns > 0; turns -= 1) await macrotask();
		// A page that heard just now that somebody else is signed in names them next.
		for (const page of clients.flatMap(({ pages }) => pages)) {
			if (page.offline === undefined || page.state.reason === 'user-mismatch') page.user = page.replica.scope?.user ?? page.user;
		}
		strangers();
	}

	/* The end. */
	unwell = 0;
	strict = 0;
	if (service.role === 'guest') service.role = 'member';
	service.lags = false;
	project();
	const calm = async (client, session) => {
		for (const page of [...client.pages]) await end(client, page, 'close');
		client.trouble = client.slow = 0;
		client.world.transit = () => 1;
		client.world.session = session;
		client.world.online = true;
		const page = open(client);
		await client.world.advance(3 * MINUTE);
		return page;
	};
	for (const client of clients) {
		client.trouble = client.slow = 0;
		client.world.failing = false;
		delete client.world.profile.fail.put;
		client.world.transit = () => 1;
		client.world.session = client.user;
		for (const page of client.pages) page.tab.hears = () => true;
		connect(client, true);
	}
	for (const client of clients) {
		const { world, user } = client;
		const there = client.pages.length;
		// The last command may be on its way to the disk.
		await world.advance(3 * MINUTE);
		if (client.pages.length < there) {
			// What a page has left that crashed the others find once they are shown again.
			for (const { tab } of client.pages) tab.dispatch('visibilitychange');
			await world.advance(3 * MINUTE);
		}
		// While one of an older version is open, what its callers wait for stays.
		const able = client.pages.some(({ contract }) => contract !== service.contract)
			? []
			: client.pages.filter((page) => !off(page) && sessionOf(page.replica.scope ?? {}) === user);
		if (able.length > 0) {
			met('goes on');
			const waits = kept(world).filter((one) => sessionOf(one) === user && one.refused === undefined);
			assert.deepEqual(waits, [], 'it waits, though there is a page that could send it');
		}
		for (const page of able) {
			const waits = [...page.outcomes].filter(([, outcome]) => outcome === 'pending');
			assert.deepEqual(waits, [], 'a caller waits for nothing');
		}
		const others = new Set(kept(client.world).map(sessionOf));
		others.delete(client.user);
		for (const session of [...others, client.user]) await calm(client, session);
	}
	// What the later ones changed the earlier ones hear of by themselves, if they are live.
	for (const { world, pages } of clients) {
		await world.advance(SAVED);
		for (const page of pages) for (const query of QUERIES) void page.refresh(query);
		await world.advance(SAVED);
	}

	const told = new Map();
	const tell = (commandId, code) => told.set(commandId, [...(told.get(commandId) ?? []), code]);
	for (const error of reported.splice(0)) {
		assert.ok(issued.has(error.commandId), `an unexpected error: ${error.stack ?? error}`);
		tell(error.commandId, error.code);
	}
	for (const [commandId, { page }] of issued) tell(commandId, page.outcomes.get(commandId));
	const ran = new Map();
	for (const { user: session, commandId, input } of service.ran) {
		assert.ok(!ran.has(commandId), `${commandId} took effect twice`);
		ran.set(commandId, { at: ran.size, session, input: canonicalJson(input) });
		const { session: of, name, number: which } = issued.get(commandId);
		assert.ok(belongs(of, session), `${name} ${which} of ${of} ran for ${session}`);
		if (input.title !== undefined) assert.ok(belongs(whose(input.title), session));
	}
	const waiting = new Set();
	for (const { world } of clients) {
		for (const { commandId, refused } of kept(world)) {
			assert.equal(typeof refused, 'string', `${commandId} is still kept`);
			waiting.add(commandId);
			met('needs its user');
		}
	}
	for (const [commandId, { client, page, name, number: which, gives, input }] of issued) {
		const outcome = page.outcomes.get(commandId);
		// Another page has taken it back, and this one had not heard that its id is free.
		if (outcome === 'REPLICA_COMMAND_ID_IN_USE') met('still in use');
		const answered = typeof outcome === 'object';
		// Without a store it is as it always was: the promise says what is known.
		const heard = told
			.get(commandId)
			.some((code) => (saved.has(commandId) ? FINAL.includes(code) : code !== 'pending'));
		const unsaved = !saved.has(commandId) || (gives.signal.aborted && !ran.has(commandId));
		if (unsaved && !page.tab.alive && outcome === 'pending') {
			met('gone with its page');
			continue;
		}
		// Whether the disk has let go of it nobody could tell.
		if (gives.signal.aborted && client.hung && outcome === 'REPLICA_COMMAND_OUTCOME_PENDING') continue;
		if (answered) assert.ok(ran.has(commandId), `${commandId} succeeded and did not run: ${outcome.stack ?? ''}`);
		assert.ok(
			ran.has(commandId) || heard,
			`nobody heard of ${name} ${which} (${commandId}): ${told.get(commandId)}`
		);
		if (waiting.has(commandId)) assert.ok(heard, `nobody heard that ${commandId} waits`);
		// One that was refused may have run before, with the input that it had then.
		if (ran.has(commandId) && (!retried.has(commandId) || ran.get(commandId).input === canonicalJson(input))) {
			// That the id is taken says nothing of the one before, which has it.
			const codes = retried.has(commandId) ? [outcome].filter((code) => code !== 'REPLICA_COMMAND_ID_IN_USE') : told.get(commandId);
			const wrong = codes.find((code) => DID_NOT_RUN.includes(code));
			assert.equal(wrong, undefined, `${commandId} did run`);
		}
		met(ran.has(commandId) ? 'ran' : 'did not run');
	}
	for (const client of clients) {
		const order = [...issued]
			.filter(([commandId, command]) => command.client === client && ran.get(commandId)?.input === canonicalJson(command.input))
			.map(([commandId, command]) => ({ ...command, id: commandId, at: ran.get(commandId).at, session: ran.get(commandId).session }));
		for (const one of order) {
			// It has left the queue, and somebody was told that it may run yet.
			if (reused.has(one.id)) continue;
			for (const other of order) {
				const before =
					one.session === other.session &&
					![one.name, other.name].includes('secret.write') &&
					// Without a store only what changes the same row waits for each other.
					!one.alone && !other.alone &&
					one.number < other.number &&
					// Nor if no disk has had it, for its store has ended; and if a disk fails no
					// page knows of what another has there.
					saved.has(one.id) && saved.has(other.id) &&
					(one.page === other.page || (other.had.has(one.id) && !client.hung));
				if (before) assert.ok(one.at < other.at, `${other.number} ran before ${one.number}`);
				// Whatever has become of the stores of a page, its user has the last word on a row.
				// But another tab, which knows of none that is not kept, may send the next one.
				const elsewhere =
					!saved.has(one.id) &&
					client.opened.some(
						({ sent }) => sent !== one.page.sent && sent.some(({ name, commandId }) => name !== 'status' && commandId === other.id)
					);
				const undone =
					!elsewhere &&
					one.page === other.page &&
					one.session === other.session &&
					one.input.id === other.input.id &&
					one.number < other.number;
				if (undone) assert.ok(one.at < other.at, `${one.number} ran over ${other.number}`);
			}
		}
	}

	const fresh = (user, query) => canonicalJson(service.resolve(user, query).data);
	for (const client of clients) {
		const [page] = client.pages;
		for (const query of QUERIES) {
			const { data, complete, stale } = page.shown(query);
			assert.deepEqual([complete, stale], [true, false], query);
			assert.equal(canonicalJson(data), fresh(page.user, query), 'after the walk');
		}
		for (const commandId of issued.keys()) {
			assert.ok(!page.replica[replicaCommandLayerHeld](commandId), 'a prediction is left');
		}
		await end(client, page, 'close');
		client.world.online = false;
		const copy = open(client, page.user);
		await client.world.advance(SAVED);
		for (const query of QUERIES) {
			assert.equal(canonicalJson(copy.shown(query).data ?? null), fresh(page.user, query), 'the copy');
		}
		await end(client, copy, 'close');
	}
}
