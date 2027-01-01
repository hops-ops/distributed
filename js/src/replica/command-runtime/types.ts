import type {
	DistributedCommandMetadata,
	DistributedCommandState,
	DistributedProtocolEnvelope,
	DistributedRecordRevision,
	DistributedTrustedPreset
} from '../../protocol.js';
import type { GqlError } from '../../types.js';
import type {
	PrepareReplicaCommandOptions,
	ReplicaCommandArtifact,
	ReplicaPreparedCommand,
	ReplicaTrustedPresetDescriptor
} from '../commands/types.js';
import type { ReplicaDiagnosticsSink } from '../diagnostics/types.js';
import type {
	ReplicaIndexMaintenanceRegistry,
	ReplicaIndexSemanticChange
} from '../index-maintenance/types.js';
import type {
	DistributedReplica,
	ReplicaAuthoritativeScope,
	ReplicaClientSurface,
	ReplicaIdentity,
	ReplicaModelArtifact,
	ReplicaOptimisticWriter,
	ReplicaResultEnvelope,
	ReplicaValue
} from '../types.js';
import type { ReplicaPureFunction } from '../projection-delta/types.js';
import {
	replicaCommandAuthority,
	replicaCommandAwaitsFetch,
	replicaCommandCaller,
	replicaCommandFreshness,
	replicaCommandIndexMaintenance,
	replicaCommandIssuedIn,
	replicaCommandDirectProjection,
	replicaCommandLayerHeld,
	replicaCommandProjectionDelta,
	replicaCommandQueue,
	replicaCommandReadRecord,
	replicaCommandSession,
	replicaResultObservation
} from './symbols.js';

export type ReplicaCommandSurfaceContract = Readonly<{
	protocolVersion: 1;
	schemaHash: string;
	protocolHash: string;
	surface: ReplicaClientSurface;
	trustedPresets: readonly ReplicaTrustedPresetDescriptor[];
}>;

export type ReplicaCommandAuthoritySnapshot = Readonly<{
	generation: number;
	scope: ReplicaAuthoritativeScope | undefined;
	trustedPresets: readonly DistributedTrustedPreset[];
	/** Aborted by the replica when this authorization generation closes. */
	signal?: AbortSignal;
}>;

export type ReplicaCommandAuthorityRegistration = Readonly<{
	read(): ReplicaCommandAuthoritySnapshot;
	dispose(): void;
}>;

export type ReplicaResultObservationRegistration = Readonly<{
	dispose(): void;
}>;

export type ReplicaCommandDirectProjection = Readonly<{
	model: ReplicaModelArtifact;
	identity: ReplicaIdentity;
	evidence: DistributedRecordRevision;
	fields: Readonly<Record<string, ReplicaValue>>;
}>;

export type ReplicaCommandAuthorityHost = DistributedReplica & {
	readonly [replicaCommandFreshness]?: (commandId: string, plan: import('../types.js').ReplicaRevalidationPlan) => void;
	readonly [replicaCommandAuthority]?: (
		contract: ReplicaCommandSurfaceContract
	) => ReplicaCommandAuthorityRegistration;
	readonly [replicaCommandIndexMaintenance]?: (
		create: () => ReplicaIndexMaintenanceRegistry
	) => void;
	readonly [replicaResultObservation]?: (
		observer: (envelope: ReplicaResultEnvelope<unknown>) => void
	) => ReplicaResultObservationRegistration;
	readonly [replicaCommandDirectProjection]?: (
		commandId: string,
		projection: ReplicaCommandDirectProjection
	) => void;
	readonly [replicaCommandProjectionDelta]?: (
		commandId: string,
		update: (writer: ReplicaOptimisticWriter) => void,
		semanticChanges: readonly ReplicaIndexSemanticChange[]
	) => boolean;
	readonly [replicaCommandReadRecord]?: (
		model: ReplicaModelArtifact,
		identity: ReplicaIdentity
	) => Readonly<Record<string, ReplicaValue>> | undefined;
	readonly [replicaCommandAwaitsFetch]?: (
		commandId: string,
		plan: import('../types.js').ReplicaRevalidationPlan
	) => boolean;
	readonly [replicaCommandLayerHeld]?: (commandId: string) => boolean;
	readonly [replicaCommandCaller]?: (caller: ReplicaCommandCaller) => void;
	readonly [replicaCommandQueue]?: ReplicaCommandQueue | undefined;
	readonly [replicaCommandSession]?: (envelope: DistributedProtocolEnvelope) => boolean;
};

/** Issues a command by its name, as the application did before the page was loaded again. */
export type ReplicaCommandCaller = Readonly<{
	/** Rejects with `REPLICA_COMMAND_INPUT_INVALID` if there is no such command any more. */
	call(
		name: string,
		input: unknown,
		options: IssuedCommandOptions
	): Promise<unknown>;
	preload(): Promise<void>;
}>;

/** How one prepared command is sent, when its turn has come. */
export type ReplicaCommandSend = Readonly<{
	/** What it was prepared under. */
	scope: ReplicaAuthoritativeScope;
	/** Those it changes, as far as its preparation tells, by a key each. */
	rows: readonly string[];
	/** Resolves once what was dispatched before for the same rows has settled. */
	ready: Promise<unknown>;
	/** Whether one of these is kept, or waits for one that is. */
	behind: boolean;
	/** As `ready`, but for those that are kept: what is on the disk has an order of its own. */
	unkept: Promise<unknown>;
	/** This is one of those. */
	kept(): void;
	dispatch: ReplicaCommandTransport['dispatch'];
	/** The answer to a generated status read for this command, if there is one. */
	status?(): Promise<ReplicaCommandTransportResult>;
	assertDispatchOpen(): void;
	updateRequired(): void;
}>;

/** What the offline store does with the commands that are issued while it is open. */
export type ReplicaCommandQueue = Readonly<{
	/** Whom the application has opened the store for. */
	user: string;
	/**
	 * Settles as `run` does. But while a command is kept, and its preparation ends
	 * because the authority for it does, it is run again in time, with the input
	 * that was kept, and one that is not kept once. `signal` ends such a run, and
	 * `session` is the one it is for, in place of those of the `options`.
	 */
	issue<T>(
		options: IssuedCommandOptions,
		input: unknown,
		run: (input: unknown, signal?: AbortSignal, session?: ReplicaCommandSession) => Promise<T>
	): Promise<T>;
	/**
	 * Keep a prepared command, whose prediction is shown. What this returns sends it
	 * in its turn, and answers only with what settles it. `undefined`: it goes as
	 * without a store.
	 */
	keep(
		prepared: ReplicaPreparedCommand<unknown, unknown>,
		send: ReplicaCommandSend
	): ReplicaCommandTransport['dispatch'] | undefined;
}>;

export type ReplicaCommandTransportRequest = Readonly<{
	operation: 'mutation';
	/** Contract of the program that prepared this mutation. */
	contractId?: string;
	commandName: string;
	commandId: string;
	mutationField: string;
	document: string;
	operationHash: string;
	variables: Readonly<Record<string, unknown>>;
	extensions: Readonly<Record<string, unknown>>;
	signal?: AbortSignal;
}>;

export type ReplicaCommandStatusArtifact = Readonly<{
	name: string;
	document: string;
	operationHash: string;
	protocol: Readonly<{
		version: 1;
		schemaHash: string;
		protocolHash: string;
		surface: ReplicaClientSurface;
		operation: string;
		/** Exact surface union: command presets plus client-evaluable policy claims. */
		trustedPresets: readonly ReplicaTrustedPresetDescriptor[];
	}>;
}>;

export type ReplicaCommandStatusRequest = Readonly<{
	operation: 'status';
	commandId: string;
	name: string;
	document: string;
	operationHash: string;
	variables: Readonly<{ commandId: string }>;
	extensions: Readonly<Record<string, unknown>>;
	signal?: AbortSignal;
}>;

export type ReplicaCommandTransportResult = Readonly<{
	data?: Readonly<Record<string, unknown>> | null;
	errors?: readonly GqlError[];
	extensions?: unknown;
	status: number;
}>;

export interface ReplicaCommandTransport {
	/** Deferred transports report credential waits and recheck admission at each send. */
	dispatch(
		request: ReplicaCommandTransportRequest,
		onWire?: (state: 'waiting' | 'sending') => void
	): Promise<ReplicaCommandTransportResult>;
	/** Execute the exact compiler-owned command-status operation. */
	status?(
		request: ReplicaCommandStatusRequest
	): Promise<ReplicaCommandTransportResult>;
}

export type ReplicaCommandProjectedOutcome<TOutput> = Readonly<{
	commandId: string;
	state: 'atomic';
	/** Present for same-transaction Atomic<T>, absent for async facts. */
	result?: TOutput;
	metadata?: DistributedCommandMetadata;
}>;

export type ReplicaCommandStatus = Readonly<{
	commandId: string;
	state: DistributedCommandState;
	/**
	 * Durable causal evidence. The server deliberately omits it for the
	 * non-enumerating `unknown` and compact `expired` states.
	 */
	metadata?: DistributedCommandMetadata;
}>;

export type ReplicaCommandReceipt<TOutput> = Readonly<{
	commandId: string;
	state: Extract<
		DistributedCommandState,
		'succeeded' | 'succeeded_pending_projection' | 'atomic'
	>;
	/** Typed application payload returned by the generated mutation. */
	result: TOutput;
	metadata: DistributedCommandMetadata;
	/** One exact generated status read. Calls coalesce while in flight. */
	status(): Promise<ReplicaCommandStatus>;
	/**
	 * Eventual visibility awaitable. It is omitted when no finite projection
	 * contract exists and never resolves because a wall-clock timer elapsed.
	 */
	projected?: Promise<ReplicaCommandProjectedOutcome<TOutput>>;
}>;

/**
 * Stable recovery handle attached to an ambiguous dispatch error.
 *
 * `status()` never infers success from time. The original immutable prepared
 * mutation remains retained by the runtime/layer; status reports the durable
 * server outcome without manufacturing rollback or confirmation.
 */
export type ReplicaCommandRecoveryReceipt<TOutput = unknown> = Readonly<{
	commandId: string;
	status(): Promise<ReplicaCommandStatus>;
	/** Phantom slot retains the originating generated output type. */
	readonly __output?: TOutput;
}>;

export type ReplicaCommandCallOptions<TOutput> = PrepareReplicaCommandOptions &
	Readonly<{
		/**
		 * Cancels dispatch while the command outcome is unknown. After finite
		 * acceptance it instead bounds only this caller's `receipt.projected`
		 * wait; causal tracking and the optimistic layer continue independently.
		 */
		signal?: AbortSignal;
		/** Exact same prepared request retries after thrown/ambiguous transport. */
		transportRetries?: number;
		onSucceeded?: (
			receipt: ReplicaCommandReceipt<TOutput>
		) => void | Promise<void>;
	}>;

export type ReplicaCommandRuntimeErrorCode =
	| 'REPLICA_COMMAND_ABORTED'
	| 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE'
	| 'REPLICA_COMMAND_DISPOSED'
	| 'REPLICA_COMMAND_ID_IN_USE'
	| 'REPLICA_COMMAND_OUTCOME_PENDING'
	| 'REPLICA_COMMAND_PROJECTION_FAILED'
	| 'REPLICA_COMMAND_PROTOCOL_INVALID'
	| 'REPLICA_COMMAND_QUEUE_FULL'
	| 'REPLICA_COMMAND_REJECTED'
	| 'REPLICA_COMMAND_RELOADING'
	| 'REPLICA_COMMAND_SCOPE_INVALIDATED'
	| 'REPLICA_COMMAND_STATUS_UNAVAILABLE'
	| 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS';

export type AnyCommandArtifact = ReplicaCommandArtifact<unknown, unknown>;
export type CommandEntry =
	| AnyCommandArtifact
	| Readonly<{ artifact: AnyCommandArtifact }>;

export type ArtifactOf<TEntry> = TEntry extends ReplicaCommandArtifact<
	infer TInput,
	infer TOutput
>
	? ReplicaCommandArtifact<TInput, TOutput>
	: TEntry extends Readonly<{
				artifact: ReplicaCommandArtifact<infer TInput, infer TOutput>;
			}>
		? ReplicaCommandArtifact<TInput, TOutput>
		: never;

export type InputOf<TEntry> =
	ArtifactOf<TEntry> extends ReplicaCommandArtifact<infer TInput, unknown>
		? TInput
		: never;

export type OutputOf<TEntry> =
	ArtifactOf<TEntry> extends ReplicaCommandArtifact<unknown, infer TOutput>
		? TOutput
		: never;

/**
 * The input a call sends: generated defaults are always present. Generated
 * input types mark a field optional when it is nullable or has a declared
 * default, and defaults never target nullable fields.
 */
export type ReplicaCommandSentInput<TInput> = {
	readonly [TKey in keyof TInput as null extends TInput[TKey]
		? TKey
		: never]?: TInput[TKey];
} & {
	readonly [TKey in keyof TInput as null extends TInput[TKey]
		? never
		: TKey]-?: Exclude<TInput[TKey], undefined>;
};

/**
 * One command call. Awaiting it yields the receipt; its command id and the
 * input it sends (generated ids included) are known synchronously, so a page
 * can tell which optimistic row is its own before the server answers.
 */
export type ReplicaCommandCall<TInput, TOutput> = Promise<
	ReplicaCommandReceipt<TOutput>
> &
	Readonly<{
		commandId: string;
		input: [TInput] extends [void] ? undefined : ReplicaCommandSentInput<TInput>;
	}>;

export type ReplicaBoundCommand<TInput, TOutput> = [TInput] extends [void]
	? (options?: ReplicaCommandCallOptions<TOutput>) => ReplicaCommandCall<TInput, TOutput>
	: (
			input: TInput,
			options?: ReplicaCommandCallOptions<TOutput>
		) => ReplicaCommandCall<TInput, TOutput>;

export type ReplicaBoundCommandPath<
	TPath extends string,
	TCommand
> = TPath extends `${infer THead}.${infer TTail}`
	? THead extends ''
		? never
		: Readonly<{
				[TKey in THead]: ReplicaBoundCommandPath<TTail, TCommand>;
			}>
	: TPath extends ''
		? never
		: Readonly<{ [TKey in TPath]: TCommand }>;

export type UnionToIntersection<TValue> = (
	TValue extends unknown ? (value: TValue) => void : never
) extends (value: infer TIntersection) => void
	? TIntersection
	: never;

export type SimplifyCommandTree<TValue> = TValue extends (
	...args: infer _TArguments
) => infer _TResult
	? TValue
	: Readonly<{
			[TKey in keyof TValue]: SimplifyCommandTree<TValue[TKey]>;
		}>;

export type ReplicaBoundCommands<
	TEntries extends Readonly<Record<string, CommandEntry>>
> = SimplifyCommandTree<
	UnionToIntersection<
		{
			[TKey in Extract<keyof TEntries, string>]: ReplicaBoundCommandPath<
				TKey,
				ReplicaBoundCommand<
					InputOf<TEntries[TKey]>,
					OutputOf<TEntries[TKey]>
				>
			>;
		}[Extract<keyof TEntries, string>]
	>
>;

export type ReplicaCommandRuntimeOptions = Readonly<{
	onBackgroundError?: (error: unknown) => void;
	/** Exact generated status operation for delayed/ambiguous recovery. */
	status?: ReplicaCommandStatusArtifact;
	/** Optional shared replica diagnostics sink used only for static artifact inspection. */
	diagnostics?: ReplicaDiagnosticsSink;
	/**
	 * Named pure functions referenced by `artifact.projection.pureReduces`.
	 * Generated clients ship their inventory; apps do not invent board sims ad hoc.
	 */
	pureFunctions?: Readonly<Record<string, ReplicaPureFunction>>;
	lifecycle?: Readonly<{
		assertDispatchOpen(): void;
		contractId?(): string | undefined;
		updateRequired?(): void;
	}>;
}>;

export interface ReplicaCommandRuntime<
	TEntries extends Readonly<Record<string, CommandEntry>>
> {
	readonly commands: ReplicaBoundCommands<TEntries>;
	/**
	 * Observe a query/live result only after the replica committed it.
	 *
	 * This completes pending causal awaitables from exact scoped observations;
	 * it does not normalize or confirm cache data itself.
	 */
	observeResult(envelope: ReplicaResultEnvelope<unknown>): void;
	/** Opaque receipt identities safe to carry across a controlled reload. */
	pendingCommandIds(): readonly string[];
	/** Look up saved IDs under the current scope without replaying any writes. */
	recoverPendingCommands(
		ids: readonly string[]
	): Promise<readonly Pick<ReplicaCommandStatus, 'commandId' | 'state'>[]>;
	dispose(): void;
}

/**
 * Whose session a command was issued in (`lib/session.ts`): of a `user` in their `tenant`,
 * or, if the server had named nobody, the one of this `generation`.
 */
export type ReplicaCommandSession = Pick<ReplicaAuthoritativeScope, 'user' | 'tenant'> &
	Readonly<{
		generation?: number;
		/** Nor had it answered at all: whose it has to be then; `null`: nobody has said. */
		expects?: string | null;
	}>;

/** The options of a call, and the session that it stays in, whatever it waits for. */
export type IssuedCommandOptions = ReplicaCommandCallOptions<unknown> &
	Readonly<{ commandId: string; [replicaCommandIssuedIn]: ReplicaCommandSession }>;

export type CapturedAuthority = Readonly<{
	generation: number;
	scope: ReplicaAuthoritativeScope;
	trustedPresets: readonly DistributedTrustedPreset[];
	signal?: AbortSignal;
}>;

export type PendingProjection = {
	readonly commandId: string;
	readonly causationId: string;
	readonly authority: CapturedAuthority;
	readonly tracker: CommandStatusTracker;
	readonly resolve: (
		value: ReplicaCommandProjectedOutcome<unknown>
	) => void;
	readonly reject: (error: unknown) => void;
	readonly promise: Promise<ReplicaCommandProjectedOutcome<unknown>>;
	readonly prepared: ReplicaPreparedCommand<unknown, unknown>;
	abort?: () => void;
	stopMonitor?: () => void;
	metadata: DistributedCommandMetadata;
	settled: boolean;
};

export type CommandStatusTracker = {
	state: DistributedCommandState | undefined;
	metadata: DistributedCommandMetadata | undefined;
	inFlight: Promise<ReplicaCommandStatus> | undefined;
	pending?: PendingProjection;
};

export type SemanticReplica = DistributedReplica & {
	createOptimisticLayer(
		id: string,
		update: (writer: ReplicaOptimisticWriter) => void,
		semanticChanges?: readonly ReplicaIndexSemanticChange[]
	): void;
};
