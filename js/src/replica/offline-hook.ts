import type { CacheEngine } from '../internal/cache-engine.js';
import type { RenderedOperation } from './distributed-replica/types.js';
import type { ReplicaAuthoritativeScope } from './types.js';

/**
 * Package-private door of the offline store (`src/offline/`) into
 * DistributedReplica. An application that does not use the store pays for
 * these few calls and nothing else.
 *
 * The store shows its copy through `CacheEngine.setUnderlay`: under the
 * server's rows, and outside everything the replica compares, keeps or sends.
 *
 * @internal
 */
export const replicaOffline = Symbol('distributed.replica.offline');
/** @internal */
export const replicaRefused = Symbol('distributed.replica.refused');

/** What the replica tells the store. None of these may throw. */
export type ReplicaOfflineObserver = Readonly<{
	/** A watch or retained handle of an operation began (one of maybe several). */
	rendered(key: string, operation: RenderedOperation): void;
	/** The last watch or retained handle of an operation ended. */
	released(key: string): void;
	/** The scope and user that an answer names, before any of its rows is shown. */
	scoped(scope: ReplicaAuthoritativeScope): void;
	/** Server state was admitted under the replica's scope. */
	admitted(): void;
	/** The server gave a complete answer to this very operation. */
	answered(key: string): void;
	/** The server refused a request, or it did not get there. */
	failed(error: unknown): void;
	/** The credential or its rights changed: the cache is about to be emptied. */
	purged(): void;
	/** Another store took this one's place. */
	replaced(): void;
}>;

export type ReplicaOfflineHost = {
	/** Register the store of this replica, or none, in place of an earlier one. */
	[replicaOffline](observer: ReplicaOfflineObserver | undefined): Readonly<{
		engine: CacheEngine;
		rendered: ReadonlyMap<string, RenderedOperation>;
		/**
		 * Ask the server again for these watched operations or, without `keys`,
		 * for every one that is incomplete or stale.
		 */
		ask(keys?: ReadonlySet<string>): void;
	}>;
	/** The server refused the credential, and there is no other. */
	[replicaRefused](): void;
};
