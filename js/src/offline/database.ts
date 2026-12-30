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
 * - `copy`: one record naming whose rows these are ({@link OfflineOwner}).
 * - `queries`: what each opted-in query last showed, confirmed rows only.
 *
 * Every transaction that reads or saves rows reads `copy` first, in the same
 * transaction: a page that was left behind (another user signed in, the copy
 * was deleted) can neither show rows of the new copy nor add its own to it.
 *
 * The version changes with the stored format, that of {@link CacheEngineSnapshot}
 * included. An upgrade deletes what the older version held: rows can be loaded
 * again. A store that cannot be loaded again (the command queue) must be
 * carried over instead.
 */
const VERSION = 1;
const COPY = 'copy';
const QUERIES = 'queries';
const CONFIRMED_AT = 'confirmedAt';

/** Whose rows a copy holds, and under which rights and schema. */
export type OfflineOwner = Readonly<{
	user: string;
	/** Sorted names of the tables that may be stored. */
	models: readonly string[];
	/** Issued by the server; absent until it has answered this user once. */
	scope?: ReplicaAuthoritativeScope | undefined;
}>;

/** The confirmed rows and lists of one query. */
export type StoredQuery = Readonly<{
	key: string;
	/** Wall-clock time of the last server answer that said so. */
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
	/** Some of its queries were past their lifetime. */
	| 'expired';

/** Whose copy is on disk now, and what became of the one before. */
export type OfflineClaim = Readonly<{
	owner: OfflineOwner;
	dropped?: OfflineDropReason | 'scope-changed';
}>;

export type OfflineBrowser = Pick<
	typeof globalThis,
	| 'indexedDB'
	| 'IDBKeyRange'
	| 'BroadcastChannel'
	| 'navigator'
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
	 * their lifetime are deleted either way.
	 *
	 * Only the page that opens the copy may `create` it: for one that was left
	 * behind, a copy that is gone or is somebody else's yields `undefined`. So
	 * does one with the caller's own scope under another user: the server issues
	 * a scope to one user, so the caller still has that user's session.
	 */
	claim(
		owner: OfflineOwner,
		options: Readonly<{ create: boolean; schemaHash?: string }>
	): Promise<OfflineClaim | undefined> {
		return this.#transact('readwrite', async (transaction) => {
			const held = await readOwner(transaction);
			if (!options.create && !sameHolder(held, owner)) return undefined;
			if (
				held?.scope !== undefined &&
				owner.scope !== undefined &&
				held.user !== owner.user &&
				sameScope(held.scope, owner.scope)
			) return undefined;
			const queries = transaction.objectStore(QUERIES);
			const reason = held === undefined ? undefined : difference(held, owner, options.schemaHash);
			const kept = held !== undefined && reason === undefined;
			if (!kept) queries.clear();
			const expired = kept && (await this.#sweep(queries));
			const scope = owner.scope ?? (kept ? held.scope : undefined);
			const next: OfflineOwner = {
				user: owner.user,
				models: owner.models,
				...(scope === undefined ? {} : { scope })
			};
			transaction.objectStore(COPY).put(next, COPY);
			const dropped = reason ?? (expired ? 'expired' : undefined);
			return { owner: next, ...(dropped === undefined ? {} : { dropped }) };
		});
	}

	/** One query of `owner`'s copy, if it is still the copy on disk. */
	read(owner: OfflineOwner, key: string): Promise<StoredQuery | undefined> {
		return this.#transact('readonly', async (transaction) => {
			if (!sameOwner(await readOwner(transaction), owner)) return undefined;
			const stored: StoredQuery | undefined = await settled(
				transaction.objectStore(QUERIES).get(key)
			);
			return stored !== undefined && this.current(stored.confirmedAt)
				? stored
				: undefined;
		});
	}

	/**
	 * Save what `owner`'s pages saw, unless the disk already holds something
	 * newer. `false`: the copy on disk is not `owner`'s, and nothing was saved.
	 */
	save(owner: OfflineOwner, entries: readonly StoredQuery[]): Promise<boolean> {
		return this.#transact('readwrite', async (transaction) => {
			if (!sameOwner(await readOwner(transaction), owner)) return false;
			const queries = transaction.objectStore(QUERIES);
			await this.#sweep(queries);
			for (const entry of entries) {
				const stored: StoredQuery | undefined = await settled(queries.get(entry.key));
				if (stored === undefined || stored.confirmedAt <= entry.confirmedAt) {
					queries.put(entry);
				}
			}
			return true;
		});
	}

	/** Delete the copy: only if it is `owner`'s, or whoever's it is. */
	erase(owner?: OfflineOwner): Promise<void> {
		return this.#transact('readwrite', async (transaction) => {
			if (owner !== undefined && !sameHolder(await readOwner(transaction), owner)) return;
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

	/** Whether what was confirmed then may still be shown. A clock set back ends it too. */
	current(confirmedAt: number): boolean {
		const age = this.#browser.Date.now() - confirmedAt;
		return age >= 0 && age < this.#lifetimeMs;
	}

	/** Delete the queries past their lifetime; whether there were any. */
	async #sweep(queries: IDBObjectStore): Promise<boolean> {
		const now = this.#browser.Date.now();
		const confirmedAt = queries.index(CONFIRMED_AT);
		const { IDBKeyRange } = this.#browser;
		const ended = [
			...(await settled(
				confirmedAt.getAllKeys(IDBKeyRange.upperBound(now - this.#lifetimeMs))
			)),
			...(await settled(confirmedAt.getAllKeys(IDBKeyRange.lowerBound(now, true))))
		];
		for (const key of ended) queries.delete(key);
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

/** `undefined` also when what is there does not read as an owner. */
async function readOwner(transaction: IDBTransaction): Promise<OfflineOwner | undefined> {
	const stored: unknown = await settled(transaction.objectStore(COPY).get(COPY));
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
): OfflineClaim['dropped'] {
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
