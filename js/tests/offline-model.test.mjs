/**
 * Random sequences of what happens to pages with an offline copy, against the
 * rules in `src/offline/index.ts`. The judge knows what the service answered to
 * whom, and in which order things happened, whatever the clocks say; it never
 * looks into the store. Tabs hear from the disk, the network and one another
 * after a random while, the disk fills up, servers fail or name nobody, and
 * pages are killed at any moment.
 *
 * With every change of the disk:
 *
 * - the epoch only grows, and does so with every deletion and change of owner;
 * - the owner is the user whom the server named to that very page, in an answer
 *   to a request that was sent after the last change of the epoch by another;
 * - what is saved came with such answers, is what the page showed, and is dated
 *   by the request;
 * - the copy is deleted only by who signed out or was refused, or for its age.
 *
 * With every change of a screen:
 *
 * - what is shown as fresh is what the server gave that very page;
 * - what is shown of the copy is of the user whom the page names and, once a
 *   server has told their rights, was given under these;
 * - it is shown because a request was lost, and the server has not answered
 *   anything to the page since.
 *
 * Single requests are lost at random too, though there is a network.
 *
 * A page opened without a network shows, byte for byte in canonical JSON, what
 * is on the disk, and has no result otherwise. A page that is left alone with a
 * network has stored all that it shows.
 *
 * And each walk is taken again while the clock of every page jumps back and
 * forth: the disk must hold the same after every step.
 *
 * `OFFLINE_SEED=12 node --test tests/offline-model.test.mjs` replays one seed,
 * and `OFFLINE_SEEDS=4000` walks more of them.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createCacheEngine } from '../dist/internal/cache-engine.js';
import { canonicalJson } from '../dist/lib/canonical-json.js';
import { materializeReplicaOperation } from '../dist/replica/materialize.js';
import { DAYS, macrotask } from './fixtures/fake-browser.mjs';
import {
	HOUR,
	LIFETIME,
	NOT_STORED,
	OPTED_IN,
	SAVED,
	STORED,
	World,
	artifact
} from './fixtures/offline-world.mjs';

const SEEDS = Number(process.env.OFFLINE_SEEDS ?? 30);
const STEPS = 60;
const MAX_PAGES = 3;
/** Longer than any clock jumps. */
const AGES = 100 * 365 * 24 * HOUR;
const QUERIES = [...STORED, ...NOT_STORED];
/** The queries that read a list of todos, and which of the two lists. */
const LIST = { all: 'all', states: 'all', notes: 'all', private: 'all', both: 'all', open: 'open' };
/** What a query reads: a list of todos or a result of its own, and one both. */
const reads = (query) => [LIST[query] ?? query, ...(query === 'both' ? ['secrets'] : [])];
const FIELDS = {
	all: ['id', 'title'],
	states: ['id', 'title', 'done'],
	open: ['id', 'title', 'done'],
	notes: ['id', 'title', 'notes', 'pinned'],
	private: ['id', 'title', 'secrets'],
	both: ['id', 'title']
};
const TABLES = {
	all: ['todos'],
	states: ['todos'],
	open: ['todos'],
	count: ['todos'],
	notes: ['notes', 'todos']
};

/** The texts in a result: whose, which row and revision, and under which rights given. */
const texts = (data) => JSON.stringify(data).match(/(?:ada|bob)\/[^"]+/g) ?? [];

/** A row until it is deleted; the text of its title says which life it is in. */
const life = ({ title }) => title.replace(/\.\d+#\w+$/, '');

const same = (one, other) => canonicalJson(one ?? null) === canonicalJson(other ?? null);

/** An envelope or a scope without the user. */
const rightsOf = ({ protocolVersion, schemaHash, authorizationGeneration, cacheScope }) => ({
	protocolVersion,
	schemaHash,
	authorizationGeneration,
	cacheScope
});

const queryOf = ({ key }) => /query:(\w+)/.exec(key)[1];

/** What a stored query says, read without the store. */
function read(row, schema) {
	const engine = createCacheEngine();
	engine.restore(structuredClone(row.cache));
	return engine.readConfirmed(
		(reader) => materializeReplicaOperation(reader, artifact(queryOf(row), schema), {}).data
	);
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
		pick: (values) => values[Math.floor(next() * values.length)],
		some: (values) => values.filter(() => next() < 0.5)
	};
}

class Judge {
	#world;
	#lifetimeMs;
	/** What is known of every page there ever was, by its tab. */
	#pages = new Map();
	/** The disk after the last transaction. */
	#disk;
	/** Every change of the epoch: when, by which tab, and whether it deleted the copy. */
	#raises = [];
	/** Which tab saved a query last. */
	#saver = new Map();
	/** When a server last answered with a text, to anybody. */
	#said = new Map();
	/** When the disk was full last. */
	full = -1;
	/** The first rule that was broken: whoever runs when it is would not pass it on. */
	#broken;

	constructor(world, lifetimeMs) {
		this.#world = world;
		this.#lifetimeMs = lifetimeMs;
		world.profile.committed = (tab) => this.#judge(() => this.#committed(tab));
	}

	#judge(rule) {
		try {
			rule();
		} catch (error) {
			this.#broken ??= error;
		}
	}

	get live() {
		return [...this.#pages.values()].filter(({ page }) => this.#world.pages.has(page));
	}

	open(page) {
		const known = {
			page,
			stores: [],
			/** Every answer under the credential of its time. */
			answers: [],
			/** Texts that came with a name. */
			named: new Set(),
			/** Queries whose last request did not reach the server. */
			unreached: new Set(),
			/** What the page showed of each query as the server's word. */
			fresh: new Map(),
			nameless: false,
			predicting: false
		};
		this.#pages.set(page.tab, known);
		this.renew(known);
		this.store(known, page.user);
		return known;
	}

	/** The page opened a store for `user`. */
	store(known, user) {
		const store = { user, opened: (this.#world.order += 1), causes: new Set(user === null ? ['no-user'] : []) };
		known.stores.push(store);
		known.nobody = false;
		// From here on a deletion by another page is one of what this page knows of.
		known.page.offline.subscribe(({ status }) => {
			if (status === 'on') store.on ??= this.#world.order += 1;
		});
	}

	/** The credential changed: the page holds nothing any more. */
	renew(known) {
		known.nobody = true;
		known.scope = known.emptiedBy = known.before = undefined;
		known.page.generation += 1;
		/** The lists, and the columns of rows with their revision, the server gave this page. */
		known.given = new Set();
		known.texts = new Set();
	}

	render(known, query) {
		known.page.render(query).subscribe(() => {
			this.#judge(() => this.#screen(known, query));
			// While an answer is taken in, the copy may still be there; not when that is done.
			process.nextTick(() => this.#judge(() => this.#network(known, query)));
		});
	}

	leave({ page, unreached }, query) {
		page.leave(query);
		unreached.delete(query);
	}

	stores({ page }, query) {
		return TABLES[query]?.every((table) => page.models.includes(table)) ?? false;
	}

	#hear() {
		for (const { page, query, outcome, scope, data, at, sent } of this.#world.answers.splice(0)) {
			const known = this.#pages.get(page.tab);
			if (sent.generation !== page.generation) continue;
			if (outcome === 'unreached') known.unreached.add(query);
			else known.unreached.clear();
			// The replica drops the answer to what it asked while the one before emptied it.
			const dropped = known.emptiedBy === query;
			if (dropped) known.emptiedBy = undefined;
			const { user: named, causes } = known.stores.at(-1);
			if (outcome === 'refused') causes.add('refused');
			if (outcome !== 'answered') continue;
			const { user } = scope;
			const rights = rightsOf(scope);
			if (known.scope !== undefined && !same(known.scope, rights)) {
				if (dropped && same(known.scope, rightsOf(page.replica.scope ?? {}))) continue;
				const { nobody, scope: under, given, texts: said } = known;
				this.renew(known);
				known.nobody = nobody;
				known.before = { scope: under, given, texts: said };
				known.emptiedBy = query;
			}
			known.scope = rights;
			known.answers.push({ query, user, scope: rights, sent });
			for (const name of reads(query)) known.given.add(name);
			for (const todo of data.todos ?? []) {
				for (const name of Object.keys(todo)) known.given.add(`${life(todo)}.${name}`);
			}
			for (const text of texts(data)) {
				this.#said.set(text, at);
				known.texts.add(text);
				if (user !== undefined) known.named.add(text);
			}
			if (user === undefined) {
				known.nameless = true;
				continue;
			}
			known.nobody = false;
			if (user !== named) causes.add('user-mismatch');
		}
	}

	/** The copy is shown for want of a network alone. */
	#network(known, query) {
		this.#hear();
		const copied = texts(known.page.shown(query)?.data ?? {}).filter((text) => !known.texts.has(text));
		const shares = (other) => other === query || (LIST[other] && LIST[query]);
		assert.ok(
			copied.length === 0 || [...known.unreached].some(shares),
			`${query} shows ${copied[0]} though there is a network`
		);
	}

	/** An answer under another scope is heard here a moment before the replica takes it in. */
	#held(known) {
		const { page, before } = known;
		return before !== undefined && same(before.scope, rightsOf(page.replica.scope ?? {})) ? before : known;
	}

	#screen(known, query) {
		this.#hear();
		const { page } = known;
		const held = this.#held(known);
		const { complete, stale, data } = page.shown(query) ?? {};
		if (data === undefined) return;
		const { user, causes } = known.stores.at(-1);
		const copied = texts(data).filter((text) => !held.texts.has(text));
		if (copied.length > 0) {
			const what = `${query} shows ${copied[0]} to ${user}`;
			assert.ok(stale, `${what} as fresh`);
			assert.ok(copied.every((text) => text.startsWith(`${user}/`)), what);
			const rights = known.scope?.authorizationGeneration.replace('rights:', '#') ?? '';
			assert.ok(copied.every((text) => text.endsWith(rights)), `${what}, whose rights are ${rights}`);
			assert.deepEqual([...causes], [], what);
			assert.ok(!known.nobody, `${what}, before a server has named them`);
			assert.equal(page.state.unconfirmed, page.replica.scope === undefined, what);
		}
		if (!complete || stale || known.predicting) return;
		const given =
			reads(query).every((name) => held.given.has(name)) &&
			(data.todos ?? []).every((todo) =>
				FIELDS[query].every((name) => held.given.has(`${life(todo)}.${name}`))
			);
		assert.ok(given, `${query} shows the copy as the server's word`);
		if (!known.fresh.has(query)) known.fresh.set(query, new Set());
		known.fresh.get(query).add(canonicalJson(data));
	}

	/** A transaction of `tab` changed the disk. */
	#committed(tab) {
		this.#hear();
		const { profile, head, stored } = this.#world;
		const known = this.#pages.get(tab);
		for (const query of known.page.queries) this.#screen(known, query);
		const rows = new Map(stored.map((row) => [row.key, row]));
		const before = this.#disk ?? { head: { id: head.id, count: 0 }, rows: new Map() };
		this.#disk = { head, rows };
		const { owner } = head;
		const held = before.head.owner;
		const raised = head.count - before.head.count;
		assert.equal(head.id, before.head.id);
		assert.ok(raised === 0 || raised === 1, 'the epoch grows by one');

		const since = Math.max(
			-1,
			...this.#raises.filter((raise) => raise.tab !== tab || raise.erased).map(({ order }) => order)
		);
		const counts = (answer) =>
			answer.user === owner.user && same(answer.scope, owner.scope) && answer.sent.order > since;
		if (raised === 0) {
			assert.ok(same(owner, held), 'the owner changed, and the epoch did not');
		} else {
			this.#raises.push({ order: (this.#world.order += 1), tab, erased: owner === undefined });
			if (owner !== undefined) {
				assert.ok(known.answers.some(counts), `nobody said that the copy is ${owner.user}'s`);
			} else {
				assert.equal(rows.size, 0);
				const mayDelete = ({ user, causes }) =>
					causes.has('signed-out') ||
					(causes.has('refused') && (held === undefined || held.user === user));
				assert.ok(known.stores.some(mayDelete), 'the copy was deleted for no reason');
			}
		}

		const goesOn =
			raised === 0 ||
			(owner?.user === held?.user &&
				same(owner?.scope, held?.scope) &&
				held?.models.every((model) => owner.models.includes(model)));
		for (const [key, row] of before.rows) {
			if (rows.get(key) === row) assert.ok(goesOn, 'a row of another copy stayed');
			else if (!rows.has(key) && goesOn) {
				const age = Math.abs(tab.Date.now() - row.confirmedAt);
				assert.ok(age >= this.#lifetimeMs, 'a row was deleted for no reason');
			}
		}
		for (const [key, row] of rows) {
			if (before.rows.get(key) === row) continue;
			const query = queryOf(row);
			assert.ok(
				known.answers.some(
					(answer) => counts(answer) && answer.query === query && answer.sent.at === row.confirmedAt
				),
				`${query} was saved without an answer that counts`
			);
			for (const text of texts(row.cache)) {
				assert.ok(text.startsWith(`${owner.user}/`), `${text} is not ${owner.user}'s`);
				assert.ok(known.named.has(text), `${text} came without a name`);
			}
			if (!known.predicting) {
				const data = canonicalJson(read(row, known.page.schema));
				assert.ok(known.fresh.get(query)?.has(data), `${query} was never shown as ${data}`);
			}
			this.#saver.set(key, tab);
		}
		assert.doesNotMatch(profile.rawText(), /secrets|PREDICTED/);
	}

	/** After a step. */
	check() {
		if (this.#broken !== undefined) throw this.#broken;
		this.#hear();
		for (const known of this.live) {
			const { page } = known;
			for (const query of page.queries) {
				this.#screen(known, query);
				this.#network(known, query);
			}
			const { opened, causes, user } = known.stores.at(-1);
			const { status, reason } = page.state;
			// An answer that the replica let go, for it had a later one, is none.
			const other = ![undefined, user].includes(page.replica.scope?.user);
			const due = [...causes].filter((cause) => cause !== 'user-mismatch' || other);
			const excuse = {
				replaced: this.#raises.some(({ order, tab }) => order > opened && tab !== page.tab),
				'storage-failed': this.full > opened || this.#world.profile.fail.put !== undefined
			};
			if (status === 'off') assert.ok(causes.has(reason) || excuse[reason], `off: ${reason}`);
			else assert.deepEqual(due, [], `a page is ${status}`);
		}
	}

	/** In a walk without jumps: nothing stays on a screen for too long. */
	checkAges() {
		const now = this.#world.profile.now();
		for (const { page, texts: given } of this.live) {
			for (const text of page.queries.flatMap((query) => texts(page.shown(query).data))) {
				const age = now - this.#said.get(text);
				assert.ok(given.has(text) || age < this.#lifetimeMs, `${text} is shown for too long`);
			}
		}
	}

	/**
	 * After all pages had a network and time: all that they show is stored, and
	 * nobody who has heard of the copy before it was deleted has a store.
	 */
	checkStored() {
		const { service } = this.#world;
		const { head, rows } = this.#disk ?? { rows: new Map() };
		let found = 0;
		for (const known of this.live) {
			const { page } = known;
			const { on = Infinity } = known.stores.at(-1);
			const erased = this.#raises.some((raise) => raise.erased && raise.order > on);
			if (erased) assert.equal(page.state.status, 'off', 'a page goes on after a sign-out');
			if (page.state.status !== 'on' || page.schema !== service.schema || known.nameless) continue;
			for (const query of page.queries.filter((query) => this.stores(known, query))) {
				const { complete, stale, data } = page.shown(query);
				if (!complete || stale) continue;
				assert.equal(head.owner?.user, known.stores.at(-1).user);
				const row = [...rows.values()].find((row) => queryOf(row) === query);
				assert.ok(row, `${query} is not stored`);
				if (this.#saver.get(row.key) !== page.tab) continue;
				assert.equal(canonicalJson(read(row, page.schema)), canonicalJson(data), query);
				found += 1;
			}
		}
		return found;
	}

	/** What a page showing these queries without a network must show. */
	expected(known, queries) {
		const { page } = known;
		const { user } = known.stores.at(-1);
		const { owner } = this.#disk?.head ?? {};
		const readable =
			page.state.status === 'on' &&
			owner?.user === user &&
			owner.scope.schemaHash === page.schema;
		const stored = new Map();
		for (const query of queries) {
			const row = [...(this.#disk?.rows.values() ?? [])].find((row) => queryOf(row) === query);
			if (!readable || row === undefined || !this.stores(known, query)) continue;
			if (Math.abs(page.tab.Date.now() - row.confirmedAt) >= this.#lifetimeMs) continue;
			stored.set(query, { data: read(row, page.schema), saved: row.saved, cache: row.cache });
		}
		// Queries share rows, and four of them one list: what was saved last is
		// shown, by every query it has all the fields for.
		const rows = new Map();
		const lists = new Map();
		for (const [query, { data, saved, cache }] of stored) {
			if (data.todos === undefined) continue;
			const list = LIST[query];
			if (saved >= (lists.get(list)?.saved ?? 0)) {
				lists.set(list, { saved, ids: data.todos.map(({ id }) => id) });
			}
			for (const todo of data.todos) {
				const record = cache.records.find(({ key }) => key === `record:Todo:["${todo.id}"]`);
				const incarnation = Number(record.incarnation);
				const held = rows.get(todo.id);
				const row =
					held === undefined || incarnation > held.incarnation ? { incarnation, fields: {} } : held;
				rows.set(todo.id, row);
				if (incarnation < row.incarnation) continue;
				for (const [name, value] of Object.entries(todo)) {
					const revision = Number(record.fields[name]?.revision ?? 0);
					if (revision > (row.fields[name]?.revision ?? -1)) row.fields[name] = { revision, value };
				}
			}
		}
		return new Map(
			queries.map((query) => {
				if (LIST[query] === undefined) {
					const held = stored.get(query);
					return [query, held && canonicalJson(held.data)];
				}
				const list = lists.get(LIST[query]);
				const todos = list?.ids.map((id) =>
					Object.fromEntries(FIELDS[query].map((name) => [name, rows.get(id).fields[name]?.value]))
				);
				const complete =
					query !== 'both' && todos?.every((todo) => !Object.values(todo).includes(undefined));
				return [query, complete ? canonicalJson({ todos }) : undefined];
			})
		);
	}
}

/** Walk once, and tell what was on the disk and the state of the pages after each step. */
async function walk(seed, { lifetimeMs, jumping = false }, stats = {}) {
	const { below, chance, pick, some } = random(seed);
	const world = new World();
	const { service } = world;
	for (const name of ['text', 'count']) {
		const plain = service[name];
		service[name] = (...row) => `${plain.apply(service, row)}#${service.role}`;
	}
	const judge = new Judge(world, lifetimeMs);
	const count = (name) => (stats[name] = (stats[name] ?? 0) + 1);
	// These have random numbers of their own, so that a walk is the same with them.
	const wait = random(~seed);
	const jump = random(seed ^ 0x5bd1e995);
	world.profile.latency = () => {
		if (jumping && jump.chance(0.05)) {
			const page = jump.pick([...world.pages, undefined]);
			if (page !== undefined) {
				page.tab.shifted = Math.floor(10 ** (1 + jump.below(10))) * jump.pick([-1, 0, 1]);
				count('jumped');
			}
		}
		return wait.chance(0.2) ? wait.below(20) : wait.below(3);
	};
	const loses = () => wait.chance(0.15) && count('lost') > 0;
	world.loses = loses;
	world.transit = () => (wait.chance(0.2) ? wait.below(40) : 1 + wait.below(3));
	const trace = [];
	const transcript = [];
	let predictions = 0;
	const live = () => judge.live;

	/** Not awaited where a page may be killed meanwhile: it then never ends. */
	const turns = async (limit) => {
		for (let left = below(limit); left > 0; left -= 1) await macrotask();
	};
	/** The person turns to a page, which looks at the disk again while it waits for answers. */
	const focus = async ({ page }) => {
		if (chance(0.5)) return;
		await turns(30);
		page.tab.dispatch('visibilitychange');
	};
	const room = async () => {
		if (live().length >= MAX_PAGES) await pick(live()).page.close();
	};
	let arrive;
	const release = () => {
		arrive?.();
		arrive = undefined;
	};
	const makeRoom = () => {
		if (world.profile.fail.put !== undefined) judge.full = world.order += 1;
		delete world.profile.fail.put;
	};
	const openPage = (options = {}) => {
		const known = judge.open(world.open({ lifetimeMs, enough: DAYS, ...options }));
		if (jumping) known.page.tab.shifted = (jump.below(2 * HOUR) - HOUR) * jump.pick([0, 1, 24]);
		return known;
	};

	const steps = {
		async visit() {
			await room();
			world.online = chance(0.8);
			const known = openPage();
			for (const query of some(QUERIES)) judge.render(known, query);
			await focus(known);
		},
		/** The point of it all: the page is opened again without a network. */
		async reopen() {
			release();
			await room();
			world.online = false;
			const queries = some(QUERIES).sort(() => below(3) - 1);
			const known = openPage();
			for (const query of queries) judge.render(known, query);
			await world.settle();
			if (!world.pages.has(known.page)) return;
			const expected = judge.expected(known, queries);
			for (const query of queries) {
				const { complete, data, status } = known.page.shown(query);
				const text = expected.get(query);
				assert.equal(complete ? canonicalJson(data) : undefined, text, `${query} is wrong`);
				if (text === undefined) assert.notEqual(status, 'ready');
				count(text === undefined ? 'unavailable' : 'shown');
			}
			assert.equal(
				known.page.state.unconfirmed,
				[...expected.values()].some((text) => text !== undefined),
				'an unconfirmed copy must say so, and only then'
			);
			count('reopened');
		},
		async answer() {
			world.online = true;
			const known = pick(live());
			if (known === undefined || known.page.queries.length === 0) return;
			void known.page.refresh(pick(known.page.queries));
			await world.settle();
		},
		/** The network is gone while a page is open. */
		async lose() {
			world.online = false;
			const known = pick(live());
			for (const query of known?.page.queries ?? []) void known.page.refresh(query);
		},
		async show() {
			const known = pick(live());
			if (known !== undefined) judge.render(known, pick(QUERIES));
		},
		async leave() {
			const known = pick(live());
			if (known?.page.queries.length > 0) judge.leave(known, pick(known.page.queries));
		},
		async edit() {
			for (let edits = 1 + below(4); edits > 0; edits -= 1) {
				const user = pick(['ada', 'bob']);
				const id = String(1 + below(4));
				if (chance(0.3)) world.service.delete(user, 'todos', id);
				else world.service.write(user, 'todos', id, { done: pick(['yes', 'no']) });
				const note = { todo: String(1 + below(4)), pinned: chance(0.5) };
				if (chance(0.3)) world.service.delete(user, 'notes', `${id}n`);
				else world.service.write(user, 'notes', `${id}n`, note);
			}
		},
		async predict() {
			const known = pick(live().filter(({ page }) => page.shown('all')?.data.todos?.length > 0));
			if (known === undefined) return;
			known.predicting = true;
			const { id } = known.page.shown('all').data.todos[0];
			const undo = known.page.predict(id, `PREDICTED${(predictions += 1)}`);
			if (chance(0.5)) await steps.answer();
			await world.advance(SAVED);
			undo();
			known.predicting = false;
			count('predicted');
		},
		async close() {
			await pick(live())?.page.close();
		},
		/** The browser dies, also after an answer and before it is saved. */
		async crash() {
			if (chance(0.5)) await steps.answer();
			await turns(30);
			for (const { page } of live()) page.kill();
			count('crashed');
		},
		async signOut() {
			const known = pick(live());
			if (chance(0.5) && live().length < MAX_PAGES) {
				// Another page is still opening, and may have had its answers.
				world.online = true;
				const late = openPage({ user: world.session ?? 'ada' });
				for (const query of some(QUERIES)) judge.render(late, query);
				await turns(60);
				count('raced');
			}
			world.session = null;
			if (known === undefined || !world.pages.has(known.page)) return;
			known.stores.at(-1).causes.add('signed-out');
			known.page.offline.signOut().then(
				() => count('signedOut'),
				() => count('notSignedOut')
			);
		},
		/** Signing in happens in a page, which opens the store for the new user. */
		async signIn() {
			const before = world.session;
			world.session = pick(['ada', 'ada', 'bob']);
			if (before !== null && before !== world.session) count('switched');
			if (chance(0.5)) return steps.visit();
			const known = pick(live());
			if (known === undefined) return;
			known.page.replica.invalidateAuthorization();
			judge.renew(known);
			known.page.openOffline(world.session, { lifetimeMs });
			judge.store(known, world.session);
			await focus(known);
		},
		async wait() {
			await world.advance(pick([1_000, LIFETIME / 3, LIFETIME - SAVED, LIFETIME]));
		},
		/** The application names a user on its own account, right or wrong. */
		async confuse() {
			await room();
			world.online = chance(0.8);
			const known = openPage({ user: pick(['ada', 'bob']) });
			for (const query of some(QUERIES)) judge.render(known, query);
			if (known.page.user !== world.session) count('confused');
		},
		async renew() {
			const known = pick(live());
			if (known === undefined) return;
			known.page.replica.invalidateAuthorization();
			judge.renew(known);
			count('renewed');
		},
		async deploy() {
			world.service.schema = `schema-${1 + Number(world.service.schema.split('-')[1])}`;
			count('deployed');
		},
		/** While servers are replaced, some of them name the user and others do not. */
		async roll() {
			const [now, later] = [chance(0.3), chance(0.5)];
			world.service.names = later ? () => wait.chance(0.5) : () => now;
			count('rolled');
		},
		async rights() {
			world.service.role = world.service.role === 'member' ? 'guest' : 'member';
		},
		async optOut() {
			for (const { page } of live()) await page.close();
			world.online = chance(0.5);
			const known = openPage({ models: pick([['todos'], [...OPTED_IN]]) });
			for (const query of some(QUERIES)) judge.render(known, query);
		},
		/** The disk is full from now on, or has room again. */
		async fill() {
			if (world.profile.fail.put !== undefined) return makeRoom();
			world.profile.fail.put = new DOMException('disk full', 'QuotaExceededError');
			count('filled');
		},
		async fail() {
			world.failing = !world.failing;
		},
		/** From now on answers are on their way, while other things happen, until they all arrive. */
		async stall() {
			if (arrive !== undefined) return release();
			arrive = world.hold();
			count('stalled');
		},
		/** The browser stops a page, or lets it go on. */
		async freeze() {
			const known = pick(live());
			if (known === undefined) return;
			const { tab } = known.page;
			known.frozen = !known.frozen;
			tab.hears = () => !known.frozen;
			if (!known.frozen) tab.dispatch('visibilitychange');
			count('frozen');
		},
		/** Everything works, and nobody does anything. */
		async rest() {
			release();
			Object.assign(world, { online: true, failing: false, loses: () => false });
			world.service.names = () => true;
			makeRoom();
			for (const known of live()) {
				known.frozen = false;
				known.page.tab.hears = () => true;
				known.page.tab.dispatch('visibilitychange');
				known.page.tab.dispatch('online');
			}
			await world.advance(5 * 60_000);
			stats.stored = (stats.stored ?? 0) + judge.checkStored();
			world.loses = loses;
		}
	};
	const weights = {
		visit: 6, reopen: 9, answer: 10, lose: 2, show: 6, leave: 4, edit: 8, predict: 2, close: 3,
		crash: 2, signOut: 2, signIn: 4, confuse: 2, renew: 2, wait: 2, deploy: 1, roll: 1, rights: 1,
		optOut: 1, fill: 2, fail: 1, stall: 4, freeze: 2, rest: 4
	};
	const deck = Object.entries(weights).flatMap(([name, share]) => Array(share).fill(name));

	/** A page is killed while the step goes on. */
	const kill = async () => {
		await turns(80);
		const known = pick(live());
		if (known === undefined) return;
		known.page.kill();
		count('killed');
	};

	try {
		for (let step = 0; step < STEPS; step += 1) {
			const name = pick(deck);
			const doomed = name !== 'rest' && chance(0.1);
			trace.push(doomed ? `${name}+kill` : name);
			await Promise.all([steps[name](), doomed && kill()]);
			await world.settle();
			judge.check();
			await world.advance(SAVED);
			judge.check();
			if (lifetimeMs === LIFETIME) judge.checkAges();
			transcript.push(
				canonicalJson({
					step: trace.at(-1),
					copy: { ...world.head, id: null },
					rows: world.stored.map(({ key, saved, cache }) => ({ key, saved, cache })),
					pages: live().map(({ page }) => ({ ...page.state, error: null }))
				})
			);
		}
	} catch (error) {
		const steps = `step ${trace.length} (${trace.slice(-12).join(', ')})`;
		const how = `${jumping ? 'jumping' : 'steady'} clocks, ${lifetimeMs / HOUR} h`;
		throw new Error(`OFFLINE_SEED=${seed}, ${how}, ${steps}: ${error.message}`, { cause: error });
	}
	for (const { page } of live()) page.kill();
	return transcript;
}

test('offline copies follow their rules in any order of events, whatever the clocks say', async () => {
	const only = process.env.OFFLINE_SEED;
	const seeds = only === undefined ? Array.from({ length: SEEDS }, (_, at) => at + 1) : [Number(only)];
	const stats = {};
	for (const seed of seeds) {
		await walk(seed, { lifetimeMs: LIFETIME }, stats);
		const steady = await walk(seed, { lifetimeMs: AGES }, stats);
		const jumping = await walk(seed, { lifetimeMs: AGES, jumping: true }, stats);
		for (const [step, was] of steady.entries()) {
			assert.equal(jumping[step], was, `OFFLINE_SEED=${seed}: a clock mattered in step ${step + 1}`);
		}
	}
	if (process.env.OFFLINE_STATS) console.log(stats);
	if (only !== undefined) return;
	// The walk must have been through what it is meant to test.
	const least = {
		reopened: 200, shown: 200, unavailable: 200, stored: 200, predicted: 20, crashed: 20,
		killed: 100, signedOut: 20, notSignedOut: 3, raced: 20, switched: 20, confused: 20, renewed: 20,
		deployed: 20, lost: 200, rolled: 20, filled: 20, stalled: 100, frozen: 20, jumped: 100
	};
	for (const [name, times] of Object.entries(least)) {
		assert.ok(stats[name] >= times, `${name}: only ${stats[name]} of ${times}: ${JSON.stringify(stats)}`);
	}
});
