import type { CacheEngineSnapshot } from '../internal/cache-engine.js';
import {
	parseAuthoritativeScope,
	sameScope
} from '../replica/distributed-replica/hydration.js';
import type { ReplicaAuthoritativeScope } from '../replica/types.js';

/**
 * The copy on disk: one IndexedDB database per application, holding the rows
 * of **one** user at a time.
 *
 * - `copy`: one record, the {@link OfflineHead}: the epoch, and whose rows
 *   these are.
 * - `queries`: what each opted-in query last showed, confirmed rows only.
 *
 * No clock and no message says which of two pages is behind, but the epoch
 * does: every deletion and every change of the owner raises it in its own
 * transaction. A transaction that saves compares it with the one its page read,
 * and one that reads tells it, with the owner, beside the rows. So every tab may
 * save for itself, and one that was left behind can neither show rows of a new
 * copy, nor add to it, nor begin a deleted one again.
 *
 * The version changes with the stored format, that of {@link CacheEngineSnapshot}
 * included. This is the first. A later one deletes the rows it finds, which can
 * be loaded again, and turns offline use off where a tab of an earlier version
 * blocks it. What cannot be loaded again (the command queue) it carries over.
 */
const VERSION = 1;
const COPY = 'copy';
const HEAD = 'head';
const QUERIES = 'queries';
const CONFIRMED_AT = 'confirmedAt';
const SAVED = 'saved';
/** Queries with free text as a variable would otherwise pile up without end. */
const MAX_QUERIES = 100;

/** Whose rows a copy holds, and under which rights and schema: the server's word. */
export type OfflineOwner = Readonly<{
	user: string;
	/** Sorted names of the tables that may be stored. */
	models: readonly string[];
	scope: ReplicaAuthoritativeScope;
}>;

export type OfflineHead = Readonly<{
	/** Made at random with the database. With `count` it is the epoch. */
	id: string;
	/** Raised by every deletion and every change of the owner; never deleted. */
	count: number;
	/** How many times something was saved in this database. */
	saves: number;
	/** What `count` was after the last deletion, and 0 before the first. */
	erased: number;
	/** Absent while there is no copy. */
	owner?: OfflineOwner;
}>;

/** The confirmed rows and lists of one query. */
export type StoredQuery = Readonly<{
	key: string;
	/** The page that saved it, by a random name. */
	page: string;
	/** Which of the `saves` this was: the one order there is between pages. */
	saved: number;
	/** When the last whole answer to it was asked for, by the clock of that page. */
	confirmedAt: number;
	cache: CacheEngineSnapshot;
}>;

/** Why an earlier copy, or part of it, is not shown or was deleted. */
export type OfflineDropReason =
	/** It was another user's. */
	| 'other-user'
	/** It held a table that is no longer listed. */
	| 'models-changed'
	/** It was stored under another schema of the service. */
	| 'schema-changed'
	/** It was stored under other rights of this user. */
	| 'scope-changed'
	/** Some of its queries were past their lifetime. */
	| 'expired';

export type OfflineBrowser = Pick<
	typeof globalThis,
	| 'indexedDB'
	| 'IDBKeyRange'
	| 'BroadcastChannel'
	| 'addEventListener'
	| 'removeEventListener'
	| 'setTimeout'
	| 'clearTimeout'
> &
	Readonly<{ Date: Pick<DateConstructor, 'now'> }>;

export class OfflineDatabase {
	readonly #browser: OfflineBrowser;
	readonly #database: IDBDatabase;
	readonly #lifetimeMs: number;

	private constructor(
		browser: OfflineBrowser,
		database: IDBDatabase,
		lifetimeMs: number
	) {
		this.#browser = browser;
		this.#database = database;
		this.#lifetimeMs = lifetimeMs;
	}

	/**
	 * `lost` runs when the browser takes the database away, or a page with a later
	 * version waits for it: then it is to be closed.
	 */
	static open(
		browser: OfflineBrowser,
		name: string,
		lifetimeMs: number,
		lost: () => void
	): Promise<OfflineDatabase> {
		return new Promise((resolve, reject) => {
			const request = browser.indexedDB.open(name, VERSION);
			request.onupgradeneeded = () => {
				const database = request.result;
				database.createObjectStore(COPY);
				const queries = database.createObjectStore(QUERIES, { keyPath: 'key' });
				queries.createIndex(CONFIRMED_AT, CONFIRMED_AT);
				queries.createIndex(SAVED, SAVED);
			};
			request.onerror = () => reject(request.error);
			request.onsuccess = () => {
				const database = request.result;
				database.onversionchange = lost;
				database.onclose = lost;
				resolve(new OfflineDatabase(browser, database, lifetimeMs));
			};
		});
	}

	/** Delete a database of any version, once every page has let go of it. */
	static async delete(browser: OfflineBrowser, name: string): Promise<void> {
		await settled(browser.indexedDB.deleteDatabase(name));
	}

	close(): void {
		this.#database.close();
	}

	/**
	 * What is on the disk now, and whether anything was past its lifetime, which
	 * is deleted. Adds nothing but the first epoch: a copy can be read while the
	 * disk is full.
	 */
	look(): Promise<Readonly<{ head: OfflineHead; expired: boolean }>> {
		return this.#transact('readwrite', async (transaction) => {
			const queries = transaction.objectStore(QUERIES);
			let head = await readHead(transaction);
			if (head === undefined) {
				head = newEpoch();
				transaction.objectStore(COPY).put(head, HEAD);
			}
			return { head, expired: await this.#sweep(queries, this.#browser.Date.now()) };
		});
	}

	/**
	 * What is stored of these queries, and of which copy it is: the one thing to
	 * go by, for the disk may be another by the time the page has it.
	 */
	read(
		keys: readonly string[]
	): Promise<Readonly<{ head: OfflineHead | undefined; queries: StoredQuery[] }>> {
		return this.#transact('readonly', async (transaction) => {
			const head = await readHead(transaction);
			const queries = transaction.objectStore(QUERIES);
			const stored: (StoredQuery | undefined)[] = await Promise.all(
				keys.map((key) => settled(queries.get(key)))
			);
			return { head, queries: stored.filter((query) => query !== undefined) };
		});
	}

	/**
	 * Make the copy `owner`'s and save these queries in it, or do nothing and
	 * yield `undefined` if the epoch is another. What the copy held stays if it is
	 * the same user's under the same rights and schema, and of no table that is
	 * no longer opted in; `dropped` says why it did not.
	 *
	 * `fresh`: a new answer, which replaces what another page saved of the query.
	 * Rows that changed since an answer replace only what this page saved itself.
	 * An answer that was on its way for a whole lifetime replaces nothing.
	 */
	write(
		epoch: OfflineHead,
		owner: OfflineOwner,
		entries: readonly Readonly<{ query: Omit<StoredQuery, 'saved'>; fresh: boolean }>[]
	): Promise<Readonly<{ head: OfflineHead; dropped?: OfflineDropReason }> | undefined> {
		return this.#transact('readwrite', async (transaction) => {
			let head = await readHead(transaction);
			if (head === undefined || !sameEpoch(head, epoch)) return undefined;
			const queries = transaction.objectStore(QUERIES);
			const held = head.owner;
			const dropped = held && difference(held, owner);
			const saved = head.saves + 1;
			if (held !== undefined && sameOwner(held, owner)) {
				head = { ...head, saves: saved };
			} else {
				if (held === undefined || dropped !== undefined) queries.clear();
				head = { ...head, count: head.count + 1, saves: saved, owner };
			}
			transaction.objectStore(COPY).put(head, HEAD);
			const now = this.#browser.Date.now();
			for (const { query, fresh } of entries) {
				if (Math.abs(now - query.confirmedAt) >= this.#lifetimeMs) continue;
				const stored: StoredQuery | undefined = await settled(queries.get(query.key));
				if (fresh || stored === undefined || stored.page === query.page) {
					queries.put({ ...query, saved });
				}
			}
			await this.#sweep(queries, now);
			return { head, ...(dropped === undefined ? {} : { dropped }) };
		});
	}

	/**
	 * Delete the copy and end the epoch: all of it or, rejecting, nothing. With a
	 * `user` nothing is done to a copy that is another user's.
	 */
	erase(user?: string): Promise<void> {
		return this.#transact(
			'readwrite',
			async (transaction) => {
				const { owner, ...head } = (await readHead(transaction)) ?? newEpoch();
				if (user !== undefined && owner !== undefined && owner.user !== user) return;
				const count = head.count + 1;
				// In this order: a full disk has room again for the number.
				transaction.objectStore(QUERIES).clear();
				transaction.objectStore(COPY).put({ ...head, count, erased: count }, HEAD);
			},
			'strict'
		);
	}

	/**
	 * Delete the queries past their lifetime, and of too many those that were
	 * saved first. One from the future was saved before the clock was set back, and
	 * lives that much longer; one that is ahead by a whole lifetime is deleted.
	 */
	async #sweep(queries: IDBObjectStore, now: number): Promise<boolean> {
		const { IDBKeyRange } = this.#browser;
		const confirmedAt = queries.index(CONFIRMED_AT);
		const ended = new Set<IDBValidKey>();
		for (const range of [
			IDBKeyRange.upperBound(now - this.#lifetimeMs),
			IDBKeyRange.lowerBound(now + this.#lifetimeMs)
		]) {
			for (const key of await settled(confirmedAt.getAllKeys(range))) ended.add(key);
		}
		const all = await settled(queries.index(SAVED).getAllKeys());
		const kept = all.filter((key) => !ended.has(key));
		for (const key of [...ended, ...kept.slice(0, -MAX_QUERIES)]) queries.delete(key);
		return ended.size > 0;
	}

	/** Run `work` in one transaction: all of it is on disk, or none. */
	#transact<T>(
		mode: IDBTransactionMode,
		work: (transaction: IDBTransaction) => Promise<T>,
		durability: IDBTransactionDurability = 'default'
	): Promise<T> {
		return new Promise((resolve, reject) => {
			const transaction = this.#database.transaction([COPY, QUERIES], mode, { durability });
			let result: T;
			transaction.oncomplete = () => resolve(result);
			transaction.onabort = () =>
				reject(transaction.error ?? new Error('the offline copy could not be used'));
			// A request that fails ends the transaction, and nothing of it stays.
			work(transaction).then((value) => (result = value), reject);
		});
	}
}

function settled<T>(request: IDBRequest<T>): Promise<T> {
	return new Promise((resolve, reject) => {
		request.onsuccess = () => resolve(request.result);
		request.onerror = () => reject(request.error);
	});
}

function newEpoch(): OfflineHead {
	return { id: randomName(), count: 0, saves: 0, erased: 0 };
}

export function randomName(): string {
	return crypto.getRandomValues(new Uint32Array(4)).join('-');
}

/** `undefined` if there is none, or what is there does not read as one. */
async function readHead(transaction: IDBTransaction): Promise<OfflineHead | undefined> {
	const stored: unknown = await settled(transaction.objectStore(COPY).get(HEAD));
	const { id, count, saves, erased, owner } = (stored ?? {}) as Partial<OfflineHead>;
	if (typeof id !== 'string' || ![count, saves, erased].every(Number.isSafeInteger)) {
		return undefined;
	}
	const epoch = { id, count: count!, saves: saves!, erased: erased! };
	const { user, models, scope } = (owner ?? {}) as Partial<OfflineOwner>;
	if (typeof user !== 'string' || !Array.isArray(models)) return epoch;
	try {
		return { ...epoch, owner: { user, models, scope: parseAuthoritativeScope(scope) } };
	} catch {
		return epoch;
	}
}

export function sameEpoch(held: OfflineHead | undefined, known: OfflineHead): boolean {
	return held?.id === known.id && held.count === known.count;
}

/** Why what `held` owns cannot go on as `owner`'s. */
function difference(held: OfflineOwner, owner: OfflineOwner): OfflineDropReason | undefined {
	if (held.user !== owner.user) return 'other-user';
	if (!held.models.every((model) => owner.models.includes(model))) return 'models-changed';
	if (held.scope.schemaHash !== owner.scope.schemaHash) return 'schema-changed';
	return sameScope(held.scope, owner.scope) ? undefined : 'scope-changed';
}

export function sameOwner(held: OfflineOwner, owner: OfflineOwner): boolean {
	return difference(held, owner) === undefined && held.models.length === owner.models.length;
}
