import type { GqlError, GraphqlVariables } from '../../types.js';
import type {
	CacheEngineSnapshot,
	CacheIndex,
	CacheValue,
	OptimisticIndexWrite,
	OptimisticRecordWrite
} from '../../internal/cache-engine.js';
import type {
	DistributedDecimalString,
	DistributedLiveCursor,
	DistributedObservedRecord,
	DistributedOpaqueString,
	DistributedTrustedPreset
} from '../../protocol.js';
import type { ReplicaTrustedPresetDescriptor } from '../commands/types.js';
import type { ReplicaIndexMembership, ReplicaIndexMemberships } from './helpers.js';
import type {
	ReplicaIndexSemanticChange,
	ReplicaLiveState,
	ReplicaOperationArtifact,
	ReplicaValue
} from '../types.js';

export type QueryState = {
	fetching: boolean;
	errors: readonly GqlError[];
	live: ReplicaLiveState;
	/** Differences that did not fit since one did: at 2, no more are asked for. */
	misfits?: number;
	/** For which differences its stream was begun anew: what the two said, by whose. */
	doubts?: Map<string, string>;
};

/** A result of another operation that is not what a stream said last of an index. */
export type LiveDoubt = {
	readonly by: string;
	readonly other: ReplicaIndexMembership;
	/** What the stream had said; nothing before the first frame. */
	readonly before: ReplicaIndexMembership | null | undefined;
	/** The last one that came after that, its revision, and the one that the index then had. */
	readonly left:
		| {
				readonly said: ReplicaIndexMembership;
				readonly revision: string;
				readonly fence: string | undefined;
		  }
		| undefined;
};

export type LiveEntry = {
	count: number;
	unsubscribe: () => void;
	active: boolean;
	protocolGeneration: number;
	operationGeneration?: number;
	/** Consecutive failed live executions; drives the reopen backoff. */
	failures?: number;
	/** Pending reopen of this entry, whose stream failed. */
	retry?: unknown;
	/**
	 * What its stream last said of each index; `null` of one that failed. Absent
	 * until the first frame.
	 */
	said?: ReplicaIndexMemberships;
	/** What it said before that. */
	previous?: ReplicaIndexMemberships;
	/** Those indexes as it wrote them. */
	lists?: Map<string, CacheIndex>;
	/** Whether its last frame had no errors. */
	whole?: boolean;
	/** When its stream sent the last frame. */
	heardAt: number;
	/** What other results say of these indexes, and of which operation. */
	readonly others: Map<string, LiveDoubt>;
	/** Pending look at whether its stream has said the same meanwhile. */
	look?: unknown;
};

export type ProtocolGeneration = {
	protocolVersion: 1;
	cacheScope: DistributedOpaqueString;
	schemaHash: string;
	authorizationGeneration: string;
	user?: string;
	tenant?: string;
};

export type RenderedOperation = {
	readonly artifact: ReplicaOperationArtifact<unknown, GraphqlVariables>;
	readonly variables: GraphqlVariables;
};

/** An operation without a watch or retained handle, awaiting collection. */
export type RetiredOperation = RenderedOperation & {
	/** Scheduler time at which its grace period ends. */
	due: number;
	/** The result held when it retired; a later write restarts the period. */
	written: {
		readonly group: OperationProtocolGroup | undefined;
		readonly query: string | undefined;
		readonly live: string | undefined;
	};
};

export type SerializedOperationProtocolState = {
	readonly operation: string;
	readonly snapshotScope?: string;
	readonly indexClocks: readonly (readonly [
		string,
		Readonly<{ scopeToken: string; position: string }>
	])[];
	readonly indexRevision?: string;
	readonly indexKeys: readonly string[];
	readonly pathRecords: readonly (readonly [string, string])[];
	readonly cursors: readonly DistributedLiveCursor[];
};

export type SerializedOperationProtocolGroup = {
	readonly key: string;
	readonly query?: SerializedOperationProtocolState;
	readonly live?: SerializedOperationProtocolState;
	readonly active?: OperationProtocolSource;
	readonly generation: number;
};

export type ReplicaDehydratedPayloadV1 = {
	readonly cache: CacheEngineSnapshot;
	readonly operations: readonly SerializedOperationProtocolGroup[];
	readonly recordClocks: readonly (readonly [string, RecordProtocolClock])[];
	readonly anonymousRecordClocks: readonly (readonly [
		string,
		AnonymousRecordProtocolClock
	])[];
	readonly trustedPresets: readonly DistributedTrustedPreset[];
	readonly nextIndexRevision: string;
};

export type ParsedReplicaHydration = {
	readonly scope: ProtocolGeneration;
	readonly cache: CacheEngineSnapshot;
	readonly operationProtocols: Map<string, OperationProtocolGroup>;
	readonly operationGenerations: Map<string, number>;
	readonly recordClocks: Map<string, RecordProtocolClock>;
	readonly recordKeysByScope: Map<DistributedOpaqueString, string>;
	readonly anonymousRecordClocks: Map<
		DistributedOpaqueString,
		AnonymousRecordProtocolClock
	>;
	readonly trustedPresets: readonly DistributedTrustedPreset[];
	readonly nextIndexRevision: string;
};

export type RegisteredCommandAuthorityContract = {
	readonly schemaHash: string;
	readonly protocolHash: string;
	readonly surfaceIdentity: string;
	readonly trustedPresets: readonly ReplicaTrustedPresetDescriptor[];
	readonly fingerprint: string;
};

export type ReplicaArtifactBinding = {
	version: 1;
	schemaHash: string;
	surfaceIdentity?: string;
	trustedPresets?: readonly ReplicaTrustedPresetDescriptor[];
};

export type RecordProtocolClock = {
	scopeToken: DistributedOpaqueString;
	incarnation: DistributedDecimalString;
	revision: DistributedDecimalString;
	tombstone: boolean;
};

export type ProjectedRecordFence = {
	readonly fields: Readonly<Record<string, ReplicaValue>>;
	readonly clock: RecordProtocolClock;
	readonly projectionGeneration: number;
};

export type AnonymousRecordProtocolClock = {
	model: string;
	clock: RecordProtocolClock;
};

export type IndexProtocolClock = {
	scopeToken: DistributedOpaqueString;
	position: DistributedDecimalString;
};

export type OperationProtocolState = {
	operation: string;
	snapshotScope?: DistributedOpaqueString;
	indexClocks: Map<string, IndexProtocolClock>;
	indexRevision?: string;
	indexKeys: Set<string>;
	pathRecords: Map<string, string>;
	cursors: readonly DistributedLiveCursor[];
};

export type OperationProtocolSource = 'query' | 'live';

export type OperationProtocolGroup = {
	query?: OperationProtocolState;
	live?: OperationProtocolState;
	active?: OperationProtocolSource;
};

export type OptimisticReceiptState = {
	causationId: DistributedOpaqueString;
	expectations: ReadonlyMap<string, true>;
	observed: Set<string>;
	/**
	 * Per observed expectation, the row revision the projector wrote for this
	 * causation. Once the base holds every one at or past it, the layer is
	 * proven and retires.
	 */
	revisions: Map<string, DistributedObservedRecord>;
};

export type IndexDisposition = 'fresh' | 'equal' | 'higher' | 'lower' | 'incomparable';

export type SharedIndexDisposition = {
	/** By positions, if there are any, and they say so of every shared index. */
	readonly disposition?: 'higher' | 'lower';
	/**
	 * Indexes of which nothing that the server said tells whether the snapshot or
	 * what is there is the newer one. In `snapshot` mode that is every index.
	 */
	readonly unordered: ReadonlySet<string>;
};

export type CapturedReplicaOptimisticOperation =
	| {
			readonly kind: 'write-record';
			readonly write: OptimisticRecordWrite;
	  }
	| {
			readonly kind: 'tombstone-record';
			readonly key: string;
	  }
	| {
			readonly kind: 'write-index';
			readonly write: OptimisticIndexWrite;
	  }
	| {
			readonly kind: 'delete-index';
			readonly key: string;
	  };

export type CapturedReplicaOptimisticUpdate = {
	readonly operations: readonly CapturedReplicaOptimisticOperation[];
	/** The writer's record changes, then the supplied semantic changes. */
	readonly changes: readonly ReplicaIndexSemanticChange[];
	readonly context: CacheValue;
};
