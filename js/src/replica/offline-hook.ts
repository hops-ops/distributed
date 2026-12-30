import type { CacheEngine } from '../internal/cache-engine.js';
import type { DistributedProtocolEnvelope } from '../protocol.js';
import type { RenderedOperation } from './distributed-replica/types.js';

/**
 * Package-private door of the offline store (`src/offline/`) into
 * DistributedReplica. An application that does not use the store pays for
 * these few calls and nothing else.
 *
 * What the store places through the engine carries **revision 0**, which no
 * server issues (rows start at 1, and the replica numbers its lists from 1).
 * It is shown, but it is evidence of nothing: it establishes no scope, takes
 * part in no comparison, is left out of `dehydrate()`, and the server's first
 * word about a row or list replaces it.
 *
 * @internal
 */
export const replicaOffline = Symbol('distributed.replica.offline');

/** What the replica tells the store. None of these may throw. */
export type ReplicaOfflineObserver = Readonly<{
	/** A watch or retained handle of an operation began (one of maybe several). */
	rendered(key: string, operation: RenderedOperation): void;
	/** The last watch or retained handle of an operation ended. */
	released(key: string): void;
	/** The server's answer for an operation, before any of it is admitted. */
	answered(key: string, answer: DistributedProtocolEnvelope): void;
	/** A request or live stream ended with this error. */
	failed(error: unknown): void;
	/** The credential or its rights changed: the cache is emptied. */
	purged(): void;
}>;

export type ReplicaOfflineHost = {
	/**
	 * Register the store of this replica, in place of an earlier one. Returns
	 * the cache it reads and fills, and what is rendered already.
	 */
	[replicaOffline](observer: ReplicaOfflineObserver): Readonly<{
		engine: CacheEngine;
		rendered: ReadonlyMap<string, RenderedOperation>;
	}>;
};
