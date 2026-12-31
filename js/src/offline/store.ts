import type { CacheEngine } from '../internal/cache-engine.js';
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
	type OfflineOwner,
	type StoredQuery
} from './database.js';
import { copyUnder } from './graph.js';
import type { OfflineCopy, OfflineOffReason, OfflineOptions, OfflineState } from './index.js';

/** How long after a change it is saved: soon, for the page may be left. */
const SAVE_DELAY_MS = 50;
/** How often at most, so that a stream of changes is not written one by one. */
const SAVE_EVERY_MS = 500;
/** How often lifetimes are looked at: timers stand still while a device sleeps. */
const CHECK_EVERY_MS = 60_000;
/** How often a page that shows the copy asks whether the server is back. */
const ASK_AGAIN = { baseMs: 2_000, maxMs: 60_000 };

/**
 * When each page (its globals) last said who is signed in: it named a user, or
 * deleted a copy; and when it has done deleting. A page's words have an order,
 * also within one millisecond, and the last one counts.
 */
const pages = new WeakMap<OfflineBrowser, { saidAt: number; erased: Promise<unknown> }>();

type Watched = {
	readonly operation: RenderedOperation;
	readonly stop: () => void;
	/** Its confirmed rows changed since they were saved. */
	changed: boolean;
	/** The answer that was saved last. */
	savedAnswer?: number;
	/** The server answered it: nothing of the copy is needed for it any more. */
	answered: boolean;
	/** This page asked for it only to learn how old it is. */
	dated: boolean;
};

/**
 * Shows the copy on disk until the server has answered, and keeps that copy up
 * to date afterwards. `index.ts` states the rules.
 *
 * The copy never enters the replica. It is shown under the server's rows
 * (`graph.ts`), each field and list of it marked stale, while `replica.scope`
 * stays what the server said. So commands wait for the server, and nothing of
 * the copy is compared, dehydrated, saved again or sent.
 */
export class OfflineStore implements OfflineCopy {
	readonly #replica: DistributedReplica;
	readonly #browser: OfflineBrowser;
	readonly #options: OfflineOptions;
	readonly #name: string;
	/** When the application named the user. */
	readonly #saidAt: number;
	/** Whose copy this page uses. Its scope is that of the copy on disk. */
	#owner: OfflineOwner;
	#host!: ReturnType<ReplicaOfflineHost[typeof replicaOffline]>;
	/** The scope under which a server last named the user of this page. */
	#named: ReplicaAuthoritativeScope | undefined;
	#state: OfflineState = { status: 'opening', unconfirmed: false };
	readonly #listeners = new Set<Readonly<{ run: (state: OfflineState) => void }>>();

	/** The credential changed, and no server has said yet whose it is now. */
	#nobody = false;
	#closed = false;

	/** The rendered queries that may be stored. */
	readonly #watched = new Map<string, Watched>();
	/** When this page got the last complete answer to each query. */
	readonly #answers = new Map<string, number>();
	/** The stored queries that are shown under the server's rows. */
	readonly #copy = new Map<string, StoredQuery>();
	/** The latest time this page knows of: its clock does not go back. */
	#now = 0;

	#database: OfflineDatabase | undefined;
	#channel: BroadcastChannel | undefined;
	/** Database work, one after the other. */
	#work: Promise<void> = Promise.resolve();
	#filling = false;
	#savedAt = 0;
	#saveTimer: ReturnType<typeof setTimeout> | undefined;
	#checkTimer: ReturnType<typeof setTimeout> | undefined;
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
		this.#name = `distributed-offline:${options.name ?? ''}`;
		this.#owner = {
			user: options.user ?? '',
			models: [...new Set(options.models)].sort()
		};
		this.#saidAt = this.#say();
		if (!supported(browser)) {
			this.#close('unsupported');
			return;
		}
		const host = (replica as Partial<ReplicaOfflineHost>)[replicaOffline];
		if (host === undefined) throw new TypeError('openOffline requires a distributed replica');
		if (options.user === null) {
			host(undefined);
			// A failure is in the state.
			this.signOut().catch(() => undefined);
			return;
		}
		this.#host = host({
			rendered: (key, operation) => this.#rendered(key, operation),
			released: (key) => this.#released(key),
			scoped: (scope) => this.#scoped(scope),
			admitted: () => this.#admitted(),
			answered: (key) => this.#answers.set(key, this.#browser.Date.now()),
			failed: (error) => this.#failed(error),
			purged: () => this.#purged(),
			replaced: () => this.#close('replaced')
		});
		// This page may have rows and a scope already: whose are they?
		if (replica.scope !== undefined) this.#scoped(replica.scope);
		if (this.#closed) return;
		browser.addEventListener('visibilitychange', this.#visibilityChanged);
		browser.addEventListener('online', this.#ask);
		this.#work = this.#open().catch((error: unknown) => this.#storageFailed(error));
		for (const [key, operation] of this.#host.rendered) this.#rendered(key, operation);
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
		if (supported(this.#browser)) await this.#erase();
	}

	destroy(): void {
		this.#save();
		this.#close('closed');
	}

	/** The time of a word about who is signed in, later than this page's last. */
	#say(): number {
		const last = pages.get(this.#browser);
		const saidAt = Math.max(this.#browser.Date.now(), (last?.saidAt ?? 0) + 1);
		pages.set(this.#browser, { saidAt, erased: last?.erased ?? Promise.resolve() });
		return saidAt;
	}

	async #open(): Promise<void> {
		// What this page deleted before it named this user is not this copy.
		await pages.get(this.#browser)!.erased;
		this.#database = await OfflineDatabase.open(
			this.#browser,
			this.#name,
			this.#options.lifetimeMs,
			() => this.#close('replaced')
		);
		if (this.#closed) return;
		this.#channel = new this.#browser.BroadcastChannel(this.#name);
		this.#channel.onmessage = () => this.#run((database) => this.#look(database));
		await this.#claim(this.#database, this.#replica.scope, { saidAt: this.#saidAt });
		if (this.#closed) return;
		this.#update({ status: 'on' });
		this.#noteTime();
	}

	/* What the replica reports. */

	#rendered(key: string, operation: RenderedOperation): void {
		if (this.#closed || this.#watched.has(key)) return;
		if (!mayStore(operation, this.#owner.models)) return;
		const { artifact, variables } = operation;
		const stop = this.#host.engine.watch(
			(visible) => {
				// Reading the visible rows subscribes to every row and list of the
				// query; only what the server confirmed counts as a change.
				materializeReplicaOperation(visible, artifact, variables);
				const { complete, data } = this.#confirmed({ operation });
				return { complete, data };
			},
			() => {
				watched.changed = true;
				this.#saveSoon();
			}
		);
		const watched: Watched = { operation, stop, changed: true, answered: false, dated: false };
		this.#watched.set(key, watched);
		this.#saveSoon();
		this.#askLater();
		this.#fill();
	}

	#released(key: string): void {
		const watched = this.#watched.get(key);
		if (watched === undefined) return;
		if (this.#unsaved(key, watched)) this.#save();
		watched.stop();
		this.#watched.delete(key);
		this.#dropIfAnswered();
	}

	/**
	 * The application's word opens the copy, and the server's word decides whose
	 * it is. It issues a scope to one user, and every answer names them. Only a
	 * server of an older version does not: what it says is of this user if a
	 * server has named them under the same scope. Otherwise nobody vouches for
	 * the copy, nor for whose rows would be saved.
	 */
	#scoped(scope: ReplicaAuthoritativeScope): void {
		if (this.#closed) return;
		if (scope.user === this.#owner.user) this.#named = scope;
		else if (
			scope.user !== undefined ||
			this.#named === undefined ||
			!sameScope(this.#named, scope)
		) {
			return this.#close('user-mismatch', true);
		}
		// The same user under other rights: these rows may not be theirs any more.
		if (this.#owner.scope !== undefined && !sameScope(this.#owner.scope, scope)) this.#drop();
	}

	/** The replica holds rows of this user now: the copy is theirs, or begins again. */
	#admitted(): void {
		const { scope } = this.#replica;
		if (this.#closed || scope === undefined) return;
		const wasNobody = this.#nobody;
		this.#nobody = false;
		this.#update({ unconfirmed: false });
		if (this.#owner.scope === undefined || !sameScope(this.#owner.scope, scope)) {
			this.#run((database) => this.#claim(database, scope, {}));
		}
		this.#dropIfAnswered();
		if (wasNobody) this.#fill();
		this.#saveSoon();
		this.#askLater();
	}

	/** Not reaching the server says nothing about the copy; being refused does. */
	#failed(error: unknown): void {
		const code = graphqlError(error).extensions?.code;
		if (code === 'UNAUTHENTICATED' || code === 'FORBIDDEN') this.#close('refused', true);
	}

	/** Until a server answers, nobody knows whose the new credential is. */
	#purged(): void {
		this.#nobody = true;
		this.#answers.clear();
		for (const watched of this.#watched.values()) watched.answered = false;
		this.#drop();
	}

	/* Whose copy is on disk. */

	/** Make the copy on disk this page's, under the scope the server gave this user. */
	async #claim(
		database: OfflineDatabase,
		scope: ReplicaAuthoritativeScope | undefined,
		options: Readonly<{ saidAt?: number; schemaHash?: string }>
	): Promise<void> {
		const claim = await database.claim({ ...this.#owner, scope }, options);
		if (this.#closed) return;
		if (claim === undefined) return this.#close('replaced');
		this.#owner = claim.owner;
		if (claim.dropped !== undefined) this.#update({ reason: claim.dropped });
		this.#channel?.postMessage('look');
	}

	/**
	 * Another tab changed the copy, or this page was frozen: is it still the one
	 * this page opened? Whoever opened it last decides.
	 */
	async #look(database: OfflineDatabase): Promise<void> {
		const held = await database.owner();
		if (this.#closed || sameOwner(held, this.#owner)) return;
		if (!sameHolder(held, this.#owner)) return this.#close('replaced');
		// Another page of this user got the first answer, or one under other rights.
		const { scope } = this.#replica;
		const { scope: opened, ...owner } = this.#owner;
		if (scope === undefined) {
			// What this page shows is outdated, and its own answer decides next,
			// whatever the scope of that: also the one this page opened under.
			this.#owner = owner;
			return this.#drop();
		}
		// Else, if it has just had its answer, that is still to be compared (`#claim`).
		if (opened !== undefined && sameScope(opened, scope)) this.#close('replaced');
	}

	/* From disk to the screen. */

	/** Show what is stored of the rendered queries the server has not answered. */
	#fill(): void {
		if (this.#filling) return;
		this.#filling = true;
		this.#run(async (database) => {
			this.#filling = false;
			if (!this.#mayShow()) return;
			const missing = [...this.#watched].filter(
				([key, watched]) => !this.#copy.has(key) && !this.#answered(watched)
			);
			if (missing.length === 0) return;
			const { schemaHash } = missing[0]![1].operation.artifact.protocol;
			if (this.#owner.scope !== undefined && this.#owner.scope.schemaHash !== schemaHash) {
				// A deployment changed the schema, and with it what every stored row
				// and list means: nothing is shown under a contract it was not
				// stored for.
				return this.#claim(database, undefined, { schemaHash });
			}
			const stored = await database.read(this.#owner, missing.map(([key]) => key));
			if (!this.#mayShow()) return;
			const shown = this.#copy.size;
			for (const query of stored) {
				// The page may have left it, or got its answer, meanwhile.
				const watched = this.#watched.get(query.key);
				if (watched !== undefined && !this.#answered(watched)) this.#copy.set(query.key, query);
			}
			this.#expire(this.#copy.size > shown);
		});
	}

	/**
	 * Without a server's word the copy is shown on the application's; with it
	 * only under the very scope it was stored for; and not between a change of
	 * the credential and the answer after it.
	 */
	#mayShow(): boolean {
		const { scope } = this.#replica;
		if (this.#nobody) return false;
		return scope === undefined || (this.#owner.scope !== undefined && sameScope(scope, this.#owner.scope));
	}

	/** Whether the server has answered this once, without help of the copy. */
	#answered(watched: Watched): boolean {
		if (!watched.answered) {
			const { complete, stale } = this.#confirmed(watched);
			watched.answered = complete && !stale;
		}
		return watched.answered;
	}

	/** What the server itself has given this page of a query. */
	#confirmed({ operation: { artifact, variables } }: Pick<Watched, 'operation'>) {
		return this.#host.engine.readConfirmed((reader) =>
			materializeReplicaOperation(reader, artifact, variables)
		);
	}

	/** Show `#copy`, all of it and nothing else. */
	#show(): void {
		const { engine } = this.#host;
		// The rows are marked before they are shown, and until they are gone.
		if (this.#copy.size === 0) {
			this.#browser.clearTimeout(this.#checkTimer);
			engine.setUnderlay(undefined);
			return this.#update({ unconfirmed: false });
		}
		this.#update({ unconfirmed: this.#replica.scope === undefined });
		engine.setUnderlay(copyUnder([...this.#copy.values()]));
		this.#askLater();
	}

	#drop(): void {
		if (this.#copy.size === 0) return;
		this.#copy.clear();
		this.#show();
	}

	/** Once the server has answered every query on the screen, the copy has served. */
	#dropIfAnswered(): void {
		for (const key of this.#copy.keys()) {
			const watched = this.#watched.get(key);
			if (watched !== undefined && !this.#answered(watched)) return;
		}
		this.#drop();
	}

	/** Take what is past its lifetime off the screen, and look again in time. */
	#expire(added = false): void {
		this.#browser.clearTimeout(this.#checkTimer);
		this.#now = Math.max(this.#now, this.#browser.Date.now());
		let ended = false;
		let due = this.#now + CHECK_EVERY_MS;
		for (const [key, { confirmedAt }] of this.#copy) {
			const ends = confirmedAt + this.#options.lifetimeMs;
			if (ends <= this.#now) ended = this.#copy.delete(key);
			else due = Math.min(due, ends);
		}
		if (added || ended) this.#show();
		if (ended) {
			this.#update({ reason: 'expired' });
			this.#run((database) => database.sweep());
		}
		if (this.#copy.size === 0) return;
		this.#checkTimer = this.#browser.setTimeout(() => {
			// So much time has passed, also if the clock was set back meanwhile.
			this.#now = Math.max(this.#now, due);
			this.#expire();
		}, due - this.#now);
	}

	/* From the screen to disk. */

	#unsaved(key: string, { changed, savedAnswer }: Watched): boolean {
		const answeredAt = this.#answers.get(key);
		return answeredAt !== undefined && (changed || answeredAt !== savedAnswer);
	}

	#saveSoon(): void {
		if (this.#closed) return;
		const since = this.#browser.Date.now() - this.#savedAt;
		this.#saveTimer ??= this.#browser.setTimeout(
			() => this.#save(),
			since >= 0 && since < SAVE_EVERY_MS ? SAVE_EVERY_MS - since : SAVE_DELAY_MS
		);
	}

	/**
	 * Save the queries whose own answer this page got, with the time of that
	 * answer. A row of theirs that another answer or a command changed is saved
	 * too, and leaves that time as it is.
	 */
	#save(): void {
		this.#browser.clearTimeout(this.#saveTimer);
		this.#saveTimer = undefined;
		const unsaved = [...this.#watched].filter(([key, watched]) => this.#unsaved(key, watched));
		if (unsaved.length === 0) return;
		const now = this.#browser.Date.now();
		this.#savedAt = now;
		const cache = this.#host.engine.extract();
		const entries: StoredQuery[] = [];
		for (const [key, watched] of unsaved) {
			const answeredAt = this.#answers.get(key)!;
			watched.changed = false;
			watched.savedAnswer = answeredAt;
			if (!this.#confirmed(watched).complete) continue;
			entries.push({
				key,
				// The clock may have been set back since.
				confirmedAt: Math.min(answeredAt, now),
				cache: reachableConfirmedState(cache, new Map([[key, watched.operation]]), () => undefined)
					.cache
			});
		}
		if (entries.length === 0) return;
		const owner = { ...this.#owner, scope: this.#replica.scope };
		this.#run(async (database) => {
			if (!(await database.save(owner, entries))) await this.#look(database);
		});
	}

	/* The page and its end. */

	readonly #visibilityChanged = (): void => {
		// A page may end without another event than this one.
		this.#save();
		// One that was frozen heard nothing, and its timers stood still.
		this.#expire();
		this.#run((database) => this.#look(database));
		this.#noteTime();
	};

	/** Best effort: a copy can be read while the disk is full. */
	#noteTime(): void {
		this.#run((database) => database.look().catch(() => undefined));
	}

	/**
	 * Ask for what is on the screen from the copy, until the server answers: only
	 * live queries ask again by themselves. One answer confirms the copy, but not
	 * that the rest of it is up to date.
	 *
	 * Ask once for a query that is complete without an answer this page got: the
	 * server rendered it, or the store was opened later. The page may itself come
	 * from a cache, so nobody knows how old it is, and it could not be saved.
	 */
	readonly #ask = (): void => {
		this.#browser.clearTimeout(this.#askTimer);
		this.#askTimer = undefined;
		const undated = new Set<string>();
		for (const [key, watched] of this.#watched) {
			if (watched.dated || this.#answers.has(key) || !this.#answered(watched)) continue;
			watched.dated = true;
			undated.add(key);
		}
		if (undated.size > 0) this.#host.ask(undated);
		if (this.#copy.size === 0) {
			this.#asked = 0;
			return;
		}
		this.#askLater();
		this.#host.ask();
	};

	#askLater(): void {
		if (this.#closed || this.#askTimer !== undefined) return;
		this.#asked += 1;
		this.#askTimer = this.#browser.setTimeout(this.#ask, backoffDelay(this.#asked, ASK_AGAIN));
	}

	/** Queue database work; nothing runs if the database could not be opened. */
	#run(work: (database: OfflineDatabase) => Promise<void>): void {
		this.#work = this.#work
			.then(() => (this.#database === undefined ? undefined : work(this.#database)))
			.catch((error: unknown) => this.#storageFailed(error));
	}

	/** A copy that can no longer be kept up to date is deleted, not left to age. */
	#storageFailed(error: unknown): void {
		this.#close('storage-failed', true, error);
	}

	/** Stop for good: nothing of the copy stays on the screen. */
	#close(reason: OfflineOffReason, erase = false, error?: unknown): void {
		if (this.#closed) return;
		this.#closed = true;
		this.#browser.clearTimeout(this.#saveTimer);
		this.#browser.clearTimeout(this.#askTimer);
		this.#browser.removeEventListener?.('visibilitychange', this.#visibilityChanged);
		this.#browser.removeEventListener?.('online', this.#ask);
		for (const { stop } of this.#watched.values()) stop();
		this.#watched.clear();
		this.#drop();
		this.#state = { status: 'off', unconfirmed: false, reason, ...(error === undefined ? {} : { error }) };
		this.#notify();
		this.#work = this.#work.then(() => {
			this.#channel?.close();
			this.#database?.close();
		});
		// A failure is in the state.
		if (erase) this.#erase(this.#owner.user).catch(() => undefined);
	}

	/**
	 * Delete the copy (`OfflineDatabase.erase`) and tell the other tabs. What
	 * this page still has under way for it finds it gone.
	 */
	#erase(user?: string): Promise<void> {
		const erasing = this.#eraseSaid(this.#say(), user);
		const page = pages.get(this.#browser)!;
		page.erased = Promise.allSettled([page.erased, erasing]);
		return erasing;
	}

	async #eraseSaid(saidAt: number, user?: string): Promise<void> {
		try {
			const database = await OfflineDatabase.open(
				this.#browser,
				this.#name,
				this.#options.lifetimeMs,
				() => undefined
			);
			try {
				await database.erase(saidAt, user);
			} finally {
				database.close();
			}
			const channel = new this.#browser.BroadcastChannel(this.#name);
			channel.postMessage('look');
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

function supported(browser: OfflineBrowser): boolean {
	try {
		return (
			browser.indexedDB !== undefined &&
			browser.indexedDB !== null &&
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
