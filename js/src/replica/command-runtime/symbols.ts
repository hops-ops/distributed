/**
 * Package-private authority handshake implemented by DistributedReplica.
 *
 * This symbol is intentionally not exported from the public replica barrel.
 * Generated command binders can therefore consume server-derived preset values,
 * while application code cannot pass an ambient caller-owned inventory.
 *
 * @internal
 */
export const replicaCommandAuthority = Symbol('distributed.replica.command-authority');
/**
 * Package-private post-commit observation channel implemented by
 * DistributedReplica. Generated command runtimes register here so framework
 * adapters never guess replica commit ordering.
 *
 * @internal
 */
export const replicaResultObservation = Symbol(
	'distributed.replica.result-observation'
);
/**
 * Package-private direct-projection commit implemented by DistributedReplica.
 *
 * The replica must advance its protocol record clock in the same confirmation
 * path as the base-cache write. Otherwise an older query response can be
 * mistaken for an incomplete write after the cache correctly rejects it.
 *
 * @internal
 */
export const replicaCommandDirectProjection = Symbol(
	'distributed.replica.command-direct-projection'
);
/** @internal Atomic preview-to-actual optimistic layer replacement. */
export const replicaCommandProjectionDelta = Symbol(
	'distributed.replica.command-projection-delta'
);
/**
 * Package-private live-record field read for pure reduce optimism.
 * Returns undefined when the record is not present (fail closed).
 *
 * @internal
 */
export const replicaCommandReadRecord = Symbol(
	'distributed.replica.command-read-record'
);

/**
 * Package-private: the {@link ReplicaCommandQueue} of the open offline store, if
 * there is one. Without it commands are dispatched as they are issued.
 *
 * @internal
 */
export const replicaCommandQueue = Symbol('distributed.replica.command-queue');

/**
 * Package-private: a command was answered in another session than the replica is of, for
 * the user has other rights now, or is another. As with any other answer the replica is
 * of that session from then on, and empty. Yields `false`, and changes nothing, if that is
 * of another contract: a later version has refused the command, and said nothing of the
 * rows that the page shows.
 *
 * @internal
 */
export const replicaCommandSession = Symbol('distributed.replica.command-session');

/** @internal Whose session a command was issued in, among the options of its call. */
export const replicaCommandIssuedIn = Symbol('distributed.replica.command-issued-in');

/** @internal Registers the {@link ReplicaCommandCaller} of a command runtime. */
export const replicaCommandCaller = Symbol('distributed.replica.command-caller');

/** @internal Generated dependency registration before dispatch/optimism. */
export const replicaCommandFreshness = Symbol('distributed.replica.command-freshness');

/**
 * Package-private retirement question implemented by DistributedReplica:
 * whether a command's proven layer can only retire through a fetch, because
 * it shows a row the base does not hold yet and no open live stream covers
 * the command's revalidation plan to deliver that row.
 *
 * @internal
 */
export const replicaCommandAwaitsFetch = Symbol(
	'distributed.replica.command-awaits-fetch'
);

/**
 * Package-private layer question implemented by DistributedReplica: whether
 * the replica still holds a command's optimistic layer. A layer can retire
 * inside the replica (a frame proves its receipt, a scope change empties the
 * cache) without the command runtime retiring it; the runtime asks this to
 * drop its own entries for that command.
 *
 * @internal
 */
export const replicaCommandLayerHeld = Symbol(
	'distributed.replica.command-layer-held'
);

/**
 * Package-private delivery of the filter, order and placement rules to
 * DistributedReplica, which does not import them: a page that only reads
 * never loads them. Whatever can start an optimistic layer brings them first
 * (the command runtime when it is constructed). The replica keeps the first
 * ones for its lifetime, so a hold outlives the runtime that caused it.
 *
 * @internal
 */
export const replicaCommandIndexMaintenance = Symbol(
	'distributed.replica.command-index-maintenance'
);
