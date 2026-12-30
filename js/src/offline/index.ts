/**
 * Offline use: a page that was open before can be opened again without a
 * network and shows what its user last saw.
 *
 * The rules (each has a test in `tests/offline-trust.test.mjs`):
 *
 * - Nothing is stored unless the application calls {@link openOffline}, and
 *   then only queries that read nothing but the tables it lists. A query that
 *   reads any other table, at any depth, is not stored at all.
 * - A copy opens only for the user the application names, and shows a query
 *   only while the server's last answer for it is younger than `lifetimeMs`.
 * - A copy is no authority. Until the server has answered, its rows are shown
 *   as `unconfirmed` and commands are refused, as without a copy. The first
 *   answer confirms the copy (the same scope) or deletes it; being refused
 *   (401 or 403) deletes it too.
 * - Only what the server confirmed is stored, never a prediction, and never a
 *   row that itself came from the copy: being offline does not extend a
 *   lifetime.
 * - A changed schema deletes the copy, and the state says so. No row is shown
 *   under a contract it was not stored for.
 * - One tab saves; the others hand it what they saw.
 * - Where the browser cannot store (no IndexedDB, Web Locks or
 *   BroadcastChannel, a private window, a full disk, an upgrade another tab
 *   blocks), offline use is off, the state says why, and nothing else changes.
 *
 * **What this does not protect against.** The copy is not encrypted. Everyone
 * who can use this browser profile, or read its files, can read it. So can
 * every script of the same origin, which can also change it: a changed copy is
 * shown as unconfirmed until the server answers, and no longer. The store
 * cannot check who the user is: rows saved under a wrong or reused `user` open
 * for that user. (It notices only a new user under the scope of the one whose
 * copy is there, and is then off.) Deletion needs a page of this application to
 * run: a copy of a user who never comes back stays on the disk, past its
 * lifetime too, and the lifetime is measured with the device's clock.
 */
import type { DistributedReplica } from '../replica/types.js';
import type { OfflineDropReason } from './database.js';
import { OfflineStore } from './store.js';

export type { OfflineDropReason } from './database.js';

export type OfflineOptions = Readonly<{
	/**
	 * A stable, unique id of the signed-in user, from the same source as the
	 * credential of the requests, and named after that credential is in place.
	 * `null`: nobody is signed in, and a stored copy is deleted.
	 */
	user: string | null;
	/**
	 * The tables that may be stored on this computer, by the name in
	 * `#[table("…")]`. A query is stored only if it reads no other table.
	 */
	models: readonly string[];
	/**
	 * How long after the server's last answer a query may still be shown. There
	 * is no default: it is how long private rows may stay on this computer.
	 */
	lifetimeMs: number;
	/** Tells apart several applications on one origin. */
	name?: string;
}>;

/** Why offline use is off. */
export type OfflineOffReason =
	/** The browser lacks IndexedDB, Web Locks (needs HTTPS) or BroadcastChannel. */
	| 'unsupported'
	/** Storing failed (`error` says how). The copy is deleted if that still works. */
	| 'storage-failed'
	/** `user` was `null`, or `signOut()` was called. */
	| 'signed-out'
	/** The server refused the credential before it confirmed the copy, now deleted. */
	| 'refused'
	/**
	 * The user's rights changed, or it is another user's session: the copy is
	 * deleted. Call `openOffline` again with the current user.
	 */
	| 'scope-changed'
	/**
	 * The copy is not this page's: another tab deleted it or opened it for another
	 * user or version, or this page still has the session of the user before.
	 */
	| 'replaced'
	/** `destroy()` was called. */
	| 'closed';

export type OfflineState = Readonly<{
	status: 'opening' | 'on' | 'off';
	/** What is on the screen is a stored copy no server has confirmed yet. */
	unconfirmed: boolean;
	/** Why it is off or, while on, why (part of) an earlier copy was deleted. */
	reason?: OfflineOffReason | OfflineDropReason;
	/** What failed: storing, or deleting a copy, which then may still be there. */
	error?: unknown;
}>;

/** A Svelte store of {@link OfflineState}, usable without Svelte too. */
export type OfflineCopy = Readonly<{
	get(): OfflineState;
	/** Calls `run` now and after every change; returns how to stop. */
	subscribe(run: (state: OfflineState) => void): () => void;
	/**
	 * Delete the copy from this computer, whoever's it is, and stop. Rejects if
	 * that failed.
	 */
	signOut(): Promise<void>;
	/** Stop storing. The copy stays for the next visit. */
	destroy(): void;
}>;

/**
 * Keep an offline copy of `replica` for one signed-in user. Call it again when
 * the signed-in user changes. On the server it does nothing.
 */
export function openOffline(
	replica: DistributedReplica,
	options: OfflineOptions
): OfflineCopy {
	const { user, models, lifetimeMs } = options;
	if (user !== null && (typeof user !== 'string' || user.length === 0)) {
		throw new TypeError('openOffline: user must be the signed-in user\'s id, or null');
	}
	if (
		!Array.isArray(models) ||
		models.some((model) => typeof model !== 'string' || model.length === 0)
	) {
		throw new TypeError('openOffline: models must list table names');
	}
	if (!(lifetimeMs > 0 && lifetimeMs < Infinity)) {
		throw new TypeError('openOffline: lifetimeMs must be a positive number of milliseconds');
	}
	return new OfflineStore(replica, options);
}
