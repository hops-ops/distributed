/**
 * One service, one browser profile and the pages open in it, for the tests of
 * offline use. Every text a row carries names its user, table, row, life and
 * revision, so a value found on a disk or a screen says where it came from.
 */
import {
	DISTRIBUTED_PROTOCOL_VERSION,
	GraphqlHttpError,
	GraphqlNetworkError
} from '../../dist/index.js';
import { OfflineStore } from '../../dist/offline/store.js';
import { createDistributedReplica } from '../../dist/replica/index.js';
import { FakeProfile, bounded, macrotask } from './fake-browser.mjs';
import { NoVariables } from './replica-todos.mjs';

export const DATABASE = 'distributed-offline:';
export const HOUR = 60 * 60 * 1000;
export const LIFETIME = HOUR;
/** Longer than the delay of a save. */
export const SAVED = 600;
/** Longer than the store waits before it asks again. */
export const ASKED = 2_100;
/** Longer than the first requests of a page wait for the database. */
export const HELD = 100;
/** How long it takes to open a page. */
export const OPENING = 10;
export const OPTED_IN = Object.freeze(['notes', 'todos']);

const scalar = (field, nullable = false) => ({
	kind: 'scalar',
	responseKey: field,
	field,
	codec: 'String',
	nullable
});

const normalized = (model, members) => ({
	typename: model,
	storage: { kind: 'normalized', model, identityFields: ['id'] },
	members
});

const relation = (field, cardinality, nullable, table, model, fields) => ({
	kind: 'branch',
	semantic: 'relationship',
	responseKey: field,
	field,
	cardinality,
	nullable,
	dependencies: [table, 'todos'].sort(),
	relationship: {
		field,
		targetModel: model,
		kind: cardinality === 'many' ? 'has_many' : 'has_one',
		keyMapping: { kind: 'direct', local: ['id'], remote: ['todo'] },
		maintenance: 'revalidate',
		dependencies: [table, 'todos'].sort()
	},
	selection: normalized(model, fields.map((name) => scalar(name)))
});

const list = (field, table, selection, args) => ({
	responseKey: field,
	field,
	cardinality: 'many',
	nullable: false,
	dependencies: [table],
	...(args === undefined ? {} : { arguments: args }),
	selection
});

const literal = (value) => ({ kind: 'literal', value });
const column = (field) => ({ field, scalar: 'String', codec: 'string', nullable: false });
const kept = ({ arguments: where = {}, ...rules } = {}) => {
	const selection = normalized('Todo', [scalar('id'), scalar('title'), scalar('done')]);
	const order_by = literal([{ id: 'asc' }]);
	return {
		...list('todos', 'todos', selection, { order_by, ...where }),
		coverage: { kind: 'complete' },
		order: { input: order_by, fields: [column('id')], tieBreakers: [column('id')] },
		pagination: {
			kind: 'complete',
			insert: 'local',
			delete: 'local',
			reorder: 'local',
			stableUpdate: 'local'
		},
		...rules
	};
};

const ROOTS = {
	/** Shares its list with `states`, `notes` and `private`. */
	all: () => list('todos', 'todos', normalized('Todo', [scalar('id'), scalar('title')])),
	/** The same list with one more column. */
	states: () =>
		list('todos', 'todos', normalized('Todo', [scalar('id'), scalar('title'), scalar('done')])),
	open: (number) =>
		list('todos', 'todos', normalized('Todo', [scalar('id'), scalar('title'), scalar('done')]), {
			where: { kind: 'literal', value: { done: 'no' } },
			...(number && { limit: { kind: 'literal', value: number } })
		}),
	/** Two lists that the client keeps up to date itself: what a command predicts shows. */
	tasks: () => kept(),
	undone: () =>
		kept({
			arguments: { where: literal({ done: { _eq: 'no' } }) },
			filter: {
				input: literal({ done: { _eq: 'no' } }),
				fields: [{ ...column('done'), operators: ['_eq'] }],
				relationships: [],
				rowPolicy: { kind: 'unrestricted' }
			}
		}),
	/** A nested list and a nested row that may be absent. */
	notes: () =>
		list(
			'todos',
			'todos',
			normalized('Todo', [
				scalar('id'),
				scalar('title'),
				relation('notes', 'many', false, 'notes', 'Note', ['id', 'text']),
				relation('pinned', 'one', true, 'notes', 'Note', ['id', 'text'])
			])
		),
	/** The list of `all` with a row in it that may be absent, and nothing else. */
	pins: () =>
		list(
			'todos',
			'todos',
			normalized('Todo', [
				scalar('id'),
				scalar('title'),
				relation('pinned', 'one', true, 'notes', 'Note', ['id', 'text'])
			])
		),
	/** Rows without an identity. */
	count: () => ({
		responseKey: 'todo_count',
		field: 'todo_count',
		cardinality: 'one',
		nullable: false,
		dependencies: ['todos'],
		selection: { typename: 'TodoCount', storage: { kind: 'embedded' }, members: [scalar('count')] }
	}),
	/** An opted-in list with rows of another table inside. */
	private: () =>
		list(
			'todos',
			'todos',
			normalized('Todo', [
				scalar('id'),
				scalar('title'),
				relation('secrets', 'many', false, 'secrets', 'Secret', ['id', 'text'])
			])
		),
	secrets: () => list('secrets', 'secrets', normalized('Secret', [scalar('id'), scalar('text')])),
	/** An opted-in list beside another one. */
	both: () => [ROOTS.all(), ROOTS.secrets()],
	/** What an external service answers: it is of no table (`external_roots.rs`). */
	external: () => ({
		responseKey: 'weather',
		field: 'weather',
		cardinality: 'one',
		nullable: false,
		dependencies: [],
		selection: { typename: 'Weather', storage: { kind: 'embedded' }, members: [scalar('text')] }
	})
};

/** Queries that read only {@link OPTED_IN} tables, and those that do not. */
export const STORED = Object.freeze(['all', 'states', 'open', 'notes', 'count']);
export const NOT_STORED = Object.freeze(['private', 'secrets', 'both', 'external']);

/** `open7` is a query like `open`, with a list of its own. */
const split = (query) => {
	const [, name, number] = /^(\D+)(\d*)$/.exec(query);
	return [name, Number(number)];
};

/** A session is that of a user, or of one in a tenant: `ada` or `ada@north`. */
export const userOf = (session) => session?.split('@')[0] ?? null;
/** The same of what says so in two parts: a scope, the owner of a copy, or a command. */
export const sessionOf = ({ user, tenant }) => user && [user, tenant?.replace('tenant:', '')].filter(Boolean).join('@');

const artifacts = new Map();
export function artifact(query, schema) {
	const [name, number] = split(query);
	const key = `${query}/${schema}`;
	if (!artifacts.has(key)) {
		artifacts.set(key, {
			id: `query:${query}`,
			document: `query ${query} { … }`,
			protocol: {
				version: 1,
				schemaHash: schema,
				surface: { kind: 'role', name: 'user' },
				operation: `query:${query}`,
				trustedPresets: []
			},
			variableCodec: NoVariables,
			live: { id: `live:${query}`, document: `subscription ${query} { … }` },
			roots: [ROOTS[name](number)].flat()
		});
	}
	return artifacts.get(key);
}

/** The service: the rows of every session, and what each query answers. */
export class Service {
	schema = 'schema-1';
	role = 'member';
	/** Rows come in the order of their ids, and not as they were created. */
	sorted = false;
	/** Whether the server that answers is one that names the user. */
	names = () => true;
	#users = new Map();

	rows(user) {
		if (!this.#users.has(user)) {
			this.#users.set(user, { version: 1, todos: new Map(), notes: new Map(), secrets: new Map() });
			for (const id of ['1', '2']) {
				this.write(user, 'todos', id);
				this.write(user, 'notes', `${id}n`, { todo: id });
				this.write(user, 'secrets', `${id}s`, { todo: id });
			}
		}
		return this.#users.get(user);
	}

	/** Create a row, edit it, or create it again after it was deleted. */
	write(user, table, id, change = {}) {
		const rows = this.rows(user);
		const row = rows[table].get(id);
		rows.version += 1;
		rows[table].set(id, {
			done: 'no',
			...row,
			...change,
			id,
			live: true,
			incarnation: row === undefined ? 1 : row.live ? row.incarnation : row.incarnation + 1,
			revision: row?.live ? row.revision + 1 : 1
		});
	}

	delete(user, table, id) {
		const rows = this.rows(user);
		const row = rows[table].get(id);
		if (!row?.live) return;
		rows.version += 1;
		rows[table].set(id, { ...row, live: false, revision: row.revision + 1 });
	}

	scope(session) {
		const [user, tenant] = session?.split('@') ?? [session];
		return {
			protocolVersion: DISTRIBUTED_PROTOCOL_VERSION,
			schemaHash: this.schema,
			authorizationGeneration: `rights:${this.role}`,
			cacheScope: `cache:${session}:${this.role}:${this.schema}`,
			...(this.names() ? { user, ...(tenant && { tenant: `tenant:${tenant}` }) } : {})
		};
	}

	text(user, table, { id, incarnation, revision }) {
		return `${user}/${table}/${id}@${incarnation}.${revision}`;
	}

	count(user, todos) {
		return `${user}/count/${todos}`;
	}

	/** The data of a query and, for each row in it, its evidence. */
	resolve(user, query) {
		const rows = this.rows(user);
		const records = [];
		const live = (table, matches = () => true) =>
			[...rows[table].values()]
				.filter((row) => row.live && matches(row))
				.sort(this.sorted ? (one, other) => (one.id < other.id ? -1 : 1) : () => 0);
		const expose = (table, model, row, path, fields) => {
			records.push({
				path,
				model,
				scopeToken: `record:${user}:${table}:${row.id}`,
				incarnation: String(row.incarnation),
				revision: String(row.revision),
				tombstone: false
			});
			return Object.fromEntries(
				fields.map((field) => [
					field,
					field === 'id' || field === 'done' ? row[field] : this.text(user, table, row)
				])
			);
		};
		const nested = (table, model, todo, path) =>
			live(table, (row) => row.todo === todo.id).map((row, at) =>
				expose(table, model, row, [...path, String(at)], ['id', 'text'])
			);
		const todos = (matches, fields, inside = () => ({})) =>
			live('todos', matches).map((row, at) => ({
				...expose('todos', 'Todo', row, ['todos', String(at)], fields),
				...inside(row, ['todos', String(at)])
			}));
		const all = () => true;
		const pinned = (todo, path) => {
			const [note] = live('notes', (row) => row.todo === todo.id && row.pinned);
			return note === undefined
				? null
				: expose('notes', 'Note', note, [...path, 'pinned'], ['id', 'text']);
		};
		const data = {
			all: () => ({ todos: todos(all, ['id', 'title']) }),
			states: () => ({ todos: todos(all, ['id', 'title', 'done']) }),
			open: () => ({ todos: todos((row) => row.done === 'no', ['id', 'title', 'done']) }),
			tasks: () => data.states(),
			undone: () => data.open(),
			notes: () => ({
				todos: todos(all, ['id', 'title'], (todo, path) => ({
					notes: nested('notes', 'Note', todo, [...path, 'notes']),
					pinned: pinned(todo, path)
				}))
			}),
			pins: () => ({
				todos: todos(all, ['id', 'title'], (todo, path) => ({ pinned: pinned(todo, path) }))
			}),
			count: () => ({ todo_count: { count: this.count(user, live('todos').length) } }),
			private: () => ({
				todos: todos(all, ['id', 'title'], (todo, path) => ({
					secrets: nested('secrets', 'Secret', todo, [...path, 'secrets'])
				}))
			}),
			secrets: () => ({
				secrets: live('secrets').map((row, at) =>
					expose('secrets', 'Secret', row, ['secrets', String(at)], ['id', 'text'])
				)
			}),
			both: () => ({ ...data.all(), ...data.secrets() }),
			external: () => ({ weather: { text: `${user}/secrets/weather` } })
		};
		return { data: data[split(query)[0]](), records };
	}

	answer(user, query) {
		const { data, records } = this.resolve(user, query);
		const position = String(this.rows(user).version);
		const projection = `projector:${/^(open|count|external|tasks|undone)/.test(query) ? query : 'lists'}`;
		return {
			data,
			extensions: {
				distributed: {
					...this.scope(user),
					operation: `query:${query}`,
					snapshot: {
						scopeToken: `snapshot:${user}:${query}`,
						recordsComplete: query !== 'count' && query !== 'external',
						indexesComparable: true,
						records,
						indexes: [
							{
								projection,
								scopeToken: `index:${user}:${projection}`,
								position,
								resume: { projection, position, token: `resume:${position}` }
							}
						],
						observations: []
					}
				}
			}
		};
	}
}

export class World {
	profile = new FakeProfile();
	service = new Service();
	online = true;
	/** The session of the browser's cookie, shared by every tab. */
	session = 'ada';
	pages = new Set();
	/** What became of every request of every page, in the order the pages heard it. */
	answers = [];
	/** Counts what happens, whatever the clocks say. */
	order = 0;
	/** How many turns of the event loop a request is on its way `there` and `back`. */
	transit = (leg) => (leg === 'there' ? 1 : 0);
	/** The server cannot answer at the moment. */
	failing = false;
	/** Whether this one request is lost, though there is a network. */
	loses = () => false;
	#held;

	open(options) {
		this.profile.clock.time += OPENING;
		const page = new Page(this, options);
		this.pages.add(page);
		return page;
	}

	settle() {
		return this.profile.settle();
	}

	/** Whatever servers answer from now on is on its way until the returned call. */
	hold() {
		const { promise, resolve } = Promise.withResolvers();
		this.#held = promise;
		return () => {
			this.#held = undefined;
			resolve();
		};
	}

	/** Not a reason for {@link settle} to wait. */
	async arrival() {
		if (this.#held === undefined) return;
		this.profile.busy -= 1;
		await this.#held;
		this.profile.busy += 1;
		// One after another, as answers do arrive.
		await macrotask();
	}

	advance(ms) {
		return this.profile.advance(ms);
	}

	/** The one record beside the queries: the epoch, and the owner of the copy. */
	get head() {
		return this.profile.databases.get(DATABASE)?.stores.get('copy')?.rows.get('head');
	}

	get copy() {
		return this.head?.owner;
	}

	/** The keys of the queries that were read from (`gets`) and written to the disk (`puts`). */
	get traffic() {
		const { gets, puts } = this.profile.databases.get(DATABASE).stores.get('queries');
		return { gets, puts };
	}

	get stored() {
		return this.profile.raw(DATABASE, 'queries');
	}
}

/** One tab showing the application. */
export class Page {
	states = [];
	requests = [];
	/** Raised with every change of the credential or its rights. */
	generation = 0;
	#world;
	#watches = new Map();
	/** Who hears that the server has answered. */
	#hearing = new Set();

	constructor(world, options = {}) {
		this.#world = world;
		const { profile, service } = world;
		this.tab = profile.tab(options.missing);
		this.schema = service.schema;
		this.user = 'user' in options ? options.user : userOf(world.session);
		this.models = options.models ?? OPTED_IN;
		const { tab } = this;
		this.replica = createDistributedReplica({
			scheduler: {
				now: () => profile.clock.now(),
				setTimeout: tab.setTimeout,
				clearTimeout: tab.clearTimeout
			},
			random: () => 0,
			transport: {
				fetch: bounded(async (request) => {
					try {
						const answer = await this.#fetch(request);
						this.#answered();
						return answer;
					} catch (error) {
						if (error instanceof GraphqlHttpError) this.#answered();
						throw error;
					}
				}, options.enough),
				subscribe: (request, observer) => {
					this.requests.push(request);
					const told = (kind) => (word) => {
						this.#answered();
						observer[kind](word);
					};
					this.live = { ...observer, next: told('next'), error: told('error') };
					return () => (this.live = undefined);
				},
				onAnswer: (heard) => {
					this.#hearing.add(heard);
					return () => this.#hearing.delete(heard);
				}
			},
			...options.replica
		});
		if (options.offline !== false) this.openOffline(this.user, options);
	}

	openOffline(user, { lifetimeMs = LIFETIME, name } = {}) {
		const options = { user, models: this.models, lifetimeMs, name };
		this.offline = new OfflineStore(this.replica, options, this.tab);
		this.offline.subscribe((state) => this.states.push(state));
	}

	#answered() {
		for (const heard of [...this.#hearing]) heard();
	}

	#fetch(request) {
		this.requests.push(request);
		const { profile, service, answers } = this.#world;
		const query = request.artifact.id.slice('query:'.length);
		const sent = {
			order: (this.#world.order += 1),
			at: this.tab.Date.now(),
			generation: this.generation
		};
		const on = async (leg) => {
			for (let turns = this.#world.transit(leg); turns > 0; turns -= 1) await macrotask();
		};
		return profile.work(async () => {
			await on('there');
			const at = profile.now();
			const said = async (outcome, { extensions, data } = {}) => {
				await on('back');
				await this.#world.arrival();
				answers.push({ page: this, query, outcome, scope: extensions?.distributed, data, at, sent });
			};
			const { session, failing } = this.#world;
			if (!this.#world.online || this.#world.loses()) {
				await said('unreached');
				throw new GraphqlNetworkError(new TypeError('fetch failed'));
			}
			if (session === null) {
				await said('refused');
				throw new GraphqlHttpError(401);
			}
			if (failing || service.schema !== this.schema) {
				await said('failed');
				throw new GraphqlHttpError(failing ? 503 : 400);
			}
			const answer = service.answer(session, query);
			await said('answered', answer);
			return answer;
		});
	}

	get state() {
		return this.offline.get();
	}

	/** Show a query (once more, if it is shown already). */
	render(query, options = { live: false }) {
		const watch = this.replica.watch(artifact(query, this.schema), {}, options);
		if (this.#watches.has(query)) this.#watches.get(query).destroy();
		this.#watches.set(query, watch);
		return watch;
	}

	watch(query) {
		return this.#watches.get(query);
	}

	shown(query) {
		return this.watch(query)?.get();
	}

	get queries() {
		return [...this.#watches.keys()];
	}

	/** Ask the server again, as a user does who reloads a list. */
	refresh(query) {
		return this.#watches.get(query).refresh().catch(() => undefined);
	}

	/** Show a command's prediction for a todo until the returned undo runs. */
	predict(id, title) {
		const layer = `command:${id}:${title}`;
		this.replica.createOptimisticLayer(layer, (writer) =>
			writer.writeRecord({ id: 'Todo', identityFields: ['id'] }, id, { fields: { title } })
		);
		return () => this.replica.rejectOptimisticLayer(layer);
	}

	leave(query) {
		this.#watches.get(query)?.destroy();
		this.#watches.delete(query);
	}

	/**
	 * Close the tab the way a browser does: the page hears that it is hidden, and
	 * is gone before anything it starts then is done.
	 */
	async close() {
		this.tab.dispatch('visibilitychange');
		this.kill();
		await this.#world.settle();
	}

	/** The tab is gone at once. */
	kill() {
		this.tab.kill();
		this.#world.pages.delete(this);
	}
}
