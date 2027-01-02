/**
 * Offline use: a page that was open before can be opened again without a
 * network, shows what its user last saw, and keeps the commands that are issued.
 *
 * The rules of the copy (each has a test in `tests/offline-trust.test.mjs`, and
 * `tests/offline-model.test.mjs` checks them in any order of events):
 *
 * - Nothing is stored unless the application calls {@link openOffline}, and
 *   then only queries that read nothing but the tables it lists. A query that
 *   reads any other table, at any depth, is not stored at all.
 * - Only the server's word decides whose the copy is: every answer names the
 *   user of the session (`replica.scope.user`), and the tenant they are in if
 *   it has one (`replica.scope.tenant`), and the copy belongs to whom
 *   it named. The user that the application names decides one thing: this page
 *   may show the copy only if it is that user's. An answer that names another
 *   user than the application did turns the store of the page off
 *   (`user-mismatch`), and what is stored from then on is that other user's.
 *   So does one that names the same user in another tenant than the store is for:
 *   that is the first one that it was told, or, before any answer, that of the copy.
 *   Wherever these rules say another user, that is another one too.
 *   An answer that names nobody is shown, never stored, and changes nothing.
 * - The copy is on the screen only while there is no network. A query shows it
 *   once a request for it found none (`GraphqlNetworkError`: `fetch` rejected
 *   with a `TypeError`, or the body of an answer broke off with one), also while
 *   the next one is on its way, and until the server answers anything at all to
 *   this page. It has answered when its status, message or close code arrives,
 *   before anything is done about that, such as renewing a credential. Then
 *   nothing of the copy stays. Whether there is a network each query finds out for
 *   itself: one that the copy was taken from shows it again only once it was lost
 *   twice in a row, with nothing answered in between.
 *   (Queries share rows: what one of them has of the copy, another that reads the
 *   same rows shows too, as stale.)
 * - Nothing but time, and the browser that says there is a network again, has a
 *   query without an answer asked for once more, whether the copy has it or not:
 *   after pauses of 2, 4, 8, 16 and 32 seconds, and then of a minute, each of them
 *   shorter by up to a half at random, until the server answers that very query.
 *   The pauses begin again with `online` and with the answer to a request, not
 *   with a frame of a live query, for its stream may be answered while every
 *   request is lost. Nor does a page that leaves a query begin them again: what the
 *   store knows of it, the copy too, stays until its next turn, and the schedule for
 *   five minutes more. By then to begin anew is to ask no more often. And an
 *   application that opens another store begins no schedule anew, but with another
 *   credential, and after a sign-out or a refusal. So a page never asks without a
 *   pause, whatever is on its screen, what it shows instead, and whatever becomes of
 *   its other queries.
 *   (A 503, or another answer of no use, is an answer. While the server has named no
 *   session to this page, a query that got one is asked for in its turns all the same,
 *   for no command can be issued or sent before. Later, one that was never lost is
 *   asked for as without a store: once it is shown anew, or its rows change. They do
 *   when the copy of another query comes or goes, and how often that is, the schedule
 *   of the other one bounds.)
 * - Once it is open the store begins a live stream anew only to renew the date of the
 *   copy, which counts from when the stream was opened, so once in half a lifetime, also
 *   if the frames may not be stored: the first that may then has the new date.
 * - A request that ends without an answer in any other way, as by a timeout of the
 *   application's own `fetch`, neither shows the copy nor takes it away. Nor does
 *   one that is lost within 30 seconds after the page began to be left: WebKit
 *   then rejects every request as if there were no network.
 * - While the store is open a redirect of the GraphQL URL is not followed, and
 *   refuses the session: one that leads to the sign-in page of another origin
 *   looks like a missing network once it is followed. So the URL has to answer
 *   by itself. Without a store redirects are followed.
 * - What a page shows of the disk is decided by what the transaction that read
 *   the rows says of them, whose they are and under which rights, and by what the
 *   page knows once it has them. What a page believes of the disk is only what a
 *   transaction that is done has said.
 * - The copy is deleted, or becomes another's, only by an answer of the server
 *   (it names another user, or came under other rights or another schema, or
 *   the application lists fewer tables), by `signOut()`, by a refusal of the
 *   session in use, and by its age. Never because a page named somebody, or
 *   nobody. A refusal or a failed renewal that arrives after the credential
 *   changed, or after `client.invalidateAuthorization()`, deletes nothing.
 * - No clock says which page is behind, but the *epoch* on the disk does: a
 *   number that every deletion and every change of the owner raises, and that is
 *   never deleted. A page stores only answers of a session that began after it
 *   had read the epoch, and only while that is still the one on the disk. Each
 *   request is of the session that there is when it is sent, but a WebSocket stays
 *   what it was when it was opened: so a page that reads another epoch begins its
 *   live queries anew, on a new socket. What a page was told before somebody
 *   signed out is worth nothing afterwards, however slow the page is.
 *   What a page had before (the server rendered it, or the store was opened
 *   later) is asked for once more, quietly, and what it had lost before there was a
 *   store is asked for as the first one opens. The first requests of a page wait
 *   for the epoch, at most a tenth of a second.
 * - A replica has one store: opening another ends the one before. If it is opened at
 *   once it shows the copy where that one did. Later than that nobody has heard what
 *   the server answered meanwhile, so a query has to be lost once more, in its turn.
 * - A deletion is one for the whole origin: every page that finds it turns its
 *   store off for good, until the application opens one again.
 * - A query is shown only while the last request that the server answered it to
 *   is younger than `lifetimeMs`. Neither being offline, nor an answer to another
 *   query, nor a page the server rendered extends that. The time is that of the
 *   device's clock: setting it back keeps the copy that much longer.
 * - A copy is no authority. What it fills in is marked stale, field by field,
 *   and `unconfirmed` until the server has answered. A refusal (401 or 403, 4401
 *   or 4403 of a socket, or an answer with the code `FORBIDDEN`) deletes the copy of
 *   the user the application named, at any time.
 * - Only what the server confirmed is stored, never a prediction, and never
 *   anything that itself came from the copy.
 * - Every tab saves for itself; of two that save one query, the last one stays.
 * - Where the browser cannot store (no IndexedDB or BroadcastChannel, a private
 *   window, a full disk), offline use is off, the state says why, and nothing
 *   else changes.
 *
 * The rules of the commands (each has a test in `tests/offline-commands.test.mjs`, and
 * `tests/offline-commands-model.test.mjs` checks them in any order of events):
 *
 * - A command on nothing but listed tables is on the disk before it is sent: its id,
 *   name and input, and whose it is. Its prediction is shown from the call on, over
 *   the copy too, and after a reload, for it is prepared again under its own id. Until
 *   the server has answered to the page that is done under what the copy says that the
 *   server last said to this user; an answer under anything else ends it. Only that long
 *   is a prediction computed from the copy: after an answer nothing of it is left in one.
 * - They come to the disk in the order of issue, also if another store is opened among
 *   them: a store does nothing before the last one has written all it had to.
 * - What a command waits for is decided in one place, with a store and without one
 *   (`replica/command-runtime/lib/order.ts`): each attempt to send it for all that this page
 *   issued before it, kept or not, and that change a row which it changes. What is found on
 *   the disk comes before all that was not sent by then. What is not kept waits for no disk.
 * - 256 of a session may wait, for the cost of their predictions grows faster than their
 *   number. The disk counts them, for the tabs do not know of each other's in time. The
 *   next one is refused, by a code, and so is another one under an id that still waits.
 * - One is sent at a time, the first on the disk, each page in its turn by a lock of
 *   the browser; where there is none each page sends the first. The ledger of the
 *   server runs an id once and repeats its answer, so a command that may have arrived is
 *   sent again, and that is how the page learns what became of it.
 * - It leaves the queue only for what the server has recorded: that it ran, that it was
 *   rejected, or that there is one under its id of which it tells nothing any more.
 *   Whoever issued it is told as ever; what nobody waits for, and failed, is reported as
 *   an unhandled error, by one page.
 * - One that the server refuses to run, or that there is no artifact for any more, stays
 *   for its user to decide. Its prediction goes, and the next ones are sent. It is told
 *   once the disk has it so, for whoever hears that it did not run goes by that.
 * - Anything else pauses the queue, on the schedule of a query without an answer; only
 *   `online` and a recorded answer begin that anew. What has waited, or was issued on
 *   another page, or before the session may have become another's, is sent only once the
 *   server has confirmed, in this turn, that the session is the one it was prepared for.
 * - Whose session it is as a command arrives only the server can tell. Each names the one
 *   it is for (`extensions.distributed.cacheScope`), and the server refuses it in another
 *   (`SESSION_CHANGED`) before it runs or repeats anything. The page takes the session
 *   that the refusal names. If it is the same user's, in the same tenant, with other rights
 *   the command is prepared again and sent, and if not it stays for its user. A session of
 *   a later contract it does not take, and goes on showing what it has.
 * - In which session a command was issued is noted with the call. It is prepared for no
 *   other, and nothing is sent that was not prepared: this is decided in one place, with a
 *   store and without one (`assertCommandSession` in
 *   `replica/command-runtime/lib/session.ts`), whatever a command has waited for.
 * - Nobody but its user sees or sends a command, and they only in the tenant that they
 *   issued it in. Another user and a refusal leave it on the disk, `signOut()` deletes
 *   those of its user, in every tenant, and has each reported.
 * - Nothing is sent for a store that has ended. A command that was on its way to the disk
 *   is there then, for the next store, or its caller hears that it did not run. What a disk
 *   that has failed does not have is sent as without a store. It has failed too if it says
 *   nothing for 30 seconds: what it may have is told as pending.
 * - Who hears that a command did not run can rely on that: no attempt of it was sent, or the
 *   server has said so of each (`commandFailure`). A signal ends one of which none was sent
 *   at once, unless the disk was given it.
 * - A store that ends, and a page that leaves, tell the other pages once they have
 *   nothing more to write. A page that hears an answer to a command it does not know
 *   looks at the disk once the other one is done, for that may end before it deletes it.
 * - A command is known by its place on the disk: if that is empty, or another one has its
 *   id, somebody took it back or has its answer. Who still waits for that has it put back
 *   and sends it, which has the server repeat the answer: once the page can send it, and
 *   not before, for the others would do so again and again.
 * - What an answer leaves in doubt (it may be an old one) is asked for again at once, and
 *   while more commands wait, each of which may leave the same, once a minute.
 * - Before a command is deleted the page that had its answer saves what it did.
 *
 * **What this asks you to trust.** Without a network the application's word is
 * all there is: it shows the copy of the user it names to whoever sits there.
 * And a browser does not say why a request got no answer: a dead server, a
 * blocker or a CORS header that is missing look like a missing network. An
 * application that cannot vouch for its user without the server should not
 * use this.
 * The copy is not encrypted. Everyone who can use this browser profile, or read
 * its files, can read it. So can every script of the same origin, which can also
 * change it: a changed copy is shown as unconfirmed until the server answers,
 * and no longer. An application whose ids are unique only within a tenant shows
 * one tenant's rows to another's user (put the tenant into `name`). Deletion needs
 * a page of this application to run: a copy of a user who never comes back stays
 * on the disk, past its lifetime too. It is not erasure either: a browser may
 * keep deleted rows in its files until it compacts them.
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
	 * nobody is named, and the store is off. The copy stays: `signOut()` deletes it.
	 */
	user: string | null;
	/**
	 * The tables that may be stored on this computer, by the name in
	 * `#[table("…")]`. A query is stored only if it reads no other table.
	 */
	models: readonly string[];
	/**
	 * How long after the last request that the server answered a query may still be
	 * shown. There is no default: it is how long private rows may stay on this
	 * computer.
	 */
	lifetimeMs: number;
	/**
	 * Tells apart several applications on one origin, or tenants whose user ids
	 * overlap: each name has a copy of its own. Under one name whoever saved last
	 * has it, and the other's store is off (`replaced`).
	 */
	name?: string;
}>;

/** Why offline use is off. */
export type OfflineOffReason =
	/** The browser lacks IndexedDB or BroadcastChannel. */
	| 'unsupported'
	/** Storing failed (`error` says how). The copy stays, until its lifetime ends. */
	| 'storage-failed'
	/** `user` was `null`. */
	| 'no-user'
	/** `signOut()` was called. */
	| 'signed-out'
	/**
	 * The server refused the credential, or the user its role, or the GraphQL URL
	 * redirected (the error of the request says which): the copy is deleted.
	 */
	| 'refused'
	/**
	 * The server says the session is another user's than `user`, or that of `user` in
	 * another tenant than before. The copy is theirs now. Call `openOffline` again.
	 */
	| 'user-mismatch'
	/**
	 * The copy is not this page's any more: another tab deleted it, or saved into
	 * it for another user or tenant, other rights, another version or other tables; the
	 * browser removed it; or this page called `openOffline` again.
	 */
	| 'replaced'
	/** `destroy()` was called. */
	| 'closed';

export type OfflineState = Readonly<{
	status: 'opening' | 'on' | 'off';
	/** What is on the screen is a stored copy no server has confirmed yet. */
	unconfirmed: boolean;
	/** Why it is off or, while on, why (part of) an earlier copy is not used. */
	reason?: OfflineOffReason | OfflineDropReason;
	/** What failed: storing, or deleting a copy, which then may still be there. */
	error?: unknown;
	/** How many commands of `user` are kept in another organization, or what was one. */
	elsewhere?: number;
}>;

/** A Svelte store of {@link OfflineState}, usable without Svelte too. */
export type OfflineCopy = Readonly<{
	get(): OfflineState;
	/** Calls `run` now and after every change; returns how to stop. */
	subscribe(run: (state: OfflineState) => void): () => void;
	/**
	 * Delete the copy (of this `name`), whoever's it is, and the commands of `user`, in
	 * every tenant, that were not answered, each of which is reported, and turn the store off in
	 * every open page, until it opens one again. Nothing that a page was told before
	 * brings the copy back, but an answer to a later request does. So end the
	 * session at the server first, and revoke a bearer token: as long as the server
	 * accepts it the user is signed in. Rejects if the copy could not be deleted, on
	 * a full disk for example: it is all there then, so try again, and until it is
	 * done do not tell the person that it is.
	 */
	signOut(): Promise<void>;
	/** Stop storing. The copy and the commands stay for the next visit. */
	destroy(): void;
}>;

/**
 * Keep an offline copy of `replica` for one signed-in user. Call it again when
 * the signed-in user changes, and not when the state of the store does. On the
 * server it does nothing. The GraphQL URL has to answer without a redirect.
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
