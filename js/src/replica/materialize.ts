import type { CacheIndex, CacheReader, SparseRecordMeta } from '../internal/cache-engine.js';
import { deepEqual } from '../lib/deep-equal.js';
import { compareDistributedDecimal } from '../protocol.js';
import type { GraphqlVariables } from '../types.js';
import { replicaIndexKey, resolveArguments } from './identity/keys.js';
import {
	ownField,
	runtimeRoot,
	type RuntimeObjectBranch,
	type RuntimeObjectSelection,
	type RuntimeRootSelection
} from './selection.js';
import type {
	ReplicaOperationArtifact,
	ReplicaPendingRows,
	ReplicaSparse
} from './types.js';

export type MaterializedReplicaResult<TData> = {
	readonly data: ReplicaSparse<TData>;
	readonly complete: boolean;
	readonly stale: boolean;
	/** Result objects that exist only through an unsettled command. */
	readonly pending: ReplicaPendingRows;
	readonly identitySignature: string;
};

const NO_PENDING_ROWS: ReplicaPendingRows = Object.freeze({
	size: 0,
	has: () => false
});

function pendingRows(rows: WeakSet<object>, size: number): ReplicaPendingRows {
	if (size === 0) return NO_PENDING_ROWS;
	return Object.freeze({
		size,
		has: (row: unknown) =>
			row !== null && typeof row === 'object' && rows.has(row)
	});
}

/** Collects the provisional objects of one materialization. */
type PendingCollector = { readonly rows: WeakSet<object>; size: number };

type MaterializedObject = {
	value?: Readonly<Record<string, unknown>>;
	complete: boolean;
	stale: boolean;
	identitySignature: string;
};

type MaterializedBranch = {
	value?: unknown;
	present: boolean;
	complete: boolean;
	stale: boolean;
	identitySignature: string;
};

type RuntimeBranchSelection = RuntimeRootSelection | RuntimeObjectBranch;

export function materializeReplicaOperation<
	TData,
	TVariables extends GraphqlVariables
>(
	reader: CacheReader,
	artifact: ReplicaOperationArtifact<TData, TVariables>,
	variables: TVariables
): MaterializedReplicaResult<TData> {
	const output: Record<string, unknown> = {};
	let complete = true;
	let stale = false;
	const signatures: string[] = [];
	const pending: PendingCollector = { rows: new WeakSet(), size: 0 };
	for (const artifactRoot of artifact.roots) {
		const root = runtimeRoot(artifactRoot);
		const argumentsValue = resolveArguments(root.arguments, variables, root.coverage);
		const indexKey = replicaIndexKey({ field: root.field, arguments: argumentsValue });
		const ownKey = replicaIndexKey({
			field: ownField(artifact.id, root.field),
			arguments: argumentsValue
		});
		const index = reader.index(indexKey);
		const branch = materializeList(
			reader,
			artifact.id,
			root,
			index,
			reader.index(ownKey),
			variables,
			pending
		);
		if (branch.present) {
			defineOutputValue(output, root.responseKey, branch.value);
		}
		complete &&= branch.complete;
		stale ||= branch.stale;
		signatures.push(`${indexKey}:${branch.identitySignature}`);
	}
	return Object.freeze({
		data: Object.freeze(output) as ReplicaSparse<TData>,
		complete,
		stale,
		pending: pendingRows(pending.rows, pending.size),
		identitySignature: signatures.join('|')
	});
}

/**
 * A list of which the rows have no identity has those of the operation that wrote it
 * last. If they lack something that is selected here, it is shown as this operation had
 * it itself, in `own`: stale, if the list has been written since with other rows.
 */
function materializeList(
	reader: CacheReader,
	artifactId: string,
	selection: RuntimeBranchSelection,
	index: CacheIndex | undefined,
	own: CacheIndex | undefined,
	variables: GraphqlVariables,
	pending: PendingCollector
): MaterializedBranch {
	const branch = materializeBranch(reader, artifactId, selection, index, variables, pending);
	if (branch.complete || own === undefined) return branch;
	const rows = materializeBranch(reader, artifactId, selection, own, variables, pending);
	if (!rows.complete) return branch;
	const later =
		index !== undefined &&
		compareDistributedDecimal(index.staleRevision ?? index.revision, own.revision) > 0;
	return {
		...rows,
		stale: rows.stale || (later && (branch.stale || !agree(reader, selection.selection, index, own)))
	};
}

/** Whether two lists have as many rows, and the same in each field that both have. */
function agree(
	reader: CacheReader,
	selection: RuntimeObjectSelection,
	{ records }: CacheIndex,
	own: CacheIndex
): boolean {
	return (
		records.length === own.records.length &&
		records.every((key, at) =>
			selection.members.every((member) => {
				if (member.kind !== 'scalar') return true;
				const value = reader.field(key, member.field);
				const mine = reader.field(own.records[at]!, member.field);
				return !value.present || !mine.present || deepEqual(value.value, mine.value);
			})
		)
	);
}

function materializeBranch(
	reader: CacheReader,
	artifactId: string,
	selection: RuntimeBranchSelection,
	index: CacheIndex | undefined,
	variables: GraphqlVariables,
	pending: PendingCollector
): MaterializedBranch {
	if (!index || !index.metadata) {
		return {
			present: false,
			complete: false,
			stale: false,
			identitySignature: 'missing-index'
		};
	}
	const stale = index.metadata.staleReason !== undefined;
	/*
	 * Completeness and freshness are independent. A stale complete index still
	 * has a structurally materializable result and remains visible during
	 * stale-while-revalidate. Partial/lifecycle-invalidated indexes explicitly
	 * carry `complete=false` and remain sparse.
	 */
	const indexComplete = index.complete;
	if (index.metadata.nullValue) {
		return {
			value: null,
			present: true,
			complete: indexComplete && selection.nullable,
			stale,
			identitySignature: `null:${index.metadata.staleReason ?? ''}`
		};
	}

	if (selection.cardinality === 'one') {
		const key = index.records[0];
		if (key === undefined) {
			// Empty relationship edge: null when the selection allows it.
			if (selection.nullable) {
				return {
					value: null,
					present: true,
					complete: indexComplete,
					stale,
					identitySignature: `null:${index.metadata.staleReason ?? ''}`
				};
			}
			return {
				present: false,
				complete: false,
				stale,
				identitySignature: `missing-record:${index.metadata.staleReason ?? ''}`
			};
		}
		const object = materializeObject(reader, artifactId, selection.selection, key, variables, pending);
		return {
			value: object.value,
			present: object.value !== undefined,
			complete: indexComplete && index.records.length === 1 && object.complete,
			stale: stale || object.stale,
			identitySignature: object.identitySignature
		};
	}

	const values: Readonly<Record<string, unknown>>[] = [];
	let childrenComplete = true;
	let childrenStale = false;
	const signatures: string[] = [];
	for (const key of index.records) {
		const object = materializeObject(reader, artifactId, selection.selection, key, variables, pending);
		if (object.value !== undefined) values.push(object.value);
		else childrenComplete = false;
		childrenComplete &&= object.complete;
		childrenStale ||= object.stale;
		signatures.push(object.identitySignature);
	}
	return {
		value: Object.freeze(values),
		present: true,
		complete: indexComplete && childrenComplete,
		stale: stale || childrenStale,
		identitySignature: signatures.join(',')
	};
}

function materializeObject(
	reader: CacheReader,
	artifactId: string,
	selection: RuntimeObjectSelection,
	key: string,
	variables: GraphqlVariables,
	pending: PendingCollector
): MaterializedObject {
	const record = reader.recordMeta(key);
	if (!record) {
		return {
			complete: false,
			stale: false,
			identitySignature: `${key}:missing`
		};
	}
	const output: Record<string, unknown> = {};
	let complete = true;
	let stale = false;
	const nestedSignatures: string[] = [];
	for (const member of selection.members) {
		if (member.kind !== 'scalar') continue;
		const presence = reader.field(key, member.field);
		if (!presence.present || (presence.value === null && !member.nullable)) {
			complete = false;
			continue;
		}
		stale ||= presence.stale === true;
		if (member.expose !== false) {
			defineOutputValue(output, member.responseKey, presence.value);
		}
	}

	for (const member of selection.members) {
		if (member.kind !== 'branch') continue;
		const branchResult = materializeNestedBranch(
			reader,
			artifactId,
			record,
			member,
			variables,
			pending
		);
		if (member.expose !== false && branchResult.present) {
			defineOutputValue(output, member.responseKey, branchResult.value);
		}
		complete &&= branchResult.complete;
		stale ||= branchResult.stale;
		nestedSignatures.push(`${member.field}:${branchResult.identitySignature}`);
	}

	const provisional = reader.provisional(key);
	const identitySignature = `${key}@${record.incarnation}${provisional ? '~' : ''}[${nestedSignatures.join('|')}]`;
	/*
	 * A typed result never carries a partially shaped object: an object missing
	 * a selected field (an optimistic row still waiting for a value, a record
	 * fetched by a narrower selection) is absent and its parent incomplete.
	 */
	if (!complete) return { complete, stale, identitySignature };
	const value = Object.freeze(output);
	if (provisional) {
		pending.rows.add(value);
		pending.size += 1;
	}
	return { value, complete, stale, identitySignature };
}

function materializeNestedBranch(
	reader: CacheReader,
	artifactId: string,
	parent: SparseRecordMeta,
	selection: RuntimeObjectBranch,
	variables: GraphqlVariables,
	pending: PendingCollector
): MaterializedBranch {
	const argumentsValue = resolveArguments(
		selection.arguments,
		variables,
		selection.coverage
	);
	const indexKey = replicaIndexKey({
		parent: parent.key,
		field: selection.field,
		arguments: argumentsValue
	});
	const index = reader.index(indexKey);
	if (index?.metadata?.parentIncarnation !== parent.incarnation) {
		/*
		 * Optimistic parent upserts often write the FK row before a relationship
		 * index exists. For nullable joins (e.g. ChatMessages.author), treat the
		 * missing edge as an authorized null so the parent list stays complete
		 * and visible. Required relationships still fail closed as incomplete,
		 * and so do those of a stored copy, which may never have been loaded.
		 */
		if (selection.nullable && !parent.copied) {
			return {
				value: null,
				present: true,
				complete: true,
				stale: index !== undefined,
				identitySignature: `null-missing-edge:${selection.field}`
			};
		}
		return {
			present: false,
			complete: false,
			stale: index !== undefined,
			identitySignature: `parent-incarnation-mismatch:${parent.incarnation}`
		};
	}
	const own = reader.index(
		replicaIndexKey({
			parent: parent.key,
			field: ownField(artifactId, selection.field),
			arguments: argumentsValue
		})
	);
	return materializeList(
		reader,
		artifactId,
		selection,
		index,
		own?.metadata?.parentIncarnation === parent.incarnation ? own : undefined,
		variables,
		pending
	);
}

function defineOutputValue(
	output: Record<string, unknown>,
	key: string,
	value: unknown
): void {
	Object.defineProperty(output, key, {
		value,
		enumerable: true,
		configurable: false,
		writable: false
	});
}
