import assert from 'node:assert/strict';
import test from 'node:test';
import { cacheEngineWork } from '../dist/internal/cache-engine.js';
import {
	canonicalizeOperationVariables,
	createDistributedReplica,
	createReplicaDiagnostics
} from '../dist/replica/index.js';
import { Game, scalingReplica } from './fixtures/cache-scaling.mjs';
import { FakeScheduler } from './fixtures/game-harness.mjs';
import {
	COMMAND_SCHEMA_HASH,
	TOKEN_CACHE_SCOPE,
	commandArtifact,
	commandId,
	commandRuntime,
	eventualResponse,
	projectionObservation
} from './fixtures/replica-commands.mjs';
import { NoVariables, Todo, Todos, wireFrame } from './fixtures/replica-todos.mjs';

const WATCHERS = 50;
const DELTAS = 100;
/** The review's size and a fifth of it: the work per delta must not differ. */
const SIZES = [2_000, 10_000];

/**
 * Apply `DELTAS` live frames that each change one record and return the
 * engine's work per frame. Counts, not wall time: they do not depend on the
 * machine or its load. `scripts/bench-cache-scaling.mjs` reports the times.
 */
async function measure(records, scenario, replicaOptions) {
	const harness = await scalingReplica({ records, watchers: WATCHERS, replicaOptions });
	const kind = scenario === 'insert' ? 'insert' : 'update';
	if (scenario === 'pending') {
		harness.replica.createOptimisticLayer('pending-command', (writer) => {
			writer.writeRecord(Game, 'game-49-0', { fields: { title: 'optimistic' } });
		});
	}
	harness.notifications.fill(0);
	const results = harness.watches.map((watch) => watch.get().data);
	const before = { ...cacheEngineWork };
	const changedLists = new Set();
	for (let n = 0; n < DELTAS; n += 1) {
		const delta = harness.prepare(n, kind);
		changedLists.add(delta.list);
		delta.apply();
	}
	const work = Object.fromEntries(
		Object.entries(cacheEngineWork).map(([name, value]) => [name, value - before[name]])
	);
	return { harness, work, results, changedLists };
}

for (const scenario of ['update', 'insert', 'pending']) {
	test(`a one-record ${scenario} delta costs the same in a cache five times larger`, async () => {
		const [small, large] = [
			await measure(SIZES[0], scenario),
			await measure(SIZES[1], scenario)
		];
		assert.ok(large.harness.records >= 5 * small.harness.records);
		assert.equal(large.harness.records, 10_000);
		assert.deepEqual(large.work, small.work, 'work per delta grew with the cache');

		const { work, harness, results, changedLists } = large;
		assert.equal(work.extracts, 0, 'no pass over the whole cache');
		assert.equal(work.indexKeysListed, 0, 'no listing of every index');
		assert.equal(work.recordsWritten, DELTAS, 'one stored record per delta');
		assert.equal(work.reselections, DELTAS, 'only the changed list is selected again');
		assert.ok(
			work.indexesWritten <= DELTAS * 40,
			`${work.indexesWritten} index writes: more than the frame's own list and relationships`
		);
		// One rebuild of the overlay per delta: the layer's write, and the index
		// each watched list derives from it. Bounded by the watchers, not the cache.
		if (scenario === 'pending') {
			assert.ok(work.overlayOperations >= DELTAS);
			assert.ok(work.overlayOperations <= DELTAS * (WATCHERS + 1));
		} else {
			assert.equal(work.overlayOperations, 0);
		}

		harness.notifications.forEach((count, list) => {
			assert.equal(
				count,
				changedLists.has(list) ? DELTAS / changedLists.size : 0,
				`list ${list} notifications`
			);
		});
		harness.watches.forEach((watch, list) => {
			if (changedLists.has(list)) return;
			assert.equal(
				watch.get().data,
				results[list],
				`list ${list} did not change and must keep its result object`
			);
		});
	});
}

test('diagnostics read the cache when asked for a snapshot, not on every write', async () => {
	const diagnostics = createReplicaDiagnostics();
	const { work, harness } = await measure(SIZES[0], 'update', { diagnostics });
	assert.equal(work.extracts, 0);
	const extractsBefore = cacheEngineWork.extracts;
	const snapshot = diagnostics.snapshot();
	assert.equal(cacheEngineWork.extracts, extractsBefore + 1);
	assert.equal(snapshot.records.length, harness.records);
	assert.ok(snapshot.events.some((event) => event.kind === 'normalization'));
	const extracts = cacheEngineWork.extracts;
	assert.equal(diagnostics.snapshot(), snapshot);
	assert.equal(cacheEngineWork.extracts, extracts, 'a second snapshot reads nothing');
});

/** An object whose every property read is counted. */
function counted(source, reads) {
	return new Proxy(source, {
		get(target, key, receiver) {
			reads.count += 1;
			return Reflect.get(target, key, receiver);
		}
	});
}

test('an operation artifact is validated once, not on every call', () => {
	const reads = { count: 0 };
	const artifact = Object.freeze({
		...Todos,
		protocol: counted(Todos.protocol, reads),
		variableCodec: counted(NoVariables, reads)
	});
	canonicalizeOperationVariables(artifact, {});
	const first = reads.count;
	assert.ok(first > 0, 'the first call validates the protocol and the codec');
	for (let call = 0; call < 100; call += 1) canonicalizeOperationVariables(artifact, {});
	assert.equal(reads.count, first, 'later calls read neither again');

	// A different object is a different artifact, however alike.
	canonicalizeOperationVariables(
		Object.freeze({ ...artifact, variableCodec: counted(NoVariables, reads) }),
		{}
	);
	assert.ok(reads.count > first);
	assert.throws(() =>
		canonicalizeOperationVariables(Object.freeze({ ...Todos, variableCodec: {} }), {})
	);
});

const ID_ORDER = Object.freeze({
	field: 'id',
	scalar: 'ID',
	codec: 'string',
	nullable: false
});
const ascending = Object.freeze({
	kind: 'literal',
	value: Object.freeze([Object.freeze({ id: 'asc' })])
});
/** A complete, locally maintained list of todos ordered by id. */
const OrderedTodos = Object.freeze({
	...Todos,
	id: 'query:todos-ordered',
	protocol: Object.freeze({
		...Todos.protocol,
		schemaHash: COMMAND_SCHEMA_HASH,
		operation: 'query:todos-ordered'
	}),
	live: Object.freeze({ ...Todos.live, id: 'live:todos-ordered' }),
	roots: Object.freeze([
		Object.freeze({
			...Todos.roots[0],
			arguments: Object.freeze({ order_by: ascending }),
			coverage: Object.freeze({ kind: 'complete' }),
			order: Object.freeze({
				input: ascending,
				fields: Object.freeze([ID_ORDER]),
				tieBreakers: Object.freeze([ID_ORDER])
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
/** One todo by id: proves commands and changes a row without touching the list. */
const TodoById = Object.freeze({
	...Todos,
	id: 'query:todo-by-id',
	document: 'query TodoById { todo(id: "todo") { id title } }',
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
			arguments: Object.freeze({ id: Object.freeze({ kind: 'literal', value: 'todo' }) })
		})
	])
});

/** A frame carries at most 4,096 records: the largest list, and a fifth of it. */
const HOLD_SIZES = [800, 4_000];

const todoId = (n) => `todo-${String(n).padStart(6, '0')}`;

function writeOrdered(replica, ids, position) {
	replica.writeResult(
		OrderedTodos,
		{},
		wireFrame({
			schemaHash: COMMAND_SCHEMA_HASH,
			cacheScope: TOKEN_CACHE_SCOPE,
			operation: OrderedTodos.live.id,
			projection: 'todos-ordered-projector',
			indexScope: 'index:todos-ordered',
			snapshotScope: 'snapshot:todos-ordered',
			position,
			rows: ids.map((id) => ({ id, title: id })),
			live: { mode: 'resumable' }
		}),
		'live'
	);
}

function writeById(replica, { id, title, position, observations = [] }) {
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
				scopeToken: `record:${id}`,
				incarnation: '1',
				revision: position,
				tombstone: false
			}
		],
		observations
	});
	frame.data = { todo: { id, title } };
	replica.writeResult(TodoById, {}, frame, 'network');
}

const counters = () => ({ ...cacheEngineWork });
const since = (before) =>
	Object.fromEntries(
		Object.entries(cacheEngineWork).map(([name, value]) => [name, value - before[name]])
	);

/**
 * A list of `rows` todos with one proven Eventual create held in it while
 * the list's read model lags. Returns the work of placing the held row on
 * proof and of `DELTAS` unrelated writes of listed rows afterwards.
 */
async function measureHold(rows) {
	const replica = createDistributedReplica({ scheduler: new FakeScheduler() });
	replica.retainOperation(OrderedTodos, {});
	const ids = Array.from({ length: rows }, (_, n) => todoId(n));
	writeOrdered(replica, ids, '1');
	const held = `${todoId(rows / 2)}x`;
	const { run, runtime } = commandRuntime(
		replica,
		commandArtifact({ model: Todo }),
		(request) =>
			eventualResponse(
				request,
				{
					schemaHash: COMMAND_SCHEMA_HASH,
					authorizationGeneration: 'auth-1',
					cacheScope: TOKEN_CACHE_SCOPE
				},
				{ model: Todo }
			)
	);
	const receipt = await run({ id: held, title: held }, { commandId: commandId(1) });
	const proving = counters();
	writeById(replica, {
		id: held,
		title: held,
		position: '2',
		observations: [projectionObservation(receipt.metadata, Todo)]
	});
	writeOrdered(replica, ids, '2');
	const proof = since(proving);
	assert.equal((await receipt.projected).state, 'atomic');
	const listed = () => replica.read(OrderedTodos, {}).data.todos;
	assert.equal(listed().length, rows + 1, 'the lagging list keeps the held row');
	assert.equal(listed()[rows / 2 + 1].id, held, 'in its place');

	const unrelated = counters();
	for (let n = 0; n < DELTAS; n += 1) {
		writeById(replica, { id: todoId(n), title: `edit ${n}`, position: String(3 + n) });
	}
	const work = since(unrelated);
	assert.equal(listed().length, rows + 1);
	runtime.dispose();
	return { proof, work };
}

test('a membership hold costs nothing per unrelated write, and binary searches to place', async () => {
	const [small, large] = [
		await measureHold(HOLD_SIZES[0]),
		await measureHold(HOLD_SIZES[1])
	];
	assert.equal(large.work.heldMembershipComparisons, 0, 'unrelated writes place nothing');
	assert.deepEqual(large.work, small.work, 'work per unrelated write grew with the list');
	// Proof places the row a few times (the proving result, the hold it
	// settles, the lagging list), each a binary search over the list.
	for (const [rows, { proof }] of [
		[HOLD_SIZES[0], small],
		[HOLD_SIZES[1], large]
	]) {
		const search = Math.ceil(Math.log2(rows + 1));
		assert.ok(
			proof.heldMembershipComparisons > 0 &&
				proof.heldMembershipComparisons <= 3 * search,
			`${proof.heldMembershipComparisons} comparisons to place one held row in ${rows}`
		);
	}
});
