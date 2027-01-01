import type { CacheEngine } from '../internal/cache-engine.js';
import type { DistributedTrustedPreset } from '../protocol.js';
import type {
	ReplicaCommandCaller,
	ReplicaCommandQueue
} from './command-runtime/types.js';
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

/** What the server last said to a user, as their stored copy has it. */
export type ReplicaLentAuthority = Readonly<{
	scope: ReplicaAuthoritativeScope;
	trustedPresets: readonly DistributedTrustedPreset[];
}>;

/** What the replica tells the store. None of these may throw. */
export type ReplicaOfflineObserver = Readonly<{
	/** As long as it is open. */
	commands: ReplicaCommandQueue | undefined;
	/** The application has commands now: `caller()` issues them. */
	callable(): void;
	/**
	 * A prediction is to be computed from a row. Whether it may be one of the copy, which
	 * is so until a server has answered: it is computed anew as that row goes.
	 */
	predicts(): boolean;
	/** Requests are sent once this has resolved, which it does soon in any case. */
	opened: Promise<void>;
	/** A request or subscription is being sent; what `scoped` gets with its answers. */
	asked(): unknown;
	/** A watch or retained handle of an operation began (one of maybe several). */
	rendered(key: string, operation: RenderedOperation): void;
	/** The last watch or retained handle of an operation ends: it is in `rendered` still. */
	released(key: string): void;
	/**
	 * The scope and user that an answer names, before any of its rows is shown.
	 * Without `asked` this page did not ask for it: the server rendered it.
	 */
	scoped(
		scope: ReplicaAuthoritativeScope & Partial<Pick<ReplicaLentAuthority, 'trustedPresets'>>,
		asked?: unknown
	): void;
	/** It is a complete answer to this very operation. */
	answered(key: string): void;
	/**
	 * It was admitted under the replica's scope; `key`: as an answer to this, and
	 * `live`: as a frame of its stream, not as the answer to a request.
	 */
	admitted(key?: string, live?: boolean): void;
	/**
	 * The server refused, or answered (a request for `key`) with something of no use.
	 * `onAnswer` was told as that arrived.
	 */
	failed(error: unknown, key?: string): void;
	/**
	 * A request for `key` ended without an answer, or not all of it came, and nor has
	 * its live stream answered since. `error` says why, but not if it found no network
	 * (`GraphqlNetworkError`) and left before this store was open.
	 */
	unanswered(error: unknown, key: string): void;
	/** The store asks for this in its time, so neither a change nor a new watch does. */
	waits(key: string): boolean;
	/** The credential or its rights changed: the cache is about to be emptied. */
	purged(): void;
	/** Another store has taken this one's place. */
	replaced(): void;
}>;

/** When the store looks at a query next, to ask for it if it has to. */
export type ReplicaOfflineTurn = {
	/** A request for it ended without an answer, and none was admitted since. */
	missed: boolean;
	/** Which pause it waits for or has next, from 1: they become longer. */
	pause: number;
	/** When that pause ends, or has ended while the page did not show it. */
	due: number | undefined;
	/** While a store is open that waits for it. */
	timer: ReturnType<typeof setTimeout> | undefined;
	/**
	 * The open store may show its copy for it, and so may one that is opened in its
	 * place at once.
	 */
	lost: boolean;
};

export type ReplicaOfflineHost = {
	/** Register the store of this replica, or none, in place of an earlier one. */
	[replicaOffline](observer: ReplicaOfflineObserver | undefined): Readonly<{
		/** That earlier one. It is to be told, and whoever hears of it may open yet another. */
		before: ReplicaOfflineObserver | undefined;
		engine: CacheEngine;
		rendered: ReadonlyMap<string, RenderedOperation>;
		/**
		 * By operation. They outlive the store, for the network is no better because an
		 * application opens another one, but not the credential.
		 */
		turns: Map<string, ReplicaOfflineTurn>;
		/** Uniform in [0, 1): spreads what many pages would do at once. */
		random: () => number;
		/**
		 * Ask the server again for this watched operation, or without `key` for all
		 * that are incomplete or stale. `quietly`: the page hears nothing of it.
		 * `anew`: nor that its live stream, if it has one, begins again.
		 */
		ask(key?: string, how?: 'quietly' | 'anew'): void;
		/**
		 * Begin every live stream anew, on a connection that begins from now on: so
		 * nothing that is asked from now on is answered in a session from before.
		 */
		reconnect(): void;
		/** `ReplicaAuthority.lend` */
		lend(lent: ReplicaLentAuthority | undefined): void;
		trustedPresets(): readonly DistributedTrustedPreset[];
		caller(): ReplicaCommandCaller | undefined;
		/** `ReplicaTransport.onAnswer` */
		onAnswer(answered: () => void): () => void;
	}>;
	/** The server refused the credential, and there is no other. */
	[replicaRefused](): void;
};
