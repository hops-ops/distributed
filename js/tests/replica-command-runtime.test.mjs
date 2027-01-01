import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import {
	createDistributedReplica,
	createReplicaCommandRuntime,
	createReplicaDevelopmentCapability,
	createReplicaDiagnostics,
	createReplicaGraphqlTransport,
	prepareReplicaCommand,
	replicaRecordKey,
	ReplicaCommandContractError,
	ReplicaCommandRuntimeError
} from '../dist/replica/index.js';
import { createLazyReplicaCommandRuntime } from '../dist/replica/lazy.js';
import {
	COMMAND_CONSISTENCY,
	COMMAND_STATE,
	commandReceipt
} from './fixtures/command-protocol.mjs';
import {
	TodosArtifact,
	TodoModel,
	todoFrame
} from './fixtures/adapter-conformance.mjs';

const HASH_A = `sha256:${'a'.repeat(64)}`;
const HASH_B = `sha256:${'b'.repeat(64)}`;
const HASH_C = `sha256:${'c'.repeat(64)}`;
const HASH_D = `sha256:${'d'.repeat(64)}`;
const PROGRAM = `pp1:sha256:${'1'.repeat(64)}`;
const BINDING = `pb1:sha256:${'2'.repeat(64)}`;
const COMMAND_A = '018f47de-3d2a-7abc-8abc-0123456789ab';
const COMMAND_B = '018f47de-3d2a-7def-8def-0123456789ab';
const COMMAND_C = '018f47de-3d2a-7123-8123-0123456789ab';
const GENERATED_DRAINING_COMMAND = JSON.parse(
	readFileSync(
		new URL(
			'../../tests/fixtures/generated-draining-command-v2.json',
			import.meta.url
		),
		'utf8'
	)
);
const SURFACE = Object.freeze({ kind: 'role', name: 'user' });
const CACHE_SCOPE = token('cache-scope', 1);

// Reuse the generated query/live selection while matching the command
// runtime's authoritative protocol scope. This keeps the regression on the
// public replica and generated-command paths rather than a hand-built cache.
const CommandTodos = Object.freeze({
	...TodosArtifact,
	id: 'query:command-runtime-todos',
	protocol: Object.freeze({
		...TodosArtifact.protocol,
		schemaHash: HASH_B,
		surface: SURFACE,
		operation: 'query:command-runtime-todos'
	}),
	live: Object.freeze({
		...TodosArtifact.live,
		id: 'live:command-runtime-todos'
	})
});
const Audit = Object.freeze({
	id: 'Audits',
	identityFields: Object.freeze(['id'])
});

const scalar = (name, typeName = 'String', codec = 'string') =>
	Object.freeze({
		name,
		typeName,
		codec,
		nullable: false,
		list: false,
		itemNullable: false
	});

const TodoInput = Object.freeze({
	name: 'TodoInput',
	fields: Object.freeze([scalar('id', 'ID'), scalar('title')])
});
const ResultOutput = Object.freeze({
	name: 'CommandResult',
	fields: Object.freeze([scalar('ok', 'Boolean', 'boolean')])
});

const input = (path) =>
	Object.freeze({ kind: 'input', path: Object.freeze(path) });
const unit = Object.freeze({ kind: 'unit' });

function scope(value, model = TodoModel.id) {
	return Object.freeze({
		partition: unit,
		model,
		key: Object.freeze([
			Object.freeze({
				ordinal: 0,
				field: 'id',
				value
			})
		])
	});
}

function projection(operation = 'upsert', model = TodoModel) {
	const event = Object.freeze({ id: 'event-1', name: 'todo.changed', version: 1 });
	const previewScope = scope(input(['id']), model.id);
	const targetScope = scope(
		Object.freeze({
			kind: 'constant',
			value: Object.freeze({ type: 'string', value: 'target' })
		}),
		model.id
	);
	let mutation;
	if (operation === 'upsert') {
		mutation = Object.freeze({
			op: 'upsert',
			scope: previewScope,
			fields: Object.freeze([
				Object.freeze({ field: 'title', value: input(['title']) })
			]),
			replace: Object.freeze(['title'])
		});
	} else if (operation === 'patch') {
		mutation = Object.freeze({
			op: 'patch',
			scope: previewScope,
			set: Object.freeze([
				Object.freeze({ field: 'title', value: input(['title']) })
			]),
			unset: Object.freeze([]),
			if_present: true
		});
	} else if (operation === 'delete') {
		mutation = Object.freeze({ op: 'delete', scope: previewScope });
	} else if (operation === 'link' || operation === 'unlink') {
		mutation = Object.freeze({
			op: operation,
			relationship: 'related',
			source: previewScope,
			target: targetScope
		});
	} else if (operation === 'invalidate_model') {
		mutation = Object.freeze({
			op: 'invalidate_model',
			partition: unit,
			model: model.id
		});
	} else {
		mutation = Object.freeze({
			op: 'invalidate_relationship',
			relationship: 'related',
			source: previewScope
		});
	}
	const capability =
		operation === 'link' || operation === 'unlink'
			? Object.freeze({
					kind: 'relationship',
					relationship: 'related',
					source_model: model.id,
					source_key: Object.freeze(['id']),
					target_model: model.id,
					target_key: Object.freeze(['id']),
					link: operation === 'link',
					unlink: operation === 'unlink'
				})
				: operation === 'invalidate_model'
					? Object.freeze({ kind: 'model', model: model.id })
					: operation === 'invalidate_relationship'
						? Object.freeze({
								kind: 'relationship',
								relationship: 'related',
								source_model: model.id,
								source_key: Object.freeze(['id']),
								target_model: model.id,
								target_key: Object.freeze(['id']),
								link: false,
								unlink: false
							})
						: Object.freeze({
								kind: 'record',
								model: model.id,
								key: Object.freeze(['id']),
								fields: Object.freeze(
									operation === 'delete' ? [] : ['title']
								),
								replace: Object.freeze(
									operation === 'upsert' ? ['title'] : []
								),
								upsert: operation === 'upsert',
								patch: operation === 'patch',
								delete: operation === 'delete'
							});
	return Object.freeze({
		version: 2,
		deltaWireVersion: 1,
		projectionProgramVersion: 2,
		operationSemanticsVersion: 1,
		projections: Object.freeze([
			Object.freeze({
				programId: PROGRAM,
				bindingId: BINDING,
				programIrVersion: 1,
				operationSemanticsVersion: 1
			})
		]),
		eventSet: Object.freeze([event]),
		capabilities: Object.freeze({
			version: 1,
			arms: Object.freeze([
				Object.freeze({
					event,
					projection_ref: 0,
					arm: `todo_${operation}`,
					partition: unit,
					mutations: Object.freeze([capability])
				})
			])
		}),
		preview: Object.freeze({
			version: 1,
			occurrences: Object.freeze([
				Object.freeze({ ordinal: 0, event })
			]),
			operations: Object.freeze([
				Object.freeze({
					occurrence_ordinal: 0,
					projection_refs: Object.freeze([0]),
					mutation
				})
			]),
			recoveries: Object.freeze([])
		}),
		fallback: 'revalidate'
	});
}

function artifact(options = {}) {
	const operation = options.operation ?? 'upsert';
	const model = options.model ?? TodoModel;
	return Object.freeze({
		version: 2,
		name: options.name ?? `todo.${operation}`,
		mutationField: options.mutationField ?? 'changeTodo',
		document:
			'mutation Client_changeTodo($commandId: ID!, $input: TodoInput!) { changeTodo(commandId: $commandId, input: $input) { ok } }',
		operationHash: HASH_A,
		protocol: Object.freeze({
			version: 1,
			schemaHash: HASH_B,
			protocolHash: HASH_C,
			surface: SURFACE,
			operation: HASH_A,
			trustedPresets: Object.freeze([])
		}),
		input: Object.freeze({ kind: 'object', definition: TodoInput }),
		output: Object.freeze({ kind: 'object', definition: ResultOutput }),
		consistency: options.consistency ?? COMMAND_CONSISTENCY.EVENTUAL,
		...(options.modeled === false
			? {}
			: { projection: projection(operation, model) }),
		...(options.directProjection === undefined
			? {}
			: { directProjection: options.directProjection }),
		revalidation: Object.freeze({
			version: 1,
			required: options.revalidate ?? false,
			dependencies: Object.freeze(['todos']),
			models: Object.freeze([model.id]),
			relationships: Object.freeze(
				operation === 'link' ||
					operation === 'unlink' ||
					operation === 'invalidate_relationship'
					? [
							Object.freeze({
								sourceModel: model.id,
								field: 'related',
								targetModel: model.id
							})
						]
					: []
			)
		})
	});
}

function directProjectionArtifact() {
	return Object.freeze({
		...artifact({
			name: 'todo.project',
			consistency: COMMAND_CONSISTENCY.ATOMIC,
			modeled: false,
			directProjection: Object.freeze({
				topology: Object.freeze({
					version: 1,
					name: 'todos',
					digest: HASH_D
				}),
				model: TodoModel.id,
				identityFields: TodoModel.identityFields
			})
		}),
		output: Object.freeze({
			kind: 'object',
			definition: Object.freeze({
				name: TodoModel.id,
				fields: Object.freeze([scalar('id', 'ID'), scalar('title')])
			})
		})
	});
}

function modeledArtifactWithAuditArm() {
	const modeled = structuredClone(artifact());
	const event = { id: 'event-2', name: 'audit.recorded', version: 1 };
	modeled.projection.eventSet.push(event);
	modeled.projection.capabilities.arms.push({
		event,
		projection_ref: 0,
		arm: 'audit_upsert',
		partition: { kind: 'unit' },
		mutations: [
			{
				kind: 'record',
				model: Audit.id,
				key: ['id'],
				fields: ['title'],
				replace: ['title'],
				upsert: true,
				patch: false,
				delete: false
			}
		]
	});
	return modeled;
}

function deltaMutation(request, options = {}) {
	const operation = options.operation ?? 'upsert';
	const model = options.model ?? TodoModel;
	const actualScope = scope({
		type: 'string',
		value: request.variables.input.id
	}, model.id);
	if (operation === 'upsert') {
		return {
			op: 'upsert',
			scope: actualScope,
			fields: [
				{
					field: 'title',
					value: {
						type: 'string',
						value: options.actualTitle ?? request.variables.input.title
					}
				}
			],
			replace: ['title']
		};
	}
	if (operation === 'patch') {
		return {
			op: 'patch',
			scope: actualScope,
			set: [
				{
					field: 'title',
					value: {
						type: 'string',
						value: options.actualTitle ?? request.variables.input.title
					}
				}
			],
			unset: [],
			if_present: true
		};
	}
	if (operation === 'delete') return { op: 'delete', scope: actualScope };
	if (operation === 'link' || operation === 'unlink') {
		return {
			op: operation,
			relationship: 'related',
			source: actualScope,
			target: scope({ type: 'string', value: 'target' }, model.id)
		};
	}
	if (operation === 'invalidate_model') {
		return { op: 'invalidate_model', partition: unit, model: model.id };
	}
	return {
		op: 'invalidate_relationship',
		relationship: 'related',
		source: actualScope
	};
}

function commandMetadata(request, options = {}) {
	const state = options.state ?? COMMAND_STATE.PENDING_PROJECTION;
	const causationId = options.causationId ?? `cause:${request.commandId}`;
	if (state === 'in_progress' && options.projection === false) {
		return commandReceipt({
			commandId: request.commandId,
			causationId,
			state,
			consistency: options.consistency ?? COMMAND_CONSISTENCY.EVENTUAL,
			expects: [],
			observations: [],
			records: []
		});
	}
	const obligations = Array.from(
		{ length: options.obligations ?? 1 },
		(_, index) => ({
			projectionRef: 0,
			model: options.obligationModel ?? options.model?.id ?? TodoModel.id,
			scopeToken: token('projection-obligation', index + 3)
		})
	);
	const projectionMetadata = {
		wireVersion: 1,
		issuedAtUnixMs: Date.now() - 1_000,
		expiresAtUnixMs: Date.now() + 60_000,
		delta: {
			wire_version: 1,
			identity: {
				manifest_version: 2,
				client_protocol_version: 1,
				surface: options.surface ?? SURFACE,
				schema_fingerprint: options.schemaHash ?? HASH_B,
				protocol_fingerprint: options.protocolHash ?? HASH_C,
				authorization_generation: options.authorizationGeneration ?? 'auth-1',
				cache_scope_token: options.cacheScope ?? CACHE_SCOPE,
				command_causation_id: causationId
			},
			projections: [
				{
					program_id: PROGRAM,
					binding_id: options.bindingId ?? BINDING,
					program_ir_version: 1,
					operation_semantics_version: 1
				}
			],
			occurrences: [
				{
					causation_id: causationId,
					ordinal: 0,
					occurrence_id: `occurrence:${request.commandId}`
				}
			],
			operations: options.emptyDelta
				? []
				: [
						{
							occurrence_ordinal: 0,
							projection_refs: [0],
							mutation:
								options.mutation ?? deltaMutation(request, options)
						}
					]
		},
		lifecycleProofs: [
			{
				projectionRef: 0,
				token: token('projection-lifecycle', 2)
			}
		],
		obligations,
		revalidate: options.revalidate ?? false
	};
	return commandReceipt({
		commandId: request.commandId,
		causationId,
		state,
		consistency: options.consistency ?? COMMAND_CONSISTENCY.EVENTUAL,
		expects: obligations.map((obligation) => ({
			projection: PROGRAM,
			model: obligation.model,
			scopeToken: obligation.scopeToken
		})),
		observations: options.observations ?? [],
		records: options.records ?? [],
		projection: projectionMetadata
	});
}

function envelope(request, options = {}) {
	const metadata =
		options.command ??
		commandMetadata(request, options);
	return {
		status: 200,
		...(options.errors === undefined ? {} : { errors: options.errors }),
		data:
			options.data ??
			{ [request.mutationField]: { ok: true } },
		extensions: {
			distributed: {
				protocolVersion: 1,
				schemaHash: HASH_B,
				authorizationGeneration:
					options.envelopeAuthorizationGeneration ?? 'auth-1',
				cacheScope: CACHE_SCOPE,
				operation: request.operationHash,
				trustedPresets: [],
				command: metadata
			}
		}
	};
}

function statusEnvelope(
	request,
	metadata,
	authorizationGeneration = 'auth-1'
) {
	return {
		status: 200,
		data: { commandStatus: { state: metadata.state } },
		extensions: {
			distributed: {
				protocolVersion: 1,
				schemaHash: HASH_B,
				authorizationGeneration,
				cacheScope: CACHE_SCOPE,
				operation: HASH_D,
				trustedPresets: [],
				command: metadata
			}
		}
	};
}

const STATUS = Object.freeze({
	name: 'Distributed_CommandStatus',
	document:
		'query Distributed_CommandStatus($commandId: ID!) { commandStatus(commandId: $commandId) { state } }',
	operationHash: HASH_D,
	protocol: Object.freeze({
		version: 1,
		schemaHash: HASH_B,
		protocolHash: HASH_C,
		surface: SURFACE,
		operation: HASH_D,
		trustedPresets: Object.freeze([])
	})
});

/*
 * The app's view of each todo the tests touch: a complete list of their ids
 * and titles. A row a layer previews is visible here exactly when the app
 * would see it, so it stands for "the record" throughout this file.
 */
const TodoTitles = Object.freeze({
	id: 'query:command-runtime-titles',
	document: 'query CommandRuntimeTitles { todos { id title } }',
	protocol: Object.freeze({
		...TodosArtifact.protocol,
		schemaHash: HASH_B,
		surface: SURFACE,
		operation: 'query:command-runtime-titles'
	}),
	variableCodec: TodosArtifact.variableCodec,
	roots: Object.freeze([
		Object.freeze({
			...TodosArtifact.roots[0],
			selection: Object.freeze({
				...TodosArtifact.roots[0].selection,
				members: Object.freeze(
					TodosArtifact.roots[0].selection.members.filter(
						(member) => member.field !== 'status'
					)
				)
			})
		})
	])
});
const TITLES_INDEX = Object.freeze({
	field: 'todos',
	dependencies: Object.freeze(['todos']),
	coverage: Object.freeze({ kind: 'complete' }),
	complete: true
});
const DEVELOPMENT = createReplicaDevelopmentCapability();

/**
 * Write the replica's base through its public layer seam: a layer confirmed
 * with base writes, exactly as a command's canonical result is written.
 */
function writeBase(replica, update) {
	const id = `base-write-${++writeBase.count}`;
	replica.createOptimisticLayer(id, () => undefined);
	replica.confirmOptimisticLayer(id, update);
}
writeBase.count = 0;

/**
 * A real replica whose authoritative scope matches the command fixtures.
 *
 * - `rows` are the todos the base holds (revision 1).
 * - `absent` are todo ids the app's list names although the base holds no
 *   row for them yet: a row a command creates shows there while previewed.
 *   The list is rewritten at index revision 2, so a test using `absent`
 *   writes no later list frame.
 * - `scoped: false` leaves the replica without an authoritative scope.
 * - `schemaHash` and `surface` bind the replica to another command protocol.
 * - `refresh(plan)` runs before the replica's own revalidation, so a test
 *   can hold or fail the refresh a command starts.
 * - `observe: true` watches the list, so `seen(id)` lists every title the
 *   app was shown for a row, in order of change. (A watched list is refetched by a
 *   revalidation, so only tests without one observe.)
 *
 * Observables: `record(id)` is the row as the app reads it (preview
 * included); `stored(id)` is the base row's fields (diagnostics);
 * `layer(id)` is a command layer's state; `layerEvents(id)` its history.
 */
function commandReplica({
	rows = [{ id: 'todo-1', title: 'base' }],
	absent = [],
	scoped = true,
	schemaHash = HASH_B,
	surface = SURFACE,
	refresh,
	observe = false
} = {}) {
	const diagnostics = createReplicaDiagnostics({
		maxEvents: 10_000,
		development: DEVELOPMENT,
		fieldValues: {
			capability: DEVELOPMENT,
			allow: () => true,
			redact: (value) => value
		}
	});
	const fetches = [];
	const replica = createDistributedReplica({
		diagnostics,
		transport: {
			fetch(request) {
				fetches.push(request);
				return Promise.reject(new Error('unexpected query fetch'));
			}
		}
	});
	const titles = Object.freeze({
		...TodoTitles,
		protocol: Object.freeze({ ...TodoTitles.protocol, schemaHash, surface })
	});
	if (scoped) {
		replica.writeResult(titles, {}, commandFrame(titles, rows), 'network');
		if (absent.length > 0) {
			writeBase(replica, (writer) =>
				writer.writeIndex(
					TITLES_INDEX,
					[...rows.map(({ id }) => id), ...absent].map((id) =>
						replicaRecordKey(TodoModel, [id])
					),
					'2'
				)
			);
		}
	}
	const shown = [];
	if (observe) {
		replica
			.watch(titles, {})
			.subscribe((snapshot) => shown.push(snapshot.data.todos ?? []));
	}
	const revalidations = [];
	const revalidate = replica.revalidate.bind(replica);
	replica.revalidate = (plan) => {
		revalidations.push(plan);
		return Promise.resolve(refresh?.(plan)).then(() => revalidate(plan));
	};
	const snapshot = () => diagnostics.snapshot();
	return {
		replica,
		diagnostics,
		fetches,
		revalidations,
		record: (id) =>
			replica.read(titles, {}).data.todos?.find((todo) => todo.id === id),
		stored: (id) =>
			snapshot().records.find(
				(record) => record.key === replicaRecordKey(TodoModel, [id])
			)?.values,
		seen: (id) =>
			shown
				.map((todos) => todos.find((todo) => todo.id === id)?.title)
				.filter((title, index, titles) => index === 0 || title !== titles[index - 1]),
		layer: (id) => snapshot().layers.find((layer) => layer.id === id)?.state,
		layerEvents: (id) =>
			snapshot()
				.events.filter((event) => event.kind === 'layer' && event.layer === id)
				.map((event) => event.action)
	};
}

function deferred() {
	let resolve;
	let reject;
	const promise = new Promise((yes, no) => {
		resolve = yes;
		reject = no;
	});
	return { promise, resolve, reject };
}

function token(purpose, byte) {
	return `v1.${purpose}.${Buffer.alloc(32, byte).toString('base64url')}`;
}

function tick() {
	return new Promise((resolve) => setTimeout(resolve, 0));
}

function commandFrame(artifactValue, rows, options = {}) {
	const frame = todoFrame(artifactValue, rows, {
		cacheScope: CACHE_SCOPE,
		authorizationGeneration: 'auth-1',
		position: options.position ?? '1',
		source: options.source ?? 'query',
		mode: options.mode ?? 'resumable',
		reset: options.reset ?? false,
		errors: options.errors
	});
	const snapshot = frame.extensions.distributed.snapshot;
	snapshot.observations = options.observations ?? [];
	if (options.recordRevision !== undefined || options.incarnation !== undefined) {
		snapshot.records = snapshot.records.map((record) => ({
			...record,
			...(options.recordRevision === undefined
				? {}
				: { revision: options.recordRevision }),
			...(options.incarnation === undefined
				? {}
				: { incarnation: options.incarnation })
		}));
	}
	return frame;
}

function obligationObservation(receipt, overrides = {}) {
	const expectation = receipt.metadata.expects[0];
	assert.ok(expectation);
	return {
		causationId: receipt.metadata.causationId,
		projection: expectation.projection,
		model: expectation.model,
		scopeToken: expectation.scopeToken,
		...overrides
	};
}

test('generated command runtime retains an accepted projection until a matching live observation', async () => {
	let liveObserver;
	const replica = createDistributedReplica({
		transport: {
			fetch() {
				return Promise.reject(new Error('unexpected query fetch'));
			},
			subscribe(_request, observer) {
				liveObserver = observer;
				return () => undefined;
			}
		}
	});
	replica.writeResult(
		CommandTodos,
		{},
		commandFrame(CommandTodos, [
			{ id: 'todo-1', title: 'base', status: 'open' }
		]),
		'network'
	);
	const watch = replica.watch(CommandTodos, {}, { live: true });
	assert.ok(liveObserver);
	const runtime = createReplicaCommandRuntime(
		replica,
		{
			dispatch(request) {
				return Promise.resolve(
					envelope(request, {
						model: TodoModel,
						actualTitle: 'server projection'
					})
				);
			}
		},
		{ change: artifact({ model: TodoModel }) }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'optimistic' },
		{ commandId: COMMAND_A }
	);
	assert.equal(receipt.metadata.expects[0].model, TodoModel.id);
	assert.equal(watch.get().data.todos[0].title, 'server projection');
	const assertOverlayRetained = () => {
		assert.equal(watch.get().data.todos[0].title, 'server projection');
		assert.throws(() => replica.createOptimisticLayer(COMMAND_A, () => undefined));
	};

	// A complete base frame without causal evidence must not retire the layer;
	// the accepted projection remains the visible overlay.
	liveObserver.next(
		commandFrame(
			CommandTodos,
			[{ id: 'todo-1', title: 'base update', status: 'open' }],
			{ source: 'live', position: '2' }
		)
	);
	assertOverlayRetained();

	// Wrong-scope evidence is ignored even though the frame is otherwise fresh.
	liveObserver.next(
		commandFrame(
			CommandTodos,
			[{ id: 'todo-1', title: 'wrong observation', status: 'open' }],
			{
				source: 'live',
				position: '3',
				observations: [
					obligationObservation(receipt, {
						scopeToken: token('projection-obligation', 99)
					})
				]
			}
		)
	);
	assertOverlayRetained();

	// Causation identity is part of the proof; a different command cannot
	// retire this command's accepted projection.
	liveObserver.next(
		commandFrame(
			CommandTodos,
			[{ id: 'todo-1', title: 'wrong causation', status: 'open' }],
			{
				source: 'live',
				position: '4',
				observations: [
					obligationObservation(receipt, {
						causationId: 'cause:other-command'
					})
				]
			}
		)
	);
	assertOverlayRetained();

	// Projection identity is equally strict; evidence from another projector
	// is not an observation of this obligation.
	liveObserver.next(
		commandFrame(
			CommandTodos,
			[{ id: 'todo-1', title: 'wrong projection', status: 'open' }],
			{
				source: 'live',
				position: '5',
				observations: [
					obligationObservation(receipt, {
						projection: 'other-projector'
					})
				]
			}
		)
	);
	assertOverlayRetained();

	// A frame with a lower record revision but no causal observation remains
	// unable to retire the layer. This intentionally tests only missing proof;
	// it does not establish whether a matching observation is subject to record
	// revision gating.
	liveObserver.next(
		commandFrame(
			CommandTodos,
			[{ id: 'todo-1', title: 'insufficient revision', status: 'open' }],
			{
				source: 'live',
				position: '4',
				recordRevision: '1'
			}
		)
	);
	assertOverlayRetained();

	// Likewise, an incarnation marker without a causal observation is not proof.
	// This does not assert a revision or incarnation fence on a matching proof.
	liveObserver.next(
		commandFrame(
			CommandTodos,
			[{ id: 'todo-1', title: 'stale incarnation', status: 'open' }],
			{
				source: 'live',
				position: '5',
				recordRevision: '5',
				incarnation: '0'
			}
		)
	);
	assertOverlayRetained();

	// Exact causal observation from the active comparable live frame retires the
	// accepted layer. Its proof is the protocol identity tuple; record-clock
	// reconciliation is a separate cache concern.
	liveObserver.next(
		commandFrame(
			CommandTodos,
			[{ id: 'todo-1', title: 'confirmed', status: 'open' }],
			{
				source: 'live',
				position: '6',
				recordRevision: '6',
				observations: [obligationObservation(receipt)]
			}
		)
	);
	assert.equal(watch.get().data.todos[0].title, 'confirmed');
	assert.equal(replica.inspectRecord(TodoModel, 'todo-1').revision, '6');
	assert.equal((await receipt.projected).state, 'atomic');
	runtime.dispose();
	watch.destroy();
});

/*
 * Retention: once every command has succeeded, failed or retired, however
 * its layer left, the replica's cache (as its diagnostics show it) returns to
 * its baseline, no command is pending, and later rounds behave the same.
 * (The watch-destroy half lives in replica-retention.test.mjs; this half
 * needs this file's command fixtures.)
 */
test('per-command state returns to baseline after commands succeed, fail, are cancelled and retire', async () => {
	const BASE = { id: 'todo-1', title: 'base', status: 'open' };
	let liveObserver;
	let position = 1;
	const frame = (source, observations = []) =>
		commandFrame(CommandTodos, [BASE], {
			source,
			position: String(source === 'live' ? ++position : position),
			observations
		});
	const diagnostics = createReplicaDiagnostics({ development: DEVELOPMENT });
	const replica = createDistributedReplica({
		diagnostics,
		transport: {
			fetch: () => Promise.resolve(frame('query')),
			subscribe(_request, observer) {
				liveObserver = observer;
				return () => undefined;
			}
		}
	});
	replica.writeResult(CommandTodos, {}, frame('query'), 'network');
	const watch = replica.watch(CommandTodos, {}, { live: true });
	liveObserver.next(frame('live'));
	const settle = async () => {
		for (let turn = 0; turn < 5; turn += 1) {
			await new Promise((resolve) => setImmediate(resolve));
		}
	};
	const observe = (metadata) =>
		metadata.expects.map((expectation) => ({
			...expectation,
			causationId: metadata.causationId
		}));

	// Per command id: how dispatch and status answer, and the dispatched request.
	const dispatches = new Map();
	const statuses = new Map();
	const requests = new Map();
	const background = [];
	const runtime = createReplicaCommandRuntime(
		replica,
		{
			dispatch(request) {
				requests.set(request.commandId, request);
				return dispatches.get(request.commandId)(request);
			},
			status(request) {
				const command = requests.get(request.commandId);
				return Promise.resolve(
					statusEnvelope(request, statuses.get(request.commandId)(command))
				);
			}
		},
		{
			change: artifact({ model: TodoModel }),
			refresh: artifact({
				name: 'todo.refresh',
				model: TodoModel,
				modeled: false,
				revalidate: true
			})
		},
		{ status: STATUS, onBackgroundError: (error) => background.push(error) }
	);
	/*
	 * What the cache holds, without the clocks a live frame advances: every
	 * round must leave exactly this behind, and no layer or receipt.
	 */
	const cacheState = () => {
		const snapshot = diagnostics.snapshot();
		return {
			records: snapshot.records.map(({ key, tombstone, presentFields }) => ({
				key,
				tombstone,
				presentFields
			})),
			indexes: snapshot.indexes.map(({ key, records, complete, deleted }) => ({
				key,
				records,
				complete,
				deleted
			})),
			layers: snapshot.layers,
			receipts: snapshot.receipts
		};
	};
	const baseline = cacheState();
	assert.deepEqual(baseline.layers, []);
	const layerState = (commandId) =>
		diagnostics.snapshot().layers.find((layer) => layer.id === commandId)?.state;
	const nextId = (() => {
		let counter = 0;
		return () =>
			`018f47de-3d2a-7${(++counter).toString(16).padStart(3, '0')}-8abc-0123456789ab`;
	})();
	const change = (commandId, options = {}) =>
		runtime.commands.change(
			{ id: 'todo-1', title: 'optimistic' },
			{ commandId, ...options }
		);

	const ROUNDS = 3;
	for (let round = 0; round < ROUNDS; round += 1) {
		// 1. Accepted, then retired by a live frame proving its receipt.
		const proven = nextId();
		dispatches.set(proven, (request) =>
			Promise.resolve(envelope(request, { model: TodoModel }))
		);
		const receipt = await change(proven);
		assert.equal(layerState(proven), 'accepted');
		liveObserver.next(frame('live', observe(receipt.metadata)));
		assert.equal((await receipt.projected).state, 'atomic');

		// 2. Outcome pending, recovered by status, then retired by a live frame
		// the runtime never sees as its own: no pending projection tracks it.
		const recovered = nextId();
		dispatches.set(recovered, (request) =>
			Promise.resolve(
				envelope(request, {
					command: commandMetadata(request, {
						state: 'in_progress',
						projection: false
					})
				})
			)
		);
		let metadata;
		statuses.set(recovered, (request) =>
			(metadata = commandMetadata(request, { model: TodoModel }))
		);
		let recovery;
		await assert.rejects(change(recovered), (error) => {
			recovery = error.recovery;
			return error.code === 'REPLICA_COMMAND_OUTCOME_PENDING';
		});
		assert.equal((await recovery.status()).state, 'succeeded_pending_projection');
		assert.deepEqual(runtime.pendingCommandIds(), [recovered]);
		liveObserver.next(frame('live', observe(metadata)));
		assert.deepEqual(
			runtime.pendingCommandIds(),
			[],
			'a layer the replica retired is no longer pending'
		);

		// 3. Ambiguous transport, then a terminal rejection by status.
		const ambiguous = nextId();
		dispatches.set(ambiguous, () => Promise.reject(new Error('connection reset')));
		statuses.set(ambiguous, (request) =>
			commandMetadata(request, { model: TodoModel, state: 'rejected' })
		);
		await assert.rejects(change(ambiguous), (error) => {
			recovery = error.recovery;
			return error.code === 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS';
		});
		assert.equal((await recovery.status()).state, 'rejected');

		// 4. A receipt with GraphQL errors fails closed and revalidates.
		const invalid = nextId();
		dispatches.set(invalid, (request) =>
			Promise.resolve(
				envelope(request, {
					model: TodoModel,
					errors: [{ message: 'unexpected resolver error' }]
				})
			)
		);
		await assert.rejects(change(invalid), {
			code: 'REPLICA_COMMAND_PROTOCOL_INVALID'
		});

		// 5. A second command on the same record queues behind the first and
		// is cancelled before it dispatches.
		const first = nextId();
		const queued = nextId();
		let release;
		dispatches.set(first, (request) =>
			new Promise((resolve) => {
				release = () => resolve(envelope(request, { model: TodoModel }));
			})
		);
		dispatches.set(queued, () => assert.fail('a cancelled command dispatched'));
		const firstCall = change(first);
		const caller = new AbortController();
		const queuedCall = change(queued, { signal: caller.signal });
		await settle();
		assert.equal(requests.has(queued), false, 'queued behind the first');
		assert.equal(layerState(queued), 'optimistic');
		caller.abort(new Error('superseded'));
		release();
		await assert.rejects(queuedCall, { code: 'REPLICA_COMMAND_ABORTED' });
		const firstReceipt = await firstCall;
		liveObserver.next(frame('live', observe(firstReceipt.metadata)));
		await firstReceipt.projected;

		// 6. Required revalidation without a modeled projection: retired by the
		// refetch the runtime starts.
		const refreshed = nextId();
		dispatches.set(refreshed, (request) =>
			Promise.resolve(
				envelope(request, {
					command: commandReceipt({
						commandId: request.commandId,
						causationId: `cause:${request.commandId}`,
						state: COMMAND_STATE.SUCCEEDED,
						consistency: COMMAND_CONSISTENCY.EVENTUAL
					})
				})
			)
		);
		await runtime.commands.refresh(
			{ id: 'todo-1', title: 'refresh' },
			{ commandId: refreshed }
		);
		await settle();

		await settle();
		assert.deepEqual(cacheState(), baseline, `cache, round ${round}`);
		assert.deepEqual(runtime.pendingCommandIds(), []);
	}
	assert.deepEqual(background, []);
	assert.equal(watch.get().data.todos[0].title, 'base');
	runtime.dispose();
	watch.destroy();
});

// A created row (`todo-2`) the base does not hold yet, proven by its receipt
// or by a later status read. `race` lets a refetch store the server row
// before the receipt arrives; `live` keeps an open stream covering the list.
async function provenCreate({ via, race = false, live = false }) {
	const BASE = { id: 'todo-1', title: 'base', status: 'open' };
	const SERVER = { id: 'todo-2', title: 'server', status: 'open' };
	// Each query answers with the rows it is given when the test releases it.
	const fetches = [];
	let liveObserver;
	const replica = createDistributedReplica({
		transport: {
			fetch() {
				let resolve;
				const response = new Promise((settle) => (resolve = settle));
				fetches.push((rows, position) =>
					resolve(commandFrame(CommandTodos, rows, { position }))
				);
				return response;
			},
			...(live
				? {
						subscribe(_request, observer) {
							liveObserver = observer;
							return () => undefined;
						}
					}
				: {})
		}
	});
	replica.writeResult(
		CommandTodos,
		{},
		commandFrame(CommandTodos, [BASE]),
		'network'
	);
	const watch = replica.watch(CommandTodos, {}, live ? { live: true } : {});
	if (live) assert.ok(liveObserver, 'live stream must be open');
	const observed = (metadata) =>
		Object.freeze({
			...metadata,
			observations: Object.freeze(
				metadata.expects.map((expectation) =>
					Object.freeze({
						...expectation,
						causationId: metadata.causationId
					})
				)
			)
		});
	let respond;
	let metadata;
	const runtime = createReplicaCommandRuntime(
		replica,
		{
			dispatch(request) {
				return new Promise((resolve) => {
					respond = () => {
						metadata = commandMetadata(request, {
							model: TodoModel,
							actualTitle: 'server'
						});
						resolve(
							envelope(request, {
								command: via === 'receipt' ? observed(metadata) : metadata
							})
						);
					};
				});
			},
			status(request) {
				return Promise.resolve(statusEnvelope(request, observed(metadata)));
			}
		},
		{ change: artifact({ model: TodoModel }) },
		{ status: STATUS }
	);
	const call = runtime.commands.change(
		{ id: 'todo-2', title: 'server' },
		{ commandId: COMMAND_A }
	);
	await new Promise((resolve) => setImmediate(resolve));
	assert.ok(respond, 'dispatch must be in flight');
	// Queries started before the proof answer now; under `race` the server
	// row reaches the base this way, before the receipt does.
	for (const release of fetches.splice(0)) {
		release(race ? [BASE, SERVER] : [BASE], '2');
	}
	await new Promise((resolve) => setImmediate(resolve));
	respond();
	const receipt = await call;
	assert.equal(receipt.state, 'succeeded_pending_projection');
	// Let the receipt, or the status monitor's first read, prove it.
	await new Promise((resolve) => setTimeout(resolve, 100));
	const layerRetained = () => {
		try {
			replica.createOptimisticLayer(COMMAND_A, () => undefined);
		} catch {
			return true;
		}
		replica.rejectOptimisticLayer(COMMAND_A);
		return false;
	};
	/** Queries started after the proof. */
	const refetches = fetches;
	const serve = () => refetches[0]([BASE, SERVER], '3');
	return { watch, runtime, receipt, refetches, serve, layerRetained };
}

for (const via of ['receipt', 'status']) {
	test(`a created row proven by its ${via} retires through a fetch without live delivery`, async () => {
		// No live stream will ever deliver the row, so only a query started
		// after the proof can bring it into the base and retire the layer.
		const { watch, runtime, receipt, refetches, serve, layerRetained } =
			await provenCreate({ via });
		try {
			assert.equal(refetches.length, 1);
			// Until that fetch lands, the layer (and its preview) stays.
			assert.equal(layerRetained(), true);
			serve();
			assert.equal((await receipt.projected).state, 'atomic');
			assert.equal(layerRetained(), false);
			assert.equal(watch.get().data.todos[1].title, 'server');
			assert.equal(watch.get().pending.size, 0);
			assert.equal(refetches.length, 1);
		} finally {
			runtime.dispose();
			watch.destroy();
		}
	});

	test(`a created row proven by its ${via} waits for an open live stream instead of fetching`, async () => {
		const { watch, runtime, refetches, layerRetained } = await provenCreate({
			via,
			live: true
		});
		try {
			// The stream will deliver the authoritative frame: no command-
			// triggered query races sibling commands.
			assert.equal(refetches.length, 0);
			assert.equal(layerRetained(), true);
		} finally {
			runtime.dispose();
			watch.destroy();
		}
	});
}

test('a created row a refetch already stored before its receipt is neither pending nor refetched', async () => {
	const { watch, runtime, refetches } = await provenCreate({
		via: 'receipt',
		race: true
	});
	try {
		// The base holds the server row, so the row is usable at once and the
		// exact delta needs no further fetch.
		assert.equal(refetches.length, 0);
		assert.equal(watch.get().pending.size, 0);
		assert.equal(watch.get().data.todos[1].title, 'server');
	} finally {
		runtime.dispose();
		watch.destroy();
	}
});

/*
 * Command receipts carry record revisions. An atomic receipt names the row
 * its own transaction wrote; an eventual receipt names only the write-side
 * causation, and the read side's observation names the row revision the
 * projector wrote. A layer retires once the base holds that row at or past
 * that revision, and never hides a later one.
 */
function revisionReplica(initial = {}) {
	const fetches = [];
	const diagnostics = createReplicaDiagnostics({ development: DEVELOPMENT });
	const replica = createDistributedReplica({
		diagnostics,
		transport: {
			fetch(request) {
				fetches.push(request);
				return Promise.reject(new Error('no refetch expected'));
			}
		}
	});
	replica.writeResult(
		CommandTodos,
		{},
		commandFrame(CommandTodos, [
			{ id: 'todo-1', title: 'base', status: 'open', ...initial }
		]),
		'network'
	);
	const watch = replica.watch(CommandTodos, {});
	return {
		replica,
		watch,
		fetches,
		row: () => watch.get().data.todos[0],
		held: () =>
			diagnostics.snapshot().layers.some((layer) => layer.id === COMMAND_A),
		serverRow(fields, position) {
			replica.writeResult(
				CommandTodos,
				{},
				commandFrame(
					CommandTodos,
					[{ id: 'todo-1', title: 'base', status: 'open', ...fields }],
					{ position }
				),
				'network'
			);
		}
	};
}

/** The status a read side reports once its projector wrote `revision`. */
function observedAt(metadata, revision) {
	return Object.freeze({
		...metadata,
		state: COMMAND_STATE.ATOMIC,
		observations: Object.freeze(
			metadata.expects.map((expectation) =>
				Object.freeze({
					...expectation,
					causationId: metadata.causationId,
					record: Object.freeze({
						scopeToken: 'record:todo-1',
						incarnation: '1',
						revision
					})
				})
			)
		)
	});
}

function eventualStatusRuntime(harness, observedRevision) {
	let metadata;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				metadata = commandMetadata(request, {
					model: TodoModel,
					actualTitle: request.variables.input.title
				});
				return Promise.resolve(envelope(request, { command: metadata }));
			},
			status(request) {
				return Promise.resolve(
					statusEnvelope(request, observedAt(metadata, observedRevision))
				);
			}
		},
		{ change: artifact({ model: TodoModel }) },
		{ status: STATUS }
	);
	return runtime;
}

for (const edit of ['done', 'reopen']) {
	test(`an atomic ${edit} edit without live delivery retires on its receipt, without a refetch`, async () => {
		const [from, to] = edit === 'done' ? ['open', 'completed'] : ['completed', 'open'];
		const harness = revisionReplica({ status: from });
		const runtime = createReplicaCommandRuntime(
			harness.replica,
			{
				dispatch(request) {
					// The same transaction wrote the row at revision 2.
					return Promise.resolve(
						envelope(request, {
							command: {
								commandId: request.commandId,
								causationId: `cause:${request.commandId}`,
								state: 'atomic',
								consistency: COMMAND_CONSISTENCY.ATOMIC,
								expects: [],
								observations: [],
								records: [
									{
										model: TodoModel.id,
										scopeToken: 'record:todo-1',
										incarnation: '1',
										revision: '2',
										tombstone: false
									}
								]
							},
							data: {
								[request.mutationField]: {
									id: 'todo-1',
									title: 'base',
									status: to
								}
							}
						})
					);
				}
			},
			{
				[edit]: Object.freeze({
					...artifact({
						name: `todo.${edit}`,
						model: TodoModel,
						consistency: COMMAND_CONSISTENCY.ATOMIC,
						modeled: false,
						directProjection: Object.freeze({
							topology: Object.freeze({ version: 1, name: 'todos', digest: HASH_D }),
							model: TodoModel.id,
							identityFields: TodoModel.identityFields
						})
					}),
					output: Object.freeze({
						kind: 'object',
						definition: Object.freeze({
							name: TodoModel.id,
							fields: Object.freeze([
								scalar('id', 'ID'),
								scalar('title'),
								scalar('status')
							])
						})
					})
				})
			}
		);
		try {
			const receipt = await runtime.commands[edit](
				{ id: 'todo-1', title: 'base' },
				{ commandId: COMMAND_A }
			);
			assert.equal(receipt.state, 'atomic');
			assert.equal((await receipt.projected).state, 'atomic');
			assert.equal(harness.held(), false);
			assert.equal(harness.row().status, to);
			assert.equal(harness.watch.get().pending.size, 0);
			assert.deepEqual(harness.fetches, []);
		} finally {
			runtime.dispose();
			harness.watch.destroy();
		}
	});
}

test('an eventual edit waits for a frame that shows its projected revision', async () => {
	const harness = revisionReplica();
	const runtime = eventualStatusRuntime(harness, '2');
	try {
		const receipt = await runtime.commands.change(
			{ id: 'todo-1', title: 'edited' },
			{ commandId: COMMAND_A }
		);
		assert.equal(receipt.state, 'succeeded_pending_projection');
		// The read side wrote the row at revision 2; the base holds revision 1.
		assert.equal((await receipt.status()).state, 'atomic');
		assert.equal((await receipt.projected).state, 'atomic');
		assert.equal(harness.held(), true);
		assert.equal(harness.row().title, 'edited');

		// A frame still at revision 1 proves nothing.
		harness.serverRow({}, '1');
		assert.equal(harness.held(), true);
		assert.equal(harness.row().title, 'edited');

		// A frame at revision 2 holds the write: the layer retires.
		harness.serverRow({ title: 'edited' }, '2');
		assert.equal(harness.held(), false);
		assert.equal(harness.row().title, 'edited');
		assert.deepEqual(harness.fetches, []);
	} finally {
		runtime.dispose();
		harness.watch.destroy();
	}
});

for (const order of ['frame-after-status', 'frame-before-status']) {
	test(`a later concurrent server change is never masked (${order})`, async () => {
		const harness = revisionReplica();
		const runtime = eventualStatusRuntime(harness, '2');
		try {
			const receipt = await runtime.commands.change(
				{ id: 'todo-1', title: 'edited' },
				{ commandId: COMMAND_A }
			);
			// Someone else renamed the row after the projector applied this
			// command: the frame is at revision 3.
			if (order === 'frame-after-status') {
				assert.equal((await receipt.status()).state, 'atomic');
				assert.equal(harness.held(), true);
				harness.serverRow({ title: 'renamed elsewhere' }, '3');
			} else {
				harness.serverRow({ title: 'renamed elsewhere' }, '3');
				// Until the status names the projected revision, nothing
				// relates revision 3 to this command.
				assert.equal(harness.held(), true);
				assert.equal((await receipt.status()).state, 'atomic');
			}
			assert.equal(harness.held(), false);
			assert.equal(harness.row().title, 'renamed elsewhere');
			assert.equal((await receipt.projected).state, 'atomic');
			assert.deepEqual(harness.fetches, []);
		} finally {
			runtime.dispose();
			harness.watch.destroy();
		}
	});
}

test('artifact v1 is rejected at the public boundary', () => {
	assert.throws(
		() =>
			prepareReplicaCommand(
				{
					...artifact(),
					version: 1
				},
				{ id: 'todo-1', title: 'preview' },
				{ commandId: COMMAND_A }
			),
		(error) =>
			error instanceof ReplicaCommandContractError &&
			error.path === 'artifact.version'
	);
});

test('coherent reload gate rejects before optimism or transport dispatch', async () => {
	const harness = commandReplica();
	let dispatches = 0;
	let blocked = true;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch() {
				dispatches += 1;
				throw new Error('must not dispatch while reloading');
			}
		},
		{ change: artifact() },
		{
			lifecycle: {
				assertDispatchOpen() {
					if (blocked) throw new Error('reload pending');
				}
			}
		}
	);
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'blocked' },
			{ commandId: COMMAND_A }
		),
		(error) =>
			error instanceof ReplicaCommandRuntimeError &&
			error.code === 'REPLICA_COMMAND_RELOADING'
	);
	assert.equal(dispatches, 0);
	assert.equal(harness.layer(COMMAND_A), undefined);
	blocked = false;
	runtime.dispose();
});

test('HTTP reload gate rolls back optimism and reports a reload, not an invalid receipt', async () => {
	for (const status of [503, 200]) {
		const harness = commandReplica();
		const runtime = createReplicaCommandRuntime(harness.replica, {
			dispatch() {
				assert.ok(harness.layer(COMMAND_A), 'optimism exists before the response');
				return { status, errors: [{message: 'application generation is reloading',
					extensions: {code: 'APPLICATION_RELOADING'}}] };
			}
		}, {change: artifact()});
		await assert.rejects(runtime.commands.change({id: 'todo-1', title: 'blocked'}, {commandId: COMMAND_A}),
			{code: status === 503 ? 'REPLICA_COMMAND_RELOADING' : 'REPLICA_COMMAND_PROTOCOL_INVALID'});
		assert.equal(harness.layer(COMMAND_A), undefined);
		runtime.dispose();
	}
});

test('a command names the session it is for, and another one refuses it', async () => {
	const elsewhere = {
		status: 200,
		data: null,
		errors: [{ message: 'the session has changed', extensions: { code: 'SESSION_CHANGED' } }]
	};
	for (const lost of [0, 1]) {
		const harness = commandReplica();
		const sent = [];
		const runtime = createReplicaCommandRuntime(harness.replica, {
			dispatch(request) {
				sent.push(request.extensions.distributed.cacheScope);
				if (sent.length <= lost) throw new Error('lost');
				const { extensions } = envelope(request, { cacheScope: token('cache-scope', 9) });
				return { ...elsewhere, extensions };
			},
			status: async () => assert.fail('unexpected status')
		}, { change: artifact() }, { status: STATUS });
		await assert.rejects(
			runtime.commands.change({ id: 'todo-1', title: 'hers' }, { commandId: COMMAND_A, transportRetries: lost }),
			// It did not run, unless the send that was lost has.
			{ code: lost === 0 ? 'REPLICA_COMMAND_SCOPE_INVALIDATED' : 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS' }
		);
		assert.deepEqual(sent, Array(lost + 1).fill(harness.replica.scope.cacheScope));
		assert.deepEqual(runtime.pendingCommandIds(), lost === 0 ? [] : [COMMAND_A]);
		runtime.dispose();
	}
});

test('for other rights of its user it is sent again as it was issued', async () => {
	const harness = commandReplica({ scoped: false });
	const titles = { ...TodoTitles, protocol: { ...TodoTitles.protocol, schemaHash: HASH_B, surface: SURFACE } };
	const frame = commandFrame(titles, [{ id: 'todo-1', title: 'base' }]);
	frame.extensions.distributed.user = 'ada';
	harness.replica.writeResult(titles, {}, frame, 'network');
	const input = { id: 'todo-1', title: 'as issued' };
	const sent = [];
	const runtime = createReplicaCommandRuntime(harness.replica, {
		dispatch(request) {
			sent.push([request.variables.input.title, request.extensions.distributed.cacheScope]);
			input.title = 'changed since';
			const { distributed } = envelope(request).extensions;
			return {
				status: 200,
				data: null,
				errors: [{ message: 'the session has changed', extensions: { code: 'SESSION_CHANGED' } }],
				extensions: { distributed: { ...distributed, user: 'ada', cacheScope: token('cache-scope', 9 - sent.length) } }
			};
		}
	}, { change: artifact() });
	await assert.rejects(runtime.commands.change(input, { commandId: COMMAND_A }), {
		code: 'REPLICA_COMMAND_SCOPE_INVALIDATED'
	});
	assert.deepEqual(sent.map(([title]) => title), ['as issued', 'as issued']);
	assert.notEqual(sent[0][1], sent[1][1]);
	runtime.dispose();
});

test('activation during credential lookup or renewal prevents the next HTTP send', async () => {
	for (const renew of [false, true]) {
		const harness = commandReplica();
		const auth = deferred();
		let blocked = false;
		let sends = 0;
		const transport = createReplicaGraphqlTransport({
			getUrl: () => '/graphql',
			getAuth: () => renew ? {} : auth.promise,
			renewAuth: () => auth.promise,
			async fetch() {
				sends++;
				return Response.json({}, { status: 401 });
			}
		});
		const runtime = createReplicaCommandRuntime(harness.replica, transport,
			{ change: artifact() },
			{ status: STATUS, lifecycle: {
				assertDispatchOpen() { if (blocked) throw new Error('reload'); }
			} }
		);
		const call = runtime.commands.change(
			{ id: 'todo-1', title: 'wait' }, { commandId: COMMAND_A, transportRetries: 1 }
		);
		await tick();
		assert.deepEqual(runtime.pendingCommandIds(), []);
		blocked = true;
		auth.resolve(renew ? true : {});
		await assert.rejects(call, { code: 'REPLICA_COMMAND_RELOADING' });
		assert.equal(sends, renew ? 1 : 0);
		assert.equal(harness.layer(COMMAND_A), undefined);
		runtime.dispose();
	}
});

test('a gated retry leaves only the first, uncertain send eligible for recovery', async () => {
	const harness = commandReplica();
	const first = deferred();
	let blocked = false;
	const sent = [];
	const runtime = createReplicaCommandRuntime(harness.replica, {
		dispatch({ commandId }) { sent.push(commandId); return first.promise; },
		status: async () => assert.fail('unexpected status')
	}, { change: artifact() }, { status: STATUS, lifecycle: {
		assertDispatchOpen() { if (blocked) throw new Error('reload'); }
	} });
	const change = commandId => runtime.commands.change(
		{ id: 'todo-1', title: 'queued' }, { commandId, transportRetries: 1 }
	);
	const a = change(COMMAND_A);
	const b = change(COMMAND_B);
	await tick();
	assert.deepEqual(runtime.pendingCommandIds(), [COMMAND_A]);
	blocked = true;
	first.reject(new Error('lost response'));
	await assert.rejects(a, { code: 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS' });
	await assert.rejects(b, { code: 'REPLICA_COMMAND_RELOADING' });
	assert.deepEqual(runtime.pendingCommandIds(), [COMMAND_A]);
	assert.deepEqual(sent, [COMMAND_A]);
	assert.equal(harness.layer(COMMAND_B), undefined);
	runtime.dispose();
});

test('stale HTTP contract closes writes while scoped ID-only status remains available', async () => {
	const harness = commandReplica();
	const contract = 'c'.repeat(64);
	let blocked = false;
	const calls = [];
	const transport = createReplicaGraphqlTransport({
		getUrl: () => '/graphql',
		getAuth: () => ({}),
		async fetch(_url, { body, headers }) {
			const { query, variables } = JSON.parse(body);
			calls.push({ query, variables, contract: headers['x-distributed-contract'] });
			if (query === STATUS.document) {
				const metadata = commandMetadata({ commandId: COMMAND_A }, {
					state: 'in_progress', projection: false
				});
				return Response.json(statusEnvelope(variables, metadata));
			}
			return Response.json({ errors: [{ message: 'update', extensions: {
				code: 'CLIENT_UPDATE_REQUIRED'
			} }] }, { status: 409 });
		}
	});
	const runtime = lazyRuntime(harness.replica, transport, undefined, { lifecycle: {
		assertDispatchOpen() { if (blocked) throw new Error('reload'); },
		contractId: () => contract,
		updateRequired() { blocked = true; }
	} });
	await assert.rejects(runtime.commands.todo.upsert(
		{ id: 'todo-1', title: 'stale' }, { commandId: COMMAND_A }
	), { code: 'REPLICA_COMMAND_RELOADING' });
	assert.ok(blocked);
	assert.equal(calls[0].contract, contract);
	assert.deepEqual(runtime.pendingCommandIds(), []);
	assert.deepEqual(await runtime.recoverPendingCommands([COMMAND_A, COMMAND_A]),
		[{ commandId: COMMAND_A, state: 'in_progress' }]);
	assert.deepEqual(calls[1], {
		query: STATUS.document, variables: { commandId: COMMAND_A }, contract: undefined
	});
	await assert.rejects(runtime.recoverPendingCommands([COMMAND_B]),
		{ code: 'REPLICA_COMMAND_PROTOCOL_INVALID' });
	assert.equal(calls.length, 3);
	assert.equal(harness.layer(COMMAND_A), undefined);
	runtime.dispose();
});

test('actual delta rebases later optimism while same-record dispatch retains invocation order', async () => {
	const harness = commandReplica();
	const first = deferred();
	const second = deferred();
	let dispatches = 0;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				dispatches += 1;
				return dispatches === 1 ? first.promise : second.promise;
			}
		},
		{ change: artifact() }
	);
	const a = runtime.commands.change(
		{ id: 'todo-1', title: 'preview-a' },
		{ commandId: COMMAND_A }
	);
	const b = runtime.commands.change(
		{ id: 'todo-1', title: 'preview-b' },
		{ commandId: COMMAND_B }
	);
	assert.equal(harness.record('todo-1').title, 'preview-b');
	await tick();
	assert.equal(dispatches, 1);

	first.resolve(
		envelope(
			{
				commandId: COMMAND_A,
				mutationField: 'changeTodo',
				operationHash: HASH_A,
				variables: { input: { id: 'todo-1', title: 'preview-a' } }
			},
			{ actualTitle: 'actual-a' }
		)
	);
	const receipt = await a;
	assert.equal(receipt.metadata.expects.length, 1);
	assert.equal(harness.layer(COMMAND_A), 'accepted');
	assert.equal(harness.record('todo-1').title, 'preview-b');
	await tick();
	assert.equal(dispatches, 2);

	second.resolve(
		envelope(
			{
				commandId: COMMAND_B,
				mutationField: 'changeTodo',
				operationHash: HASH_A,
				variables: { input: { id: 'todo-1', title: 'preview-b' } }
			},
			{ state: 'rejected', projection: false, obligations: 0 }
		)
	);
	await assert.rejects(b, { code: 'REPLICA_COMMAND_REJECTED' });
	// A's actual delta replaced its preview under B's later optimism.
	assert.equal(harness.record('todo-1').title, 'actual-a');
	runtime.dispose();
});

test('rejecting an earlier create suppresses a dependent conditional patch', async () => {
	const harness = commandReplica({ absent: ['dependent', 'independent'] });
	const createResult = deferred();
	const patchResult = deferred();
	const independentResult = deferred();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				if (request.commandName === 'todo.upsert') {
					return request.commandId === COMMAND_C
						? independentResult.promise
						: createResult.promise;
				}
				return patchResult.promise;
			}
		},
		{
			create: artifact(),
			patch: artifact({
				name: 'todo.patch',
				mutationField: 'patchTodo',
				operation: 'patch'
			})
		}
	);
	const create = runtime.commands.create(
		{ id: 'dependent', title: 'create' },
		{ commandId: COMMAND_A }
	);
	const patch = runtime.commands.patch(
		{ id: 'dependent', title: 'patch' },
		{ commandId: COMMAND_B }
	);
	const independent = runtime.commands.create(
		{ id: 'independent', title: 'safe' },
		{ commandId: COMMAND_C }
	);
	assert.equal(harness.record('dependent').title, 'patch');
	assert.equal(harness.record('independent').title, 'safe');

	createResult.resolve(
		envelope(
			{
				commandId: COMMAND_A,
				mutationField: 'changeTodo',
				operationHash: HASH_A,
				variables: { input: { id: 'dependent', title: 'create' } }
			},
			{ state: 'rejected', projection: false }
		)
	);
	await assert.rejects(create, { code: 'REPLICA_COMMAND_REJECTED' });
	assert.equal(harness.record('dependent'), undefined);
	assert.equal(harness.record('independent').title, 'safe');

	runtime.dispose();
	await assert.rejects(patch, { code: 'REPLICA_COMMAND_DISPOSED' });
	await assert.rejects(independent, { code: 'REPLICA_COMMAND_DISPOSED' });
});

test('status replay is idempotent only for byte-identical actual metadata', async () => {
	const harness = commandReplica();
	let statusCalls = 0;
	let actual;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(
					envelope(request, {
						command: commandMetadata(request, {
							state: 'in_progress',
							projection: false
						})
					})
				),
			status(request) {
				statusCalls += 1;
				const commandRequest = {
					commandId: request.commandId,
					mutationField: 'changeTodo',
					operationHash: HASH_A,
					variables: { input: { id: 'todo-1', title: 'preview' } }
				};
				actual ??= commandMetadata(commandRequest, {
					actualTitle: 'actual'
				});
				const metadata =
					statusCalls < 3
						? actual
						: commandMetadata(commandRequest, {
								actualTitle: 'changed'
							});
				return Promise.resolve(statusEnvelope(request, metadata));
			}
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	let recovery;
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		(error) => {
			recovery = error.recovery;
			return (
				error instanceof ReplicaCommandRuntimeError &&
				error.code === 'REPLICA_COMMAND_OUTCOME_PENDING'
			);
		}
	);
	assert.equal((await recovery.status()).state, 'succeeded_pending_projection');
	assert.equal(harness.record('todo-1').title, 'actual');
	assert.equal((await recovery.status()).state, 'succeeded_pending_projection');
	await assert.rejects(recovery.status(), {
		code: 'REPLICA_COMMAND_PROTOCOL_INVALID'
	});
	runtime.dispose();
});

test('status causation is validated before actual delta mutation and rolls back preview', async () => {
	const harness = commandReplica({ observe: true });
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(
					envelope(request, {
						command: commandMetadata(request, {
							state: 'in_progress',
							projection: false
						})
					})
				),
			status(request) {
				const commandRequest = {
					commandId: request.commandId,
					mutationField: 'changeTodo',
					operationHash: HASH_A,
					variables: { input: { id: 'todo-1', title: 'preview' } }
				};
				return Promise.resolve(
					statusEnvelope(
						request,
						commandMetadata(commandRequest, {
							causationId: 'cause:wrong',
							actualTitle: 'must-not-apply'
						})
					)
				);
			}
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	let recovery;
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		(error) => {
			recovery = error.recovery;
			return error.code === 'REPLICA_COMMAND_OUTCOME_PENDING';
		}
	);
	await assert.rejects(recovery.status(), {
		code: 'REPLICA_COMMAND_PROTOCOL_INVALID'
	});
	assert.equal(harness.record('todo-1').title, 'base');
	assert.deepEqual(harness.seen('todo-1'), ['base', 'preview', 'base']);
	runtime.dispose();
});

test('draining lifecycle status revalidates without applying old-scope delta and retires only after refresh', async () => {
	const terminalRefresh = deferred();
	let refreshCalls = 0;
	const harness = commandReplica({
		refresh() {
			refreshCalls += 1;
			return refreshCalls === 1 ? undefined : terminalRefresh.promise;
		}
	});
	let commandRequest;
	let statusCalls = 0;
	const disposition = (state) => ({
		commandId: COMMAND_A,
		causationId: `cause:${COMMAND_A}`,
		state,
		consistency: COMMAND_CONSISTENCY.EVENTUAL,
		projectionDisposition: 'revalidate',
		expects: [],
		observations: [],
		records: []
	});
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				commandRequest = request;
				return Promise.resolve(
					envelope(request, {
						command: commandMetadata(request, {
							state: 'in_progress',
							projection: false
						})
					})
				);
			},
			status(request) {
				statusCalls += 1;
				assert.equal(request.commandId, commandRequest.commandId);
				return Promise.resolve(
					statusEnvelope(
						request,
						disposition(
							statusCalls === 1
								? 'succeeded_pending_projection'
								: 'atomic'
						)
					)
				);
			}
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	let recovery;
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		(error) => {
			recovery = error.recovery;
			return error.code === 'REPLICA_COMMAND_OUTCOME_PENDING';
		}
	);
	assert.equal(harness.record('todo-1').title, 'preview');

	const pendingStatus = await recovery.status();
	assert.equal(pendingStatus.state, 'succeeded_pending_projection');
	assert.equal(harness.record('todo-1').title, 'preview');
	assert.notEqual(harness.layer(COMMAND_A), undefined);
	await tick();
	assert.equal(refreshCalls, 1);
	assert.notEqual(harness.layer(COMMAND_A), undefined);

	let terminalSettled = false;
	const terminalStatus = recovery.status().then((status) => {
		terminalSettled = true;
		return status;
	});
	await tick();
	assert.equal(refreshCalls, 2);
	assert.equal(terminalSettled, false);
	assert.equal(harness.record('todo-1').title, 'preview');
	assert.notEqual(harness.layer(COMMAND_A), undefined);

	terminalRefresh.resolve();
	assert.equal((await terminalStatus).state, 'atomic');
	assert.equal(harness.layer(COMMAND_A), undefined);
	assert.equal(harness.record('todo-1').title, 'base');
	runtime.dispose();
});

test('generated Draining command handles a fresh succeeded response through current revalidation then retirement', async () => {
	const terminalRefresh = deferred();
	const harness = commandReplica({
		schemaHash: GENERATED_DRAINING_COMMAND.protocol.schemaHash,
		surface: GENERATED_DRAINING_COMMAND.protocol.surface,
		refresh: () => terminalRefresh.promise
	});
	const generatedStatus = Object.freeze({
		...STATUS,
		protocol: Object.freeze({
			...GENERATED_DRAINING_COMMAND.protocol,
			operation: HASH_D
		})
	});
	const terminalMetadata = (commandId) => ({
		commandId,
		causationId: `cause:${commandId}`,
		state: 'succeeded',
		consistency: COMMAND_CONSISTENCY.EVENTUAL,
		projectionDisposition: 'revalidate',
		expects: [],
		observations: [],
		records: []
	});
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				return Promise.resolve({
					status: 200,
					data: {
						[request.mutationField]: {
							todo_id: request.variables.input.todo_id
						}
					},
					extensions: {
						distributed: {
							protocolVersion: 1,
							schemaHash: GENERATED_DRAINING_COMMAND.protocol.schemaHash,
							authorizationGeneration: 'auth-1',
							cacheScope: CACHE_SCOPE,
							operation: request.operationHash,
							trustedPresets: [],
							command: terminalMetadata(request.commandId)
						}
					}
				});
			},
			status(request) {
				return Promise.resolve({
					status: 200,
					data: { commandStatus: { state: 'succeeded' } },
					extensions: {
						distributed: {
							protocolVersion: 1,
							schemaHash: GENERATED_DRAINING_COMMAND.protocol.schemaHash,
							authorizationGeneration: 'auth-1',
							cacheScope: CACHE_SCOPE,
							operation: request.operationHash,
							trustedPresets: [],
							command: terminalMetadata(request.commandId)
						}
					}
				});
			}
		},
		{ complete: GENERATED_DRAINING_COMMAND },
		{ status: generatedStatus }
	);

	const receipt = await runtime.commands.complete(
		{ todo_id: 'todo-1' },
		{ commandId: COMMAND_A }
	);
	assert.equal(receipt.state, 'succeeded');
	assert.equal(receipt.metadata.projection, undefined);
	assert.deepEqual(harness.revalidations, [
		GENERATED_DRAINING_COMMAND.revalidation
	]);
	assert.equal(harness.layer(COMMAND_A), 'accepted');

	let terminalSettled = false;
	const terminalStatus = receipt.status().then((status) => {
		terminalSettled = true;
		return status;
	});
	await tick();
	assert.equal(terminalSettled, false);
	terminalRefresh.resolve();
	assert.equal((await terminalStatus).state, 'succeeded');
	assert.equal(terminalSettled, true);
	// The refresh confirmed the layer: it retired rather than rolled back.
	assert.equal(harness.layerEvents(COMMAND_A).at(-1), 'retired');
	assert.equal(harness.layerEvents(COMMAND_A).includes('rejected'), false);
	assert.equal(harness.layer(COMMAND_A), undefined);
	runtime.dispose();
});

test('draining lifecycle live frames keep polling while pending and retire only after terminal refresh', async () => {
	const terminalRefresh = deferred();
	const backgroundErrors = [];
	let commandRequest;
	let terminalObserved = false;
	let terminalRefreshAttempts = 0;
	let statusCalls = 0;
	const harness = commandReplica({
		refresh() {
			if (!terminalObserved) return undefined;
			terminalRefreshAttempts += 1;
			if (terminalRefreshAttempts === 1) {
				return Promise.reject(new Error('first terminal refresh failed'));
			}
			return terminalRefresh.promise;
		}
	});
	const disposition = (state) => ({
		commandId: commandRequest.commandId,
		causationId: `cause:${commandRequest.commandId}`,
		state,
		consistency: COMMAND_CONSISTENCY.EVENTUAL,
		projectionDisposition: 'revalidate',
		expects: [],
		observations: [],
		records: []
	});
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				commandRequest = request;
				return Promise.resolve(
					envelope(request, { actualTitle: 'accepted' })
				);
			},
			status(request) {
				statusCalls += 1;
				// Status is durable and monotonic: a poll issued after the terminal
				// frame can never report the earlier state. Polls back off on a
				// timer (25 ms, then 75 ms, ...), so one may land while this test
				// drives the live frames; hold it so it cannot race them.
				if (terminalObserved) return new Promise(() => undefined);
				return Promise.resolve(
					statusEnvelope(
						request,
						disposition('succeeded_pending_projection')
					)
				);
			}
		},
		{ change: artifact() },
		{
			status: STATUS,
			onBackgroundError: (error) => backgroundErrors.push(error)
		}
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	let projectedSettled = false;
	const projected = receipt.projected.then((outcome) => {
		projectedSettled = true;
		return outcome;
	});
	// The receipt's actual delta replaced the preview.
	assert.equal(harness.record('todo-1').title, 'accepted');
	assert.notEqual(harness.layer(COMMAND_A), undefined);

	runtime.observeResult({
		extensions: envelope(commandRequest, {
			command: disposition('succeeded_pending_projection')
		}).extensions
	});
	await new Promise((resolve) => setTimeout(resolve, 40));
	assert.ok(statusCalls >= 1);
	assert.equal(projectedSettled, false);
	assert.equal(harness.record('todo-1').title, 'accepted');
	assert.notEqual(harness.layer(COMMAND_A), undefined);
	assert.deepEqual(backgroundErrors, []);

	terminalObserved = true;
	runtime.observeResult({
		extensions: envelope(commandRequest, {
			command: disposition('atomic')
		}).extensions
	});
	await tick();
	assert.equal(terminalRefreshAttempts, 1);
	assert.equal(projectedSettled, false);
	assert.equal(harness.record('todo-1').title, 'accepted');
	assert.notEqual(harness.layer(COMMAND_A), undefined);
	assert.equal(backgroundErrors.length, 1);
	assert.equal(backgroundErrors[0].message, 'first terminal refresh failed');
	assert.notEqual(
		backgroundErrors[0].code,
		'REPLICA_COMMAND_PROTOCOL_INVALID'
	);

	runtime.observeResult({
		extensions: envelope(commandRequest, {
			command: disposition('atomic')
		}).extensions
	});
	await tick();
	assert.equal(terminalRefreshAttempts, 2);
	assert.equal(projectedSettled, false);
	assert.equal(harness.record('todo-1').title, 'accepted');
	assert.notEqual(harness.layer(COMMAND_A), undefined);
	assert.equal(backgroundErrors.length, 1);

	terminalRefresh.resolve();
	assert.equal((await projected).state, 'atomic');
	assert.equal(harness.layer(COMMAND_A), undefined);
	assert.equal(harness.record('todo-1').title, 'base');
	assert.equal(backgroundErrors.length, 1);
	runtime.dispose();
});

test('an invalid initial result does not poison corrected status recovery', async () => {
	const modeled = modeledArtifactWithAuditArm();
	const harness = commandReplica();
	let commandRequest;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				commandRequest = request;
				return Promise.resolve(
					envelope(request, {
						bindingId: `pb1:sha256:${'9'.repeat(64)}`,
						obligationModel: Audit.id,
						mutation: {
							op: 'upsert',
							scope: scope(
								{
									type: 'string',
									value: request.variables.input.id
								},
								Audit.id
							),
							fields: [
								{
									field: 'title',
									value: {
										type: 'string',
										value: 'invalid initial'
									}
								}
							],
							replace: ['title']
						}
					})
				);
			},
			status(request) {
				return Promise.resolve(
					statusEnvelope(
						request,
						commandMetadata(commandRequest, { actualTitle: 'corrected' })
					)
				);
			}
		},
		{ change: modeled },
		{ status: STATUS }
	);
	let recovery;
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		(error) => {
			recovery = error.recovery;
			return error.code === 'REPLICA_COMMAND_PROTOCOL_INVALID';
		}
	);
	/*
	 * The initial protocol failure correctly retired the old preview. Recreate
	 * only the cache seam so this regression isolates the status tracker's
	 * authority to accept corrected server metadata on retry.
	 */
	harness.replica.createOptimisticLayer(COMMAND_A, () => undefined);
	assert.equal(harness.record('todo-1').title, 'base');
	assert.equal(
		(await recovery.status()).state,
		'succeeded_pending_projection'
	);
	// The corrected actual delta replaced the recreated layer.
	assert.equal(harness.record('todo-1').title, 'corrected');
	runtime.dispose();
});

test('live causation is validated before actual delta mutation and rejects its layer', async () => {
	const harness = commandReplica({ observe: true });
	let request;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(candidate) {
				request = candidate;
				return Promise.resolve(envelope(candidate, { actualTitle: 'accepted' }));
			}
		},
		{ change: artifact() }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	const projected = assert.rejects(receipt.projected, {
		code: 'REPLICA_COMMAND_PROTOCOL_INVALID'
	});
	runtime.observeResult({
		extensions: envelope(request, {
			causationId: 'cause:wrong',
			actualTitle: 'must-not-apply'
		}).extensions
	});
	await projected;
	assert.equal(harness.record('todo-1').title, 'base');
	// Only the receipt's delta was ever shown, never the forged live one.
	assert.deepEqual(harness.seen('todo-1'), [
		'base',
		'preview',
		'accepted',
		'base'
	]);
	runtime.dispose();
});

test('live command state cannot regress before actual projection mutation', async () => {
	const harness = commandReplica({ observe: true });
	let request;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(candidate) {
				request = candidate;
				return Promise.resolve(
					envelope(candidate, { actualTitle: 'accepted' })
				);
			}
		},
		{ change: artifact() }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	const projected = assert.rejects(receipt.projected, {
		code: 'REPLICA_COMMAND_PROTOCOL_INVALID'
	});
	runtime.observeResult({
		extensions: envelope(request, {
			command: commandMetadata(request, {
				state: 'in_progress',
				projection: false
			})
		}).extensions
	});
	await projected;
	assert.equal(harness.record('todo-1').title, 'base');
	assert.deepEqual(harness.seen('todo-1'), [
		'base',
		'preview',
		'accepted',
		'base'
	]);
	runtime.dispose();
});

for (const statusState of ['atomic', 'succeeded_pending_projection']) {
	test(`live terminal progression ${
		statusState === 'atomic'
			? 'permits an idempotent status replay'
			: 'rejects a later status regression'
	}`, async () => {
		const harness = commandReplica();
		let request;
		let liveMetadata;
		const runtime = createReplicaCommandRuntime(
			harness.replica,
			{
				dispatch(candidate) {
					request = candidate;
					return Promise.resolve(envelope(candidate));
				},
				status(statusRequest) {
					return Promise.resolve(
						statusEnvelope(statusRequest, {
							...liveMetadata,
							state: statusState
						})
					);
				}
			},
			{ change: artifact() },
			{ status: STATUS }
		);
		const receipt = await runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		);
		liveMetadata = Object.freeze({
			...receipt.metadata,
			state: 'atomic'
		});
		const projected =
			statusState === 'atomic'
				? receipt.projected
				: assert.rejects(receipt.projected, {
						code: 'REPLICA_COMMAND_PROTOCOL_INVALID'
					});
		runtime.observeResult({
			extensions: envelope(request, {
				command: liveMetadata
			}).extensions
		});
		if (statusState === 'atomic') {
			assert.equal((await receipt.status()).state, 'atomic');
			assert.equal((await projected).state, 'atomic');
		} else {
			await assert.rejects(receipt.status(), {
				code: 'REPLICA_COMMAND_PROTOCOL_INVALID'
			});
			await projected;
		}
		runtime.dispose();
	});
}

test('terminal exact projection status settles without command-triggered revalidation', async () => {
	const harness = commandReplica();
	let pendingMetadata;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				pendingMetadata = commandMetadata(request, {
					actualTitle: 'accepted'
				});
				return Promise.resolve(
					envelope(request, { command: pendingMetadata })
				);
			},
			status(request) {
				const terminalMetadata = Object.freeze({
					...pendingMetadata,
					state: 'atomic',
					observations: Object.freeze(
						pendingMetadata.expects.map((expectation) =>
							Object.freeze({
								...expectation,
								causationId: pendingMetadata.causationId
							})
						)
					)
				});
				return Promise.resolve(
					statusEnvelope(request, terminalMetadata)
				);
			}
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);

	assert.equal((await receipt.status()).state, 'atomic');
	assert.equal((await receipt.projected).state, 'atomic');
	assert.deepEqual(harness.revalidations, []);
	assert.equal(harness.layer(COMMAND_A), 'accepted');
	assert.equal(harness.record('todo-1').title, 'accepted');
	runtime.dispose();
});

test('terminal succeeded status with exact observations settles delivery without retiring the layer', async () => {
	const harness = commandReplica();
	let pendingMetadata;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				pendingMetadata = commandMetadata(request, {
					actualTitle: 'accepted',
					state: 'succeeded'
				});
				return Promise.resolve(
					envelope(request, { command: pendingMetadata })
				);
			},
			status(request) {
				const terminalMetadata = Object.freeze({
					...pendingMetadata,
					state: 'succeeded',
					observations: Object.freeze(
						pendingMetadata.expects.map((expectation) =>
							Object.freeze({
								...expectation,
								causationId: pendingMetadata.causationId
							})
						)
					)
				});
				return Promise.resolve(
					statusEnvelope(request, terminalMetadata)
				);
			}
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);

	const projectedState = receipt.projected.then(
		(outcome) => outcome.state,
		() => 'rejected'
	);
	try {
		assert.equal((await receipt.status()).state, 'succeeded');
		const state = await Promise.race([
			projectedState,
			new Promise((resolve) =>
				setTimeout(() => resolve('timed_out'), 100)
			)
		]);
		assert.equal(state, 'atomic');
		assert.deepEqual(harness.revalidations, []);
		assert.equal(harness.layer(COMMAND_A), 'accepted');
		assert.equal(harness.record('todo-1').title, 'accepted');
	} finally {
		runtime.dispose();
	}
});

test('terminal succeeded status ignores incomplete or mismatched observations', async () => {
	const cases = [
		{
			name: 'missing',
			transform: () => []
		},
		{
			name: 'causation',
			transform: (observations) =>
				observations.map((observation) => ({
					...observation,
					causationId: 'cause:other'
				})),
			protocolFailure: true
		},
		{
			name: 'projection',
			transform: (observations) =>
				observations.map((observation) => ({
					...observation,
					projection: 'program:other'
				})),
			protocolFailure: true
		},
		{
			name: 'scope',
			transform: (observations) =>
				observations.map((observation) => ({
					...observation,
					scopeToken: 'scope:other'
				})),
			protocolFailure: true
		}
	];

	for (const { name, transform, protocolFailure = false } of cases) {
		const harness = commandReplica();
		let pendingMetadata;
		const runtime = createReplicaCommandRuntime(
			harness.replica,
			{
				dispatch(request) {
					pendingMetadata = commandMetadata(request, {
						actualTitle: 'accepted',
						state: 'succeeded'
					});
					return Promise.resolve(
						envelope(request, { command: pendingMetadata })
					);
				},
				status(request) {
					const observations = pendingMetadata.expects.map(
						(expectation) => ({
							...expectation,
							causationId: pendingMetadata.causationId
						})
					);
					return Promise.resolve(
						statusEnvelope(request, {
							...pendingMetadata,
							state: 'succeeded',
							observations: transform(observations)
						})
					);
				}
			},
			{ change: artifact() },
			{ status: STATUS }
		);
		const receipt = await runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		);
		const projectedState = receipt.projected.then(
			(outcome) => outcome.state,
			() => 'rejected'
		);
		try {
			if (protocolFailure) {
				await assert.rejects(
					receipt.status(),
					{ code: 'REPLICA_COMMAND_PROTOCOL_INVALID' },
					name
				);
				await assert.rejects(
					receipt.projected,
					{ code: 'REPLICA_COMMAND_PROTOCOL_INVALID' },
					name
				);
				assert.equal(harness.layer(COMMAND_A), undefined, name);
				continue;
			}
			assert.equal((await receipt.status()).state, 'succeeded', name);
			const state = await Promise.race([
				projectedState,
				new Promise((resolve) =>
					setTimeout(() => resolve('timed_out'), 50)
				)
			]);
			assert.equal(state, 'timed_out', name);
			assert.deepEqual(harness.revalidations, [], name);
			assert.equal(harness.layer(COMMAND_A), 'accepted', name);
		} finally {
			runtime.dispose();
		}
	}
});

test('invalid live progression cannot poison a later valid status transition', async () => {
	const harness = commandReplica();
	let request;
	let projectedMetadata;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(candidate) {
				request = candidate;
				return Promise.resolve(envelope(candidate));
			},
			status(statusRequest) {
				return Promise.resolve(
					statusEnvelope(statusRequest, projectedMetadata)
				);
			}
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	projectedMetadata = Object.freeze({
		...receipt.metadata,
		state: 'atomic'
	});
	const projected = assert.rejects(receipt.projected, {
		code: 'REPLICA_COMMAND_PROTOCOL_INVALID'
	});
	runtime.observeResult({
		extensions: envelope(request, {
			command: {
				...receipt.metadata,
				state: 'rejected'
			}
		}).extensions
	});
	await projected;
	assert.equal((await receipt.status()).state, 'atomic');
	runtime.dispose();
});

test('terminal live deltas never replace optimism before rollback', async () => {
	const harness = commandReplica({ observe: true });
	let request;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(candidate) {
				request = candidate;
				return Promise.resolve(envelope(candidate, { actualTitle: 'accepted' }));
			}
		},
		{ change: artifact() }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	const projected = assert.rejects(receipt.projected, {
		code: 'REPLICA_COMMAND_PROJECTION_FAILED'
	});
	runtime.observeResult({
		extensions: envelope(request, {
			state: 'projection_failed',
			actualTitle: 'must-not-apply'
		}).extensions
	});
	await projected;
	assert.equal(harness.record('todo-1').title, 'base');
	assert.deepEqual(harness.seen('todo-1'), [
		'base',
		'preview',
		'accepted',
		'base'
	]);
	runtime.dispose();
});

test('an allowed unpreviewed event arm can authoritatively replace the preview', async () => {
	const modeled = structuredClone(artifact());
	const event = { id: 'event-2', name: 'todo.corrected', version: 1 };
	modeled.projection.eventSet.push(event);
	modeled.projection.capabilities.arms.push({
		event,
		projection_ref: 0,
		arm: 'todo_patch',
		partition: { kind: 'unit' },
		mutations: [
			{
				kind: 'record',
				model: TodoModel.id,
				key: ['id'],
				fields: ['title'],
				replace: [],
				upsert: false,
				patch: true,
				delete: false
			}
		]
	});
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(
					envelope(request, {
						operation: 'patch',
						actualTitle: 'server-correction'
					})
				)
		},
		{ change: modeled }
	);
	await runtime.commands.change(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	assert.equal(harness.record('todo-1').title, 'server-correction');
	runtime.dispose();
});

test('explicit revalidation includes actual unpreviewed target models', async () => {
	const modeled = modeledArtifactWithAuditArm();
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(
					envelope(request, {
						obligations: 0,
						revalidate: true,
						mutation: {
							op: 'upsert',
							scope: scope(
								{
									type: 'string',
									value: request.variables.input.id
								},
								Audit.id
							),
							fields: [
								{
									field: 'title',
									value: {
										type: 'string',
										value: 'authoritative audit'
									}
								}
							],
							replace: ['title']
						}
					})
				)
		},
		{ change: modeled }
	);
	const receipt = await runtime.commands.change(
		{ id: 'audit-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	assert.equal(receipt.projected, undefined);
	await tick();
	assert.deepEqual(harness.revalidations[0].models, [Audit.id, TodoModel.id]);
	assert.equal(harness.layer(COMMAND_A), undefined);
	runtime.dispose();
});

test('actual deltas outside every selected-arm capability fail closed', async () => {
	const harness = commandReplica({ observe: true });
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(
					envelope(request, {
						operation: 'patch',
						actualTitle: 'forged'
					})
				)
		},
		{ change: artifact() }
	);
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		{ code: 'REPLICA_COMMAND_PROTOCOL_INVALID' }
	);
	assert.equal(harness.record('todo-1').title, 'base');
	assert.deepEqual(harness.seen('todo-1'), ['base', 'preview', 'base']);
	runtime.dispose();
});

test('surface, digest, scope, causation, and expiry mismatches fail before mutation', async () => {
	for (const override of [
		{ surface: { kind: 'role', name: 'admin' } },
		{ bindingId: `pb1:sha256:${'9'.repeat(64)}` },
		{ cacheScope: token('cache-scope', 9) },
		{ protocolHash: HASH_D },
		{ authorizationGeneration: 'auth-wrong' },
		{ envelopeAuthorizationGeneration: 'auth-wrong' }
	]) {
		const harness = commandReplica({ observe: true });
		const runtime = createReplicaCommandRuntime(
			harness.replica,
			{
				dispatch: (request) =>
					Promise.resolve(
						envelope(request, { ...override, actualTitle: 'must-not-apply' })
					)
			},
			{ change: artifact() }
		);
		await assert.rejects(
			runtime.commands.change(
				{ id: 'todo-1', title: 'preview' },
				{ commandId: COMMAND_A }
			),
			{ code: 'REPLICA_COMMAND_PROTOCOL_INVALID' }
		);
		assert.equal(harness.record('todo-1').title, 'base');
		assert.deepEqual(harness.seen('todo-1'), ['base', 'preview', 'base']);
		runtime.dispose();
	}
});

test('status and live ingress enforce authorization generation before mutation', async () => {
	{
		const harness = commandReplica({ observe: true });
		let commandRequest;
		const runtime = createReplicaCommandRuntime(
			harness.replica,
			{
				dispatch(request) {
					commandRequest = request;
					return Promise.resolve(
						envelope(request, {
							command: commandMetadata(request, {
								state: 'in_progress',
								projection: false
							})
						})
					);
				},
				status(request) {
					return Promise.resolve(
						statusEnvelope(
							request,
							commandMetadata(commandRequest, {
								actualTitle: 'must-not-apply'
							}),
							'auth-wrong'
						)
					);
				}
			},
			{ change: artifact() },
			{ status: STATUS }
		);
		let recovery;
		await assert.rejects(
			runtime.commands.change(
				{ id: 'todo-1', title: 'preview' },
				{ commandId: COMMAND_A }
			),
			(error) => {
				recovery = error.recovery;
				return error.code === 'REPLICA_COMMAND_OUTCOME_PENDING';
			}
		);
		await assert.rejects(recovery.status(), {
			code: 'REPLICA_COMMAND_PROTOCOL_INVALID'
		});
		assert.deepEqual(harness.seen('todo-1'), ['base', 'preview', 'base']);
		runtime.dispose();
	}

	{
		const harness = commandReplica({ observe: true });
		let request;
		const runtime = createReplicaCommandRuntime(
			harness.replica,
			{
				dispatch(candidate) {
					request = candidate;
					return Promise.resolve(envelope(candidate));
				}
			},
			{ change: artifact() }
		);
		const receipt = await runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		);
		const projected = assert.rejects(receipt.projected, {
			code: 'REPLICA_COMMAND_PROTOCOL_INVALID'
		});
		runtime.observeResult({
			extensions: envelope(request, {
				envelopeAuthorizationGeneration: 'auth-wrong',
				actualTitle: 'must-not-apply'
			}).extensions
		});
		assert.equal(harness.layer(COMMAND_A), 'accepted');
		runtime.observeResult({
			extensions: envelope(request, {
				authorizationGeneration: 'auth-wrong',
				actualTitle: 'must-not-apply'
			}).extensions
		});
		await projected;
		assert.equal(harness.record('todo-1').title, 'base');
		assert.deepEqual(harness.seen('todo-1'), ['base', 'preview', 'base']);
		runtime.dispose();
	}
});

test('zero, one, and many obligations are server-derived and never predicted keys', async () => {
	for (const count of [0, 1, 3]) {
		const harness = commandReplica();
		const runtime = createReplicaCommandRuntime(
			harness.replica,
			{
				dispatch: (request) =>
					Promise.resolve(envelope(request, { obligations: count }))
			},
			{ change: artifact() }
		);
		const receipt = await runtime.commands.change(
			{ id: `todo-${count}`, title: 'preview' },
			{ commandId: [COMMAND_A, COMMAND_B, COMMAND_C][count === 3 ? 2 : count] }
		);
		assert.equal(receipt.metadata.expects.length, count);
		assert.equal(receipt.projected === undefined, count === 0);
		if (count === 0) {
			await tick();
			assert.equal(harness.revalidations.length, 0);
			assert.equal(harness.layer(receipt.commandId), 'accepted');
		}
		runtime.dispose();
	}
});

test('delete remains a provisional tombstone while its causal obligation is pending', async () => {
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(envelope(request, { operation: 'delete' }))
		},
		{
			remove: artifact({
				name: 'todo.delete',
				operation: 'delete'
			})
		}
	);
	const receipt = await runtime.commands.remove(
		{ id: 'todo-1', title: 'unused' },
		{ commandId: COMMAND_A }
	);
	assert.equal(harness.record('todo-1'), undefined);
	// Only the layer hides the row: the base still holds it.
	assert.equal(harness.stored('todo-1').title, 'base');
	assert.equal(harness.layer(COMMAND_A), 'accepted');
	assert.equal(receipt.projected instanceof Promise, true);
	runtime.dispose();
});

test('direct Atomic results retain the canonical record-clock path', async () => {
	const harness = commandReplica();
	const directArtifact = directProjectionArtifact();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				const metadata = {
					commandId: request.commandId,
					causationId: `cause:${request.commandId}`,
					state: 'atomic',
					consistency: COMMAND_CONSISTENCY.ATOMIC,
					expects: [],
					observations: [],
					records: [
						{
							model: TodoModel.id,
							scopeToken: 'record:todo-1',
							incarnation: '1',
							revision: '2',
							tombstone: false
						}
					]
				};
				return Promise.resolve(
					envelope(request, {
						command: metadata,
						data: {
							[request.mutationField]: {
								id: request.variables.input.id,
								title: 'canonical'
							}
						}
					})
				);
			}
		},
		{ project: directArtifact }
	);
	const receipt = await runtime.commands.project(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	assert.equal(receipt.state, 'atomic');
	// The canonical row went straight to the base at the receipt's revision.
	assert.equal(harness.stored('todo-1').title, 'canonical');
	assert.equal(
		harness.replica.inspectRecord(TodoModel, 'todo-1').revision,
		'2'
	);
	assert.equal(harness.record('todo-1').title, 'canonical');
	assert.equal(harness.layer(COMMAND_A), undefined);
	runtime.dispose();
});

test('authorization rollover aborts the captured generation and rolls back preview', async () => {
	const harness = commandReplica();
	const pending = deferred();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{ dispatch: () => pending.promise },
		{ change: artifact() }
	);
	const command = runtime.commands.change(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	assert.equal(harness.record('todo-1').title, 'preview');
	harness.replica.invalidateAuthorization();
	await assert.rejects(command, { code: 'REPLICA_COMMAND_SCOPE_INVALIDATED' });
	// The closed generation's cache, preview included, is gone.
	assert.equal(harness.record('todo-1'), undefined);
	assert.deepEqual(harness.diagnostics.snapshot().layers, []);
	runtime.dispose();
});

test('pre-abort and disposal cancel work without leaking optimistic layers', async () => {
	const harness = commandReplica();
	const pending = deferred();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{ dispatch: () => pending.promise },
		{ change: artifact() }
	);
	const aborted = new AbortController();
	aborted.abort(new Error('caller cancelled'));
	await assert.rejects(
		runtime.commands.change(
			{ id: 'never', title: 'never' },
			{ commandId: COMMAND_A, signal: aborted.signal }
		),
		{ code: 'REPLICA_COMMAND_ABORTED' }
	);
	assert.equal(harness.layer(COMMAND_A), undefined);

	const inFlight = runtime.commands.change(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_B }
	);
	assert.equal(harness.layer(COMMAND_B), 'optimistic');
	runtime.dispose();
	await assert.rejects(inFlight, { code: 'REPLICA_COMMAND_DISPOSED', commandId: COMMAND_B });
	assert.equal(harness.layer(COMMAND_B), undefined);
});

for (const operation of [
	'link',
	'unlink',
	'invalidate_model',
	'invalidate_relationship'
]) {
	test(`${operation} remains a semantic projection change`, async () => {
		const harness = commandReplica();
		const runtime = createReplicaCommandRuntime(
			harness.replica,
			{
				dispatch: (request) =>
					Promise.resolve(
						envelope(request, {
							operation,
							...(
								operation === 'invalidate_model' ||
								operation === 'invalidate_relationship'
									? { obligations: 0 }
									: {}
							)
						})
					)
			},
			{
				change: artifact({
					name: `todo.${operation}`,
					operation
				})
			}
		);
		await runtime.commands.change(
			{ id: 'todo-1', title: 'unused' },
			{ commandId: COMMAND_A }
		);
		// The layer carries one semantic change and writes no record.
		const [layer] = harness.diagnostics.snapshot().layers;
		assert.equal(layer.id, COMMAND_A);
		assert.equal(layer.recordChanges, 0);
		assert.equal(layer.indexChanges, 0);
		assert.equal(layer.semanticChanges, 1);
		assert.equal(harness.record('todo-1').title, 'base');
		runtime.dispose();
	});
}

test('transport retries reuse one frozen prepared command unit', async () => {
	const harness = commandReplica();
	const requests = [];
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				requests.push(request);
				if (requests.length === 1) return Promise.reject(new Error('retry'));
				return Promise.resolve(envelope(request));
			}
		},
		{ change: artifact() }
	);
	await runtime.commands.change(
		{ id: 'todo-1', title: 'once' },
		{ commandId: COMMAND_A, transportRetries: 1 }
	);
	assert.equal(requests.length, 2);
	assert.equal(requests[0].commandId, requests[1].commandId);
	assert.equal(requests[0].variables, requests[1].variables);
	// Both attempts carried the one preview the call created.
	assert.equal(
		harness.layerEvents(COMMAND_A).filter((action) => action === 'created')
			.length,
		1
	);
	runtime.dispose();
});

test('generated status reads coalesce while one exact read is in flight', async () => {
	const harness = commandReplica();
	const statusResult = deferred();
	let statusCalls = 0;
	let metadata;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				metadata = commandMetadata(request);
				return Promise.resolve(envelope(request, { command: metadata }));
			},
			status(request) {
				statusCalls += 1;
				return statusResult.promise.then(() =>
					statusEnvelope(request, metadata)
				);
			}
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'accepted' },
		{ commandId: COMMAND_A }
	);
	const first = receipt.status();
	const second = receipt.status();
	assert.equal(first, second);
	assert.equal(statusCalls, 1);
	statusResult.resolve();
	assert.equal((await first).state, 'succeeded_pending_projection');
	runtime.dispose();
});

test('ambiguous dispatch exposes generated recovery and retains optimism', async () => {
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: () => Promise.reject(new Error('ambiguous')),
			status: () => Promise.reject(new Error('not read'))
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	let recovery;
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		(error) => {
			recovery = error.recovery;
			return error.code === 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS';
		}
	);
	assert.equal(typeof recovery.status, 'function');
	assert.equal(harness.layer(COMMAND_A), 'optimistic');
	assert.deepEqual(runtime.pendingCommandIds(), [COMMAND_A]);
	runtime.dispose();
});

test('terminal status rolls back only its tracked optimistic layer', async () => {
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(
					envelope(request, {
						command: commandMetadata(request, {
							state: 'in_progress',
							projection: false
						})
					})
				),
			status(request) {
				const commandRequest = {
					commandId: request.commandId,
					mutationField: 'changeTodo',
					operationHash: HASH_A,
					variables: { input: { id: 'todo-1', title: 'preview' } }
				};
				return Promise.resolve(
					statusEnvelope(
						request,
						commandMetadata(commandRequest, { state: 'rejected' })
					)
				);
			}
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	let recovery;
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		(error) => {
			recovery = error.recovery;
			return error.code === 'REPLICA_COMMAND_OUTCOME_PENDING';
		}
	);
	assert.deepEqual(runtime.pendingCommandIds(), [COMMAND_A]);
	assert.equal((await recovery.status()).state, 'rejected');
	assert.equal(harness.layer(COMMAND_A), undefined);
	runtime.dispose();
});

test('a closed authorization generation drops the entries of the layers its purge removed', async () => {
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(
					envelope(request, {
						command: commandMetadata(request, {
							state: 'in_progress',
							projection: false
						})
					})
				),
			status: () => Promise.reject(new Error('not read'))
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		{ code: 'REPLICA_COMMAND_OUTCOME_PENDING' }
	);
	assert.deepEqual(runtime.pendingCommandIds(), [COMMAND_A]);
	// The replica aborts the generation, then empties its cache.
	harness.replica.invalidateAuthorization();
	assert.deepEqual(harness.diagnostics.snapshot().layers, []);
	await Promise.resolve();
	assert.deepEqual(runtime.pendingCommandIds(), []);
	runtime.dispose();
});

test('caller abort after acceptance only bounds its projected awaitable', async () => {
	const harness = commandReplica();
	const caller = new AbortController();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{ dispatch: (request) => Promise.resolve(envelope(request)) },
		{ change: artifact() }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'accepted' },
		{ commandId: COMMAND_A, signal: caller.signal }
	);
	caller.abort(new Error('caller stopped waiting'));
	await assert.rejects(receipt.projected, {
		code: 'REPLICA_COMMAND_ABORTED'
	});
	assert.equal(harness.layer(COMMAND_A), 'accepted');
	runtime.dispose();
});

test('required revalidation requires a replica coordinator at construction', () => {
	const harness = commandReplica();
	harness.replica.revalidate = undefined;
	assert.throws(
		() =>
			createReplicaCommandRuntime(
				harness.replica,
				{ dispatch: () => Promise.reject(new Error('unused')) },
				{
					change: artifact({
						modeled: false,
						revalidate: true
					})
				}
			),
		/required revalidation plan/
	);
});

test('every modeled projection requires a coordinator before dispatch or layers', () => {
	const harness = commandReplica();
	harness.replica.revalidate = undefined;
	const modeled = modeledArtifactWithAuditArm();
	let dispatches = 0;
	assert.throws(
		() =>
			createReplicaCommandRuntime(
				harness.replica,
				{
					dispatch(request) {
						dispatches += 1;
						return Promise.resolve(
							envelope(request, {
								obligations: 0,
								mutation: {
									op: 'upsert',
									scope: scope(
										{
											type: 'string',
											value: request.variables.input.id
										},
										Audit.id
									),
									fields: [
										{
											field: 'title',
											value: {
												type: 'string',
												value: 'widened actual'
											}
										}
									],
									replace: ['title']
								}
							})
						);
					}
				},
				{ change: modeled }
			),
		/generated modeled projection/
	);
	assert.equal(dispatches, 0);
	assert.deepEqual(harness.diagnostics.snapshot().layers, []);
	assert.deepEqual(harness.layerEvents(COMMAND_A), []);
});

test('unmodeled direct Atomic commands do not require a revalidation coordinator', () => {
	const harness = commandReplica();
	harness.replica.revalidate = undefined;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{ dispatch: () => Promise.reject(new Error('unused')) },
		{ project: directProjectionArtifact() }
	);
	runtime.dispose();
});

test('generated status artifacts require a status transport at construction', () => {
	const harness = commandReplica();
	assert.throws(
		() =>
			createReplicaCommandRuntime(
				harness.replica,
				{ dispatch: () => Promise.reject(new Error('unused')) },
				{ change: artifact() },
				{ status: STATUS }
			),
		/requires transport.status/
	);
});

test('disposing aborts an in-flight generated status read', async () => {
	const harness = commandReplica();
	const statusResult = deferred();
	let metadata;
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				metadata = commandMetadata(request);
				return Promise.resolve(envelope(request, { command: metadata }));
			},
			status: () => statusResult.promise
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'accepted' },
		{ commandId: COMMAND_A }
	);
	const status = receipt.status();
	runtime.dispose();
	await assert.rejects(status, { code: 'REPLICA_COMMAND_DISPOSED' });
	assert.equal(harness.layer(COMMAND_A), undefined);
});

test('authority invalidation aborts an in-flight generated status read', async () => {
	const harness = commandReplica();
	const statusResult = deferred();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) => Promise.resolve(envelope(request)),
			status: () => statusResult.promise
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'accepted' },
		{ commandId: COMMAND_A }
	);
	const status = receipt.status();
	harness.replica.invalidateAuthorization();
	await assert.rejects(status, {
		code: 'REPLICA_COMMAND_SCOPE_INVALIDATED'
	});
	runtime.dispose();
});

test('a throwing background reporter cannot reject successful command work', async () => {
	const harness = commandReplica({
		refresh: () => Promise.reject(new Error('refresh failed'))
	});
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(envelope(request, { obligations: 0 }))
		},
		{ change: artifact() },
		{
			onBackgroundError() {
				throw new Error('reporter failed');
			}
		}
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'accepted' },
		{ commandId: COMMAND_A }
	);
	assert.equal(receipt.state, 'succeeded_pending_projection');
	await tick();
	runtime.dispose();
});

test('dotted generated names become deeply frozen command namespaces', () => {
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{ dispatch: () => Promise.reject(new Error('unused')) },
		{
			'todos.create': artifact({ name: 'todos.create' }),
			'todos.admin.remove': artifact({
				name: 'todos.admin.remove',
				operation: 'delete'
			})
		}
	);
	assert.equal(typeof runtime.commands.todos.create, 'function');
	assert.equal(typeof runtime.commands.todos.admin.remove, 'function');
	assert.equal(Object.isFrozen(runtime.commands.todos.admin), true);
	assert.equal(Object.isFrozen(runtime.commands.todos), true);
	runtime.dispose();
});

test('generated command namespaces reject prefix collisions', () => {
	const harness = commandReplica();
	assert.throws(() =>
		createReplicaCommandRuntime(
			harness.replica,
			{ dispatch: () => Promise.reject(new Error('unused')) },
			{
				todos: artifact({ name: 'todos' }),
				'todos.create': artifact({ name: 'todos.create' })
			}
		)
	);
});

test('post-dispatch protocol failure retains recovery while rolling back its layer', async () => {
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(
					envelope(request, {
						command: commandMetadata(request, {
							bindingId: `pb1:sha256:${'9'.repeat(64)}`
						})
					})
				),
			status: () => Promise.reject(new Error('unused'))
		},
		{ change: artifact() },
		{ status: STATUS }
	);
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		(error) =>
			error.code === 'REPLICA_COMMAND_PROTOCOL_INVALID' &&
			typeof error.recovery?.status === 'function'
	);
	assert.equal(harness.layer(COMMAND_A), undefined);
	runtime.dispose();
});

for (const state of ['projection_failed', 'expired']) {
	test(`${state} dispatch rolls back optimism and requests canonical recovery`, async () => {
		const harness = commandReplica();
		const runtime = createReplicaCommandRuntime(
			harness.replica,
			{
				dispatch: (request) =>
					Promise.resolve(envelope(request, { state }))
			},
			{ change: artifact() }
		);
		await assert.rejects(
			runtime.commands.change(
				{ id: 'todo-1', title: 'preview' },
				{ commandId: COMMAND_A }
			),
			{ code: 'REPLICA_COMMAND_PROJECTION_FAILED' }
		);
		assert.equal(harness.layer(COMMAND_A), undefined);
		assert.equal(harness.revalidations.length, 1);
		runtime.dispose();
	});
}

test('GraphQL errors attached to a successful command receipt fail closed', async () => {
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(
					envelope(request, {
						errors: [{ message: 'unexpected resolver error' }]
					})
				)
		},
		{ change: artifact() }
	);
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		{ code: 'REPLICA_COMMAND_PROTOCOL_INVALID' }
	);
	assert.equal(harness.layer(COMMAND_A), undefined);
	runtime.dispose();
});

test('malformed command output rolls back its optimistic layer', async () => {
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(envelope(request, { data: { changeTodo: null } }))
		},
		{ change: artifact() }
	);
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		{ code: 'REPLICA_COMMAND_PROTOCOL_INVALID' }
	);
	assert.equal(harness.layer(COMMAND_A), undefined);
	runtime.dispose();
});

test('onSucceeded failures are reported without changing a valid receipt', async () => {
	const harness = commandReplica();
	const reported = [];
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{ dispatch: (request) => Promise.resolve(envelope(request)) },
		{ change: artifact() },
		{ onBackgroundError: (error) => reported.push(error) }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'accepted' },
		{
			commandId: COMMAND_A,
			onSucceeded() {
				throw new Error('observer failed');
			}
		}
	);
	assert.equal(receipt.commandId, COMMAND_A);
	assert.equal(reported.length, 1);
	runtime.dispose();
});

test('disposing an accepted command rejects its causal lifecycle and layer', async () => {
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{ dispatch: (request) => Promise.resolve(envelope(request)) },
		{ change: artifact() }
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'accepted' },
		{ commandId: COMMAND_A }
	);
	const projected = assert.rejects(receipt.projected, {
		code: 'REPLICA_COMMAND_DISPOSED'
	});
	runtime.dispose();
	await projected;
	assert.equal(harness.layer(COMMAND_A), undefined);
});

test('commands fail before optimism when no authoritative scope is available', async () => {
	const harness = commandReplica({ scoped: false });
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{ dispatch: () => Promise.reject(new Error('must not dispatch')) },
		{ change: artifact() }
	);
	await assert.rejects(
		runtime.commands.change(
			{ id: 'todo-1', title: 'preview' },
			{ commandId: COMMAND_A }
		),
		{ code: 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE' }
	);
	assert.deepEqual(harness.layerEvents(COMMAND_A), []);
	runtime.dispose();
});

test('Atomic direct path normalizes a new record with its generated model identity', async () => {
	const { harness, runtime } = await directProjectionRuntime();
	assert.deepEqual(harness.stored('todo-1'), {
		__typename: TodoModel.id,
		id: 'todo-1',
		title: 'canonical'
	});
	runtime.dispose();
});

for (const scenario of ['older-row', 'newer-row', 'newer-tombstone']) {
	test(`Atomic direct path fences ${scenario}`, async () => {
		const { harness, runtime } = await directProjectionRuntime();
		writeBase(harness.replica, (writer) => {
			if (scenario === 'newer-tombstone') {
				writer.tombstoneRecord(TodoModel, ['todo-1'], '3');
				return;
			}
			writer.writeRecord(
				TodoModel,
				['todo-1'],
				scenario === 'older-row' ? '1' : '3',
				{ fields: { id: 'todo-1', title: scenario } }
			);
		});
		const stored = harness.stored('todo-1');
		if (scenario === 'older-row') {
			assert.equal(stored.title, 'canonical');
		} else if (scenario === 'newer-row') {
			assert.equal(stored.title, 'newer-row');
		} else {
			assert.equal(stored, undefined);
			assert.equal(harness.replica.inspectRecord(TodoModel, 'todo-1'), undefined);
		}
		runtime.dispose();
	});
}

test('Atomic with portable preview IR does not require an eventual projection-delta response', async () => {
	// Direct commands may export the same mutation program for `.applies`
	// previews. The response still seals via confirmDirectProjection only —
	// no async projection-delta envelope.
	const harness = commandReplica();
	const directWithPreview = Object.freeze({
		...artifact({
			name: 'todo.project',
			consistency: COMMAND_CONSISTENCY.ATOMIC,
			modeled: true,
			directProjection: Object.freeze({
				topology: Object.freeze({
					version: 1,
					name: 'todos',
					digest: HASH_D
				}),
				model: TodoModel.id,
				identityFields: TodoModel.identityFields
			})
		}),
		output: Object.freeze({
			kind: 'object',
			definition: Object.freeze({
				name: TodoModel.id,
				fields: Object.freeze([scalar('id', 'ID'), scalar('title')])
			})
		})
	});
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				return Promise.resolve(
					envelope(request, {
						command: {
							commandId: request.commandId,
							causationId: `cause:${request.commandId}`,
							state: 'atomic',
							consistency: COMMAND_CONSISTENCY.ATOMIC,
							expects: [],
							observations: [],
							records: [
								{
									model: TodoModel.id,
									scopeToken: 'record:todo-1',
									incarnation: '1',
									revision: '2',
									tombstone: false
								}
							]
						},
						data: {
							[request.mutationField]: {
								id: 'todo-1',
								title: 'from-handler'
							}
						}
					})
				);
			}
		},
		{ project: directWithPreview }
	);
	const receipt = await runtime.commands.project(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	assert.equal(receipt.result.title, 'from-handler');
	assert.equal((await receipt.projected).state, 'atomic');
	assert.equal(harness.record('todo-1').title, 'from-handler');
	runtime.dispose();
});

test('link obligations may name any server-selected affected model', async () => {
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(
					envelope(request, {
						operation: 'link',
						obligationModel: 'RelationshipSummary'
					})
				)
		},
		{
			change: artifact({
				name: 'todo.link',
				operation: 'link'
			})
		}
	);
	const receipt = await runtime.commands.change(
		{ id: 'todo-1', title: 'unused' },
		{ commandId: COMMAND_A }
	);
	assert.equal(
		receipt.metadata.projection.obligations[0].model,
		'RelationshipSummary'
	);
	runtime.dispose();
});

test('equivalent event arms may fan out to the same read-model mutation', async () => {
	const modeled = structuredClone(artifact());
	const event = { id: 'event-2', name: 'todo.duplicated', version: 1 };
	modeled.projection.eventSet.push(event);
	modeled.projection.capabilities.arms.push({
		...structuredClone(modeled.projection.capabilities.arms[0]),
		event,
		arm: 'todo_upsert_duplicate'
	});
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: (request) =>
				Promise.resolve(envelope(request, { actualTitle: 'actual' }))
		},
		{ change: modeled }
	);
	await runtime.commands.change(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	// The actual delta replaced the preview through the duplicated arm.
	assert.equal(harness.record('todo-1').title, 'actual');
	runtime.dispose();
});

async function directProjectionRuntime() {
	const harness = commandReplica({ rows: [] });
	const directArtifact = Object.freeze({
		...artifact({
			name: 'todo.project',
			consistency: COMMAND_CONSISTENCY.ATOMIC,
			modeled: false,
			directProjection: Object.freeze({
				topology: Object.freeze({
					version: 1,
					name: 'todos',
					digest: HASH_D
				}),
				model: TodoModel.id,
				identityFields: TodoModel.identityFields
			})
		}),
		output: Object.freeze({
			kind: 'object',
			definition: Object.freeze({
				name: TodoModel.id,
				fields: Object.freeze([scalar('id', 'ID'), scalar('title')])
			})
		})
	});
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{
			dispatch(request) {
				return Promise.resolve(
					envelope(request, {
						command: {
							commandId: request.commandId,
							causationId: `cause:${request.commandId}`,
							state: 'atomic',
							consistency: COMMAND_CONSISTENCY.ATOMIC,
							expects: [],
							observations: [],
							records: [
								{
									model: TodoModel.id,
									scopeToken: 'record:todo-1',
									incarnation: '1',
									revision: '2',
									tombstone: false
								}
							]
						},
						data: {
							[request.mutationField]: {
								id: 'todo-1',
								title: 'canonical'
							}
						}
					})
				);
			}
		},
		{ project: directArtifact }
	);
	await runtime.commands.project(
		{ id: 'todo-1', title: 'preview' },
		{ commandId: COMMAND_A }
	);
	return { harness, runtime };
}

function lazyRuntime(replica, transport, load, options) {
	return createLazyReplicaCommandRuntime(replica, transport,
		{ commands: { 'todo.upsert': { operationHash: HASH_A, hasInput: true } }, status: STATUS },
		load ?? (async () => ({ entries: { 'todo.upsert': artifact() } })), options);
}

test('lazy commands register authority before loading, share imports, and snapshot invocation inputs', async () => {
	const harness = commandReplica();
	const gate = deferred();
	let loads = 0;
	// Construction binds the catalog's surface to the replica before any
	// chunk loads: a replica bound to another surface refuses it at once.
	const admin = commandReplica({ surface: { kind: 'role', name: 'admin' } });
	assert.throws(
		() =>
			lazyRuntime(admin.replica, { status: async () => {} }, () => {
				loads++;
				return gate.promise;
			}),
		/does not match the active replica client surface/
	);
	const requests = [];
	const runtime = lazyRuntime(harness.replica, {
		dispatch: async request => { requests.push(request); return envelope(request); },
		status: async () => { throw new Error('not requested'); }
	}, () => { loads++; return gate.promise; });
	assert.equal(loads, 0);
	assert.deepEqual(runtime.pendingCommandIds(), []);
	const input = { id: 'todo-1', title: 'original' };
	const first = runtime.commands.todo.upsert(input, { commandId: COMMAND_A });
	input.title = 'edited while loading';
	const second = runtime.commands.todo.upsert({ id: 'todo-2', title: 'second' }, { commandId: COMMAND_B });
	await tick();
	assert.equal(loads, 1);
	assert.equal(requests.length, 0);
	gate.resolve({ entries: { 'todo.upsert': artifact() } });
	const receipts = await Promise.all([first, second]);
	assert.deepEqual(receipts.map(r => r.commandId), [COMMAND_A, COMMAND_B]);
	assert.equal(requests[0].variables.input.title, 'original');
	assert.equal(harness.record('todo-1').title, 'original');
	await runtime.preload();
	assert.equal(loads, 1);
	runtime.dispose();
});

for (const failure of ['scope', 'dispose', 'abort']) {
	test(`lazy commands reject ${failure} while the chunk is still loading without dispatch`, async () => {
		const harness = commandReplica();
		const gate = deferred();
		const abort = new AbortController();
		let dispatches = 0;
		const runtime = lazyRuntime(harness.replica, {
			dispatch: async request => { dispatches++; return envelope(request); }, status: async () => {}
		}, () => gate.promise);
		const pending = runtime.commands.todo.upsert({ id: 'todo-1', title: 'stale' }, { commandId: COMMAND_A, signal: abort.signal });
		if (failure === 'scope') harness.replica.invalidateAuthorization();
		if (failure === 'dispose') runtime.dispose();
		if (failure === 'abort') abort.abort();
		await assert.rejects(pending, { code: failure === 'scope' ? 'REPLICA_COMMAND_SCOPE_INVALIDATED' : failure === 'dispose' ? 'REPLICA_COMMAND_DISPOSED' : 'REPLICA_COMMAND_ABORTED' });
		assert.equal(dispatches, 0);
		gate.resolve({ entries: { 'todo.upsert': artifact() } });
		await tick();
		assert.equal(dispatches, 0);
		// No preview was applied once the chunk landed.
		assert.deepEqual(harness.layerEvents(COMMAND_A), []);
		runtime.dispose();
	});
}

test('lazy chunk failures retry without dispatch and reject mismatched inventory', async () => {
	const harness = commandReplica();
	let loads = 0;
	let dispatches = 0;
	const runtime = lazyRuntime(harness.replica, {
		dispatch: async request => { dispatches++; return envelope(request); }, status: async () => {}
	}, async () => {
		if (++loads === 1) throw new Error('chunk unavailable');
		return { entries: { 'todo.upsert': artifact() } };
	});
	await assert.rejects(runtime.preload(), /chunk unavailable/);
	await runtime.preload();
	assert.equal(loads, 2);
	assert.equal(dispatches, 0);
	runtime.dispose();
	const mismatch = lazyRuntime(harness.replica, { status: async () => {} }, async () => ({ entries: { 'todo.upsert': { ...artifact(), operationHash: HASH_D } } }));
	await assert.rejects(mismatch.preload(), /does not match its catalog/);
	mismatch.dispose();
});

test('lazy commands preserve transport retry identity, status recovery and pending IDs', async () => {
	const harness = commandReplica();
	const requests = [];
	const runtime = lazyRuntime(harness.replica, {
		dispatch(request) { requests.push(request); return Promise.reject(new Error('ambiguous')); },
		status(request) {
			return Promise.resolve(statusEnvelope(request, commandMetadata(requests[0], { state: 'rejected', projection: false })));
		}
	});
	let recovery;
	await assert.rejects(runtime.commands.todo.upsert({ id: 'todo-1', title: 'preview' }, { commandId: COMMAND_A, transportRetries: 1 }), error => {
		recovery = error.recovery;
		return error.code === 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS';
	});
	assert.equal(requests.length, 2);
	assert.equal(requests[0].variables, requests[1].variables);
	assert.deepEqual(runtime.pendingCommandIds(), [COMMAND_A]);
	assert.equal(harness.layer(COMMAND_A), 'optimistic');
	await runtime.preload();
	assert.equal((await recovery.status()).state, 'rejected');
	assert.equal(harness.record('todo-1').title, 'base');
	assert.deepEqual(runtime.pendingCommandIds(), []);
	runtime.dispose();
});

test('lazy commands recheck the reload dispatch gate after import', async () => {
	const harness = commandReplica();
	const gate = deferred();
	let reloading = false;
	let dispatches = 0;
	const runtime = lazyRuntime(harness.replica, { dispatch: async () => { dispatches++; }, status: async () => {} }, () => gate.promise,
		{ lifecycle: { assertDispatchOpen() { if (reloading) throw new Error('reload'); } } });
	const pending = runtime.commands.todo.upsert({ id: 'todo-1', title: 'preview' }, { commandId: COMMAND_A });
	reloading = true;
	gate.resolve({ entries: { 'todo.upsert': artifact() } });
	await assert.rejects(pending, { code: 'REPLICA_COMMAND_RELOADING' });
	assert.equal(dispatches, 0);
	assert.equal(harness.record('todo-1').title, 'base');
	runtime.dispose();
});

test('lazy no-input commands keep options, cancellation, command ID and callbacks in the first argument', async () => {
	const harness = commandReplica();
	const gate = deferred();
	const noInput = { ...artifact({ modeled: false, revalidate: true }), name: 'todo.ping', input: { kind: 'none' } };
	let calls = 0;
	let succeeded = 0;
	const runtime = createLazyReplicaCommandRuntime(harness.replica, {
		dispatch: async request => { calls++; assert.equal(request.commandId, COMMAND_A); return envelope(request, { command: commandReceipt({ commandId: request.commandId, causationId: `cause:${request.commandId}`, state: 'succeeded', consistency: 'eventual', expects: [], observations: [], records: [] }) }); },
		status: async () => {}
	}, { commands: { 'todo.ping': { operationHash: HASH_A, hasInput: false } }, status: STATUS }, () => gate.promise);
	const abort = new AbortController();
	const cancelled = runtime.commands.todo.ping({ signal: abort.signal, commandId: COMMAND_B });
	abort.abort();
	await assert.rejects(cancelled, { code: 'REPLICA_COMMAND_ABORTED' });
	gate.resolve({ entries: { 'todo.ping': noInput } });
	await runtime.preload();
	const receipt = await runtime.commands.todo.ping({ commandId: COMMAND_A, onSucceeded() { succeeded++; } });
	assert.equal(receipt.commandId, COMMAND_A);
	assert.equal(calls, 1);
	assert.equal(succeeded, 1);
	runtime.dispose();
});

test('calls made after preload cannot overtake earlier commands waiting for the same import', async () => {
	const harness = commandReplica();
	const gate = deferred();
	const requests = [];
	const runtime = lazyRuntime(harness.replica, {
		dispatch: async request => { requests.push(request.commandId); return envelope(request); }, status: async () => {}
	}, () => gate.promise);
	const preload = runtime.preload();
	// This continuation runs before the cold callers' import continuations.
	const warm = preload.then(() => runtime.commands.todo.upsert({ id: 'todo-3', title: 'third' }, { commandId: COMMAND_C }));
	const first = runtime.commands.todo.upsert({ id: 'todo-1', title: 'first' }, { commandId: COMMAND_A });
	const second = runtime.commands.todo.upsert({ id: 'todo-2', title: 'second' }, { commandId: COMMAND_B });
	gate.resolve({ entries: { 'todo.upsert': artifact() } });
	await Promise.all([first, second, warm]);
	assert.deepEqual(requests, [COMMAND_A, COMMAND_B, COMMAND_C]);
	runtime.dispose();
});

const ID_DEFAULT = Object.freeze({
	version: 1,
	defaults: Object.freeze([
		Object.freeze({ path: Object.freeze(['id']), generator: 'uuid_v7' })
	])
});
const UUID_V7 = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

test('a command call holds its command id and generated input before dispatch settles', async () => {
	const harness = commandReplica();
	const requests = [];
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{ dispatch: async (request) => (requests.push(request), envelope(request)) },
		{ change: Object.freeze({ ...artifact(), inputDefaults: ID_DEFAULT }) }
	);
	const call = runtime.commands.change({ title: 'drafted' });
	assert.match(call.commandId, UUID_V7);
	assert.match(call.input.id, UUID_V7);
	assert.equal(call.input.title, 'drafted');
	assert.ok(Object.isFrozen(call));
	// The preview row is keyed by the id the caller already holds.
	assert.deepEqual(
		harness.replica.inspectRecord(TodoModel, call.input.id).presentFields,
		['__typename', 'id', 'title']
	);
	const receipt = await call;
	assert.equal(receipt.commandId, call.commandId);
	assert.equal(requests[0].variables.commandId, call.commandId);
	assert.equal(requests[0].variables.input.id, call.input.id);

	// An explicit value is sent as given and never regenerated.
	const explicit = runtime.commands.change(
		{ id: 'todo-9', title: 'mine' },
		{ commandId: COMMAND_B }
	);
	assert.equal(explicit.commandId, COMMAND_B);
	assert.equal(explicit.input.id, 'todo-9');
	await explicit;
	assert.equal(requests[1].variables.input.id, 'todo-9');
	runtime.dispose();
});

test('a failed call rejects and leaves no provisional row behind', async () => {
	const harness = commandReplica();
	const runtime = createReplicaCommandRuntime(
		harness.replica,
		{ dispatch: async () => ({ status: 503, errors: [{ message: 'down' }] }) },
		{ change: Object.freeze({ ...artifact(), inputDefaults: ID_DEFAULT }) }
	);
	const call = runtime.commands.change({ title: 'doomed' });
	assert.ok(harness.layer(call.commandId), 'the preview exists while in flight');
	assert.ok(harness.replica.inspectRecord(TodoModel, call.input.id));
	await assert.rejects(call);
	assert.equal(harness.layer(call.commandId), undefined);
	assert.equal(harness.replica.inspectRecord(TodoModel, call.input.id), undefined);
	runtime.dispose();
});

test('lazy commands generate catalog defaults before their code loads', async () => {
	const harness = commandReplica();
	const gate = deferred();
	const requests = [];
	const runtime = createLazyReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: async (request) => (requests.push(request), envelope(request)),
			status: async () => { throw new Error('not requested'); }
		},
		{
			commands: {
				'todo.upsert': {
					operationHash: HASH_A,
					hasInput: true,
					inputDefaults: ID_DEFAULT.defaults
				}
			},
			status: STATUS
		},
		() => gate.promise
	);
	const call = runtime.commands.todo.upsert({ title: 'early' });
	assert.match(call.commandId, UUID_V7);
	assert.match(call.input.id, UUID_V7);
	gate.resolve({
		entries: {
			'todo.upsert': Object.freeze({ ...artifact(), inputDefaults: ID_DEFAULT })
		}
	});
	await call;
	assert.equal(requests[0].variables.commandId, call.commandId);
	assert.equal(requests[0].variables.input.id, call.input.id);
	runtime.dispose();
});

test('lazy catalog defaults must match the loaded command', async () => {
	const harness = commandReplica();
	const runtime = createLazyReplicaCommandRuntime(
		harness.replica,
		{
			dispatch: async () => { throw new Error('not dispatched'); },
			status: async () => { throw new Error('not requested'); }
		},
		{
			commands: {
				'todo.upsert': {
					operationHash: HASH_A,
					hasInput: true,
					inputDefaults: ID_DEFAULT.defaults
				}
			},
			status: STATUS
		},
		async () => ({ entries: { 'todo.upsert': artifact() } })
	);
	await assert.rejects(runtime.preload(), /does not match its catalog/);
	runtime.dispose();
});
