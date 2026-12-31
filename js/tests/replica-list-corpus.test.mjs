import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';

import {
	createReplicaIndexMaintenanceRegistry,
	replicaIndexKey,
	replicaRecordKey
} from '../dist/replica/index.js';

// What one changed row does to a list the client holds, as SQL answers it.
// `tests/graphql/graphql_compile/list_corpus.rs` generates the file from
// SQLite and Postgres and says what a case holds.
const corpus = JSON.parse(
	await readFile(
		new URL('../../tests/fixtures/client-list-corpus.json', import.meta.url),
		'utf8'
	)
);

const MODEL = Object.freeze({ id: 'ListRow', identityFields: Object.freeze(['id']) });
const TABLE = 'list_rows';
const ID = corpus.fields.find(({ field }) => field === 'id');
const NO_VARIABLES = {
	version: 2,
	limits: { maxDepth: 8, maxBoolWidth: 256, maxInList: 1_000 },
	variables: {},
	defaults: {},
	inputs: {}
};

const literal = (value) => ({ kind: 'literal', value });
const orderField = ({ field, scalar, codec, nullable }) => ({
	field,
	scalar,
	codec,
	nullable
});
const recordKey = (id) => replicaRecordKey(MODEL, { id });
const record = (row) => ({ key: recordKey(row.id), model: MODEL.id, fields: row });
const records = new Map(corpus.records.map((row) => [row.id, row]));

/** The artifact the client compiler emits for the case's query. */
function operation(entry) {
	const given = Object.entries({
		where: entry.where,
		order_by: entry.orderBy,
		limit: entry.limit,
		offset: entry.offset
	}).filter(([, value]) => value !== undefined);
	return {
		id: 'ListRows',
		document: `query ListRows { ${TABLE} { id } }`,
		protocol: {
			version: 1,
			schemaHash: `sha256:${'1'.repeat(64)}`,
			surface: { kind: 'role', name: 'user' },
			operation: 'ListRows',
			trustedPresets: corpus.claims.map(({ name, codec }) => ({ name, codec }))
		},
		variableCodec: NO_VARIABLES,
		roots: [
			{
				responseKey: TABLE,
				field: TABLE,
				cardinality: 'many',
				nullable: false,
				arguments: Object.fromEntries(
					given.map(([name, value]) => [name, literal(value)])
				),
				dependencies: [TABLE],
				coverage: {
					kind: 'offset',
					offsetArgument: 'offset',
					limitArgument: 'limit',
					defaultLimit: corpus.pagination.default_limit,
					maxLimit: corpus.pagination.max_limit
				},
				filter: {
					...(entry.where === undefined ? {} : { input: literal(entry.where) }),
					fields: corpus.fields,
					relationships: [],
					rowPolicy:
						entry.rowPolicy === undefined
							? { kind: 'unrestricted' }
							: { kind: 'predicate', expression: entry.rowPolicy }
				},
				order: {
					input: literal(entry.orderBy),
					fields: corpus.fields.map(orderField),
					tieBreakers: [orderField(ID)]
				},
				pagination: {
					kind: 'offset',
					insert: 'local',
					delete: 'local',
					reorder: 'local',
					stableUpdate: 'local'
				},
				selection: {
					typename: MODEL.id,
					storage: {
						kind: 'normalized',
						model: MODEL.id,
						identityFields: MODEL.identityFields
					},
					members: corpus.fields.map(({ field, codec, nullable }) => ({
						kind: 'scalar',
						responseKey: field,
						field,
						codec,
						nullable
					}))
				}
			}
		]
	};
}

/** The changed row's id, and the row as the change leaves it. */
function changed({ insert, update, delete: deleted }) {
	const row = insert ?? (update && { ...records.get(update.id), ...update });
	return { id: row?.id ?? deleted, row };
}

/**
 * The ids the replica lists after the change, or `undefined` when it marks
 * the list as needing a server result. It holds the rows of `known`.
 */
function maintain(entry, before, known, { layers, holds }) {
	const registry = createReplicaIndexMaintenanceRegistry();
	registry.registerOperation(operation(entry), {});
	const limit = entry.limit ?? corpus.pagination.default_limit;
	const offset = entry.offset ?? 0;
	const argumentsValue = {
		...(entry.where === undefined ? {} : { where: entry.where }),
		order_by: entry.orderBy,
		limit,
		offset
	};
	const index = {
		key: replicaIndexKey({ field: TABLE, arguments: argumentsValue }),
		records: before.map(recordKey),
		complete: true,
		metadata: {
			field: TABLE,
			arguments: argumentsValue,
			coverage: { kind: 'offset', offset, limit, returned: before.length },
			dependencies: [TABLE]
		}
	};
	const held = new Map(known.map((row) => [recordKey(row.id), record(row)]));
	const [decision, ...others] = registry.evaluate(
		{
			record: (key) => held.get(key),
			index: (key) => {
				assert.equal(key, index.key, 'the query names its list');
				return index;
			},
			indexes: () => [index]
		},
		layers ?? [],
		corpus.claims,
		holds && new Map([[index.key, holds]])
	);
	assert.deepEqual(others, []);
	if (decision?.kind === 'stale') return undefined;
	const ids = new Map([...held.values()].map(({ key, fields }) => [key, fields.id]));
	for (const { changes } of layers ?? []) {
		for (const { key, fields } of changes) if (fields) ids.set(key, fields.id);
	}
	return decision?.kind === 'write'
		? decision.records.map((key) => ids.get(key))
		: before;
}

/** What the replica makes of the change, for each cache it may hold. */
function answers(entry, lists) {
	const { id, row } = changed(entry.change);
	const change = {
		model: MODEL.id,
		key: recordKey(id),
		...(row === undefined ? { kind: 'delete' } : { kind: 'upsert', fields: row })
	};
	const layers = [{ id: 'change', changes: [change] }];
	const listed = lists.before.map((key) => records.get(key));
	const old = records.get(id);
	// A row the list does not show may be known from another query.
	const caches =
		old === undefined || listed.includes(old) ? [listed] : [listed, [...listed, old]];
	return caches.map((known) => maintain(entry, lists.before, known, { layers }));
}

/**
 * The same row once its command is confirmed and the list lags behind: where
 * the replica puts it, or `undefined` when it leaves the list as it was.
 */
function placed(entry, lists) {
	const { id, row } = changed(entry.change);
	if (row === undefined || lists.before.includes(id)) return undefined;
	const old = records.get(id);
	const listed = lists.before.map((key) => records.get(key));
	const after = maintain(entry, lists.before, [...listed, row], {
		holds: [{ model: MODEL.id, key: recordKey(id), ...(old && { before: old }) }]
	});
	return after.includes(id) ? after : undefined;
}

for (const entry of corpus.cases) {
	for (const [backend, lists] of [
		[entry.postgres ? 'SQLite' : 'SQL', entry],
		['Postgres', entry.postgres]
	]) {
		if (lists === undefined) continue;
		test(`list corpus: ${entry.name} (${backend})`, () => {
			for (const after of [...answers(entry, lists), placed(entry, lists)]) {
				if (after === undefined) continue;
				assert.equal(
					lists.ask,
					undefined,
					`the replica answered ${JSON.stringify(after)}, and only the server can`
				);
				assert.deepEqual(after, lists.after);
			}
		});
	}
}

test('list corpus: the replica answers some of every kind of change', (t) => {
	// A client that always asks the server would pass every case above.
	for (const kind of ['insert', 'update', 'delete']) {
		const all = corpus.cases
			.filter(({ ask, change }) => ask === undefined && kind in change)
			.flatMap((entry) => answers(entry, entry));
		const answered = all.filter((after) => after !== undefined).length;
		t.diagnostic(`${kind}: ${answered} of ${all.length} decided without the server`);
		assert.ok(answered * 4 > all.length, `${kind}: only ${answered} of ${all.length}`);
	}
});
