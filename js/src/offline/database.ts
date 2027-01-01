import type { CacheEngineSnapshot } from '../internal/cache-engine.js';
import {
	parseAuthoritativeScope,
	sameScope,
	sameSession
} from '../replica/distributed-replica/hydration.js';
import {
	parseDistributedTrustedPresetInventory,
	type DistributedTrustedPreset
} from '../protocol.js';
import type { ReplicaAuthoritativeScope } from '../replica/types.js';

/**
 * The copy on disk: one IndexedDB database per application, holding the rows
 * of **one** user at a time, and the commands that await their answer, of any.
 *
 * - `copy`: one record, the {@link OfflineHead}: the epoch, and whose rows
 *   these are.
 * - `queries`: what each opted-in query last showed, confirmed rows only.
 * - `commands`: one {@link KeptCommand} each, in the order of issue. They outlive
 *   the copy, for nothing can bring them back; only `erase` deletes them with it.
 *
 * No clock and no message says which of two pages is behind, but the epoch
 * does: every deletion and every change of the owner raises it in its own
 * transaction. A transaction that saves compares it with the one its page read,
 * and one that reads tells it, with the owner, beside the rows. So every tab may
 * save for itself, and one that was left behind can neither show rows of a new
 * copy, nor add to it, nor begin a deleted one again.
 *
 * The version changes with the stored format, that of {@link CacheEngineSnapshot}
 * included. A new one deletes the rows it finds, which can be loaded again, and
 * turns offline use off where a tab of an earlier version blocks it. Version 1 had
 * no commands. One after this carries them over, and keeps the three stores and the
 * head: a page of an earlier version may sign its user out, and does so in there.
 */
const VERSION = 2;
const COPY = 'copy';
const HEAD = 'head';
const QUERIES = 'queries';
const COMMANDS = 'commands';
const CONFIRMED_AT = 'confirmedAt';
const SAVED = 'saved';
/**
 * How many commands of one session may wait, whichever tabs they are from. Each prediction
 * is shown over all those before it, so a page gets slower with the square.
 */
export const MAX_KEPT = 256;
/** Queries with free text as a variable would otherwise pile up without end. */
const MAX_QUERIES = 100;
/** How long the disk may take. One that hangs never says so, and somebody waits for it. */
const ANSWERS_MS = 30_000;

/** Whose something is: the server's word. */
export type OfflineSession = Readonly<{
	user: string;
	/** The organization, or other tenant, this user was in; absent if the server named none. */
	tenant?: string | undefined;
}>;

/** Whose rows a copy holds, and under which rights and schema: the server's word. */
export type OfflineOwner = OfflineSession & Readonly<{
	/** Sorted names of the tables that may be stored. */
	models: readonly string[];
	scope: ReplicaAuthoritativeScope;
	/** What the server told of this user for predictions, under this scope. */
	trustedPresets: readonly DistributedTrustedPreset[];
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

/**
 * A command that no recorded answer is known to. It is for nobody else to see or to send
 * than who issued it, and in the tenant that they were in.
 */
export type KeptCommand = OfflineSession & Readonly<{
	/** Given by the database: the order of issue, also among several pages. */
	order: number;
	commandId: string;
	name: string;
	/** With everything that was generated for it; absent if the command has none. */
	input?: unknown;
	/** It was given to the network at least once, so the server may have run it. */
	sent: boolean;
	/** Why it is not sent any more: its user has to decide. */
	refused?: string;
}>;

/** Why an earlier copy, or part of it, is not shown or was deleted. */
export type OfflineDropReason =
	/** It was another user's, or of another tenant of this one. */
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
		navigator?: Readonly<{ locks?: Pick<LockManager, 'request'> }>;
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

	/**
	 * `lost` runs when the browser takes the database away, or a page with a later
	 * version waits for it: then it is to be closed. `any`: as it is, also if a later
	 * version has made it.
	 */
	static open(
		browser: OfflineBrowser,
		name: string,
		lifetimeMs: number,
		lost: () => void,
		any = false
	): Promise<OfflineDatabase> {
		let late = false;
		const opening = new Promise<OfflineDatabase>((resolve, reject) => {
			const request = browser.indexedDB.open(name, any ? undefined : VERSION);
			request.onupgradeneeded = () => {
				const database = request.result;
				for (const store of [...database.objectStoreNames]) database.deleteObjectStore(store);
				database.createObjectStore(COPY);
				database.createObjectStore(COMMANDS, { keyPath: 'order', autoIncrement: true });
				const queries = database.createObjectStore(QUERIES, { keyPath: 'key' });
				queries.createIndex(CONFIRMED_AT, CONFIRMED_AT);
				queries.createIndex(SAVED, SAVED);
			};
			request.onerror = () => reject(request.error);
			request.onsuccess = () => {
				const database = request.result;
				const stores = [...database.objectStoreNames];
				if (late || ![COPY, QUERIES, COMMANDS].every((store) => stores.includes(store))) {
					database.close();
					return reject(new Error('the offline copy is not of this application'));
				}
				database.onversionchange = lost;
				database.onclose = lost;
				resolve(new OfflineDatabase(browser, database, lifetimeMs));
			};
		});
		return inTime(browser, opening, () => {
			late = true;
			return new SilentError();
		});
	}

	/** Delete a database of any version, once every page has let go of it. */
	static async delete(browser: OfflineBrowser, name: string): Promise<void> {
		const deleted = settled(browser.indexedDB.deleteDatabase(name));
		await inTime(browser, deleted, () => new SilentError());
	}

	close(): void {
		this.#database.close();
	}

	/**
	 * What is on the disk now, with the commands of `user` in any tenant, and whether anything was
	 * past its lifetime, which is deleted. Adds nothing but the first epoch: a copy
	 * can be read while the disk is full.
	 */
	look(
		user: string
	): Promise<Readonly<{ head: OfflineHead; expired: boolean; commands: readonly KeptCommand[] }>> {
		return this.#transact('readwrite', async (transaction) => {
			const queries = transaction.objectStore(QUERIES);
			let head = await readHead(transaction);
			if (head === undefined) {
				head = newEpoch();
				transaction.objectStore(COPY).put(head, HEAD);
			}
			return {
				head,
				expired: await this.#sweep(queries, this.#browser.Date.now()),
				commands: await readCommands(transaction.objectStore(COMMANDS), user)
			};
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
	 * the same user's, in the same tenant, under the same rights and schema, and of no
	 * table that is no longer opted in; `dropped` says why it did not.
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
	 * Delete the copy and end the epoch: all of it or, rejecting, nothing. If `user`
	 * was `refused`, nothing is done to a copy that is another user's, and the
	 * commands stay. If they signed out, whoever's copy it is goes, and with it the
	 * commands of `user`, or else of the owner, in every tenant: those are returned.
	 */
	erase(user: string | null, refused: boolean): Promise<readonly KeptCommand[]> {
		return this.#transact(
			'readwrite',
			async (transaction) => {
				const { owner, ...head } = (await readHead(transaction)) ?? newEpoch();
				if (refused && owner !== undefined && owner.user !== user) return [];
				const count = head.count + 1;
				// In this order: a full disk has room again for the number.
				transaction.objectStore(QUERIES).clear();
				const store = transaction.objectStore(COMMANDS);
				const commands = refused ? [] : await readCommands(store, user ?? owner?.user);
				for (const { order } of commands) store.delete(order);
				transaction.objectStore(COPY).put({ ...head, count, erased: count }, HEAD);
				return commands;
			},
			'strict'
		);
	}

	/**
	 * Keep a command, after all there are unless it has been there before, and yield its
	 * place, or do nothing and yield `undefined` if the epoch is another: its user may
	 * have signed out. One that is there stays as it is, but for one that was refused:
	 * this is its user's decision, and it is issued anew.
	 */
	keep(
		epoch: OfflineHead,
		command: Omit<KeptCommand, 'order'> & Partial<Pick<KeptCommand, 'order'>>
	): Promise<number | 'full' | undefined> {
		let order: number | undefined;
		const keeping = this.#transact('readwrite', async (transaction) => {
			if (!sameEpoch(await readHead(transaction), epoch)) return undefined;
			const store = transaction.objectStore(COMMANDS);
			const commands = (await readCommands(store, command.user)).filter((other) =>
				sameSession(other, command)
			);
			const held = commands.find(({ commandId }) => commandId === command.commandId);
			if (held !== undefined && held.refused === undefined) return held.order;
			const waiting = commands.filter(({ refused }) => refused === undefined);
			if (command.order === undefined && waiting.length >= MAX_KEPT) return 'full';
			if (held !== undefined) store.delete(held.order);
			const kept = held === undefined ? command : { ...command, sent: held.sent };
			return (order = (await settled(store.put(kept))) as number);
		});
		return keeping.catch((error: unknown) => {
			// Maybe it is there, and is sent some day: nobody may hear that it is not.
			if (error instanceof SilentError && error.unsure && order !== undefined) return order;
			throw error;
		});
	}

	/**
	 * The commands of a session, in order, or `undefined` if the epoch is another. The
	 * first that is to be sent is marked as `sent` if `sends` says so: so whoever
	 * sends it has compared the epoch just before.
	 */
	commands(
		epoch: OfflineHead,
		session: OfflineSession,
		sends: (command: KeptCommand) => boolean
	): Promise<readonly KeptCommand[] | undefined> {
		return this.#transact('readwrite', async (transaction) => {
			if (!sameEpoch(await readHead(transaction), epoch)) return undefined;
			const store = transaction.objectStore(COMMANDS);
			const commands = (await readCommands(store, session.user)).filter((command) =>
				sameSession(command, session)
			);
			const first = commands.find(({ refused }) => refused === undefined);
			if (first !== undefined && sends(first) && !first.sent) {
				store.put({ ...first, sent: true });
			}
			return commands;
		});
	}

	/**
	 * Delete a command, for its answer is known; if only one that is `unsent`, unless the
	 * server may have it; or leave it to its user, for it was `refused`. Yields whether
	 * that is done: of one that another page has deleted only the first is.
	 */
	settle(
		order: number,
		how: 'answered' | 'unsent' | Readonly<{ refused: string; sent: boolean | undefined }>
	): Promise<Readonly<{ sent: boolean }> | false> {
		return this.#transact('readwrite', async (transaction) => {
			const store = transaction.objectStore(COMMANDS);
			const command: KeptCommand | undefined = await settled(store.get(order));
			if (command === undefined) return how === 'answered' && { sent: true };
			if (how === 'unsent' && command.sent) return false;
			if (typeof how === 'string') {
				store.delete(order);
				return command;
			}
			const { refused, sent = command.sent } = how;
			store.put({ ...command, refused, sent });
			return { sent };
		});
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

	/**
	 * Run `work` in one transaction: all of it is on disk, or none. If the disk takes too
	 * long, this connection ends, and with it all that is asked of it from then on.
	 */
	async #transact<T>(
		mode: IDBTransactionMode,
		work: (transaction: IDBTransaction) => Promise<T>,
		durability: IDBTransactionDurability = 'default'
	): Promise<T> {
		const transaction = this.#database.transaction([COPY, QUERIES, COMMANDS], mode, { durability });
		const done = new Promise<T>((resolve, reject) => {
			let result: T;
			transaction.oncomplete = () => resolve(result);
			transaction.onabort = () =>
				reject(transaction.error ?? new Error('the offline copy could not be used'));
			// A request that fails ends the transaction, and nothing of it stays.
			work(transaction).then((value) => (result = value), reject);
		});
		return inTime(this.#browser, done, () => {
			this.#database.close();
			try {
				transaction.abort();
				return new SilentError();
			} catch {
				// The browser is about to keep it, and cannot be stopped.
				return new SilentError(true);
			}
		});
	}
}

/** The disk does not answer. `unsure`: what it was given may be there all the same. */
class SilentError extends Error {
	constructor(readonly unsure = false) {
		super('the disk does not answer');
	}
}

/** What `done` yields, or a rejection with what `late` yields if that takes too long. */
function inTime<T>(browser: OfflineBrowser, done: Promise<T>, late: () => Error): Promise<T> {
	return new Promise((resolve, reject) => {
		const waiting = browser.setTimeout(() => reject(late()), ANSWERS_MS);
		const ended = (): void => browser.clearTimeout(waiting);
		done.then(resolve, reject).finally(ended);
	});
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
	const { user, tenant, models, scope, trustedPresets } = (owner ?? {}) as Partial<OfflineOwner>;
	if (typeof user !== 'string' || !Array.isArray(models)) return epoch;
	try {
		return {
			...epoch,
			owner: {
				user,
				tenant,
				models,
				scope: parseAuthoritativeScope(scope),
				trustedPresets: parseDistributedTrustedPresetInventory(trustedPresets, 'owner')
			}
		};
	} catch {
		return epoch;
	}
}

async function readCommands(
	store: IDBObjectStore,
	user: string | undefined
): Promise<readonly KeptCommand[]> {
	const commands: KeptCommand[] = await settled(store.getAll());
	return commands.filter((command) => command.user === user);
}

export function sameEpoch(held: OfflineHead | undefined, known: OfflineHead): boolean {
	return held?.id === known.id && held.count === known.count;
}

/** Why what `held` owns cannot go on as `owner`'s. */
function difference(held: OfflineOwner, owner: OfflineOwner): OfflineDropReason | undefined {
	if (!sameSession(held, owner)) return 'other-user';
	if (!held.models.every((model) => owner.models.includes(model))) return 'models-changed';
	if (held.scope.schemaHash !== owner.scope.schemaHash) return 'schema-changed';
	return sameScope(held.scope, owner.scope) ? undefined : 'scope-changed';
}

export function sameOwner(held: OfflineOwner, owner: OfflineOwner): boolean {
	return difference(held, owner) === undefined && held.models.length === owner.models.length;
}
