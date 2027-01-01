/**
 * Generated-shape command artifacts, a scripted command transport and the
 * receipts a server returns, so replica tests can drive the package-private
 * replica handshake through the public `createReplicaCommandRuntime`.
 *
 * Every artifact upserts one string field (`field`, default `title`) of one
 * record of `model`, keyed by `input.id`. The replica must already hold an
 * authoritative scope whose schema hash equals the artifact's.
 */
import { createReplicaCommandRuntime } from '../../dist/replica/index.js';
import { COMMAND_CONSISTENCY } from './command-protocol.mjs';

export const COMMAND_SCHEMA_HASH = `sha256:${'5'.repeat(64)}`;
export const COMMAND_PROTOCOL_HASH = `sha256:${'6'.repeat(64)}`;
const OPERATION_HASH = `sha256:${'7'.repeat(64)}`;
const TOPOLOGY_DIGEST = `sha256:${'8'.repeat(64)}`;
const PROGRAM = `pp1:sha256:${'1'.repeat(64)}`;
const BINDING = `pb1:sha256:${'2'.repeat(64)}`;
const USER = Object.freeze({ kind: 'role', name: 'user' });
const unit = Object.freeze({ kind: 'unit' });

/** A server-issued opaque protocol token, as projection deltas require. */
export function protocolToken(purpose, byte) {
	return `v1.${purpose}.${Buffer.alloc(32, byte).toString('base64url')}`;
}

/** Delta identities carry the cache scope, so Eventual tests use a token scope. */
export const TOKEN_CACHE_SCOPE = protocolToken('cache-scope', 1);
const EXPECTATION = protocolToken('projection-obligation', 3);

/** Command ids are UUIDv7; `n` keeps them distinct and ordered. */
export function commandId(n) {
	return `018f47de-3d2a-7abc-8abc-${String(n).padStart(12, '0')}`;
}

const scalar = (name, typeName = 'String', codec = 'string') =>
	Object.freeze({
		name,
		typeName,
		codec,
		nullable: false,
		list: false,
		itemNullable: false
	});

function recordScope(model, value) {
	return Object.freeze({
		partition: unit,
		model: model.id,
		key: Object.freeze([Object.freeze({ ordinal: 0, field: 'id', value })])
	});
}

function projection(model, fields) {
	const names = Object.freeze(Object.keys(fields).sort());
	const event = Object.freeze({ id: 'event-1', name: 'record.changed', version: 1 });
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
					arm: 'record_upsert',
					partition: unit,
					mutations: Object.freeze([
						Object.freeze({
							kind: 'record',
							model: model.id,
							key: Object.freeze(['id']),
							fields: names,
							replace: names,
							upsert: true,
							patch: false,
							delete: false
						})
					])
				})
			])
		}),
		preview: Object.freeze({
			version: 1,
			occurrences: Object.freeze([Object.freeze({ ordinal: 0, event })]),
			operations: Object.freeze([
				Object.freeze({
					occurrence_ordinal: 0,
					projection_refs: Object.freeze([0]),
					mutation: Object.freeze({
						op: 'upsert',
						scope: recordScope(
							model,
							Object.freeze({ kind: 'input', path: Object.freeze(['id']) })
						),
						fields: Object.freeze(
							names.map((field) => Object.freeze({ field, value: fields[field] }))
						),
						replace: names
					})
				})
			]),
			recoveries: Object.freeze([])
		}),
		fallback: 'revalidate'
	});
}

/**
 * An Eventual command whose preview upserts `field` from `input[field]`
 * (or from `previewValue`, e.g. a trusted preset), or an Atomic command
 * (`atomic: true`) that seals the returned row through the direct path and
 * previews nothing unless `preview` is set. `more` names further fields of both.
 */
export function commandArtifact({
	model,
	name,
	field = 'title',
	more = [],
	atomic = false,
	preview = !atomic,
	previewValue = Object.freeze({ kind: 'input', path: Object.freeze([field]) }),
	schemaHash = COMMAND_SCHEMA_HASH,
	protocolHash = COMMAND_PROTOCOL_HASH,
	surface = USER,
	trustedPresets = Object.freeze([]),
	dependencies = Object.freeze(['todos'])
}) {
	const fields = Object.freeze([
		scalar('id', 'ID'),
		...[field, ...more].map((other) => scalar(other))
	]);
	const input = (other) => Object.freeze({ kind: 'input', path: Object.freeze([other]) });
	const mutationField = name?.replace('.', '_') ?? 'changeRecord';
	return Object.freeze({
		version: 2,
		name: name ?? (atomic ? 'record.seal' : 'record.change'),
		mutationField,
		document:
			`mutation Client_${mutationField}($commandId: ID!, $input: RecordInput!) { ${mutationField}(commandId: $commandId, input: $input) { id } }`,
		operationHash: OPERATION_HASH,
		protocol: Object.freeze({
			version: 1,
			schemaHash,
			protocolHash,
			surface,
			operation: OPERATION_HASH,
			trustedPresets
		}),
		// The surface presets this command reads (here: all of them).
		...(trustedPresets.length === 0 ? {} : { trustedPresets }),
		input: Object.freeze({
			kind: 'object',
			definition: Object.freeze({ name: 'RecordInput', fields })
		}),
		output: Object.freeze({
			kind: 'object',
			definition: Object.freeze({ name: model.id, fields })
		}),
		consistency: atomic ? COMMAND_CONSISTENCY.ATOMIC : COMMAND_CONSISTENCY.EVENTUAL,
		...(preview
			? {
					projection: projection(model, {
						[field]: previewValue,
						...Object.fromEntries(more.map((other) => [other, input(other)]))
					})
				}
			: {}),
		...(atomic
			? {
					directProjection: Object.freeze({
						topology: Object.freeze({
							version: 1,
							name: 'records',
							digest: TOPOLOGY_DIGEST
						}),
						model: model.id,
						identityFields: model.identityFields
					})
				}
			: {}),
		revalidation: Object.freeze({
			version: 1,
			required: false,
			dependencies,
			models: Object.freeze([model.id]),
			relationships: Object.freeze([])
		})
	});
}

/** A server that never answers; the request fails only when aborted. */
function unanswered(request) {
	return new Promise((_resolve, reject) => {
		request.signal?.addEventListener('abort', () => reject(request.signal.reason), {
			once: true
		});
	});
}

/**
 * A runtime over `replica` whose transport records each request and answers
 * it with `respond(request)` (a value or a promise; default: never answers).
 */
export function commandRuntime(replica, artifact, respond = unanswered) {
	const requests = [];
	const runtime = createReplicaCommandRuntime(
		replica,
		{
			dispatch(request) {
				requests.push(request);
				return Promise.resolve().then(() => respond(request));
			}
		},
		{ run: artifact }
	);
	return { runtime, requests, run: runtime.commands.run };
}

function envelope(request, scope, command, data) {
	return {
		status: 200,
		data: { [request.mutationField]: data },
		extensions: {
			distributed: {
				protocolVersion: 1,
				schemaHash: scope.schemaHash,
				authorizationGeneration: scope.authorizationGeneration,
				cacheScope: scope.cacheScope,
				operation: request.operationHash,
				trustedPresets: [],
				command
			}
		}
	};
}

/**
 * The Atomic receipt: the server committed the returned row at `revision`
 * under the record scope `scopeToken`.
 */
export function atomicResponse(
	request,
	scope,
	{ model, scopeToken, revision, incarnation = '1', row = request.variables.input }
) {
	return envelope(
		request,
		scope,
		{
			commandId: request.commandId,
			causationId: `cause:${request.commandId}`,
			state: 'atomic',
			consistency: COMMAND_CONSISTENCY.ATOMIC,
			expects: [],
			observations: [],
			records: [
				{ model: model.id, scopeToken, incarnation, revision, tombstone: false }
			]
		},
		row
	);
}

/**
 * The Eventual receipt: accepted, pending projection, with the server's
 * actual delta upserting `fields` (`field` = `value`) and one projection
 * obligation (`expectation`) that a later frame observation proves.
 */
export function eventualResponse(
	request,
	scope,
	{
		model,
		field = 'title',
		value = request.variables.input[field],
		fields = { [field]: value },
		expectation = EXPECTATION,
		surface = USER,
		protocolHash = COMMAND_PROTOCOL_HASH
	}
) {
	const causationId = `cause:${request.commandId}`;
	return envelope(
		request,
		scope,
		{
			commandId: request.commandId,
			causationId,
			state: 'succeeded_pending_projection',
			consistency: COMMAND_CONSISTENCY.EVENTUAL,
			expects: [{ projection: PROGRAM, model: model.id, scopeToken: expectation }],
			observations: [],
			records: [],
			projection: {
				wireVersion: 1,
				issuedAtUnixMs: Date.now() - 1_000,
				expiresAtUnixMs: Date.now() + 60_000,
				delta: {
					wire_version: 1,
					identity: {
						manifest_version: 2,
						client_protocol_version: 1,
						surface,
						schema_fingerprint: scope.schemaHash,
						protocol_fingerprint: protocolHash,
						authorization_generation: scope.authorizationGeneration,
						cache_scope_token: scope.cacheScope,
						command_causation_id: causationId
					},
					projections: [
						{
							program_id: PROGRAM,
							binding_id: BINDING,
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
					operations: [
						{
							occurrence_ordinal: 0,
							projection_refs: [0],
							mutation: {
								op: 'upsert',
								scope: recordScope(model, {
									type: 'string',
									value: request.variables.input.id
								}),
								fields: Object.entries(fields)
									.sort(([one], [other]) => (one < other ? -1 : 1))
									.map(([field, value]) => ({ field, value: { type: 'string', value } })),
								replace: Object.keys(fields).sort()
							}
						}
					]
				},
				lifecycleProofs: [{ projectionRef: 0, token: protocolToken('projection-lifecycle', 2) }],
				obligations: [
					{ projectionRef: 0, model: model.id, scopeToken: expectation }
				],
				revalidate: false
			}
		},
		{ id: request.variables.input.id, ...fields }
	);
}

/** The causal observation a frame carries once it projected the command. */
export function projectionObservation(request, model, expectation = EXPECTATION) {
	return {
		causationId: `cause:${request.commandId}`,
		projection: PROGRAM,
		model: model.id,
		scopeToken: expectation
	};
}
