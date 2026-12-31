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
 * transaction, and every transaction that reads or saves rows compares it with
 * the one its page read. So every tab may save for itself, and one that was
 * left behind can neither show rows of a new copy, nor add to it, nor begin a
 * deleted one again.
 *
 * The version changes with the stored format, that of {@link CacheEngineSnapshot}
 * included. An upgrade deletes what the older version held: rows can be loaded
 * again. A store that cannot be loaded again (the command queue) must be
 * carried over instead.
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
	/** How many times something was saved under this epoch. */
	saves: number;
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
	Readonly<{
		Date: Pick<DateConstructor, 'now'>;
		navigator: Pick<Navigator, 'onLine'>;
	}>;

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

	/** `lost` runs when the browser or a newer page takes the database away. */
	static open(
		browser: OfflineBrowser,
		name: string,
		lifetimeMs: number,
		lost: () => void
	): Promise<OfflineDatabase> {
		return new Promise((resolve, reject) => {
			const request = browser.indexedDB.open(name, VERSION);
			let abandoned = false;
			request.onupgradeneeded = () => {
				const database = request.result;
				for (const store of [...database.objectStoreNames]) {
					database.deleteObjectStore(store);
				}
				database.createObjectStore(COPY);
				const queries = database.createObjectStore(QUERIES, { keyPath: 'key' });
				queries.createIndex(CONFIRMED_AT, CONFIRMED_AT);
				queries.createIndex(SAVED, SAVED);
			};
			request.onblocked = () => {
				abandoned = true;
				reject(new Error('a tab with an older version keeps the offline copy open'));
			};
			request.onerror = () => reject(request.error);
			request.onsuccess = () => {
				const database = request.result;
				if (abandoned) return database.close();
				database.onversionchange = () => {
					database.close();
					lost();
				};
				database.onclose = lost;
				resolve(new OfflineDatabase(browser, database, lifetimeMs));
			};
		});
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
				queries.clear();
				transaction.objectStore(COPY).put(head, HEAD);
			}
			return { head, expired: await this.#sweep(queries) };
		});
	}

	/** What is stored of these queries, or `undefined` if the epoch is another. */
	read(epoch: OfflineHead, keys: readonly string[]): Promise<StoredQuery[] | undefined> {
		return this.#transact('readonly', async (transaction) => {
			if (!sameEpoch(await readHead(transaction), epoch)) return undefined;
			const queries = transaction.objectStore(QUERIES);
			const stored: (StoredQuery | undefined)[] = await Promise.all(
				keys.map((key) => settled(queries.get(key)))
			);
			const now = this.#browser.Date.now();
			return stored.filter(
				(query) => query !== undefined && Math.abs(now - query.confirmedAt) < this.#lifetimeMs
			) as StoredQuery[];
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
				head = { id: head.id, count: head.count + 1, saves: saved, owner };
			}
			transaction.objectStore(COPY).put(head, HEAD);
			for (const { query, fresh } of entries) {
				const stored: StoredQuery | undefined = await settled(queries.get(query.key));
				if (fresh || stored === undefined || stored.page === query.page) {
					queries.put({ ...query, saved });
				}
			}
			await this.#sweep(queries);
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
				const { id, count, saves, owner } = (await readHead(transaction)) ?? newEpoch();
				if (user !== undefined && owner !== undefined && owner.user !== user) return;
				// In this order: a full disk has room again for the number.
				transaction.objectStore(QUERIES).clear();
				transaction.objectStore(COPY).put({ id, count: count + 1, saves }, HEAD);
			},
			'strict'
		);
	}

	/**
	 * Delete the queries past their lifetime, and of too many those that were
	 * saved first. One from the future was saved before the clock was set back, and
	 * lives that much longer; one that is ahead by a whole lifetime is deleted.
	 */
	async #sweep(queries: IDBObjectStore): Promise<boolean> {
		const { IDBKeyRange } = this.#browser;
		const confirmedAt = queries.index(CONFIRMED_AT);
		const now = this.#browser.Date.now();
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
			work(transaction).then(
				(value) => {
					result = value;
				},
				(error: unknown) => {
					reject(error);
					try {
						transaction.abort();
					} catch {
						// It ended with the request that failed.
					}
				}
			);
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
	return { id: randomName(), count: 0, saves: 0 };
}

export function randomName(): string {
	return crypto.getRandomValues(new Uint32Array(4)).join('-');
}

/** `undefined` if there is none, or what is there does not read as one. */
async function readHead(transaction: IDBTransaction): Promise<OfflineHead | undefined> {
	const stored: unknown = await settled(transaction.objectStore(COPY).get(HEAD));
	const { id, count, saves, owner } = (stored ?? {}) as Partial<OfflineHead>;
	if (typeof id !== 'string' || !Number.isSafeInteger(count) || !Number.isSafeInteger(saves)) {
		return undefined;
	}
	const epoch = { id, count: count!, saves: saves! };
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
