/**
 * Membership holds: a proven Eventual create stays in the lists it belongs
 * to until each list's own snapshot shows it or causally covers the command,
 * the confirmed row goes away, or the hold's time bound ends. Only list
 * membership is held: row fields always come from the confirmed base, and
 * every server list snapshot is admitted.
 *
 * Driven through the public API only: a real replica, a real command
 * runtime over a scripted transport, and wire frames.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import {
	createDistributedReplica,
	createReplicaDiagnostics,
	replicaRecordKey
} from '../dist/replica/index.js';
import {
	COMMAND_SCHEMA_HASH,
	TOKEN_CACHE_SCOPE,
	commandArtifact,
	commandId,
	commandRuntime,
	eventualResponse,
	projectionObservation
} from './fixtures/replica-commands.mjs';
import { FakeScheduler, flush } from './fixtures/game-harness.mjs';
import { Todo, Todos, wireFrame } from './fixtures/replica-todos.mjs';

const SCOPE = Object.freeze({
	schemaHash: COMMAND_SCHEMA_HASH,
	authorizationGeneration: 'auth-1',
	cacheScope: TOKEN_CACHE_SCOPE
});

/** How long a proven command keeps rows listed that no list has shown. */
const HOLD_MS = 30_000;
/** Retention grace of the test replicas, apart from the hold bound. */
const GRACE = 10_000;

const ID_FIELD = Object.freeze({
	field: 'id',
	scalar: 'ID',
	codec: 'string',
	nullable: false
});

const literal = (value) => Object.freeze({ kind: 'literal', value });

/**
 * A locally maintained list of todos ordered by id. `root` overrides the
 * root's plan (`arguments` are added to `order_by`): a filter, an offset or
 * a cursor window.
 */
function todoList({ id, live, direction, root = {} }) {
	const order = Object.freeze([Object.freeze({ id: direction })]);
	return Object.freeze({
		...Todos,
		id,
		protocol: Object.freeze({
			...Todos.protocol,
			schemaHash: COMMAND_SCHEMA_HASH,
			operation: id
		}),
		live: Object.freeze({ ...Todos.live, id: live }),
		roots: Object.freeze([
			Object.freeze({
				...Todos.roots[0],
				coverage: Object.freeze({ kind: 'complete' }),
				order: Object.freeze({
					input: literal(order),
					fields: Object.freeze([ID_FIELD]),
					tieBreakers: Object.freeze([ID_FIELD])
				}),
				pagination: Object.freeze({
					kind: 'complete',
					insert: 'local',
					delete: 'local',
					reorder: 'local',
					stableUpdate: 'local'
				}),
				...root,
				arguments: Object.freeze({
					order_by: literal(order),
					...(root.arguments ?? {})
				})
			})
		])
	});
}

const Ascending = todoList({
	id: 'query:todos-asc',
	live: 'live:todos-asc',
	direction: 'asc'
});
const Descending = todoList({
	id: 'query:todos-desc',
	live: 'live:todos-desc',
	direction: 'desc'
});
/** `todos(where: {title: {_eq: "posted"}})`. */
const Posted = todoList({
	id: 'query:todos-posted',
	live: 'live:todos-posted',
	direction: 'asc',
	root: {
		arguments: { where: literal({ title: { _eq: 'posted' } }) },
		filter: Object.freeze({
			input: literal({ title: { _eq: 'posted' } }),
			fields: Object.freeze([
				Object.freeze({ ...ID_FIELD, operators: Object.freeze(['_eq']) }),
				Object.freeze({
					field: 'title',
					scalar: 'String',
					codec: 'string',
					nullable: false,
					operators: Object.freeze(['_eq'])
				})
			]),
			relationships: Object.freeze([]),
			rowPolicy: Object.freeze({ kind: 'unrestricted' })
		})
	}
});

/** An offset page of `limit` todos starting at `offset`. */
function offsetPage(name, offset, limit) {
	return todoList({
		id: `query:todos-${name}`,
		live: `live:todos-${name}`,
		direction: 'asc',
		root: {
			arguments: { offset: literal(offset), limit: literal(limit) },
			coverage: Object.freeze({
				kind: 'offset',
				offsetArgument: 'offset',
				limitArgument: 'limit',
				defaultLimit: 100,
				maxLimit: 1000
			}),
			pagination: Object.freeze({
				kind: 'offset',
				insert: 'local',
				delete: 'local',
				reorder: 'local',
				stableUpdate: 'local'
			})
		}
	});
}
const FirstTwo = offsetPage('first-two', 0, 2);
const SecondPage = offsetPage('second-page', 2, 2);
/** A cursor window, which the runtime never maintains locally. */
const CursorPage = todoList({
	id: 'query:todos-cursor',
	live: 'live:todos-cursor',
	direction: 'asc',
	root: {
		arguments: { after: literal('cursor-a'), first: literal(2) },
		coverage: Object.freeze({
			kind: 'cursor',
			afterArgument: 'after',
			firstArgument: 'first'
		}),
		pagination: Object.freeze({
			kind: 'cursor',
			insert: 'local',
			delete: 'local',
			reorder: 'local',
			stableUpdate: 'local'
		})
	}
});

/** One todo by id: a frame that proves a command without touching a list. */
function todoById(id) {
	return Object.freeze({
		...Todos,
		id: `query:todo-by-id:${id}`,
		document: `query TodoById { todo(id: "${id}") { id title } }`,
		protocol: Object.freeze({
			...Todos.protocol,
			schemaHash: COMMAND_SCHEMA_HASH,
			operation: `query:todo-by-id:${id}`
		}),
		live: undefined,
		roots: Object.freeze([
			Object.freeze({
				...Todos.roots[0],
				responseKey: 'todo',
				field: 'todo',
				cardinality: 'one',
				nullable: true,
				arguments: Object.freeze({ id: literal(id) })
			})
		])
	});
}
const TodoById = todoById('todo-2');

const LISTS = new Map([
	[Ascending, { projection: 'todos-asc-projector', scope: 'todos-asc' }],
	[Descending, { projection: 'todos-desc-projector', scope: 'todos-desc' }],
	[Posted, { projection: 'todos-posted-projector', scope: 'todos-posted' }],
	[FirstTwo, { projection: 'todos-first-two-projector', scope: 'todos-first-two' }],
	[SecondPage, { projection: 'todos-second-page-projector', scope: 'todos-second-page' }],
	[CursorPage, { projection: 'todos-cursor-projector', scope: 'todos-cursor' }]
]);

const TITLES = Object.freeze({
	'todo-1': 'first',
	'todo-2': 'posted',
	'todo-3': 'third',
	'todo-4': 'fourth'
});

/**
 * A frame of `list`; `live` makes it that list's live snapshot,
 * `observations` the causations its projectors observed, `comparable:
 * false` hides its index position, and `otherProjection` adds a second
 * projector's index to the frame, as a query reading two read models does.
 */
function listFrame(
	list,
	{
		position,
		ids,
		live = false,
		observations = [],
		comparable = true,
		titles = {},
		otherProjection
	}
) {
	const { projection, scope } = LISTS.get(list);
	const own = {
		projection,
		scopeToken: `index:${scope}`,
		position,
		resume: { projection, position, token: `resume:${position}` }
	};
	const indexes =
		otherProjection === undefined || !comparable
			? undefined
			: [
					own,
					{
						projection: otherProjection,
						scopeToken: `index:${otherProjection}`,
						position,
						resume: {
							projection: otherProjection,
							position,
							token: `resume:${otherProjection}:${position}`
						}
					}
				];
	return wireFrame({
		schemaHash: COMMAND_SCHEMA_HASH,
		cacheScope: TOKEN_CACHE_SCOPE,
		operation: live ? list.live.id : list.id,
		projection,
		indexScope: `index:${scope}`,
		snapshotScope: `snapshot:${scope}`,
		position,
		rows: ids.map((id) => ({ id, title: titles[id] ?? TITLES[id] })),
		observations,
		indexesComparable: comparable,
		...(indexes === undefined ? {} : { indexes }),
		...(live
			? {
					live: {
						mode: 'resumable',
						...(indexes === undefined
							? {}
							: { cursors: indexes.map(({ resume }) => resume) })
					}
				}
			: {})
	});
}

function writeList(replica, list, options) {
	replica.writeResult(
		list,
		{},
		listFrame(list, options),
		options.live === true ? 'live' : 'network'
	);
}

/**
 * A by-id frame for `id` (default `todo-2`) at `position` (its row revision)
 * that carries `observations` and `command` (a receipt status), proving or
 * failing commands. `tombstone` deletes the row instead.
 */
function writeTodo(
	replica,
	{
		id = 'todo-2',
		position,
		observations = [],
		command,
		title = TITLES[id],
		tombstone = false
	}
) {
	const record = {
		model: Todo.id,
		scopeToken: `record:${id}`,
		incarnation: '1',
		revision: position,
		tombstone
	};
	const artifact = todoById(id);
	const frame = wireFrame({
		schemaHash: COMMAND_SCHEMA_HASH,
		cacheScope: TOKEN_CACHE_SCOPE,
		operation: artifact.id,
		projection: 'todo-by-id-projector',
		indexScope: `index:todo-by-id:${id}`,
		snapshotScope: `snapshot:todo-by-id:${id}`,
		position,
		rows: [],
		records: [tombstone ? record : { path: ['todo'], ...record }],
		observations,
		...(command === undefined ? {} : { command })
	});
	frame.data = { todo: tombstone ? null : { id, title } };
	replica.writeResult(artifact, {}, frame, 'network');
}

function listed(replica, list) {
	return replica.read(list, {}).data.todos.map(({ id }) => id);
}

function titled(replica, list) {
	return replica.read(list, {}).data.todos.map(({ id, title }) => `${id}:${title}`);
}

/**
 * A replica holding `todo-1` (or `ids.get(list)`) in every given list, each retained (`release`
 * lets one go). `layers()` counts the optimistic layers the replica holds,
 * `memberships()` its membership holds: rows `held` for proven commands, and
 * (list, row) memberships `fenced`, i.e. listed only through a hold.
 * `fetch(request)` answers a watch's fetches.
 */
function replicaWithLists(lists, { fetch, ids = new Map(), otherProjection } = {}) {
	const scheduler = new FakeScheduler();
	const diagnostics = createReplicaDiagnostics();
	const replica = createDistributedReplica({
		scheduler,
		diagnostics,
		retentionGraceMs: GRACE,
		...(fetch === undefined ? {} : { transport: { fetch } })
	});
	const releases = new Map();
	for (const list of lists) {
		releases.set(list, replica.retainOperation(list, {}));
		writeList(replica, list, {
			position: '1',
			ids: ids.get(list) ?? ['todo-1'],
			otherProjection
		});
	}
	return {
		replica,
		scheduler,
		release: (list) => releases.get(list)(),
		layers: () => diagnostics.snapshot().layers.length,
		memberships: () => ({ ...diagnostics.snapshot().memberships })
	};
}

/** A runtime whose server accepts every command as Eventual. */
function eventualRuntime(replica, respond) {
	return commandRuntime(
		replica,
		commandArtifact({ model: Todo }),
		respond ?? ((request) => eventualResponse(request, SCOPE, { model: Todo }))
	);
}

/** Create `todo-2` and prove it with a by-id frame at `position`. */
async function createProven(replica, run, position = '2', n = 1) {
	const receipt = await run(
		{ id: 'todo-2', title: 'posted' },
		{ commandId: commandId(n) }
	);
	writeTodo(replica, {
		position,
		observations: [projectionObservation(receipt.metadata, Todo)]
	});
	// Proof settles the command and retires its layer; only membership stays.
	assert.equal((await receipt.projected).state, 'atomic');
	return receipt;
}

const NONE = Object.freeze({ held: 0, fenced: 0 });

test('comparable live snapshot cannot drop an Eventual list row after confirmation', async () => {
	const { replica, layers, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	assert.deepEqual(runtime.pendingCommandIds(), []);
	assert.equal(layers(), 0, 'proof retires the layer');
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);

	// The list's projector has not caught up with the confirmed create.
	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });
	assert.equal(replica.read(Ascending, {}).complete, true);
	assert.deepEqual(
		listed(replica, Ascending),
		['todo-1', 'todo-2'],
		'a live snapshot behind the confirmed Eventual row must not shrink the list'
	);

	// The snapshot that shows the row releases the fence ...
	writeList(replica, Ascending, {
		position: '3',
		ids: ['todo-1', 'todo-2'],
		live: true
	});
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	assert.deepEqual(memberships(), { held: 1, fenced: 0 });
	// ... so a later removal is the server's truth.
	writeList(replica, Ascending, { position: '4', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	runtime.dispose();
});

test('Eventual membership fences are independent per index', async () => {
	const { replica, memberships } = replicaWithLists([Ascending, Descending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	assert.deepEqual(listed(replica, Descending), ['todo-2', 'todo-1']);
	assert.deepEqual(memberships(), { held: 1, fenced: 2 });

	// Ascending shows the row: its fence releases, Descending's stays.
	writeList(replica, Ascending, {
		position: '2',
		ids: ['todo-1', 'todo-2'],
		live: true
	});
	writeList(replica, Descending, { position: '2', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Descending), ['todo-2', 'todo-1']);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });

	// Ascending's fence is gone: its server snapshot is its truth.
	writeList(replica, Ascending, { position: '3', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);

	// Descending shows the row: the last fence releases.
	writeList(replica, Descending, {
		position: '3',
		ids: ['todo-2', 'todo-1'],
		live: true
	});
	assert.deepEqual(memberships(), { held: 1, fenced: 0 });
	assert.deepEqual(listed(replica, Descending), ['todo-2', 'todo-1']);
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	runtime.dispose();
});

test('overlapping Eventual commands retain every membership-fence owner', async () => {
	const { replica, layers, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	const created = await run(
		{ id: 'todo-2', title: 'posted' },
		{ commandId: commandId(1) }
	);
	const repeated = await run(
		{ id: 'todo-2', title: 'posted' },
		{ commandId: commandId(2) }
	);
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);

	// The second command fails; the first one's membership must survive it.
	writeTodo(replica, {
		position: '2',
		command: { ...repeated.metadata, state: 'projection_failed' }
	});
	await assert.rejects(repeated.projected, {
		code: 'REPLICA_COMMAND_PROJECTION_FAILED'
	});
	writeTodo(replica, {
		position: '3',
		observations: [projectionObservation(created.metadata, Todo)]
	});
	assert.equal((await created.projected).state, 'atomic');
	assert.equal(layers(), 0);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });

	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);

	writeList(replica, Ascending, {
		position: '3',
		ids: ['todo-1', 'todo-2'],
		live: true
	});
	assert.deepEqual(memberships(), { held: 1, fenced: 0 });
	runtime.dispose();
});

test('a later update of a held row does not extend its hold', async () => {
	const { replica, scheduler, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run, '2', 1);
	await scheduler.advance(HOLD_MS / 2);
	const edited = await run(
		{ id: 'todo-2', title: 'edited' },
		{ commandId: commandId(2) }
	);
	writeTodo(replica, {
		position: '3',
		title: 'edited',
		observations: [projectionObservation(edited.metadata, Todo)]
	});
	assert.equal((await edited.projected).state, 'atomic');
	// Both commands hold the row; only the create put it in the list.
	assert.deepEqual(memberships(), { held: 2, fenced: 1 });
	assert.deepEqual(titled(replica, Ascending), ['todo-1:first', 'todo-2:edited']);

	// The create's bound ends: the edit never listed the row, so the list
	// is the server's again.
	await scheduler.advance(HOLD_MS / 2);
	assert.deepEqual(memberships(), { held: 1, fenced: 0 });
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	await scheduler.advance(HOLD_MS / 2);
	assert.deepEqual(memberships(), NONE);
	runtime.dispose();
});

test('collecting a fenced list releases its fence; the hold ends at its bound', async () => {
	const { replica, scheduler, release, layers, memberships } = replicaWithLists([
		Ascending
	]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	assert.equal(layers(), 0);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });

	// Nothing renders the list any more; after the grace period it is collected.
	release(Ascending);
	await scheduler.advance(GRACE - 1);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 }, 'still retained within grace');
	await scheduler.advance(1);
	assert.deepEqual(memberships(), { held: 1, fenced: 0 });
	assert.deepEqual(runtime.pendingCommandIds(), []);
	await scheduler.advance(HOLD_MS - GRACE);
	assert.deepEqual(memberships(), NONE);
	runtime.dispose();
});

test('a watched list without live delivery releases its fence on its next complete fetch', async () => {
	const fetches = [];
	const { replica, memberships } = replicaWithLists([Ascending], {
		fetch: (request) =>
			new Promise((resolve) => fetches.push({ request, resolve }))
	});
	const watch = replica.watch(Ascending, {}, { live: false });
	await flush();
	fetches.splice(0).forEach(({ resolve }) =>
		resolve(listFrame(Ascending, { position: '1', ids: ['todo-1'] }))
	);
	await flush();
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	await flush();
	// No live stream will deliver the row, and proof triggers no fetch.
	assert.equal(fetches.length, 0);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });
	assert.deepEqual(watch.get().data.todos.map(({ id }) => id), ['todo-1', 'todo-2']);

	// A refresh answered by a lagging read model keeps the row ...
	const lagging = watch.refresh();
	await flush();
	fetches.shift().resolve(listFrame(Ascending, { position: '2', ids: ['todo-1'] }));
	await lagging;
	assert.deepEqual(watch.get().data.todos.map(({ id }) => id), ['todo-1', 'todo-2']);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });

	// ... and the one that shows it releases the fence.
	const caughtUp = watch.refresh();
	await flush();
	fetches.shift().resolve(
		listFrame(Ascending, { position: '3', ids: ['todo-1', 'todo-2'] })
	);
	await caughtUp;
	assert.deepEqual(memberships(), { held: 1, fenced: 0 });
	assert.deepEqual(watch.get().data.todos.map(({ id }) => id), ['todo-1', 'todo-2']);
	watch.destroy();
	runtime.dispose();
});

test('a server tombstone removes a fenced row everywhere and later snapshots apply', async () => {
	const { replica, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);

	writeTodo(replica, { position: '5', tombstone: true });
	assert.equal(replica.read(TodoById, {}).data.todo, null);
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	assert.deepEqual(memberships(), NONE);

	writeList(replica, Ascending, { position: '7', ids: ['todo-3'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-3']);
	writeList(replica, Ascending, { position: '8', ids: ['todo-4'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-4']);
	runtime.dispose();
});

test('a snapshot that covers the command and omits the row (moved out of the list) is authoritative', async () => {
	const { replica, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	const created = await createProven(replica, run);

	// The list's projector observed the create and does not list the row.
	writeList(replica, Ascending, {
		position: '2',
		ids: ['todo-1'],
		live: true,
		observations: [projectionObservation(created.metadata, Todo)]
	});
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	assert.deepEqual(memberships(), { held: 1, fenced: 0 });
	runtime.dispose();
});

test('an older snapshot omitting the row keeps it; a covering one removes it', async () => {
	const { replica, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	const created = await createProven(replica, run);

	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });

	writeList(replica, Ascending, {
		position: '3',
		ids: ['todo-1'],
		live: true,
		observations: [projectionObservation(created.metadata, Todo)]
	});
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	assert.deepEqual(memberships(), { held: 1, fenced: 0 });
	runtime.dispose();
});

test('other changes to a fenced list pass through', async () => {
	const { replica, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);

	writeList(replica, Ascending, { position: '2', ids: ['todo-3'], live: true });
	const snapshot = replica.read(Ascending, {});
	assert.equal(snapshot.complete, true);
	assert.deepEqual(listed(replica, Ascending), ['todo-2', 'todo-3']);

	writeList(replica, Ascending, {
		position: '3',
		ids: ['todo-3', 'todo-4'],
		live: true
	});
	assert.deepEqual(listed(replica, Ascending), ['todo-2', 'todo-3', 'todo-4']);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });
	runtime.dispose();
});

test('newer confirmed fields of a fenced row win', async () => {
	const { replica, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });

	writeTodo(replica, { position: '5', title: 'renamed' });
	assert.equal(replica.read(TodoById, {}).data.todo.title, 'renamed');
	assert.deepEqual(titled(replica, Ascending), ['todo-1:first', 'todo-2:renamed']);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });
	runtime.dispose();
});

test('a follow-up update by the same client does not mask a later server edit', async () => {
	const { replica, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);

	const edited = await run(
		{ id: 'todo-2', title: 'edited' },
		{ commandId: commandId(2) }
	);
	assert.deepEqual(titled(replica, Ascending), ['todo-1:first', 'todo-2:edited']);
	writeTodo(replica, {
		position: '3',
		title: 'edited',
		observations: [projectionObservation(edited.metadata, Todo)]
	});
	assert.equal((await edited.projected).state, 'atomic');
	assert.deepEqual(titled(replica, Ascending), ['todo-1:first', 'todo-2:edited']);

	writeTodo(replica, { position: '4', title: 'server-edit' });
	assert.deepEqual(titled(replica, Ascending), [
		'todo-1:first',
		'todo-2:server-edit'
	]);
	assert.deepEqual(memberships(), { held: 2, fenced: 1 });
	runtime.dispose();
});

test('a list first loaded after the delta or after proof is protected too', async () => {
	const { replica, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	replica.retainOperation(Descending, {});
	const created = await run(
		{ id: 'todo-2', title: 'posted' },
		{ commandId: commandId(1) }
	);
	// Descending first loads after the projection delta, behind the create.
	writeList(replica, Descending, { position: '1', ids: ['todo-1'] });
	// Ascending catches up before proof.
	writeList(replica, Ascending, {
		position: '2',
		ids: ['todo-1', 'todo-2'],
		live: true
	});
	writeTodo(replica, {
		position: '2',
		observations: [projectionObservation(created.metadata, Todo)]
	});
	assert.equal((await created.projected).state, 'atomic');
	assert.deepEqual(listed(replica, Descending), ['todo-2', 'todo-1']);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });

	runtime.dispose();

	// Another replica: Ascending is first written after proof, lagging too.
	const later = replicaWithLists([Descending]);
	const second = eventualRuntime(later.replica);
	later.replica.retainOperation(Ascending, {});
	await createProven(later.replica, second.run);
	assert.deepEqual(later.memberships(), { held: 1, fenced: 1 });
	writeList(later.replica, Ascending, { position: '1', ids: ['todo-1'] });
	assert.deepEqual(listed(later.replica, Ascending), ['todo-1', 'todo-2']);
	assert.deepEqual(later.memberships(), { held: 1, fenced: 2 });
	second.runtime.dispose();
});

test('a repeated proof holds the row once', async () => {
	const { replica, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	const created = await createProven(replica, run);
	const proof = [projectionObservation(created.metadata, Todo)];
	writeTodo(replica, { position: '2', observations: proof });
	writeTodo(replica, { position: '3', observations: proof });
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);

	writeList(replica, Ascending, {
		position: '2',
		ids: ['todo-1', 'todo-2'],
		live: true
	});
	assert.deepEqual(memberships(), { held: 1, fenced: 0 });
	runtime.dispose();
});

test('proof that arrives before the command response holds the row', async () => {
	const harness = replicaWithLists([Ascending]);
	const { replica, memberships } = harness;
	const { run, runtime } = eventualRuntime(replica, (request) => {
		// The read model wrote the row before the command response arrived.
		writeTodo(replica, { position: '2' });
		const response = eventualResponse(request, SCOPE, { model: Todo });
		const command = response.extensions.distributed.command;
		command.observations = [
			{
				...projectionObservation(request, Todo),
				record: { scopeToken: 'record:todo-2', incarnation: '1', revision: '2' }
			}
		];
		return response;
	});
	const created = await run(
		{ id: 'todo-2', title: 'posted' },
		{ commandId: commandId(1) }
	);
	assert.equal((await created.projected).state, 'atomic');
	assert.equal(harness.layers(), 0);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	runtime.dispose();
});

test('a list whose snapshots cannot be compared keeps the row only until the hold bound', async () => {
	const { replica, scheduler, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);

	// Row-filtered authorization hides the index position: no snapshot of
	// this list can show that it covers the command.
	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], comparable: false });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	await scheduler.advance(HOLD_MS - 1);
	writeList(replica, Ascending, { position: '3', ids: ['todo-1'], comparable: false });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });

	await scheduler.advance(1);
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	assert.deepEqual(memberships(), NONE);
	runtime.dispose();
});

test('purge and cold hydration clear membership holds', async () => {
	const { replica, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	const seed = replica.dehydrate();

	replica.invalidateAuthorization();
	assert.deepEqual(memberships(), NONE);
	assert.equal(replica.hydrate(seed, seed.scope), true);
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	assert.deepEqual(memberships(), NONE);
	runtime.dispose();
});

test('only an observation by the list\'s own projector makes its omission authoritative', async () => {
	const { replica, memberships } = replicaWithLists([Ascending], {
		otherProjection: 'todo-stats-projector'
	});
	const { run, runtime } = eventualRuntime(replica);
	const created = await createProven(replica, run);

	// The frame also reads a second read model, whose projector observed the
	// command; the list's projector has not.
	const stats = {
		...projectionObservation(created.metadata, Todo),
		projection: 'pp1:stats-program',
		model: 'TodoStatsView'
	};
	writeList(replica, Ascending, {
		position: '2',
		ids: ['todo-1'],
		live: true,
		otherProjection: 'todo-stats-projector',
		observations: [stats]
	});
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });

	// The list's projector observed it too: the omission is the truth.
	writeList(replica, Ascending, {
		position: '3',
		ids: ['todo-1'],
		live: true,
		otherProjection: 'todo-stats-projector',
		observations: [stats, projectionObservation(created.metadata, Todo)]
	});
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	assert.deepEqual(memberships(), { held: 1, fenced: 0 });
	runtime.dispose();
});

test('a proven update of a listed row holds no membership', async () => {
	const { replica, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	const renamed = await run(
		{ id: 'todo-1', title: 'renamed' },
		{ commandId: commandId(1) }
	);
	writeTodo(replica, {
		id: 'todo-1',
		position: '2',
		title: 'renamed',
		observations: [projectionObservation(renamed.metadata, Todo)]
	});
	assert.equal((await renamed.projected).state, 'atomic');
	assert.deepEqual(titled(replica, Ascending), ['todo-1:renamed']);

	// The server's list no longer has the row, and says nothing about the
	// update: the row was listed before the command, so the command did not
	// put it there and nothing holds it.
	writeList(replica, Ascending, { position: '2', ids: ['todo-3'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-3']);
	assert.equal(memberships().fenced, 0);
	runtime.dispose();
});

test('a proven update holds the row in a list it moved into, loaded before or after proof', async () => {
	const { replica, memberships } = replicaWithLists([Posted], {
		ids: new Map([[Posted, []]])
	});
	writeList(replica, Ascending, { position: '1', ids: ['todo-1'] });
	replica.retainOperation(Ascending, {});
	const { run, runtime } = eventualRuntime(replica);
	const posted = await run(
		{ id: 'todo-1', title: 'posted' },
		{ commandId: commandId(1) }
	);
	assert.deepEqual(listed(replica, Posted), ['todo-1']);
	writeTodo(replica, {
		id: 'todo-1',
		position: '2',
		title: 'posted',
		observations: [projectionObservation(posted.metadata, Todo)]
	});
	assert.equal((await posted.projected).state, 'atomic');

	// Posted's read model lags: the update moved the row in, so it stays.
	writeList(replica, Posted, { position: '2', ids: [], live: true });
	assert.deepEqual(listed(replica, Posted), ['todo-1']);
	// Ascending listed the row before: its omission is the server's.
	writeList(replica, Ascending, { position: '2', ids: ['todo-3'] });
	assert.deepEqual(listed(replica, Ascending), ['todo-3']);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });
	runtime.dispose();
});

test('a held row leaves a filtered list when its confirmed fields leave the filter', async () => {
	const { replica, memberships } = replicaWithLists([Ascending, Posted], {
		ids: new Map([[Posted, []]])
	});
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	assert.deepEqual(listed(replica, Posted), ['todo-2']);

	writeList(replica, Posted, { position: '2', ids: [], live: true });
	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Posted), ['todo-2']);
	assert.deepEqual(memberships(), { held: 1, fenced: 2 });

	// The server renamed the row: it no longer belongs to Posted, and still
	// belongs to Ascending.
	writeTodo(replica, { position: '5', title: 'renamed' });
	assert.deepEqual(listed(replica, Posted), []);
	assert.deepEqual(titled(replica, Ascending), ['todo-1:first', 'todo-2:renamed']);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });
	runtime.dispose();
});

test('a held row takes its place in a full first page until the page shows or covers it', async () => {
	const { replica, memberships } = replicaWithLists([FirstTwo], {
		ids: new Map([[FirstTwo, ['todo-1', 'todo-3']]])
	});
	const { run, runtime } = eventualRuntime(replica);
	const created = await createProven(replica, run);
	assert.deepEqual(listed(replica, FirstTwo), ['todo-1', 'todo-2']);

	// The page's read model lags. The held row sorts into the page and
	// displaces its last row, as the optimistic insert did; the page still
	// reads as the complete window it is.
	writeList(replica, FirstTwo, {
		position: '2',
		ids: ['todo-1', 'todo-3'],
		live: true
	});
	assert.deepEqual(listed(replica, FirstTwo), ['todo-1', 'todo-2']);
	assert.equal(replica.read(FirstTwo, {}).complete, true);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });

	// Covered by the page's projector: the server's page is the truth.
	writeList(replica, FirstTwo, {
		position: '3',
		ids: ['todo-1', 'todo-3'],
		live: true,
		observations: [projectionObservation(created.metadata, Todo)]
	});
	assert.deepEqual(listed(replica, FirstTwo), ['todo-1', 'todo-3']);
	assert.deepEqual(memberships(), { held: 1, fenced: 0 });
	runtime.dispose();
});

test('a later offset page and a cursor window are not held', async () => {
	const lists = [Ascending, SecondPage, CursorPage];
	const { replica, memberships } = replicaWithLists(lists, {
		ids: new Map([
			[SecondPage, ['todo-3', 'todo-4']],
			[CursorPage, ['todo-3', 'todo-4']]
		])
	});
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);

	// Neither window can place a row locally: their server pages stand.
	writeList(replica, SecondPage, { position: '2', ids: ['todo-3', 'todo-4'], live: true });
	writeList(replica, CursorPage, { position: '2', ids: ['todo-3', 'todo-4'], live: true });
	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, SecondPage), ['todo-3', 'todo-4']);
	assert.deepEqual(listed(replica, CursorPage), ['todo-3', 'todo-4']);
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	assert.deepEqual(memberships(), { held: 1, fenced: 1 });
	runtime.dispose();
});

test('a local delete of a held row hides it, and its tombstone ends the hold', async () => {
	const { replica, memberships } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);

	const key = replicaRecordKey(Todo, 'todo-2');
	replica.createOptimisticLayer(
		'delete-todo-2',
		(writer) => writer.tombstoneRecord(Todo, 'todo-2'),
		[{ kind: 'delete', model: Todo.id, key }]
	);
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);

	// The delete lands: the server tombstones the row.
	writeTodo(replica, { position: '6', tombstone: true });
	assert.equal(replica.rejectOptimisticLayer('delete-todo-2'), true);
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	assert.deepEqual(memberships(), NONE);
	runtime.dispose();
});
