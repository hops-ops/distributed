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
 * - `copy`: whose rows these are ({@link OfflineOwner}), and the latest time
 *   any page looked at them.
 * - `queries`: what each opted-in query last showed, confirmed rows only.
 *
 * Every transaction that reads or saves rows reads the owner first, in the
 * same transaction. So every tab may save for itself: one that was left behind
 * (another user signed in, the copy was deleted) can neither show rows of the
 * new copy nor add its own to it, and of two saves of one query the one the
 * server confirmed later stays.
 *
 * The version changes with the stored format, that of {@link CacheEngineSnapshot}
 * included. An upgrade deletes what the older version held: rows can be loaded
 * again. A store that cannot be loaded again (the command queue) must be
 * carried over instead.
 */
const VERSION = 1;
const COPY = 'copy';
const OWNER = 'owner';
const SEEN_AT = 'seenAt';
const QUERIES = 'queries';
const CONFIRMED_AT = 'confirmedAt';
/** Queries with free text as a variable would otherwise pile up without end. */
const MAX_QUERIES = 100;
/** How far a clock may be corrected backwards without ending the copy. */
const CLOCK_SLACK_MS = 60_000;

/** Whose rows a copy holds, and under which rights and schema. */
export type OfflineOwner = Readonly<{
	user: string;
	/** Sorted names of the tables that may be stored. */
	models: readonly string[];
	/** Issued by the server to this very user; absent until it has answered once. */
	scope?: ReplicaAuthoritativeScope | undefined;
}>;

/** The confirmed rows and lists of one query. */
export type StoredQuery = Readonly<{
	key: string;
	/** Wall-clock time of the server's last answer to this query. */
	confirmedAt: number;
	cache: CacheEngineSnapshot;
}>;

/** Why an earlier copy, or part of it, was deleted instead of opened. */
export type OfflineDropReason =
	/** It was another user's. */
	| 'other-user'
	/** It held a table that is no longer listed. */
	| 'models-changed'
	/** It was stored under another schema of the service. */
	| 'schema-changed'
	/** It was stored under other rights of this user. */
	| 'scope-changed'
	/** Some of its queries were past their lifetime, or the clock was set back. */
	| 'expired';

/** Whose copy is on disk now, and what became of the one before. */
export type OfflineClaim = Readonly<{
	owner: OfflineOwner;
	dropped?: OfflineDropReason;
}>;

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
				database
					.createObjectStore(QUERIES, { keyPath: 'key' })
					.createIndex(CONFIRMED_AT, CONFIRMED_AT);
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

	/** Whose rows are on disk now. */
	owner(): Promise<OfflineOwner | undefined> {
		return this.#transact('readonly', readOwner);
	}

	/**
	 * Make the copy `owner`'s. What is there is kept when it is the same user's,
	 * holds no table that is no longer opted in, and has the scope and schema the
	 * caller knows; otherwise it is deleted and an empty copy begins. Queries past
	 * their lifetime are deleted either way. Adds nothing if nothing changes: a
	 * copy can be read while the disk is full.
	 *
	 * Only the page that opens the copy may `create` it: for one that was left
	 * behind, a copy that is gone or is somebody else's yields `undefined`.
	 */
	claim(
		owner: OfflineOwner,
		options: Readonly<{ create: boolean; schemaHash?: string }>
	): Promise<OfflineClaim | undefined> {
		return this.#transact('readwrite', async (transaction) => {
			const held = await readOwner(transaction);
			if (!options.create && !sameHolder(held, owner)) return undefined;
			const copy = transaction.objectStore(COPY);
			const queries = transaction.objectStore(QUERIES);
			const setBack = this.#browser.Date.now() < (await seenAt(copy)) - CLOCK_SLACK_MS;
			const changed =
				held === undefined ? undefined : difference(held, owner, options.schemaHash);
			const kept = held !== undefined && changed === undefined;
			if (!kept || setBack) queries.clear();
			if (setBack) copy.delete(SEEN_AT);
			const expired = (await this.#sweep(queries)) || setBack;
			const scope = owner.scope ?? (kept ? held.scope : undefined);
			const next: OfflineOwner = {
				user: owner.user,
				models: owner.models,
				...(scope === undefined ? {} : { scope })
			};
			if (!sameOwner(held, next)) copy.put(next, OWNER);
			const dropped = changed ?? (kept && expired ? 'expired' : undefined);
			return { owner: next, ...(dropped === undefined ? {} : { dropped }) };
		});
	}

	/** What is stored of these queries, if the copy on disk is still `owner`'s. */
	read(owner: OfflineOwner, keys: readonly string[]): Promise<StoredQuery[]> {
		return this.#transact('readonly', async (transaction) => {
			if (!sameOwner(await readOwner(transaction), owner)) return [];
			const queries = transaction.objectStore(QUERIES);
			const stored: (StoredQuery | undefined)[] = await Promise.all(
				keys.map((key) => settled(queries.get(key)))
			);
			return stored.filter((query) => query !== undefined);
		});
	}

	/**
	 * Save what `owner`'s page saw, unless the disk already holds a later answer.
	 * `false`: the copy on disk is not `owner`'s, and nothing was saved.
	 */
	save(owner: OfflineOwner, entries: readonly StoredQuery[]): Promise<boolean> {
		return this.#transact('readwrite', async (transaction) => {
			if (!sameOwner(await readOwner(transaction), owner)) return false;
			const queries = transaction.objectStore(QUERIES);
			for (const entry of entries) {
				const stored: StoredQuery | undefined = await settled(queries.get(entry.key));
				if (stored === undefined || stored.confirmedAt <= entry.confirmedAt) {
					queries.put(entry);
				}
			}
			await this.#sweep(queries);
			await this.#look(transaction);
			return true;
		});
	}

	/** Delete the copy: only if it is `user`'s, or whoever's it is. */
	erase(user?: string): Promise<void> {
		return this.#transact('readwrite', async (transaction) => {
			if (user !== undefined && (await readOwner(transaction))?.user !== user) return;
			transaction.objectStore(COPY).clear();
			transaction.objectStore(QUERIES).clear();
		});
	}

	/** Delete the queries past their lifetime. */
	sweep(): Promise<void> {
		return this.#transact('readwrite', async (transaction) => {
			await this.#sweep(transaction.objectStore(QUERIES));
		});
	}

	/** Note that somebody looked at the copy now, so that the clock cannot go back. */
	look(): Promise<void> {
		return this.#transact('readwrite', async (transaction) => {
			if ((await readOwner(transaction)) !== undefined) await this.#look(transaction);
		});
	}

	async #look(transaction: IDBTransaction): Promise<void> {
		const copy = transaction.objectStore(COPY);
		const now = this.#browser.Date.now();
		if ((await seenAt(copy)) < now) copy.put(now, SEEN_AT);
	}

	/** Delete the queries past their lifetime, and the oldest of too many. */
	async #sweep(queries: IDBObjectStore): Promise<boolean> {
		const confirmedAt = queries.index(CONFIRMED_AT);
		const oldest = this.#browser.Date.now() - this.#lifetimeMs;
		const ended = await settled(
			confirmedAt.getAllKeys(this.#browser.IDBKeyRange.upperBound(oldest))
		);
		const stored = await settled(confirmedAt.getAllKeys());
		for (const key of [...ended, ...stored.slice(ended.length, -MAX_QUERIES)]) {
			queries.delete(key);
		}
		return ended.length > 0;
	}

	/** Run `work` in one transaction: all of it is on disk, or none. */
	#transact<T>(
		mode: IDBTransactionMode,
		work: (transaction: IDBTransaction) => Promise<T>
	): Promise<T> {
		return new Promise((resolve, reject) => {
			const transaction = this.#database.transaction([COPY, QUERIES], mode);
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

/** The latest time a page looked at the copy; 0 if none did. */
async function seenAt(copy: IDBObjectStore): Promise<number> {
	return Number(await settled<unknown>(copy.get(SEEN_AT))) || 0;
}

/** `undefined` also when what is there does not read as an owner. */
async function readOwner(transaction: IDBTransaction): Promise<OfflineOwner | undefined> {
	const stored: unknown = await settled(transaction.objectStore(COPY).get(OWNER));
	const { user, models, scope } = (stored ?? {}) as Partial<OfflineOwner>;
	if (typeof user !== 'string' || !Array.isArray(models)) return undefined;
	try {
		return {
			user,
			models,
			...(scope === undefined ? {} : { scope: parseAuthoritativeScope(scope) })
		};
	} catch {
		return undefined;
	}
}

/** Why `held` cannot go on as `owner`'s copy. */
function difference(
	held: OfflineOwner,
	owner: OfflineOwner,
	schemaHash = owner.scope?.schemaHash
): OfflineDropReason | undefined {
	if (held.user !== owner.user) return 'other-user';
	if (!held.models.every((model) => owner.models.includes(model))) return 'models-changed';
	if (held.scope === undefined) return undefined;
	if (schemaHash !== undefined && held.scope.schemaHash !== schemaHash) return 'schema-changed';
	if (owner.scope !== undefined && !sameScope(held.scope, owner.scope)) return 'scope-changed';
	return undefined;
}

/** The same user under the same configuration, whatever the server's scope. */
export function sameHolder(held: OfflineOwner | undefined, owner: OfflineOwner): boolean {
	return (
		held !== undefined &&
		held.user === owner.user &&
		held.models.length === owner.models.length &&
		held.models.every((model, at) => model === owner.models[at])
	);
}

export function sameOwner(held: OfflineOwner | undefined, owner: OfflineOwner): boolean {
	return (
		sameHolder(held, owner) &&
		(held!.scope === undefined || owner.scope === undefined
			? held!.scope === owner.scope
			: sameScope(held!.scope, owner.scope))
	);
}
