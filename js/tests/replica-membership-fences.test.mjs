/**
 * Membership fences: a confirmed Eventual create stays in every list it
 * entered until that list's own complete snapshot shows it.
 *
 * Driven through the public API only: a real replica, a real command
 * runtime over a scripted transport, and wire frames.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import {
	createDistributedReplica,
	createReplicaDiagnostics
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

const ID_FIELD = Object.freeze({
	field: 'id',
	scalar: 'ID',
	codec: 'string',
	nullable: false
});

/** A complete, locally maintained list of todos ordered by id. */
function todoList({ id, live, direction }) {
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
				arguments: Object.freeze({
					order_by: Object.freeze({
						kind: 'literal',
						value: Object.freeze([Object.freeze({ id: direction })])
					})
				}),
				coverage: Object.freeze({ kind: 'complete' }),
				order: Object.freeze({
					input: Object.freeze({
						kind: 'literal',
						value: Object.freeze([Object.freeze({ id: direction })])
					}),
					fields: Object.freeze([ID_FIELD]),
					tieBreakers: Object.freeze([ID_FIELD])
				}),
				pagination: Object.freeze({
					kind: 'complete',
					insert: 'local',
					delete: 'local',
					reorder: 'local',
					stableUpdate: 'local'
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

/** One todo by id: a frame that proves a command without touching a list. */
const TodoById = Object.freeze({
	...Todos,
	id: 'query:todo-by-id',
	document: 'query TodoById { todo(id: "todo-2") { id title } }',
	protocol: Object.freeze({
		...Todos.protocol,
		schemaHash: COMMAND_SCHEMA_HASH,
		operation: 'query:todo-by-id'
	}),
	live: undefined,
	roots: Object.freeze([
		Object.freeze({
			...Todos.roots[0],
			responseKey: 'todo',
			field: 'todo',
			cardinality: 'one',
			nullable: true,
			arguments: Object.freeze({
				id: Object.freeze({ kind: 'literal', value: 'todo-2' })
			})
		})
	])
});

const LISTS = new Map([
	[Ascending, { projection: 'todos-asc-projector', scope: 'todos-asc' }],
	[Descending, { projection: 'todos-desc-projector', scope: 'todos-desc' }]
]);

/** A frame of `list`; `live` makes it that list's live snapshot. */
function listFrame(list, { position, ids, live = false }) {
	const { projection, scope } = LISTS.get(list);
	return wireFrame({
			schemaHash: COMMAND_SCHEMA_HASH,
			cacheScope: TOKEN_CACHE_SCOPE,
			operation: live ? list.live.id : list.id,
			projection,
			indexScope: `index:${scope}`,
			snapshotScope: `snapshot:${scope}`,
			position,
			rows: ids.map((id) => ({ id, title: TITLES[id] })),
		...(live ? { live: { mode: 'resumable' } } : {})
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

const TITLES = Object.freeze({ 'todo-1': 'first', 'todo-2': 'posted' });

/**
 * A by-id frame for `todo-2` at `position` that carries `observations` and
 * `command` (a receipt status), proving or failing commands.
 */
function writeTodo(replica, { position, observations = [], command }) {
	const frame = wireFrame({
		schemaHash: COMMAND_SCHEMA_HASH,
		cacheScope: TOKEN_CACHE_SCOPE,
		operation: TodoById.id,
		projection: 'todo-by-id-projector',
		indexScope: 'index:todo-by-id',
		snapshotScope: 'snapshot:todo-by-id',
		position,
		rows: [],
		records: [
			{
				path: ['todo'],
				model: Todo.id,
				scopeToken: 'record:todo-2',
				incarnation: '1',
				revision: position,
				tombstone: false
			}
		],
		observations,
		...(command === undefined ? {} : { command })
	});
	frame.data = { todo: { id: 'todo-2', title: 'posted' } };
	replica.writeResult(TodoById, {}, frame, 'network');
}

function listed(replica, list) {
	return replica.read(list, {}).data.todos.map(({ id }) => id);
}

const GRACE = 30_000;

/**
 * A replica holding `todo-1` in every given list, each retained (`release`
 * lets one go). `layers()` counts the optimistic layers the replica holds.
 * `fetch(request)` answers a watch's fetches.
 */
function replicaWithLists(lists, { fetch } = {}) {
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
		writeList(replica, list, { position: '1', ids: ['todo-1'] });
	}
	return {
		replica,
		scheduler,
		release: (list) => releases.get(list)(),
		layers: () => diagnostics.snapshot().layers.length
	};
}

/** A runtime whose server accepts every command as Eventual. */
function eventualRuntime(replica) {
	return commandRuntime(replica, commandArtifact({ model: Todo }), (request) =>
		eventualResponse(request, SCOPE, { model: Todo })
	);
}

/** Create `todo-2` and prove it with a by-id frame at `position`. */
async function createProven(replica, run, position = '2', n = 1) {
	const receipt = await run({ id: 'todo-2', title: 'posted' }, { commandId: commandId(n) });
	writeTodo(replica, {
		position,
		observations: [projectionObservation(receipt.metadata, Todo)]
	});
	// Proof settles the command; its layer only holds list membership now.
	assert.equal((await receipt.projected).state, 'atomic');
	return receipt;
}

test('comparable live snapshot cannot drop an Eventual list row after confirmation', async () => {
	const { replica, layers } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	assert.deepEqual(runtime.pendingCommandIds(), []);
	assert.equal(layers(), 1);
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);

	// The list's projector has not caught up with the confirmed create.
	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });
	assert.equal(replica.read(Ascending, {}).complete, true);
	assert.deepEqual(
		listed(replica, Ascending),
		['todo-1', 'todo-2'],
		'a live snapshot behind the confirmed Eventual row must not shrink the list'
	);

	// The snapshot that shows the row releases the fence and the layer ...
	writeList(replica, Ascending, {
		position: '3',
		ids: ['todo-1', 'todo-2'],
		live: true
	});
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	assert.equal(layers(), 0);
	// ... so a later removal is the server's truth.
	writeList(replica, Ascending, { position: '4', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	runtime.dispose();
});

test('Eventual membership fences are independent per index', async () => {
	const { replica, layers } = replicaWithLists([Ascending, Descending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	assert.deepEqual(listed(replica, Descending), ['todo-2', 'todo-1']);

	// Ascending shows the row: its fence releases, Descending's stays.
	writeList(replica, Ascending, {
		position: '2',
		ids: ['todo-1', 'todo-2'],
		live: true
	});
	writeList(replica, Descending, { position: '2', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Descending), ['todo-2', 'todo-1']);
	assert.equal(layers(), 1);

	// Descending's fence does not hold Ascending: this snapshot is admitted.
	writeList(replica, Ascending, { position: '3', ids: ['todo-1'], live: true });

	// Descending shows the row: the last fence releases and the layer retires.
	writeList(replica, Descending, {
		position: '3',
		ids: ['todo-2', 'todo-1'],
		live: true
	});
	assert.equal(layers(), 0);
	assert.deepEqual(listed(replica, Descending), ['todo-2', 'todo-1']);
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);
	runtime.dispose();
});

test('overlapping Eventual commands retain every membership-fence owner', async () => {
	const { replica, layers } = replicaWithLists([Ascending]);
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

	// The second command fails; the first one's fence must survive it.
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
	assert.equal(layers(), 1);

	writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);

	writeList(replica, Ascending, {
		position: '3',
		ids: ['todo-1', 'todo-2'],
		live: true
	});
	assert.equal(layers(), 0);
	runtime.dispose();
});

test('collecting a fenced list retires the proven layer it held', async () => {
	const { replica, scheduler, release, layers } = replicaWithLists([Ascending]);
	const { run, runtime } = eventualRuntime(replica);
	await createProven(replica, run);
	assert.equal(layers(), 1);

	// Nothing renders the list any more; after the grace period it is collected.
	release(Ascending);
	await scheduler.advance(GRACE - 1);
	assert.equal(layers(), 1, 'still retained within grace');
	await scheduler.advance(1);
	assert.equal(layers(), 0);
	assert.deepEqual(runtime.pendingCommandIds(), []);
	runtime.dispose();
});

test('a watched list without live delivery releases its fence on its next complete fetch', async () => {
	const fetches = [];
	const { replica, layers } = replicaWithLists([Ascending], {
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
	assert.equal(layers(), 1);
	assert.deepEqual(watch.get().data.todos.map(({ id }) => id), ['todo-1', 'todo-2']);

	// A refresh answered by a lagging read model keeps the row ...
	const lagging = watch.refresh();
	await flush();
	fetches.shift().resolve(listFrame(Ascending, { position: '2', ids: ['todo-1'] }));
	await lagging;
	assert.deepEqual(watch.get().data.todos.map(({ id }) => id), ['todo-1', 'todo-2']);
	assert.equal(layers(), 1);

	// ... and the one that shows it releases the fence and the layer.
	const caughtUp = watch.refresh();
	await flush();
	fetches.shift().resolve(
		listFrame(Ascending, { position: '3', ids: ['todo-1', 'todo-2'] })
	);
	await caughtUp;
	assert.equal(layers(), 0);
	assert.deepEqual(watch.get().data.todos.map(({ id }) => id), ['todo-1', 'todo-2']);
	watch.destroy();
	runtime.dispose();
});
