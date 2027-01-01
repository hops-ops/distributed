import type { GqlError, GraphqlVariables } from '../../types.js';
import type { Pace } from '../../lib/backoff.js';
import type {
	CacheEngineSnapshot,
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
	/** Between the streams of this operation that were lost or failed. */
	streams: Pace;
	/**
	 * An answer or a frame had errors beside its data, or could not be taken in. Only an
	 * answer without any ends this: the next one may fail whatever the frames say.
	 */
	flawed?: boolean;
	/** Between the requests that the page makes by itself meanwhile. */
	requests: Pace;
	/** The next of them waits for its delay. */
	waits?: boolean;
	/** Differences that did not fit since one did: at 2, no more are asked for. */
	misfits?: number;
};

export type LiveEntry = {
	count: number;
	unsubscribe: () => void;
	active: boolean;
	protocolGeneration: number;
	/** Local fence for taking over query snapshots that preceded this stream. */
	startRevision: string;
	operationGeneration?: number;
	/** Pending reopen of this inactive entry after a failed stream. */
	retry?: unknown;
	/**
	 * Shared indexes whose independent owner disagreed with this stream's last
	 * frame. Another operation rewriting one of them reopens this stream.
	 */
	fencedIndexKeys?: ReadonlySet<string>;
	/**
	 * The server refused this stream for good, or it could not be opened. It stays
	 * registered, so that only a request for the same query begins it anew.
	 */
	refused?: boolean;
};

export type ProtocolGeneration = {
	protocolVersion: 1;
	cacheScope: DistributedOpaqueString;
	schemaHash: string;
	authorizationGeneration: string;
	user?: string;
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
	/** Local boundary after which a disposed live owner may be handed off. */
	readonly retiredAtRevision?: string;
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
	/** Local boundary after which a disposed live owner may be handed off. */
	retiredAtRevision?: string;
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
	readonly compared: boolean;
	readonly disposition?: 'equal' | 'higher' | 'lower';
	readonly indexRevision?: string;
	readonly restartAfterOwner?: boolean;
	/**
	 * Incoming indexes owned by an independent live stream or later query
	 * owner. A snapshot frame may be admitted without writing them when its
	 * membership for each is identical to the owner's.
	 */
	readonly fencedIndexKeys?: ReadonlySet<string>;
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
