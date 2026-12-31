/**
 * Offline use: a page that was open before can be opened again without a
 * network and shows what its user last saw.
 *
 * The rules (each has a test in `tests/offline-trust.test.mjs`):
 *
 * - Nothing is stored unless the application calls {@link openOffline}, and
 *   then only queries that read nothing but the tables it lists. A query that
 *   reads any other table, at any depth, is not stored at all.
 * - Rows are stored only for the user the *server* says the session is: every
 *   answer names them (`replica.scope.user`), and an answer that names another
 *   user than the application did stores nothing, takes the copy off the
 *   screen, deletes a copy of the user the application named, and turns the
 *   store off (`user-mismatch`). A copy of the user the server names stays, for
 *   a page that names them. An answer that names nobody (from a server of an
 *   older version) is this user's if it has a scope under which a server has
 *   named them to this page; otherwise it counts as another user's.
 * - Without a network nothing but the application's word says who sits there:
 *   a copy opens for the user the application names. It opens for no other,
 *   and it shows a query only while the server's last answer to that very
 *   query is younger than `lifetimeMs`. Neither being offline, nor an answer
 *   to another query, nor a page the server rendered, nor a clock that is set
 *   back extends that.
 * - The last word about who is signed in counts, whichever page says it: one
 *   that named its user before another page signed out, or was refused, does
 *   not begin the copy again, however slow it is to open the database.
 * - A copy is no authority. What it fills in is marked stale, field by field,
 *   and `unconfirmed` until the server has answered; commands are refused till
 *   then, as without a copy, and never compute from it. A refusal (401, 403, or
 *   an answer with the code `FORBIDDEN`) deletes the copy, at any time.
 * - Only what the server confirmed is stored, never a prediction, and never
 *   anything that itself came from the copy.
 * - A changed schema, and changed rights of the same user, delete the copy, and
 *   the state says so. The copy then begins again.
 * - Every tab saves for itself; the later answer to a query stays.
 * - Where the browser cannot store (no IndexedDB or BroadcastChannel, a private
 *   window, a full disk, an upgrade another tab blocks), offline use is off,
 *   the state says why, and nothing else changes.
 *
 * **What this does not protect against.** The copy is not encrypted. Everyone
 * who can use this browser profile, or read its files, can read it. So can
 * every script of the same origin, which can also change it: a changed copy is
 * shown as unconfirmed until the server answers, and no longer. An application
 * that names the wrong user while there is no network shows that user's copy to
 * whoever sits there, and so does one whose ids are unique only within a tenant
 * (put the tenant into `name`). Deletion needs a page of this application to run: a copy
 * of a user who never comes back stays on the disk, past its lifetime too. It
 * is not erasure either: a browser may keep deleted rows in its files until it
 * compacts them. The lifetime is measured with the device's clock, which may
 * be set back to the last time a page looked at the copy, but not before it.
 */
import type { DistributedReplica } from '../replica/types.js';
import type { OfflineDropReason } from './database.js';
import { OfflineStore } from './store.js';

export type { OfflineDropReason } from './database.js';

export type OfflineOptions = Readonly<{
	/**
	 * The signed-in user, by the id the server knows (`replica.scope?.user`): the
	 * session's `x-user-id`, with OIDC the access token's `sub` or configured
	 * claim. The id must be one person's among all who can sign in at this
	 * origin. Name them after the credential of the requests is in place. `null`:
	 * nobody is signed in, and a stored copy is deleted.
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
	/**
	 * Tells apart several applications on one origin, or tenants whose user ids
	 * overlap: each name has a copy of its own. Under one name whoever opened it
	 * last has it, and the other's store is off (`replaced`).
	 */
	name?: string;
}>;

/** Why offline use is off. */
export type OfflineOffReason =
	/** The browser lacks IndexedDB or BroadcastChannel. */
	| 'unsupported'
	/** Storing failed (`error` says how). The copy is deleted if that still works. */
	| 'storage-failed'
	/** `user` was `null`, or `signOut()` was called. */
	| 'signed-out'
	/** The server refused the credential, or the user its role: the copy is deleted. */
	| 'refused'
	/**
	 * The server says the session is another user's than `user`, or does not say
	 * whose it is. Nothing of it was stored, and a copy of `user` is deleted; one
	 * of the session's user stays. Call `openOffline` again with that user.
	 */
	| 'user-mismatch'
	/**
	 * The copy is not this page's any more: another tab deleted it (maybe while
	 * this one was opening) or opened it for another user, other rights or
	 * another version, the browser removed it, or this page called `openOffline`
	 * again.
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
	 * Delete the copy from this computer, whoever's it is, and stop. No page that
	 * is open or opening brings it back; one that is opened later, and is told
	 * that the user is signed in, begins a new one. So end the session at the
	 * server first. Rejects if the copy could not be deleted.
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
