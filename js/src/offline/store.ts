import {
	createCacheEngine,
	type CacheEngine,
	type CacheEngineSnapshot
} from '../internal/cache-engine.js';
import { compareDistributedDecimal, type DistributedProtocolEnvelope } from '../protocol.js';
import { backoffDelay } from '../lib/backoff.js';
import { reportUnhandledError } from '../lib/report.js';
import { graphqlError } from '../replica/distributed-replica/helpers.js';
import { reachableConfirmedState, sameScope } from '../replica/distributed-replica/hydration.js';
import type { RenderedOperation } from '../replica/distributed-replica/types.js';
import { materializeReplicaOperation } from '../replica/materialize.js';
import { replicaOffline, type ReplicaOfflineHost } from '../replica/offline-hook.js';
import { runtimeRoot, type RuntimeObjectSelection } from '../replica/selection.js';
import type { DistributedReplica, ReplicaAuthoritativeScope } from '../replica/types.js';
import {
	OfflineDatabase,
	sameHolder,
	sameOwner,
	type OfflineBrowser,
	type OfflineClaim,
	type OfflineOwner,
	type StoredQuery
} from './database.js';
import type { OfflineCopy, OfflineOffReason, OfflineOptions, OfflineState } from './index.js';

/** How long after a change it is saved, so that a burst is saved once. */
const SAVE_DELAY_MS = 500;
const MAX_TIMER_MS = 2 ** 31 - 1;
/** How often a copy on the screen asks whether the server is back. */
const ASK_AGAIN = { baseMs: 2_000, maxMs: 60_000 };
const EMPTY_CACHE: CacheEngineSnapshot = { version: 1, records: [], indexes: [] };
const EVERYTHING = { dependencies: [], models: [], relationships: [] } as const;

/** What the tabs of one browser profile tell each other. */
type TabMessage =
	/** To the writer: save these for me. */
	| Readonly<{ kind: 'save'; owner: OfflineOwner; entries: readonly StoredQuery[] }>
	/** From the writer: these are on disk. */
	| Readonly<{ kind: 'saved'; entries: readonly Pick<StoredQuery, 'key' | 'confirmedAt'>[] }>
	/** A tab became the writer: send it what is not on disk yet. */
	| Readonly<{ kind: 'writer' }>
	/** The copy was opened, confirmed or deleted: look whose it is. */
	| Readonly<{ kind: 'look' }>;

type Watched = {
	readonly operation: RenderedOperation;
	readonly stop: () => void;
	/** What it shows was not in `#unsaved` yet, or was not all the server's. */
	dirty: boolean;
};

/**
 * Fills a replica from the copy on disk before the server has answered, and
 * keeps that copy up to date afterwards. `index.ts` states the rules.
 *
 * The copy never gives the replica a scope. Its rows are placed at revision 0
 * (`offline-hook.ts`) while `replica.scope` stays `undefined`, so commands wait
 * for the server, and nothing stored is sent to it, exactly as without a copy.
 */
export class OfflineStore implements OfflineCopy {
	readonly #replica: DistributedReplica;
	readonly #browser: OfflineBrowser;
	readonly #options: OfflineOptions;
	readonly #name: string;
	/** Whose copy this tab reads and saves; its scope is the one on disk or, once confirmed, the server's. */
	#owner: OfflineOwner;
	#engine!: CacheEngine;
	#state: OfflineState = { status: 'opening', unconfirmed: false };
	readonly #listeners = new Set<Readonly<{ run: (state: OfflineState) => void }>>();

	/** A server answered under `#owner.scope`. */
	#confirmed = false;
	/** The replica dropped its credential since the application named the user. */
	#purged = false;
	#closed = false;

	/** The rendered queries that may be stored. */
	readonly #watched = new Map<string, Watched>();
	/** When the server last answered anything, or had rendered the page. */
	#answeredAt: number;
	/** When the server last confirmed what a query shows. */
	readonly #confirmedAt = new Map<string, number>();
	/** What this tab saw and no tab has saved yet. */
	readonly #unsaved = new Map<string, StoredQuery>();
	/** The lists shown from the copy, and when the server last answered each. */
	readonly #placedLists = new Map<string, number>();
	/** The server's revision of every field shown from the copy. */
	readonly #placedFields = new Map<string, Record<string, string>>();

	#database: OfflineDatabase | undefined;
	#channel: BroadcastChannel | undefined;
	readonly #lockRequest = new AbortController();
	#releaseLock: (() => void) | undefined;
	/** Database work, one after the other. */
	#work: Promise<void> = Promise.resolve();
	#saveTimer: ReturnType<typeof setTimeout> | undefined;
	#expiryTimer: ReturnType<typeof setTimeout> | undefined;
	#askTimer: ReturnType<typeof setTimeout> | undefined;
	#asked = 0;

	constructor(
		replica: DistributedReplica,
		options: OfflineOptions,
		browser: OfflineBrowser = globalThis
	) {
		this.#replica = replica;
		this.#browser = browser;
		this.#options = options;
		this.#answeredAt = browser.Date.now();
		this.#name = `distributed-offline:${options.name ?? ''}`;
		this.#owner = {
			user: options.user ?? '',
			models: [...new Set(options.models)].sort()
		};
		if (!supported(browser)) {
			this.#close('unsupported');
		} else if (options.user === null) {
			// A failure is in the state.
			this.signOut().catch(() => undefined);
		} else {
			this.#start();
		}
	}

	get(): OfflineState {
		return this.#state;
	}

	subscribe(run: (state: OfflineState) => void): () => void {
		const listener = { run };
		this.#listeners.add(listener);
		run(this.#state);
		return () => {
			this.#listeners.delete(listener);
		};
	}

	async signOut(): Promise<void> {
		this.#close('signed-out');
		await this.#work;
		if (supported(this.#browser)) await this.#erase();
	}

	destroy(): void {
		this.#save();
		this.#close('closed');
	}

	#start(): void {
		const host = (this.#replica as Partial<ReplicaOfflineHost>)[replicaOffline];
		if (host === undefined) throw new TypeError('openOffline requires a distributed replica');
		const { engine, rendered } = host({
			rendered: (key, operation) => this.#rendered(key, operation),
			released: (key) => this.#released(key),
			answered: (key, answer) => this.#answered(key, answer),
			failed: (error) => this.#failed(error),
			purged: () => {
				this.#purged = true;
				this.#placedLists.clear();
				this.#placedFields.clear();
				this.#update({ unconfirmed: false });
			}
		});
		this.#engine = engine;
		for (const [key, operation] of rendered) this.#rendered(key, operation);
		this.#browser.addEventListener('pagehide', this.#save);
		this.#browser.addEventListener('visibilitychange', this.#visibilityChanged);
		this.#browser.addEventListener('online', this.#askServer);
		this.#work = this.#open().catch((error: unknown) => this.#storageFailed(error));
	}

	async #open(): Promise<void> {
		const database = await OfflineDatabase.open(
			this.#browser,
			this.#name,
			this.#options.lifetimeMs,
			() => this.#close('replaced')
		);
		this.#database = database;
		if (this.#closed) return;
		this.#channel = new this.#browser.BroadcastChannel(this.#name);
		this.#channel.onmessage = ({ data }) => this.#received(data as TabMessage);
		this.#settle();
		const claim = await database.claim(this.#owner, { create: true });
		if (!this.#claimed(claim)) return;
		// An answer that arrived meanwhile knows the scope better than the disk;
		// `#confirm` has queued the comparison.
		if (!this.#confirmed) this.#owner = claim.owner;
		this.#update({ status: 'on' });
		this.#elect();
		for (const key of this.#watched.keys()) this.#fill(key);
	}

	/** One tab holds the lock for as long as it lives, and it alone saves. */
	#elect(): void {
		this.#browser.navigator.locks
			.request(this.#name, { signal: this.#lockRequest.signal }, () => {
				if (this.#closed) return undefined;
				return new Promise<void>((release) => {
					this.#releaseLock = release;
					this.#tell({ kind: 'writer' });
					this.#handOver();
				});
			})
			.catch((error: unknown) => this.#storageFailed(error));
	}

	#received(message: TabMessage): void {
		switch (message.kind) {
			case 'save':
				if (this.#releaseLock === undefined) return;
				return this.#run(async (database) => {
					const saved = await database.save(message.owner, message.entries);
					if (saved) this.#tell({ kind: 'saved', entries: message.entries.map(savedAt) });
				});
			case 'saved':
				return this.#forgetUnsaved(message.entries);
			case 'writer':
				return this.#handOver();
			case 'look':
				return this.#run((database) => this.#look(database));
		}
	}

	/* What the replica reports. */

	#rendered(key: string, operation: RenderedOperation): void {
		if (this.#closed || this.#watched.has(key)) return;
		if (!mayStore(operation, this.#owner.models)) return;
		const { artifact, variables } = operation;
		const materialize = (reader: Parameters<typeof materializeReplicaOperation>[0]) =>
			materializeReplicaOperation(reader, artifact, variables);
		const stop = this.#engine.watch(
			(visible) => {
				// Reading the visible rows subscribes to every row and list of the
				// query; only what the server confirmed counts as a change.
				materialize(visible);
				const { complete, data } = this.#engine.readConfirmed(materialize);
				return { complete, data };
			},
			() => this.#changed(key)
		);
		this.#watched.set(key, { operation, stop, dirty: false });
		// Rows that are there already may differ from the copy.
		this.#changed(key, this.#confirmedAt.get(key));
		if (this.#state.status === 'on') this.#fill(key);
	}

	#released(key: string): void {
		const watched = this.#watched.get(key);
		if (watched === undefined) return;
		if (watched.dirty) this.#save();
		watched.stop();
		this.#watched.delete(key);
	}

	#answered(key: string, answer: DistributedProtocolEnvelope): void {
		if (this.#closed) return;
		this.#confirm({
			protocolVersion: 1,
			schemaHash: answer.schemaHash,
			authorizationGeneration: answer.authorizationGeneration,
			cacheScope: answer.cacheScope
		});
		if (answer.snapshot === undefined) return;
		this.#answeredAt = this.#browser.Date.now();
		this.#changed(key);
	}

	/** Not reaching the server says nothing about the copy; being refused does. */
	#failed(error: unknown): void {
		if (this.#confirmed) return;
		const code = graphqlError(error).extensions?.code;
		if (code === 'UNAUTHENTICATED' || code === 'FORBIDDEN') this.#close('refused', true);
	}

	/* Whose rows these are. */

	/** The server's word on the scope, also when hydration brought it. */
	#settle(): void {
		const scope = this.#replica.scope;
		if (!this.#closed && scope !== undefined) this.#confirm(scope);
	}

	/**
	 * The first answer confirms the copy or deletes it. A scope other than the
	 * one known may be another user's session, and so may any scope after the
	 * credential changed: the application named the user for the credential it
	 * had then, so it has to open the store again. Only a new schema changes the
	 * scope of the same session; the copy then begins again.
	 */
	#confirm(scope: ReplicaAuthoritativeScope): void {
		const known = this.#owner.scope;
		if (known === undefined ? this.#purged : !sameScope(known, scope)) {
			if (this.#confirmed || this.#purged || known?.schemaHash === scope.schemaHash) {
				return this.#close('scope-changed', true);
			}
			this.#unplace();
		} else if (this.#confirmed) {
			return;
		}
		this.#confirmed = true;
		this.#owner = { ...this.#owner, scope };
		this.#update({ unconfirmed: false });
		this.#run(async (database) => {
			this.#claimed(await database.claim(this.#owner, { create: false }));
		});
	}

	/** Go on with what the disk said; whether there is something to go on with. */
	#claimed(claim: OfflineClaim | undefined): claim is OfflineClaim {
		if (this.#closed) return false;
		if (claim === undefined) this.#close('replaced');
		else if (claim.dropped === 'scope-changed') this.#close('scope-changed', true);
		else {
			if (claim.dropped !== undefined) this.#update({ reason: claim.dropped });
			this.#tell({ kind: 'look' });
		}
		return !this.#closed;
	}

	/**
	 * Another tab changed the copy, or this page was frozen: is it still the one
	 * this page opened? Whoever opened it last decides.
	 */
	async #look(database: OfflineDatabase): Promise<void> {
		const owner = this.#owner;
		const held = await database.owner();
		// An answer that arrived meanwhile has queued its own comparison.
		if (this.#closed || this.#owner !== owner || sameOwner(held, owner)) return;
		// Another page got the first answer: this one waits for its own.
		if (owner.scope === undefined && sameHolder(held, owner)) return;
		this.#close('replaced');
	}

	/* From disk to the screen. */

	/** Show the stored rows of a query the replica cannot answer yet. */
	#fill(key: string): void {
		this.#run(async (database) => {
			this.#settle();
			const operation = this.#watched.get(key)?.operation;
			if (operation === undefined || !this.#mayPlace(this.#owner) || this.#answers(operation)) return;
			const { schemaHash } = operation.artifact.protocol;
			if (this.#owner.scope !== undefined && this.#owner.scope.schemaHash !== schemaHash) {
				// A deployment changed the schema, and with it what every stored row
				// and list means: nothing is shown under a contract it was not
				// stored for. The copy begins again with the next answer.
				if (this.#confirmed) return;
				const { user, models } = this.#owner;
				const claim = await database.claim({ user, models }, { create: false, schemaHash });
				if (!this.#claimed(claim) || this.#confirmed) return;
				this.#unplace();
				this.#owner = claim.owner;
			}
			const owner = this.#owner;
			const stored = await database.read(owner, key);
			if (
				stored === undefined ||
				!this.#watched.has(key) ||
				!this.#mayPlace(owner) ||
				this.#answers(operation) ||
				!this.#place(operation, stored)
			) return;
			this.#update({ unconfirmed: !this.#confirmed });
			this.#scheduleExpiry();
			this.#askLater();
		});
	}

	/**
	 * Before the server's first answer `owner`'s copy may be shown; afterwards
	 * only under the very scope it was stored for; never between a purge and the
	 * answer after it, when nobody knows whose session it is.
	 */
	#mayPlace(owner: OfflineOwner): boolean {
		if (this.#closed) return false;
		const scope = this.#replica.scope;
		if (scope === undefined) return !this.#confirmed && !this.#purged;
		return owner.scope !== undefined && sameScope(scope, owner.scope);
	}

	/** Whether the server has answered this; what the copy shows is stale. */
	#answers({ artifact, variables }: RenderedOperation): boolean {
		const { complete, stale } = this.#engine.readConfirmed((reader) =>
			materializeReplicaOperation(reader, artifact, variables)
		);
		return complete && !stale;
	}

	/**
	 * Add stored rows and lists to the cache at revision 0. What the cache holds
	 * from the server stays; where two stored queries share a row or a list, the
	 * newer one is shown. All or nothing: `false` when the query would not be
	 * complete.
	 */
	#place(operation: RenderedOperation, { cache, confirmedAt }: StoredQuery): boolean {
		const held = this.#engine.extract();
		const heldRecords = new Map(held.records.map((record) => [record.key, record]));
		const heldIndexes = new Map(held.indexes.map((index) => [index.key, index]));
		const revisions = new Map<string, Record<string, string>>();
		const records = cache.records.flatMap((record) => {
			let current = heldRecords.get(record.key);
			let known = this.#placedFields.get(record.key) ?? {};
			if (current !== undefined && current.incarnation !== record.incarnation) {
				// Another life of the row, with nothing in common but the key.
				if (
					current.revision !== '0' ||
					compareDistributedDecimal(record.incarnation!, current.incarnation!) < 0
				) return [];
				current = undefined;
				known = {};
			}
			if (current?.tombstoneRevision !== undefined) return [];
			const newer = Object.entries(record.fields).filter(([name, { revision }]) => {
				const present = current?.fields[name];
				return (
					present === undefined ||
					(present.revision === '0' &&
						compareDistributedDecimal(revision, known[name] ?? '0') > 0)
				);
			});
			if (current !== undefined && newer.length === 0) return [];
			revisions.set(record.key, {
				...known,
				...Object.fromEntries(newer.map(([name, { revision }]) => [name, revision]))
			});
			const fields = Object.fromEntries(
				newer.map(([name, { value }]) => [name, { revision: '0', value }])
			);
			return [
				{
					...(current ?? { ...record, revision: '0' }),
					fields: { ...current?.fields, ...fields }
				}
			];
		});
		const indexes = cache.indexes
			.filter(({ key }) => {
				const current = heldIndexes.get(key);
				return (
					current === undefined ||
					(current.revision === '0' && confirmedAt > (this.#placedLists.get(key) ?? Infinity))
				);
			})
			.map((index) => ({
				...index,
				revision: '0',
				staleRevision: '0',
				records: index.records.filter(
					(key) => heldRecords.get(key)?.tombstoneRevision === undefined
				),
				metadata: { ...index.metadata!, staleReason: 'offline-copy' }
			}));
		const placed: CacheEngineSnapshot = { version: 1, records, indexes };

		const together: CacheEngineSnapshot = {
			version: 1,
			records: [...held.records.filter(({ key }) => !revisions.has(key)), ...records],
			indexes: [
				...held.indexes.filter(({ key }) => !indexes.some((index) => index.key === key)),
				...indexes
			]
		};
		if (!completeIn(together, operation)) return false;
		for (const [key, known] of revisions) this.#placedFields.set(key, known);
		for (const { key } of indexes) this.#placedLists.set(key, confirmedAt);
		this.#engine.mergeConfirmed(placed);
		return true;
	}

	/** Take what is still shown from the copy off the screen. */
	#unplace(lists = [...this.#placedLists.keys()]): void {
		if (lists.length === 0) return;
		for (const key of lists) this.#placedLists.delete(key);
		if (this.#placedLists.size === 0) {
			this.#placedFields.clear();
			// No server has answered: every row in the cache came from the copy.
			if (this.#replica.scope === undefined) return this.#engine.restoreConfirmed(EMPTY_CACHE);
		}
		const fences = this.#engine.confirmedIndexFences(lists);
		this.#engine.discardIndexes(lists.filter((key) => fences.get(key) === '0'));
	}

	readonly #expire = (): void => {
		const ended = [...this.#placedLists]
			.filter(([, confirmedAt]) => !this.#database!.current(confirmedAt))
			.map(([key]) => key);
		if (ended.length > 0) {
			this.#unplace(ended);
			this.#update({
				reason: 'expired',
				unconfirmed: !this.#confirmed && this.#placedLists.size > 0
			});
			this.#run((database) => database.sweep());
		}
		this.#scheduleExpiry();
	};

	#scheduleExpiry(): void {
		this.#browser.clearTimeout(this.#expiryTimer);
		if (this.#placedLists.size === 0) return;
		const oldest = Math.min(...this.#placedLists.values());
		const left = oldest + this.#options.lifetimeMs - this.#browser.Date.now();
		this.#expiryTimer = this.#browser.setTimeout(
			this.#expire,
			Math.min(Math.max(left, 0), MAX_TIMER_MS)
		);
	}

	/* From the screen to disk. */

	/** What this query shows, confirmed by the server at that time, is to be saved. */
	#changed(key: string, confirmedAt = this.#answeredAt): void {
		this.#confirmedAt.set(key, confirmedAt);
		if (this.#closed) return;
		const watched = this.#watched.get(key);
		if (watched !== undefined) watched.dirty = true;
		// Also for a query that is not stored: it may share rows with one that is.
		this.#saveTimer ??= this.#browser.setTimeout(this.#save, SAVE_DELAY_MS);
	}

	readonly #save = (): void => {
		this.#browser.clearTimeout(this.#saveTimer);
		this.#saveTimer = undefined;
		this.#settle();
		const dirty = [...this.#watched].filter(([, watched]) => watched.dirty);
		if (this.#closed || this.#replica.scope === undefined || dirty.length === 0) return;
		const cache = this.#engine.extract();
		for (const [key, watched] of dirty) {
			const rows = confirmedRows(key, watched.operation, cache);
			if (rows === undefined) {
				// A later answer may confirm the rest, and is then the one that counts.
				this.#confirmedAt.delete(key);
				continue;
			}
			watched.dirty = false;
			this.#unsaved.set(key, {
				key,
				confirmedAt: this.#confirmedAt.get(key) ?? this.#answeredAt,
				cache: rows
			});
		}
		this.#handOver();
	};

	/** Save what is not on disk yet, or ask the tab that saves to do it. */
	#handOver(): void {
		if (this.#unsaved.size === 0) return;
		this.#run(async (database) => {
			const entries = [...this.#unsaved.values()];
			if (entries.length === 0) return;
			if (this.#releaseLock === undefined) {
				return this.#tell({ kind: 'save', owner: this.#owner, entries });
			}
			if (await database.save(this.#owner, entries)) this.#forgetUnsaved(entries);
			else await this.#look(database);
		});
	}

	#forgetUnsaved(saved: readonly Pick<StoredQuery, 'key' | 'confirmedAt'>[]): void {
		for (const { key, confirmedAt } of saved) {
			const unsaved = this.#unsaved.get(key);
			if (unsaved !== undefined && unsaved.confirmedAt <= confirmedAt) this.#unsaved.delete(key);
		}
	}

	/* The page and its end. */

	readonly #visibilityChanged = (): void => {
		this.#save();
		if (this.#database === undefined) return;
		// A page that was frozen heard nothing and its timers stood still.
		this.#expire();
		this.#run((database) => this.#look(database));
	};

	/**
	 * Only live queries ask again by themselves; without them nothing would. One
	 * answer confirms the copy, but not that the rest of it is up to date.
	 */
	readonly #askServer = (): void => {
		this.#browser.clearTimeout(this.#askTimer);
		this.#askTimer = undefined;
		this.#save();
		if (this.#confirmed && ![...this.#watched.values()].some(({ dirty }) => dirty)) return;
		this.#replica
			.revalidate(EVERYTHING)
			.catch(() => undefined)
			.finally(() => this.#askLater());
	};

	#askLater(): void {
		if (this.#closed || this.#confirmed || this.#askTimer !== undefined) return;
		this.#asked += 1;
		this.#askTimer = this.#browser.setTimeout(
			this.#askServer,
			backoffDelay(this.#asked, ASK_AGAIN)
		);
	}

	#tell(message: TabMessage): void {
		this.#channel?.postMessage(message);
	}

	/** Queue database work; nothing runs if the database could not be opened. */
	#run(work: (database: OfflineDatabase) => Promise<void> | void): void {
		this.#work = this.#work
			.then(() => (this.#database === undefined ? undefined : work(this.#database)))
			.catch((error: unknown) => this.#storageFailed(error));
	}

	/** A copy that can no longer be kept up to date is deleted, not left to age. */
	#storageFailed(error: unknown): void {
		this.#close('storage-failed', true, error);
	}

	/** Stop for good: nothing of the copy stays on the screen that is unconfirmed. */
	#close(reason: OfflineOffReason, erase = false, error?: unknown): void {
		if (this.#closed) return;
		this.#closed = true;
		this.#browser.clearTimeout(this.#saveTimer);
		this.#browser.clearTimeout(this.#expiryTimer);
		this.#browser.clearTimeout(this.#askTimer);
		this.#browser.removeEventListener?.('pagehide', this.#save);
		this.#browser.removeEventListener?.('visibilitychange', this.#visibilityChanged);
		this.#browser.removeEventListener?.('online', this.#askServer);
		for (const { stop } of this.#watched.values()) stop();
		this.#watched.clear();
		this.#unplace();
		this.#state = { status: 'off', unconfirmed: false, reason, ...(error === undefined ? {} : { error }) };
		this.#notify();
		this.#work = this.#work.then(async () => {
			this.#lockRequest.abort();
			this.#releaseLock?.();
			this.#channel?.close();
			this.#database?.close();
			// A failure is in the state.
			if (erase) await this.#erase(this.#owner).catch(() => undefined);
		});
	}

	/** Delete the copy (only `owner`'s, if given) and tell the other tabs. */
	async #erase(owner?: OfflineOwner): Promise<void> {
		try {
			const database = await OfflineDatabase.open(
				this.#browser,
				this.#name,
				this.#options.lifetimeMs,
				() => undefined
			);
			try {
				await database.erase(owner);
			} finally {
				database.close();
			}
			const channel = new this.#browser.BroadcastChannel(this.#name);
			channel.postMessage({ kind: 'look' } satisfies TabMessage);
			channel.close();
		} catch (error) {
			// The copy may still be there: the application must know.
			this.#state = { ...this.#state, error };
			this.#notify();
			throw error;
		}
	}

	#update(change: Partial<OfflineState>): void {
		if (this.#closed) return;
		const next = { ...this.#state, ...change };
		if (
			next.status === this.#state.status &&
			next.unconfirmed === this.#state.unconfirmed &&
			next.reason === this.#state.reason
		) return;
		this.#state = next;
		this.#notify();
	}

	#notify(): void {
		for (const { run } of [...this.#listeners]) {
			try {
				run(this.#state);
			} catch (error) {
				reportUnhandledError(new AggregateError([error], 'offline state observer failed'));
			}
		}
	}
}

function savedAt({ key, confirmedAt }: StoredQuery): Pick<StoredQuery, 'key' | 'confirmedAt'> {
	return { key, confirmedAt };
}

function supported(browser: OfflineBrowser): boolean {
	try {
		return (
			browser.indexedDB !== undefined &&
			browser.indexedDB !== null &&
			browser.navigator?.locks !== undefined &&
			browser.BroadcastChannel !== undefined
		);
	} catch {
		// Reading `indexedDB` throws where the browser denies storage.
		return false;
	}
}

/**
 * A query is stored only when every table it reads, at any depth, is opted in.
 * Leaving out a nested part instead would later show it as empty.
 */
function mayStore({ artifact }: RenderedOperation, models: readonly string[]): boolean {
	const allowed = (dependencies: readonly string[], selection: RuntimeObjectSelection): boolean =>
		dependencies.length > 0 &&
		dependencies.every((table) => models.includes(table)) &&
		selection.members.every(
			(member) => member.kind === 'scalar' || allowed(member.dependencies, member.selection)
		);
	return artifact.roots.map(runtimeRoot).every((root) => allowed(root.dependencies, root.selection));
}

/** What a query shows, if every row and list of it is the server's. */
function confirmedRows(
	key: string,
	operation: RenderedOperation,
	cache: CacheEngineSnapshot
): CacheEngineSnapshot | undefined {
	// Reaches no list placed from the copy, so a query that needs one is
	// incomplete here.
	const rows = reachableConfirmedState(cache, new Map([[key, operation]]), () => undefined).cache;
	const placed = rows.records.some(({ fields }) =>
		Object.values(fields).some(({ revision }) => revision === '0')
	);
	return placed || !completeIn(rows, operation) ? undefined : rows;
}

function completeIn(
	cache: CacheEngineSnapshot,
	{ artifact, variables }: RenderedOperation
): boolean {
	const engine = createCacheEngine();
	engine.restore(cache);
	return engine.readConfirmed((reader) =>
		materializeReplicaOperation(reader, artifact, variables)
	).complete;
}
