import assert from 'node:assert/strict';
import test from 'node:test';

import {
	createDistributedReplica,
	createReplicaDiagnostics,
	createReplicaIndexMaintenanceRegistry,
	formatReplicaIndexStaleReason,
	replicaIndexKey,
	replicaRecordKey
} from '../dist/replica/index.js';
import {
	COMMAND_SCHEMA_HASH,
	TOKEN_CACHE_SCOPE,
	commandArtifact,
	commandId,
	commandRuntime,
	eventualResponse
} from './fixtures/replica-commands.mjs';
import {
	Todo as TodoView,
	Todos as TodoViews,
	wireFrame
} from './fixtures/replica-todos.mjs';

const Todo = Object.freeze({ id: 'Todo', identityFields: Object.freeze(['id']) });
const Board = Object.freeze({ id: 'Board', identityFields: Object.freeze(['id']) });
const Card = Object.freeze({ id: 'Card', identityFields: Object.freeze(['id']) });

const COMPLETE = Object.freeze({ kind: 'complete' });
const COMPLETE_PAGINATION = Object.freeze({
	kind: 'complete',
	insert: 'local',
	delete: 'local',
	reorder: 'local',
	stableUpdate: 'local'
});
const OFFSET_PAGINATION = Object.freeze({
	kind: 'offset',
	insert: 'local',
	delete: 'local',
	reorder: 'local',
	stableUpdate: 'local'
});

const literal = (value) => Object.freeze({ kind: 'literal', value });
const variable = (name) => Object.freeze({ kind: 'variable', name });
const scalar = (responseKey, field) =>
	Object.freeze({
		kind: 'scalar',
		responseKey,
		field,
		codec: 'string',
		nullable: false
	});
const record = (model, identity, fields) =>
	Object.freeze({
		key: replicaRecordKey(model, identity),
		model: model.id,
		fields: Object.freeze({ ...fields })
	});
const index = (
	field,
	records,
	{
		parent,
		arguments: argumentsValue = {},
		coverage = COMPLETE,
		dependencies = ['todos'],
		complete = true,
		staleReason
	} = {}
) =>
	Object.freeze({
		key: replicaIndexKey({
			...(parent === undefined ? {} : { parent }),
			field,
			arguments: argumentsValue
		}),
		records: Object.freeze([...records]),
		complete,
		metadata: Object.freeze({
			...(parent === undefined ? {} : { parent }),
			field,
			arguments: Object.freeze(argumentsValue),
			coverage,
			dependencies: Object.freeze([...dependencies]),
			...(staleReason === undefined ? {} : { staleReason })
		})
	});

const FILTER_FIELDS = Object.freeze([
	Object.freeze({
		field: 'active',
		scalar: 'Boolean',
		codec: 'boolean',
		nullable: false,
		operators: Object.freeze(['_eq'])
	}),
	Object.freeze({
		field: 'id',
		scalar: 'ID',
		codec: 'string',
		nullable: false,
		operators: Object.freeze(['_eq'])
	}),
	Object.freeze({
		field: 'rank',
		scalar: 'Int',
		codec: 'int32',
		nullable: false,
		operators: Object.freeze(['_eq', '_gt', '_gte', '_lt', '_lte'])
	}),
	Object.freeze({
		field: 'tenantId',
		scalar: 'ID',
		codec: 'string',
		nullable: false,
		operators: Object.freeze(['_eq'])
	})
]);

const ORDER = Object.freeze({
	input: literal(Object.freeze([Object.freeze({ rank: 'asc' })])),
	fields: Object.freeze(
		FILTER_FIELDS.map(({ field, scalar: scalarName, codec, nullable }) =>
			Object.freeze({ field, scalar: scalarName, codec, nullable })
		)
	),
	tieBreakers: Object.freeze([
		Object.freeze({
			field: 'id',
			scalar: 'ID',
			codec: 'string',
			nullable: false
		})
	])
});

const unrestrictedFilter = (input = literal({ active: { _eq: true } })) =>
	Object.freeze({
		input,
		fields: FILTER_FIELDS,
		relationships: Object.freeze([]),
		rowPolicy: Object.freeze({ kind: 'unrestricted' })
	});

const TODO_SELECTION = Object.freeze({
	typename: Todo.id,
	storage: Object.freeze({
		kind: 'normalized',
		model: Todo.id,
		identityFields: Todo.identityFields
	}),
	members: Object.freeze([
		scalar('id', 'id'),
		scalar('active', 'active'),
		scalar('rank', 'rank'),
		scalar('tenantId', 'tenantId')
	])
});

const VARIABLE_CODEC = Object.freeze({
	version: 2,
	limits: Object.freeze({
		maxDepth: 8,
		maxBoolWidth: 256,
		maxInList: 1_000
	}),
	variables: Object.freeze({
		owner: Object.freeze({
			kind: 'scalar',
			scalar: 'ID',
			codec: 'string',
			nullable: false
		})
	}),
	defaults: Object.freeze({}),
	inputs: Object.freeze({})
});

const NO_VARIABLES = Object.freeze({
	version: 2,
	limits: Object.freeze({
		maxDepth: 8,
		maxBoolWidth: 256,
		maxInList: 1_000
	}),
	variables: Object.freeze({}),
	defaults: Object.freeze({}),
	inputs: Object.freeze({})
});

function todoArtifact({
	id = 'Todos',
	responseKey = 'todos',
	where = unrestrictedFilter(),
	order = ORDER,
	pagination = COMPLETE_PAGINATION,
	coverage = COMPLETE,
	arguments: argumentsValue = Object.freeze({ owner: variable('owner') }),
	rowPolicy,
	trustedPresets = Object.freeze([]),
	extraRoots = []
} = {}) {
	const filter =
		rowPolicy === undefined
			? where
			: Object.freeze({ ...where, rowPolicy: Object.freeze(rowPolicy) });
	const root = Object.freeze({
		responseKey,
		field: 'todos',
		cardinality: 'many',
		nullable: false,
		arguments: argumentsValue,
		dependencies: Object.freeze(['todos']),
		coverage,
		filter,
		order,
		pagination,
		selection: TODO_SELECTION
	});
	return Object.freeze({
		id,
		document: `query ${id} { ${responseKey}: todos { id } }`,
		protocol: Object.freeze({
			version: 1,
			schemaHash: `sha256:${'1'.repeat(64)}`,
			surface: Object.freeze({ kind: 'role', name: 'user' }),
			operation: id,
			trustedPresets
		}),
		variableCodec: VARIABLE_CODEC,
		roots: Object.freeze([root, ...extraRoots])
	});
}

function snapshot(records, indexes) {
	const recordsByKey = new Map(records.map((record) => [record.key, record]));
	const indexesByKey = new Map(indexes.map((index) => [index.key, index]));
	return Object.freeze({
		record: (key) => recordsByKey.get(key),
		index: (key) => indexesByKey.get(key),
		indexes: () => indexes
	});
}

function layer(id, changes) {
	return Object.freeze({ id, changes: Object.freeze(changes) });
}

function upsert(model, identity, fields, dependencies = ['todos']) {
	return Object.freeze({
		kind: 'upsert',
		model: model.id,
		key: replicaRecordKey(model, identity),
		fields: Object.freeze(fields),
		dependencies: Object.freeze(dependencies)
	});
}

test('canonical operation instances deduplicate aliases and maintain complete membership/order', () => {
	const baseA = record(Todo, 'a', {
		id: 'a',
		active: true,
		rank: 2,
		tenantId: 'tenant-1'
	});
	const rootAlias = Object.freeze({
		...todoArtifact().roots[0],
		responseKey: 'sameTodos'
	});
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(
		todoArtifact({ extraRoots: [rootAlias] }),
		{ owner: 1 }
	);
	const rootIndex = index('todos', [baseA.key], {
		arguments: { owner: '1' }
	});
	const insertB = upsert(Todo, 'b', {
		id: 'b',
		active: true,
		rank: 1,
		tenantId: 'tenant-1'
	});

	let decisions = registry.evaluate(
		snapshot([baseA], [rootIndex]),
		[layer('insert-b', [insertB])]
	);
	assert.deepEqual(decisions, [
		{
			kind: 'write',
			indexKey: rootIndex.key,
			records: [insertB.key, baseA.key],
			complete: true
		}
	]);

	decisions = registry.evaluate(
		snapshot([baseA], [rootIndex]),
		[
			layer('close-a', [
				upsert(Todo, 'a', {
					active: false
				})
			])
		]
	);
	assert.deepEqual(decisions[0], {
		kind: 'write',
		indexKey: rootIndex.key,
		records: [],
		complete: true
	});
});

test('maintenance registration rejects an unbound or mismatched operation artifact', () => {
	const registry = createReplicaIndexMaintenanceRegistry();
	const artifact = todoArtifact();
	assert.throws(
		() =>
			registry.registerOperation(
				Object.freeze({
					...artifact,
					protocol: Object.freeze({
						...artifact.protocol,
						operation: 'OtherOperation'
					})
				}),
				{ owner: 'tenant-1' }
			),
		/replica artifact protocol binding is invalid/
	);
});

test('semantic layers recompute from confirmed state when an earlier layer disappears', () => {
	const base = record(Todo, 'base', {
		id: 'base',
		active: true,
		rank: 1,
		tenantId: 'tenant-1'
	});
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(todoArtifact(), { owner: 'owner-1' });
	const root = index('todos', [base.key], {
		arguments: { owner: 'owner-1' }
	});
	const insertA = upsert(Todo, 'a', {
		id: 'a',
		active: true,
		rank: 2,
		tenantId: 'tenant-1'
	});
	const insertB = upsert(Todo, 'b', {
		id: 'b',
		active: true,
		rank: 3,
		tenantId: 'tenant-1'
	});

	assert.deepEqual(
		registry.evaluate(snapshot([base], [root]), [
			layer('A', [insertA]),
			layer('B', [insertB])
		])[0].records,
		[base.key, insertA.key, insertB.key]
	);
	assert.deepEqual(
		registry.evaluate(snapshot([base], [root]), [layer('B', [insertB])])[0]
			.records,
		[base.key, insertB.key]
	);
});

/*
 * A replica whose scope matches the generated command artifacts, holding one
 * `TodoView` row; a command runtime upserts that row's title.
 */
const COMMAND_SCOPE = Object.freeze({
	schemaHash: COMMAND_SCHEMA_HASH,
	authorizationGeneration: 'auth-1',
	cacheScope: TOKEN_CACHE_SCOPE
});
const CommandTodos = Object.freeze({
	...TodoViews,
	protocol: Object.freeze({
		...TodoViews.protocol,
		schemaHash: COMMAND_SCHEMA_HASH
	})
});

function commandReplica(options = {}) {
	const replica = createDistributedReplica(options);
	replica.writeResult(
		CommandTodos,
		{},
		wireFrame({
			schemaHash: COMMAND_SCHEMA_HASH,
			cacheScope: TOKEN_CACHE_SCOPE,
			rows: [{ id: 'seam', title: 'base' }]
		}),
		'network'
	);
	return replica;
}

function seamTitle(replica) {
	return replica.read(CommandTodos, {}).data.todos[0].title;
}

async function waitFor(predicate) {
	for (let attempt = 0; attempt < 100; attempt += 1) {
		if (predicate()) return;
		await new Promise((resolve) => setImmediate(resolve));
	}
	assert.fail('condition was not reached');
}

test('replacing an optimistic layer rebases it in place over its prefix', async () => {
	const replica = commandReplica();
	const title = (value) => (writer) =>
		writer.writeRecord(TodoView, 'seam', { fields: { title: value } });
	replica.createOptimisticLayer('lower', title('lower'));
	let answer;
	const answered = new Promise((resolve) => {
		answer = resolve;
	});
	const { run, runtime, requests } = commandRuntime(
		replica,
		commandArtifact({ model: TodoView }),
		(request) =>
			answered.then(() =>
				eventualResponse(request, COMMAND_SCOPE, {
					model: TodoView,
					value: 'actual'
				})
			)
	);
	const call = run({ id: 'seam', title: 'preview' }, { commandId: commandId(1) });
	await waitFor(() => requests.length === 1);
	assert.equal(seamTitle(replica), 'preview');
	replica.createOptimisticLayer('suffix', title('suffix'));

	// The server's actual delta replaces the preview where it sits.
	answer();
	await call;
	assert.deepEqual(runtime.pendingCommandIds(), [commandId(1)]);
	assert.equal(seamTitle(replica), 'suffix');
	assert.equal(replica.rejectOptimisticLayer('suffix'), true);
	assert.equal(seamTitle(replica), 'actual');
	assert.equal(replica.rejectOptimisticLayer('lower'), true);
	assert.equal(seamTitle(replica), 'actual');

	// No layer ever wrote the confirmed row.
	runtime.dispose();
	assert.equal(seamTitle(replica), 'base');
});

test('a projection-delta replacement preserves the replica receipt and diagnostic layer', async () => {
	const diagnostics = createReplicaDiagnostics();
	const replica = commandReplica({ diagnostics });
	const { run, runtime } = commandRuntime(
		replica,
		commandArtifact({ model: TodoView }),
		(request) =>
			eventualResponse(request, COMMAND_SCOPE, {
				model: TodoView,
				value: 'actual'
			})
	);
	const receipt = await run(
		{ id: 'seam', title: 'preview' },
		{ commandId: commandId(1) }
	);
	assert.equal(seamTitle(replica), 'actual');
	const accepted = diagnostics.snapshot();
	assert.equal(accepted.layers.length, 1);
	const layer = accepted.layers[0];
	assert.equal(layer.state, 'accepted');
	assert.equal(accepted.receipts.length, 1);
	assert.equal(accepted.receipts[0].expectations.length, 1);
	// The replacement neither retired nor recreated the preview's layer.
	assert.deepEqual(
		accepted.events
			.filter((event) => event.kind === 'layer')
			.map((event) => event.action),
		['created', 'accepted']
	);

	// Rejection retires the layer the replacement kept, with its receipt.
	const before = accepted.events.length;
	const frame = wireFrame({
		schemaHash: COMMAND_SCHEMA_HASH,
		cacheScope: TOKEN_CACHE_SCOPE,
		rows: [{ id: 'seam', title: 'base' }],
		command: { ...receipt.metadata, state: 'projection_failed' }
	});
	replica.writeResult(CommandTodos, {}, frame, 'network');
	await assert.rejects(
		receipt.projected,
		(error) => error?.code === 'REPLICA_COMMAND_PROJECTION_FAILED'
	);
	const events = diagnostics
		.snapshot()
		.events.slice(before)
		.filter((event) => event.kind === 'layer' || event.kind === 'receipt')
		.map(({ sequence: _sequence, at: _at, ...event }) => event);
	const rejected = events.findIndex(
		(event) => event.kind === 'layer' && event.action === 'rejected'
	);
	assert.deepEqual(events.slice(rejected, rejected + 2), [
		{
			kind: 'layer',
			layer: layer.id,
			action: 'rejected',
			recordChanges: layer.recordChanges,
			indexChanges: layer.indexChanges
		},
		{
			kind: 'receipt',
			command: layer.id,
			state: 'rejected',
			obligations: 1,
			observed: 0
		}
	]);
	assert.equal(seamTitle(replica), 'base');
	runtime.dispose();
});

test('a stale complete index keeps a later patch ordered during rebase', () => {
	const earlier = record(Todo, 'earlier', {
		id: 'earlier',
		active: true,
		rank: 1,
		tenantId: 'tenant-1'
	});
	const target = record(Todo, 'target', {
		id: 'target',
		active: true,
		rank: 2,
		tenantId: 'tenant-1'
	});
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(todoArtifact(), { owner: 'owner-1' });
	const root = index('todos', [earlier.key, target.key], {
		arguments: { owner: 'owner-1' },
		staleReason: 'command-authoritative-revalidation'
	});

	const decisions = registry.evaluate(snapshot([earlier, target], [root]), [
		layer('later-rank-change', [
			upsert(Todo, 'target', {
				rank: 0
			})
		])
	]);

	assert.deepEqual(decisions[0], {
		kind: 'write',
		indexKey: root.key,
		records: [target.key, earlier.key],
		complete: true
	});
});

test('one record change updates every distinct exact root index once', () => {
	const registry = createReplicaIndexMaintenanceRegistry();
	const openArtifact = todoArtifact({
		id: 'OpenTodos',
		arguments: Object.freeze({
			owner: variable('owner'),
			state: literal('open')
		})
	});
	const allArtifact = todoArtifact({
		id: 'AllTodos',
		arguments: Object.freeze({
			owner: variable('owner'),
			state: literal('all')
		}),
		where: unrestrictedFilter(literal({}))
	});
	registry.registerOperation(openArtifact, { owner: 'one' });
	registry.registerOperation(allArtifact, { owner: 'one' });
	const open = index('todos', [], {
		arguments: { owner: 'one', state: 'open' }
	});
	const all = index('todos', [], {
		arguments: { owner: 'one', state: 'all' }
	});
	const inserted = upsert(Todo, 'new', {
		id: 'new',
		active: true,
		rank: 1,
		tenantId: 'tenant-1'
	});
	const decisions = registry.evaluate(
		snapshot([], [open, all]),
		[layer('insert', [inserted])]
	);
	assert.equal(decisions.length, 2);
	assert.deepEqual(
		decisions.map(({ indexKey }) => indexKey).sort(),
		[all.key, open.key].sort()
	);
	assert.ok(decisions.every(({ records }) => records[0] === inserted.key));
});

test('reorders are deterministic and duplicates fail closed', () => {
	const a = record(Todo, 'a', {
		id: 'a',
		active: true,
		rank: 1,
		tenantId: 'tenant-1'
	});
	const b = record(Todo, 'b', {
		id: 'b',
		active: true,
		rank: 2,
		tenantId: 'tenant-1'
	});
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(todoArtifact(), { owner: 'one' });
	const root = index('todos', [a.key, b.key], {
		arguments: { owner: 'one' }
	});
	const reordered = registry.evaluate(
		snapshot([a, b], [root]),
		[layer('reorder', [upsert(Todo, 'a', { rank: 3 })])]
	);
	assert.deepEqual(reordered[0].records, [b.key, a.key]);

	const duplicate = registry.evaluate(
		snapshot(
			[a, b],
			[
				Object.freeze({
					...root,
					records: Object.freeze([a.key, a.key])
				})
			]
		),
		[layer('touch', [upsert(Todo, 'a', { rank: 3 })])]
	);
	assert.equal(duplicate[0].kind, 'stale');
	assert.equal(duplicate[0].reason.code, 'duplicate_index_record');
});

test('a list filtered by a text column is maintained locally', () => {
	const a = record(Todo, 'a', {
		id: 'a',
		active: true,
		rank: 1,
		tenantId: 'tenant-1'
	});
	const b = record(Todo, 'b', {
		id: 'b',
		active: true,
		rank: 2,
		tenantId: 'tenant-2'
	});
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(
		todoArtifact({
			where: unrestrictedFilter(literal({ tenantId: { _eq: 'tenant-1' } }))
		}),
		{ owner: 'one' }
	);
	const root = index('todos', [a.key], { arguments: { owner: 'one' } });

	// Leaving the filter removes the row; entering it inserts the row. Neither
	// needs the server: text equality is byte equality.
	const left = registry.evaluate(snapshot([a, b], [root]), [
		layer('leave', [upsert(Todo, 'a', { tenantId: 'tenant-2' })])
	]);
	assert.deepEqual(left[0].records, []);
	const entered = registry.evaluate(snapshot([a, b], [root]), [
		layer('enter', [upsert(Todo, 'b', { tenantId: 'tenant-1' })])
	]);
	assert.deepEqual(entered[0].records, [a.key, b.key]);
	const differentCase = registry.evaluate(snapshot([a, b], [root]), [
		layer('case', [upsert(Todo, 'b', { tenantId: 'TENANT-1' })])
	]);
	assert.equal(differentCase[0].kind, 'unchanged');
});

test('missing dependencies, claims, and offset windows become precise stale decisions', () => {
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(todoArtifact(), { owner: 'one' });
	const complete = index('todos', [], { arguments: { owner: 'one' } });
	const missing = upsert(Todo, 'missing', {
		id: 'missing',
		rank: 1,
		tenantId: 'tenant-1'
	});
	let decision = registry.evaluate(
		snapshot([], [complete]),
		[layer('missing', [missing])]
	)[0];
	assert.equal(decision.kind, 'stale');
	assert.equal(decision.reason.code, 'missing_field');
	assert.match(formatReplicaIndexStaleReason(decision.reason), /^query-plan:missing_field:/);

	const claimPolicy = Object.freeze({
		kind: 'predicate',
		expression: Object.freeze({
			kind: 'cmp',
			value: Object.freeze({
				column: 'rank',
				op: 'eq',
				rhs: Object.freeze({
					kind: 'claim',
					value: Object.freeze({ header: 'x-distributed-rank' })
				})
			})
		})
	});
	const claimDescriptor = Object.freeze({
		name: 'x-distributed-rank',
		codec: 'int32'
	});
	const claimed = createReplicaIndexMaintenanceRegistry();
	claimed.registerOperation(
		todoArtifact({
			id: 'ClaimedTodos',
			rowPolicy: claimPolicy,
			trustedPresets: Object.freeze([claimDescriptor])
		}),
		{ owner: 'one' }
	);
	decision = claimed.evaluate(
		snapshot([], [complete]),
		[
			layer('claimed', [
				upsert(Todo, 'claimed', {
					id: 'claimed',
					active: true,
					rank: 1,
					tenantId: 'tenant-1'
				})
			])
		]
	)[0];
	assert.equal(decision.reason.code, 'claim_inventory');

	const scopedRank = (value) =>
		Object.freeze([
			Object.freeze({
				...claimDescriptor,
				value
			})
		]);
	decision = claimed.evaluate(
		snapshot([], [complete]),
		[
			layer('claimed', [
				upsert(Todo, 'claimed', {
					id: 'claimed',
					active: true,
					rank: 1,
					tenantId: 'tenant-1'
				})
			])
		],
		scopedRank(1)
	)[0];
	assert.deepEqual(decision, {
		kind: 'write',
		indexKey: complete.key,
		records: [replicaRecordKey(Todo, 'claimed')],
		complete: true
	});

	decision = claimed.evaluate(
		snapshot([], [complete]),
		[
			layer('claimed', [
				upsert(Todo, 'claimed', {
					id: 'claimed',
					active: true,
					rank: 1,
					tenantId: 'tenant-1'
				})
			])
		],
		scopedRank(2)
	)[0];
	assert.equal(decision.kind, 'unchanged');

	decision = claimed.evaluate(
		snapshot([], [complete]),
		[
			layer('claimed', [
				upsert(Todo, 'claimed', {
					id: 'claimed',
					active: true,
					rank: 1,
					tenantId: 'tenant-1'
				})
			])
		],
		[
			...scopedRank(1),
			{ name: 'x-forged-extra', codec: 'string', value: 'forged' }
		]
	)[0];
	assert.equal(decision.kind, 'stale');
	assert.equal(decision.reason.code, 'claim_inventory');

	const offsetRegistry = createReplicaIndexMaintenanceRegistry();
	offsetRegistry.registerOperation(
		todoArtifact({
			id: 'OffsetTodos',
			pagination: OFFSET_PAGINATION,
			coverage: Object.freeze({
				kind: 'offset',
				offsetArgument: 'offset',
				limitArgument: 'limit'
			}),
			arguments: Object.freeze({
				owner: variable('owner'),
				offset: literal(0),
				limit: literal(10)
			})
		}),
		{ owner: 'one' }
	);
	const offset = index('todos', [], {
		arguments: { owner: 'one', offset: 0, limit: 10 },
		coverage: { kind: 'offset', offset: 0, limit: 10, returned: 0 }
	});
	decision = offsetRegistry.evaluate(
		snapshot([], [offset]),
		[
			layer('offset-insert', [
				upsert(Todo, 'offset', {
					id: 'offset',
					active: true,
					rank: 1,
					tenantId: 'tenant-1'
				})
			])
		]
	)[0];
	assert.deepEqual(decision, {
		kind: 'write',
		indexKey: offset.key,
		records: [replicaRecordKey(Todo, 'offset')],
		complete: true
	});

	const full = Object.freeze({
		...offset,
		records: Object.freeze(
			Array.from({ length: 10 }, (_, item) => replicaRecordKey(Todo, `base-${item}`))
		),
		metadata: Object.freeze({
			...offset.metadata,
			coverage: Object.freeze({
				kind: 'offset',
				offset: 0,
				limit: 10,
				returned: 10
			})
		})
	});
	decision = offsetRegistry.evaluate(
		snapshot(
			Array.from({ length: 10 }, (_, item) =>
				record(Todo, `base-${item}`, {
					id: `base-${item}`,
					active: true,
					rank: item + 2,
					tenantId: 'tenant-1'
				})
			),
			[full]
		),
		[
			layer('full-offset-insert', [
				upsert(Todo, 'offset', {
					id: 'offset',
					active: true,
					rank: 1,
					tenantId: 'tenant-1'
				})
			])
		]
	)[0];
	// Full first page still accepts inserts: re-sort + truncate to limit.
	assert.equal(decision.kind, 'write');
	assert.equal(decision.records.length, 10);
	assert.equal(decision.records[0], replicaRecordKey(Todo, 'offset'));
	assert.equal(
		decision.records.includes(replicaRecordKey(Todo, 'base-9')),
		false,
		'drops the worst page member after the optimistic insert'
	);

	const first = record(Todo, 'first', {
		id: 'first',
		active: true,
		rank: 1,
		tenantId: 'tenant-1'
	});
	const boundary = record(Todo, 'boundary', {
		id: 'boundary',
		active: true,
		rank: 2,
		tenantId: 'tenant-1'
	});
	const fullBoundary = index('todos', [first.key, boundary.key], {
		arguments: { owner: 'one', offset: 0, limit: 10 },
		coverage: { kind: 'offset', offset: 0, limit: 10, returned: 2 }
	});
	const forgedCoverage = (coverage) =>
		Object.freeze({
			...fullBoundary,
			metadata: Object.freeze({
				...fullBoundary.metadata,
				coverage: Object.freeze(coverage)
			})
		});
	// Mismatched offset / returned still fail closed.
	for (const coverage of [
		{ kind: 'offset', offset: 1, limit: 10, returned: 2 },
		{ kind: 'offset', offset: 0, limit: 10, returned: 1 }
	]) {
		decision = offsetRegistry.evaluate(
			snapshot([first, boundary], [forgedCoverage(coverage)]),
			[
				layer('coverage-mismatch', [
					upsert(Todo, 'third', {
						id: 'third',
						active: true,
						rank: 3,
						tenantId: 'tenant-1'
					})
				])
			]
		)[0];
		assert.equal(decision.kind, 'stale');
		assert.equal(decision.reason.code, 'invalid_index_metadata');
	}
	// hasNext on the first page does not block optimistic inserts.
	decision = offsetRegistry.evaluate(
		snapshot(
			[first, boundary],
			[
				forgedCoverage({
					kind: 'offset',
					offset: 0,
					limit: 10,
					returned: 2,
					hasNext: true
				})
			]
		),
		[
			layer('has-next-insert', [
				upsert(Todo, 'third', {
					id: 'third',
					active: true,
					rank: 0,
					tenantId: 'tenant-1'
				})
			])
		]
	)[0];
	assert.equal(decision.kind, 'write');
	assert.deepEqual(decision.records, [
		replicaRecordKey(Todo, 'third'),
		first.key,
		boundary.key
	]);
});

test('stacked local offset inserts preserve the exact first-page limit', () => {
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(
		todoArtifact({
			id: 'SafeOffsetTodos',
			pagination: OFFSET_PAGINATION,
			coverage: Object.freeze({
				kind: 'offset',
				offsetArgument: 'offset',
				limitArgument: 'limit'
			}),
			arguments: Object.freeze({
				owner: variable('owner'),
				offset: literal(0),
				limit: literal(2)
			})
		}),
		{ owner: 'one' }
	);
	const base = record(Todo, 'base', {
		id: 'base',
		active: true,
		rank: 3,
		tenantId: 'tenant-1'
	});
	const root = index('todos', [base.key], {
		arguments: { owner: 'one', offset: 0, limit: 2 },
		coverage: { kind: 'offset', offset: 0, limit: 2, returned: 1 }
	});
	const first = upsert(Todo, 'first', {
		id: 'first',
		active: true,
		rank: 1,
		tenantId: 'tenant-1'
	});
	const second = upsert(Todo, 'second', {
		id: 'second',
		active: true,
		rank: 2,
		tenantId: 'tenant-1'
	});
	const decision = registry.evaluate(
		snapshot([base], [root]),
		[layer('first', [first]), layer('second', [second])]
	)[0];
	assert.deepEqual(decision.records, [first.key, second.key]);

	assert.deepEqual(
		registry.evaluate(
			snapshot([base], [root]),
			[layer('second', [second])]
		)[0].records,
		[second.key, base.key]
	);
	assert.deepEqual(
		registry.evaluate(
			snapshot([base], [root]),
			[layer('first', [first])]
		)[0].records,
		[first.key, base.key]
	);
});

test('offset order changes use net tuples and full windows fail closed at unseen boundaries', () => {
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(
		todoArtifact({
			id: 'OffsetOrderTodos',
			pagination: OFFSET_PAGINATION,
			coverage: Object.freeze({
				kind: 'offset',
				offsetArgument: 'offset',
				limitArgument: 'limit'
			}),
			arguments: Object.freeze({
				owner: variable('owner'),
				offset: literal(0),
				limit: literal(2)
			})
		}),
		{ owner: 'one' }
	);
	const a = record(Todo, 'a', {
		id: 'a',
		active: true,
		rank: 1,
		tenantId: 'tenant-1'
	});
	const b = record(Todo, 'b', {
		id: 'b',
		active: true,
		rank: 2,
		tenantId: 'tenant-1'
	});
	const full = index('todos', [a.key, b.key], {
		arguments: { owner: 'one', offset: 0, limit: 2 },
		coverage: { kind: 'offset', offset: 0, limit: 2, returned: 2 }
	});

	let decision = registry.evaluate(
		snapshot([a, b], [full]),
		[layer('boundary', [upsert(Todo, 'b', { rank: 100 })])]
	)[0];
	assert.equal(decision.kind, 'stale');
	assert.equal(decision.reason.code, 'reorder_changes_offset_window');

	decision = registry.evaluate(
		snapshot([a, b], [full]),
		[
			layer('away', [upsert(Todo, 'b', { rank: 100 })]),
			layer('restore', [upsert(Todo, 'b', { rank: 2 })])
		]
	)[0];
	assert.equal(decision.kind, 'unchanged');

	const nonFull = Object.freeze({
		...full,
		metadata: Object.freeze({
			...full.metadata,
			coverage: Object.freeze({
				kind: 'offset',
				offset: 0,
				limit: 3,
				returned: 2
			}),
			arguments: Object.freeze({ owner: 'one', offset: 0, limit: 3 })
		}),
		key: replicaIndexKey({
			field: 'todos',
			arguments: { owner: 'one', offset: 0, limit: 3 }
		})
	});
	const nonFullRegistry = createReplicaIndexMaintenanceRegistry();
	nonFullRegistry.registerOperation(
		todoArtifact({
			id: 'NonFullOffsetOrderTodos',
			pagination: OFFSET_PAGINATION,
			coverage: Object.freeze({
				kind: 'offset',
				offsetArgument: 'offset',
				limitArgument: 'limit'
			}),
			arguments: Object.freeze({
				owner: variable('owner'),
				offset: literal(0),
				limit: literal(3)
			})
		}),
		{ owner: 'one' }
	);
	decision = nonFullRegistry.evaluate(
		snapshot([a, b], [nonFull]),
		[layer('local-reorder', [upsert(Todo, 'a', { rank: 3 })])]
	)[0];
	assert.deepEqual(decision.records, [b.key, a.key]);

	decision = nonFullRegistry.evaluate(
		snapshot([a, b], [nonFull]),
		[layer('local-delete', [Object.freeze({
			kind: 'delete',
			model: Todo.id,
			key: a.key
		})])]
	)[0];
	assert.deepEqual(decision.records, [b.key]);
});

test('cursor windows remain stale at integration boundaries without compiler proof IR', () => {
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(
		todoArtifact({
			id: 'CursorTodos',
			pagination: Object.freeze({
				kind: 'cursor',
				// Neither a forged flag nor local dispositions constitute a
				// versioned compiler proof understood by this runtime.
				certified: true,
				insert: 'local',
				delete: 'local',
				reorder: 'local',
				stableUpdate: 'local'
			}),
			coverage: Object.freeze({
				kind: 'cursor',
				afterArgument: 'after',
				firstArgument: 'first'
			}),
			arguments: Object.freeze({
				owner: variable('owner'),
				after: literal('cursor-a'),
				first: literal(10)
			})
		}),
		{ owner: 'one' }
	);
	const window = index('todos', [], {
		arguments: { owner: 'one', after: 'cursor-a', first: 10 },
		coverage: {
			kind: 'cursor',
			after: 'cursor-a',
			first: 10,
			start: 'cursor-b',
			end: 'cursor-z',
			hasNext: true
		}
	});
	const decision = registry.evaluate(
		snapshot([], [window]),
		[
			layer('cursor-boundary-insert', [
				upsert(Todo, 'cursor-c', {
					id: 'cursor-c',
					active: true,
					rank: 3,
					tenantId: 'tenant-1'
				})
			])
		]
	)[0];
	assert.equal(decision.kind, 'stale');
	assert.equal(decision.reason.code, 'cursor_not_certified');
});

function relationshipArtifact(
	relationship,
	{
		id = 'BoardCards',
		filter = unrestrictedFilter(),
		order = ORDER
	} = {}
) {
	const selection = Object.freeze({
		typename: Board.id,
		storage: Object.freeze({
			kind: 'normalized',
			model: Board.id,
			identityFields: Board.identityFields
		}),
		members: Object.freeze([
			scalar('id', 'id'),
			Object.freeze({
				kind: 'branch',
				semantic: 'relationship',
				responseKey: 'cards',
				field: 'cards',
				cardinality: 'many',
				nullable: false,
				dependencies: relationship.dependencies,
				coverage: COMPLETE,
				filter,
				order,
				pagination: COMPLETE_PAGINATION,
				relationship,
				selection: Object.freeze({
					typename: Card.id,
					storage: Object.freeze({
						kind: 'normalized',
						model: Card.id,
						identityFields: Card.identityFields
					}),
					members: TODO_SELECTION.members
				})
			})
		])
	});
	return Object.freeze({
		id,
		document: `query ${id} { board { cards { id } } }`,
		protocol: Object.freeze({
			version: 1,
			schemaHash: `sha256:${'1'.repeat(64)}`,
			surface: Object.freeze({ kind: 'role', name: 'user' }),
			operation: id,
			trustedPresets: Object.freeze([])
		}),
		variableCodec: NO_VARIABLES,
		roots: Object.freeze([
			Object.freeze({
				responseKey: 'board',
				field: 'board_by_pk',
				cardinality: 'one',
				nullable: false,
				dependencies: Object.freeze(['boards']),
				selection
			})
		])
	});
}

const M2M = Object.freeze({
	field: 'cards',
	targetModel: 'Card',
	kind: 'many_to_many',
	keyMapping: Object.freeze({
		kind: 'through',
		local: Object.freeze(['id']),
		remote: Object.freeze(['id']),
		table: 'board_cards',
		sourceForeignKey: Object.freeze(['board_id']),
		targetForeignKey: Object.freeze(['card_id'])
	}),
	maintenance: 'local',
	dependencies: Object.freeze(['board_cards', 'boards', 'cards'])
});

test('direct candidate-key membership preserves row identity and SQL null semantics', () => {
	const direct = Object.freeze({
		field: 'cards',
		targetModel: 'Card',
		kind: 'has_many',
		keyMapping: Object.freeze({
			kind: 'direct',
			local: Object.freeze(['namespace', 'revision']),
			remote: Object.freeze(['scope', 'version'])
		}),
		maintenance: 'local',
		dependencies: Object.freeze(['boards', 'cards'])
	});
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(relationshipArtifact(direct), {});
	const parent = (namespace, revision) =>
		record(Board, 'board-1', { id: 'board-1', namespace, revision });
	const target = (keys) =>
		upsert(
			Card,
			'opaque-object-id',
			{
				id: 'opaque-object-id',
				active: true,
				rank: 1,
				tenantId: 'tenant-1',
				...keys
			},
			['cards']
		);
	const cards = (board) =>
		index('cards', [], { parent: board.key, dependencies: direct.dependencies });
	const membership = (board, keys) =>
		registry.evaluate(snapshot([board], [cards(board)]), [
			layer('target', [target(keys)])
		]);
	const indexKey = cards(parent('team-a', 'v1')).key;
	const related = [
		{
			kind: 'write',
			indexKey,
			records: [replicaRecordKey(Card, 'opaque-object-id')],
			complete: true
		}
	];
	const unrelated = [{ kind: 'unchanged', indexKey }];

	assert.deepEqual(
		membership(parent('team-a', 'v1'), { scope: 'team-a', version: 'v1' }),
		related
	);
	assert.deepEqual(
		membership(parent('team-a', 'v1'), { scope: 'team-b', version: 'v1' }),
		unrelated
	);
	assert.deepEqual(
		membership(parent('team-a', 'v2'), { scope: 'team-a', version: 'v1' }),
		unrelated
	);
	assert.deepEqual(
		membership(parent('team-a', 'v2'), { scope: 'team-a', version: 'v2' }),
		related
	);
	// Direct SQL joins use equality: null never joins null.
	assert.deepEqual(
		membership(parent('team-a', null), { scope: 'team-a', version: null }),
		unrelated
	);
	const missing = membership(parent('team-a', 'v1'), { scope: 'team-a' });
	assert.equal(missing[0].kind, 'stale');
	assert.equal(missing[0].reason.code, 'missing_field');
});

test('many-to-many link/unlink recomputes semantically and requires join dependencies', () => {
	const board = record(Board, 'board-1', { id: 'board-1' });
	const first = record(Card, 'card-1', {
		id: 'card-1',
		active: true,
		rank: 1,
		tenantId: 'tenant-1'
	});
	const second = record(Card, 'card-2', {
		id: 'card-2',
		active: true,
		rank: 2,
		tenantId: 'tenant-1'
	});
	const cards = index('cards', [first.key], {
		parent: board.key,
		dependencies: M2M.dependencies
	});
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(relationshipArtifact(M2M), {});
	const link = Object.freeze({
		kind: 'link',
		sourceModel: 'Board',
		field: 'cards',
		targetModel: 'Card',
		sourceKey: board.key,
		targetKey: second.key,
		dependencies: M2M.dependencies
	});
	let decision = registry.evaluate(
		snapshot([board, first, second], [cards]),
		[layer('link', [link])]
	)[0];
	assert.deepEqual(decision.records, [first.key, second.key]);

	decision = registry.evaluate(
		snapshot([board, first, second], [cards]),
		[
			layer('unlink', [
				Object.freeze({ ...link, kind: 'unlink', targetKey: first.key })
			])
		]
	)[0];
	assert.deepEqual(decision.records, []);

	decision = registry.evaluate(
		snapshot([board, first, second], [cards]),
		[
			layer('unsafe-link', [
				Object.freeze({
					...link,
					dependencies: Object.freeze(['boards', 'cards'])
				})
			])
		]
	)[0];
	assert.equal(decision.kind, 'stale');
	assert.equal(decision.reason.code, 'relationship_dependency_missing');
});

test('relationship target changes and opaque mappings fail closed without explicit proof', () => {
	const board = record(Board, 'board-1', { id: 'board-1' });
	const cards = index('cards', [], {
		parent: board.key,
		dependencies: M2M.dependencies
	});
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(relationshipArtifact(M2M), {});
	let decision = registry.evaluate(
		snapshot([board], [cards]),
		[
			layer('unproven-target', [
				upsert(
					Card,
					'card-1',
					{
						id: 'card-1',
						active: true,
						rank: 1,
						tenantId: 'tenant-1'
					},
					['cards']
				)
			])
		]
	)[0];
	assert.equal(decision.reason.code, 'relationship_mapping_unknown');

	const opaque = Object.freeze({
		...M2M,
		keyMapping: Object.freeze({
			kind: 'through_opaque',
			local: Object.freeze(['id']),
			remote: Object.freeze(['id']),
			dependency: 'private_membership'
		}),
		maintenance: 'revalidate',
		dependencies: Object.freeze([
			'private_membership',
			'boards',
			'cards'
		])
	});
	const opaqueRegistry = createReplicaIndexMaintenanceRegistry();
	opaqueRegistry.registerOperation(
		relationshipArtifact(opaque, { id: 'OpaqueCards' }),
		{}
	);
	const opaqueCards = index('cards', [], {
		parent: board.key,
		dependencies: opaque.dependencies
	});
	decision = opaqueRegistry.evaluate(
		snapshot([board], [opaqueCards]),
		[
			layer('opaque-link', [
				Object.freeze({
					kind: 'link',
					sourceModel: 'Board',
					field: 'cards',
					targetModel: 'Card',
					sourceKey: board.key,
					targetKey: replicaRecordKey(Card, 'card-1'),
					dependencies: opaque.dependencies
				})
			])
		]
	)[0];
	assert.equal(decision.reason.code, 'relationship_maintenance_revalidate');
});

test('aggregate snapshots invalidate from declared dependencies and registry clear fences scope changes', () => {
	const aggregateArtifact = Object.freeze({
		id: 'TodoAggregate',
		document: 'query TodoAggregate { todos_aggregate { aggregate { count } } }',
		protocol: Object.freeze({
			version: 1,
			schemaHash: `sha256:${'1'.repeat(64)}`,
			surface: Object.freeze({ kind: 'role', name: 'user' }),
			operation: 'TodoAggregate',
			trustedPresets: Object.freeze([])
		}),
		variableCodec: NO_VARIABLES,
		roots: Object.freeze([
			Object.freeze({
				responseKey: 'todos_aggregate',
				field: 'todos_aggregate',
				cardinality: 'one',
				nullable: false,
				dependencies: Object.freeze(['todos']),
				selection: Object.freeze({
					typename: 'todo_aggregate',
					storage: Object.freeze({ kind: 'embedded' }),
					members: Object.freeze([])
				})
			})
		])
	});
	const aggregate = index('todos_aggregate', ['embedded:aggregate'], {
		dependencies: ['todos']
	});
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(aggregateArtifact, {});
	let decisions = registry.evaluate(
		snapshot([], [aggregate]),
		[
			layer('invalidate', [
				Object.freeze({
					kind: 'invalidate',
					dependencies: Object.freeze(['todos'])
				})
			])
		]
	);
	assert.equal(decisions[0].kind, 'stale');
	assert.equal(decisions[0].reason.code, 'aggregate_dependency_changed');

	registry.clear();
	decisions = registry.evaluate(
		snapshot([], [aggregate]),
		[
			layer('old-scope', [
				Object.freeze({
					kind: 'invalidate',
					dependencies: Object.freeze(['todos'])
				})
			])
		]
	);
	assert.deepEqual(decisions, []);
});

test('conditional patches do not synthesize a row when an earlier create is rejected', () => {
	const replica = createDistributedReplica();
	replica.createOptimisticLayer('create', (writer) =>
		writer.writeRecord(Todo, 'dependent', {
			fields: { id: 'dependent', title: 'preview' }
		})
	);
	replica.createOptimisticLayer('patch', (writer) =>
		writer.writeRecord(Todo, 'dependent', {
			fields: { status: 'completed' },
			unset: ['title'],
			ifPresent: true
		})
	);
	replica.createOptimisticLayer('independent', (writer) =>
		writer.writeRecord(Todo, 'independent', {
			fields: { id: 'independent', title: 'safe' }
		})
	);
	assert.deepEqual(replica.inspectRecord(Todo, 'dependent').presentFields, [
		'id',
		'status'
	]);

	assert.equal(replica.rejectOptimisticLayer('create'), true);
	assert.equal(replica.inspectRecord(Todo, 'dependent'), undefined);
	assert.deepEqual(replica.inspectRecord(Todo, 'independent').presentFields, [
		'id',
		'title'
	]);
});
