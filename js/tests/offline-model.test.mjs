/**
 * Random sequences of what happens to a page with an offline copy, against a
 * model of the rules in `src/offline/index.ts`. The model knows what the
 * service answered to whom and what each page showed; it never looks into the
 * store. After every step:
 *
 * - the disk holds exactly the queries the model expects, all of one user, and
 *   nothing of a table that is not opted in and no prediction;
 * - a page opened without a network shows, byte for byte in canonical JSON,
 *   the last confirmed results its user saw, and has no result otherwise.
 *
 * `OFFLINE_SEED=12 node --test tests/offline-model.test.mjs` replays one seed.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { canonicalJson } from '../dist/lib/canonical-json.js';
import { LIFETIME, NOT_STORED, OPTED_IN, SAVED, STORED, World } from './fixtures/offline-world.mjs';

const SEEDS = 40;
const STEPS = 60;
const MAX_PAGES = 3;
const QUERIES = [...STORED, ...NOT_STORED];
/** The queries that read a list of todos, and which of the two lists. */
const LIST = { all: 'all', states: 'all', notes: 'all', private: 'all', open: 'open' };
const FIELDS = {
	all: ['id', 'title'],
	states: ['id', 'title', 'done'],
	open: ['id', 'title', 'done'],
	notes: ['id', 'title', 'notes', 'pinned'],
	private: ['id', 'title', 'secrets']
};
const TABLES = {
	all: ['todos'],
	states: ['todos'],
	open: ['todos'],
	count: ['todos'],
	notes: ['notes', 'todos']
};

/** A row until it is deleted; the text of its title says which life it is in. */
const life = ({ title }) => title.replace(/\.\d+$/, '');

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

/** What the rules say is on the disk, and which pages still take part. */
class Model {
	copy;
	pages = new Map();

	open(page, now) {
		const { user, models, schema } = page;
		const state = {
			page,
			user,
			models,
			schema,
			on: true,
			confirmed: false,
			/** The scope this page knows of: the disk's or, once confirmed, the server's. */
			known: undefined,
			answeredAt: now,
			/** The lists, and the columns of rows, the server itself gave this page. */
			given: new Set(),
			/** What each query showed last, all of it the server's. */
			last: new Map()
		};
		this.pages.set(page, state);
		if (user === null) {
			state.on = false;
			return this.replace(undefined);
		}
		const { copy } = this;
		if (copy?.user !== user || !copy.models.every((model) => models.includes(model))) {
			this.replace({ user, models, scope: undefined, queries: new Map() }, state);
		} else {
			// Whoever opened the copy last decides which tables it may hold.
			for (const other of this.pages.values()) {
				if (other.user !== user || canonicalJson(other.models) !== canonicalJson(models)) other.on = false;
			}
			copy.models = models;
			this.sweep(now);
		}
		state.known = this.copy.scope;
	}

	/** Another copy: every page of the one before is left behind. */
	replace(copy, by) {
		this.copy = copy;
		for (const state of this.pages.values()) {
			if (state === by || !state.on) continue;
			const waiting =
				copy !== undefined &&
				state.known === undefined &&
				state.user === copy.user &&
				canonicalJson(state.models) === canonicalJson(copy.models);
			if (!waiting) state.on = false;
		}
	}

	sweep(now) {
		for (const [query, { at }] of this.copy?.queries ?? []) {
			if (now - at >= LIFETIME) this.copy.queries.delete(query);
		}
	}

	stores(state, query) {
		return TABLES[query]?.every((table) => state.models.includes(table)) ?? false;
	}

	/** An old copy is found out by the first query of the new version. */
	render(state, query) {
		const { copy } = this;
		if (!state.on || state.confirmed || !this.stores(state, query)) return;
		if (state.known === undefined || state.known.schemaHash === state.schema) return;
		state.known = undefined;
		this.replace({ ...copy, scope: undefined, queries: new Map() }, state);
	}

	answered(state, { query, outcome, scope, data, at }) {
		if (!state.on) return;
		if (outcome === 'answered') {
			state.answeredAt = at;
			state.given.add(LIST[query] ?? query);
			for (const todo of data.todos ?? []) {
				for (const name of Object.keys(todo)) state.given.add(`${life(todo)}.${name}`);
			}
		}
		if (outcome === 'refused' && !state.confirmed) {
			state.on = false;
			return this.replace(undefined);
		}
		if (outcome !== 'answered') return;
		// Another scope is other rights or another user, unless the schema changed
		// too and the page was only opened: then the copy begins again.
		const other = [state.known, this.copy.scope].find(
			(known) => known !== undefined && canonicalJson(known) !== canonicalJson(scope)
		);
		if (other !== undefined && (state.confirmed || other.schemaHash === scope.schemaHash)) {
			state.on = false;
			return this.replace(undefined);
		}
		if (state.confirmed) return;
		state.confirmed = true;
		state.known = scope;
		if (other !== undefined) this.replace({ ...this.copy, scope, queries: new Map() }, state);
		this.copy.scope = scope;
	}

	/** Whether what a page shows is all the server's, and nothing the copy's. */
	given(state, query, { todos = [] }) {
		return (
			state.given.has(LIST[query] ?? query) &&
			todos.every((todo) => FIELDS[query].every((name) => state.given.has(`${life(todo)}.${name}`)))
		);
	}

	/** A page shows this, and all of it is the server's. */
	seen(state, query, text, answeredAt, changedAt) {
		const before = state.last.get(query);
		if (answeredAt === undefined && before?.text === text) return false;
		const at = answeredAt ?? changedAt ?? before?.at ?? state.answeredAt;
		state.last.set(query, { text, at });
		return { query, text, at };
	}

	save({ query, text, at }) {
		const held = this.copy.queries.get(query);
		if (held === undefined || held.at <= at) this.copy.queries.set(query, { text, at });
	}

	/** What a page showing these queries without a network must show. */
	shown(state, queries) {
		const stored = new Map(
			queries.flatMap((query) => {
				const held = state.on ? this.copy.queries.get(query) : undefined;
				return held !== undefined && this.stores(state, query) ? [[query, held]] : [];
			})
		);
		// Queries share rows, and four of them one list: the newest is shown, by
		// every query it has all the fields for.
		const rows = new Map();
		const lists = new Map();
		for (const [query, { text, at }] of stored) {
			const { todos } = JSON.parse(text);
			if (todos === undefined) continue;
			const list = LIST[query];
			if (at > (lists.get(list)?.at ?? -1)) lists.set(list, { at, ids: todos.map(({ id }) => id) });
			for (const todo of todos) {
				const [life, revision] = todo.title.split('@')[1].split('.').map(Number);
				const known = rows.get(todo.id);
				const row = known === undefined || life > known.life ? { life, fields: {} } : known;
				rows.set(todo.id, row);
				if (life < row.life) continue;
				for (const [name, value] of Object.entries(todo)) {
					if (revision > (row.fields[name]?.revision ?? -1)) row.fields[name] = { revision, value };
				}
			}
		}
		return new Map(
			queries.map((query) => {
				if (LIST[query] === undefined) return [query, stored.get(query)?.text];
				const list = lists.get(LIST[query]);
				const todos = list?.ids.map((id) =>
					Object.fromEntries(FIELDS[query].map((name) => [name, rows.get(id).fields[name]?.value]))
				);
				const complete = todos?.every((todo) => !Object.values(todo).includes(undefined));
				return [query, complete ? canonicalJson({ todos }) : undefined];
			})
		);
	}
}

async function walk(seed, stats) {
	const { below, chance, pick, some } = random(seed);
	const world = new World();
	const model = new Model();
	const trace = [];
	const now = () => world.profile.clock.now();
	let predictions = 0;

	const live = () => [...model.pages.values()];

	/** Tell the model what happened since the last time, in order. */
	const absorb = ({ saved = true } = {}) => {
		const events = world.answers.splice(0);
		for (const event of events) {
			const state = model.pages.get(event.page);
			if (state !== undefined) model.answered(state, event);
		}
		const toSave = [];
		for (const state of live()) {
			if (!state.on || !state.confirmed) continue;
			const own = events.filter(({ page, outcome }) => page === state.page && outcome === 'answered');
			for (const query of state.page.queries) {
				const { complete, stale, data } = state.page.shown(query);
				if (!model.stores(state, query) || !complete || stale) continue;
				if (!model.given(state, query, data)) continue;
				const seen = model.seen(
					state,
					query,
					canonicalJson(data),
					own.findLast((event) => event.query === query)?.at,
					own.at(-1)?.at
				);
				if (seen) toSave.push(seen);
			}
		}
		if (saved) for (const seen of toSave) model.save(seen);
	};

	const render = (state, query) => {
		state.page.render(query);
		model.render(state, query);
	};

	const openPage = (options = {}) => {
		const page = world.open(options);
		model.open(page, now());
		return model.pages.get(page);
	};

	const closePage = async (state, how = 'close') => {
		await state.page[how]();
		model.pages.delete(state.page);
	};

	const steps = {
		async visit() {
			if (live().length >= MAX_PAGES) await closePage(pick(live()));
			world.online = chance(0.8);
			const state = openPage();
			for (const query of some(QUERIES)) render(state, query);
		},
		/** The point of it all: the page is opened again without a network. */
		async reopen() {
			if (live().length >= MAX_PAGES) await closePage(pick(live()));
			world.online = false;
			const queries = some(QUERIES).sort(() => below(3) - 1);
			const state = openPage();
			for (const query of queries) render(state, query);
			await world.settle();
			absorb();
			const expected = model.shown(state, queries);
			for (const query of queries) {
				const { complete, data, status } = state.page.shown(query);
				const text = expected.get(query);
				assert.equal(complete ? canonicalJson(data) : undefined, text, `${query} is wrong`);
				if (text === undefined) {
					stats.unavailable += 1;
					assert.notEqual(status, 'ready');
				} else {
					stats.shown += 1;
					assert.ok(text.includes(`${state.user}/`) || text === '{"todos":[]}');
				}
			}
			assert.equal(
				state.page.state.unconfirmed,
				[...expected.values()].some((text) => text !== undefined),
				'an unconfirmed copy must say so, and only then'
			);
			stats.reopened += 1;
		},
		async answer() {
			world.online = true;
			const state = pick(live());
			if (state === undefined || state.page.queries.length === 0) return;
			await state.page.refresh(pick(state.page.queries));
		},
		async show() {
			const state = pick(live());
			if (state !== undefined) render(state, pick(QUERIES));
		},
		async leave() {
			const state = pick(live());
			if (state?.page.queries.length > 0) state.page.leave(pick(state.page.queries));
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
			const state = pick(live().filter(({ page }) => page.shown('all')?.data.todos?.length > 0));
			if (state === undefined) return;
			const undo = state.page.predict(state.page.shown('all').data.todos[0].id, `PREDICTED${(predictions += 1)}`);
			if (chance(0.5)) await steps.answer();
			await world.advance(SAVED);
			assert.doesNotMatch(world.profile.rawText(), /PREDICTED/);
			undo();
			stats.predicted += 1;
		},
		async close() {
			const state = pick(live());
			if (state !== undefined) await closePage(state);
		},
		/** The browser dies after an answer and before it is saved. */
		async crash() {
			if (live().length === 0) return;
			await steps.answer();
			await world.settle();
			absorb({ saved: false });
			for (const state of live()) await closePage(state, 'kill');
			stats.crashed += 1;
		},
		async signOut() {
			const state = pick(live().filter(({ user }) => user !== null));
			world.session = null;
			if (state === undefined) return;
			await state.page.offline.signOut();
			state.on = false;
			model.replace(undefined);
			stats.signedOut += 1;
		},
		/** Signing in happens in a page, which opens the store for the new user. */
		async signIn() {
			const before = world.session;
			world.session = pick(['ada', 'ada', 'bob']);
			if (before !== null && before !== world.session) stats.switched += 1;
			await steps.visit();
		},
		async wait() {
			await world.advance(pick([1_000, LIFETIME / 3, LIFETIME - SAVED, LIFETIME]));
		},
		async deploy() {
			world.service.schema = `schema-${1 + Number(world.service.schema.split('-')[1])}`;
			stats.deployed += 1;
		},
		async rights() {
			world.service.role = world.service.role === 'member' ? 'guest' : 'member';
		},
		async optOut() {
			for (const state of live()) await closePage(state);
			world.online = chance(0.5);
			const state = openPage({ models: pick([['todos'], [...OPTED_IN]]) });
			for (const query of some(QUERIES)) render(state, query);
		},
		/** The disk is full when the next result is saved. */
		async full() {
			const on = live().filter((state) => state.on);
			world.profile.fail.put = new DOMException('disk full', 'QuotaExceededError');
			await steps.answer();
			await world.advance(SAVED);
			delete world.profile.fail.put;
			if (!on.some(({ page }) => page.state.reason === 'storage-failed')) return;
			absorb({ saved: false });
			model.replace(undefined);
			stats.failed += 1;
		}
	};
	const weights = {
		visit: 5, reopen: 8, answer: 10, show: 6, leave: 4, edit: 8, predict: 2, close: 3, crash: 2,
		signOut: 1, signIn: 3, wait: 2, deploy: 1, rights: 1, optOut: 1, full: 3
	};
	const deck = Object.entries(weights).flatMap(([name, count]) => Array(count).fill(name));

	try {
		for (let step = 0; step < STEPS; step += 1) {
			const name = pick(deck);
			trace.push(name);
			await steps[name]();
			await world.settle();
			// A page may have asked again just now: wait until all is saved.
			do {
				absorb();
				await world.advance(SAVED);
			} while (world.answers.length > 0);
			absorb();
			check();
		}
	} catch (error) {
		const steps = `step ${trace.length} (${trace.slice(-12).join(', ')})`;
		throw new Error(`OFFLINE_SEED=${seed}, ${steps}: ${error.message}`, { cause: error });
	}

	function check() {
		const text = world.profile.rawText();
		assert.doesNotMatch(text, /secrets|PREDICTED/);
		const { copy } = model;
		assert.equal(world.copy?.user, copy?.user, 'the copy is of the wrong user');
		const other = copy?.user === 'ada' ? /bob\// : /ada\//;
		if (copy !== undefined) assert.doesNotMatch(text, other, 'rows of another user');
		const current = ({ at, confirmedAt = at }) => now() - confirmedAt < LIFETIME;
		assert.deepEqual(
			world.stored.filter(current).map(({ key }) => key.match(/query:(\w+)/)[1]).sort(),
			[...(copy?.queries ?? [])].filter(([, held]) => current(held)).map(([query]) => query).sort(),
			'the disk holds other queries than were seen'
		);
		assert.deepEqual(
			canonicalJson(world.copy?.scope ?? null),
			canonicalJson(copy?.scope ?? null),
			'the copy has the wrong scope'
		);
		for (const state of live()) {
			assert.equal(
				state.page.state.status,
				state.on ? 'on' : 'off',
				`a page is ${state.page.state.status} (${state.page.state.reason})`
			);
		}
	}
}

test('offline copies follow their rules in any order of events', async () => {
	const only = process.env.OFFLINE_SEED;
	const seeds = only === undefined ? Array.from({ length: SEEDS }, (_, at) => at + 1) : [Number(only)];
	const stats = {
		reopened: 0, shown: 0, unavailable: 0, predicted: 0, crashed: 0,
		signedOut: 0, switched: 0, deployed: 0, failed: 0
	};
	for (const seed of seeds) await walk(seed, stats);
	if (process.env.OFFLINE_STATS) console.log(stats);
	if (only !== undefined) return;
	// The walk must have been through what it is meant to test.
	const least = {
		reopened: 200, shown: 200, unavailable: 200, predicted: 20, crashed: 20,
		signedOut: 20, switched: 20, deployed: 20, failed: 10
	};
	for (const [name, count] of Object.entries(least)) {
		assert.ok(stats[name] >= count, `${name}: only ${stats[name]} of ${count}: ${JSON.stringify(stats)}`);
	}
});
