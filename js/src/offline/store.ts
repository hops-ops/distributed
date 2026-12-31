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
	sameEpoch,
	sameOwner,
	type OfflineBrowser,
	type OfflineHead,
	type OfflineOwner,
	type StoredQuery
} from './database.js';
import { copyUnder } from './graph.js';
import type { OfflineCopy, OfflineOffReason, OfflineOptions, OfflineState } from './index.js';

/** How long the first requests of a page wait for the epoch, at most. */
const OPENING_MS = 100;
/** How long after a change it is saved: soon, for the page may be left. */
const SAVE_DELAY_MS = 50;
/** How often at most, so that a stream of changes is not written one by one. */
const SAVE_EVERY_MS = 500;
/** How often lifetimes are looked at: timers stand still while a device sleeps. */
const CHECK_EVERY_MS = 60_000;
/** How often the store asks for what this page has no answer to that counts. */
const ASK_AGAIN = { baseMs: 2_000, maxMs: 60_000 };

/** What this page read of the disk last, and writes to as long as it is so. */
type Seen = {
	epoch: OfflineHead;
	/** Whose the copy is, or will be once what this page writes is on the disk. */
	owner: OfflineOwner | undefined;
	/** This page has written. */
	held: boolean;
};

/** When this page asked for something, and what it had seen of the disk then. */
type Asked = Readonly<{ seen: Seen | undefined; at: number }>;

/** Where the state that the replica is taking in comes from. */
type Source =
	/** An answer that names its user, to a request sent after the epoch was read. */
	| Readonly<{ kind: 'answer'; at: number }>
	/** One to an earlier request: it may be older than a sign-out. */
	| Readonly<{ kind: 'early' }>
	/** One that does not say whose rows it brings. */
	| Readonly<{ kind: 'nameless' }>
	/** This page did not ask for it: the server rendered it. */
	| Readonly<{ kind: 'rendered' }>;

type Watched = {
	readonly operation: RenderedOperation;
	readonly stop: () => void;
	/** Its confirmed rows changed since they were saved. */
	changed: boolean;
	/** The answer that was saved last. */
	saved?: Readonly<{ at: number }>;
	/** The server answered all of it: nothing of the copy is needed for it. */
	whole: boolean;
	/** The last request for it did not reach the server. */
	unreached: boolean;
	/** It was shown from the copy, and the server has not answered it since. */
	lent: boolean;
	/** The store has asked for it, and there is no use in asking again. */
	asked: boolean;
};

/**
 * Keeps the copy on disk up to date, and shows it while there is no network.
 * `index.ts` states the rules.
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
	readonly #models: readonly string[];
	#host!: ReturnType<ReplicaOfflineHost[typeof replicaOffline]>;
	#state: OfflineState = { status: 'opening', unconfirmed: false };
	readonly #listeners = new Set<Readonly<{ run: (state: OfflineState) => void }>>();

	/** The credential changed, and no server has said yet whose it is now. */
	#nobody = false;
	#closed = false;

	#seen: Seen | undefined;
	/** What the replica is taking in at this moment. */
	#source: Source | undefined;
	/** The rendered queries that may be stored. */
	readonly #watched = new Map<string, Watched>();
	/** The last answer to each query that may be stored, by when it was asked for. */
	readonly #answers = new Map<string, Readonly<{ at: number }>>();
	/** The stored queries that are shown under the server's rows. */
	readonly #copy = new Map<string, StoredQuery>();
	/** The latest time this page knows of: its clock does not go back. */
	#now = 0;

	#database: OfflineDatabase | undefined;
	#channel: BroadcastChannel | undefined;
	/** Database work, one after the other. */
	#work: Promise<void> = Promise.resolve();
	/** Lets the requests go that wait for the epoch. */
	#opened: () => void = () => undefined;
	#filling = false;
	#saveTimer: ReturnType<typeof setTimeout> | undefined;
	#checkTimer: ReturnType<typeof setTimeout> | undefined;
	#askTimer: ReturnType<typeof setTimeout> | undefined;
	#asks = 0;

	constructor(
		replica: DistributedReplica,
		options: OfflineOptions,
		browser: OfflineBrowser = globalThis
	) {
		this.#replica = replica;
		this.#browser = browser;
		this.#options = options;
		this.#name = `distributed-offline:${options.name ?? ''}`;
		this.#models = [...new Set(options.models)].sort();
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
			opened: new Promise((resolve) => {
				const waiting = browser.setTimeout(resolve, OPENING_MS);
				this.#opened = () => {
					browser.clearTimeout(waiting);
					resolve();
				};
			}),
			asked: (): Asked => ({ seen: this.#seen, at: this.#browser.Date.now() }),
			rendered: (key, operation) => this.#rendered(key, operation),
			released: (key) => this.#released(key),
			scoped: (scope, asked) => this.#scoped(scope, asked as Asked | undefined),
			answered: (key) => this.#answered(key),
			admitted: (key) => this.#admitted(key),
			failed: (error, key, unreached) => this.#failed(error, key, unreached),
			purged: () => this.#purged(),
			replaced: () => this.#close('replaced')
		});
		// This page may have rows already: whose are they?
		const named = replica.scope?.user;
		if (named !== undefined && named !== options.user) {
			this.#close('user-mismatch');
			return;
		}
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
		this.#channel.onmessage = this.#look;
		await this.#see(database);
		this.#opened();
		this.#update({ status: 'on' });
	}

	/* What the replica reports. */

	#rendered(key: string, operation: RenderedOperation): void {
		if (this.#closed || this.#watched.has(key)) return;
		if (!mayStore(operation, this.#models)) return;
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
				// Of these rows nobody says whose they are: they are not stored.
				const from = this.#source?.kind;
				if (from === 'nameless' || from === 'rendered') this.#answers.delete(key);
				this.#saveSoon();
			}
		);
		const watched: Watched = {
			operation,
			stop,
			changed: true,
			whole: false,
			unreached: false,
			lent: false,
			asked: false
		};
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
		this.#prune();
	}

	/**
	 * Only the server says whose rows these are, and whose the copy is. If that is
	 * somebody else than the application says, the copy becomes theirs, empty,
	 * and this page has none.
	 */
	#scoped(scope: ReplicaAuthoritativeScope, asked: Asked | undefined): void {
		if (this.#closed) return;
		const { user } = scope;
		if (asked === undefined) this.#source = { kind: 'rendered' };
		else if (user === undefined) this.#source = { kind: 'nameless' };
		else if (asked.seen !== undefined && asked.seen === this.#seen) {
			this.#source = { kind: 'answer', at: asked.at };
		}
		else this.#source = { kind: 'early' };
		if (user !== undefined && user !== this.#options.user) {
			if (this.#source.kind === 'answer') this.#write(this.#owner(user, scope), []);
			return this.#close('user-mismatch');
		}
		if (this.#source.kind === 'nameless' || this.#source.kind === 'rendered') {
			// Nobody would notice that it changes a query that is not on the screen.
			for (const key of this.#answers.keys()) {
				if (!this.#watched.has(key)) this.#answers.delete(key);
			}
		}
		// The same user under other rights: these rows may not be theirs any more.
		const owner = this.#seen?.owner;
		if (owner !== undefined && !sameScope(owner.scope, scope)) this.#drop();
	}

	#answered(key: string): void {
		const source = this.#source;
		if (this.#closed || source === undefined || source.kind === 'rendered') return;
		if (source.kind === 'answer') this.#answers.set(key, { at: source.at });
		else if (source.kind === 'early') this.#answers.delete(key);
		const watched = this.#watched.get(key);
		// A server that names nobody would not do so if it were asked once more.
		if (watched !== undefined) watched.asked = source.kind === 'nameless';
	}

	/** The replica holds what the server said. */
	#admitted(key: string | undefined): void {
		const source = this.#source;
		this.#source = undefined;
		const { scope } = this.#replica;
		if (this.#closed || source === undefined || scope === undefined) return;
		const watched = key === undefined ? undefined : this.#watched.get(key);
		if (watched !== undefined) watched.unreached = watched.lent = false;
		if (source.kind === 'answer' || source.kind === 'early') this.#nobody = false;
		if (source.kind === 'answer') {
			const owner = this.#owner(this.#options.user!, scope);
			const held = this.#seen!.owner;
			if (held === undefined || !sameOwner(held, owner)) this.#write(owner, []);
		}
		this.#update({ unconfirmed: false });
		this.#prune();
		this.#fill();
		this.#saveSoon();
		this.#askLater();
	}

	/** Not reaching the server says nothing about the copy; being refused does. */
	#failed(error: unknown, key: string | undefined, unreached = false): void {
		if (this.#closed) return;
		const code = graphqlError(error).extensions?.code;
		if (code === 'UNAUTHENTICATED' || code === 'FORBIDDEN') {
			this.#close('refused');
			// A failure is in the state.
			this.#erase(this.#options.user!).catch(() => undefined);
			return;
		}
		const watched = key === undefined ? undefined : this.#watched.get(key);
		if (watched === undefined) return;
		watched.asked = false;
		watched.unreached = unreached;
		this.#prune();
		this.#fill();
		this.#askLater();
	}

	/** Until a server answers, nobody knows whose the new credential is. */
	#purged(): void {
		this.#nobody = true;
		this.#forget();
		for (const watched of this.#watched.values()) watched.whole = false;
	}

	/** Nothing that this page was told so far counts any more. */
	#forget(): void {
		this.#answers.clear();
		for (const watched of this.#watched.values()) watched.asked = false;
		this.#drop();
	}

	/* What is on the disk. */

	#owner(user: string, scope: ReplicaAuthoritativeScope): OfflineOwner {
		// Of an answer only what makes the scope, and not its rows.
		const { protocolVersion, schemaHash, authorizationGeneration, cacheScope } = scope;
		return {
			user,
			models: this.#models,
			scope: { protocolVersion, schemaHash, authorizationGeneration, cacheScope }
		};
	}

	/**
	 * Read the epoch. If it is another than this page knows, somebody signed out,
	 * or the copy changed hands. A page that had written to it ends here; one that
	 * had not begins anew, and its next answer decides.
	 */
	async #see(database: OfflineDatabase): Promise<void> {
		const { head, expired } = await database.look();
		if (this.#closed) return;
		if (expired && head.owner?.user === this.#options.user) this.#update({ reason: 'expired' });
		if (this.#seen !== undefined && sameEpoch(head, this.#seen.epoch)) return;
		if (this.#seen?.held) return this.#close('replaced');
		this.#seen = { epoch: head, owner: head.owner, held: false };
		this.#forget();
		this.#fill();
		this.#askLater();
	}

	readonly #look = (): void => this.#run((database) => this.#see(database));

	/** Save queries, or none, in the copy, which is `owner`'s from then on. */
	#write(owner: OfflineOwner, entries: Parameters<OfflineDatabase['write']>[2]): void {
		const seen = this.#seen!;
		seen.owner = owner;
		this.#run(async (database) => {
			const written = await database.write(seen.epoch, owner, entries);
			if (written === undefined) return this.#see(database);
			const { head, dropped } = written;
			if (!sameEpoch(head, seen.epoch)) this.#channel?.postMessage('look');
			seen.epoch = head;
			seen.held = true;
			if (dropped !== undefined) this.#update({ reason: dropped });
		});
	}

	/* From disk to the screen. */

	/** Show what is stored of the rendered queries that may be shown. */
	#fill(): void {
		if (this.#filling) return;
		this.#filling = true;
		this.#run(async (database) => {
			this.#filling = false;
			const missing = [...this.#watched].filter(
				([key, watched]) => !this.#copy.has(key) && this.#mayShow(watched)
			);
			if (missing.length === 0) return;
			const { epoch, owner } = this.#seen!;
			const { schemaHash } = missing[0]![1].operation.artifact.protocol;
			if (owner!.scope.schemaHash !== schemaHash) {
				// A deployment changed the schema, and with it what every stored row
				// and list means: nothing is shown under a contract it was not
				// stored for.
				return this.#update({ reason: 'schema-changed' });
			}
			const stored = await database.read(epoch, missing.map(([key]) => key));
			if (stored === undefined) return this.#see(database);
			const shown = this.#copy.size;
			for (const query of stored) {
				// The page may have left it, or got its answer, meanwhile.
				const watched = this.#watched.get(query.key);
				if (watched === undefined || !this.#mayShow(watched)) continue;
				watched.lent = true;
				this.#copy.set(query.key, query);
			}
			this.#expire(this.#copy.size > shown);
		});
	}

	/**
	 * The copy is shown if there is no network, and only to the user whose it is.
	 * Without a network that is the application's word; if a server has answered
	 * before, only under the scope it gave; and never after the credential
	 * changed, until a server has named its user.
	 */
	#mayShow(watched: Watched): boolean {
		const owner = this.#seen?.owner;
		const { scope } = this.#replica;
		return (
			(watched.unreached || this.#browser.navigator.onLine === false) &&
			owner !== undefined &&
			owner.user === this.#options.user &&
			!this.#nobody &&
			(scope === undefined || sameScope(scope, owner.scope)) &&
			!this.#whole(watched)
		);
	}

	/** Whether the server has answered this once, without help of the copy. */
	#whole(watched: Watched): boolean {
		if (!watched.whole) {
			const { complete, stale } = this.#confirmed(watched);
			watched.whole = complete && !stale;
		}
		return watched.whole;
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

	/** Take off the screen what may not be shown any more. */
	#prune(): void {
		const shown = this.#copy.size;
		for (const key of this.#copy.keys()) {
			const watched = this.#watched.get(key);
			if (watched === undefined || !this.#mayShow(watched)) this.#copy.delete(key);
		}
		if (this.#copy.size < shown) this.#show();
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
			this.#look();
		}
		if (this.#copy.size === 0) return;
		this.#checkTimer = this.#browser.setTimeout(() => {
			// So much time has passed, also if the clock was set back meanwhile.
			this.#now = Math.max(this.#now, due);
			this.#expire();
		}, due - this.#now);
	}

	/* From the screen to disk. */

	#unsaved(key: string, { changed, saved }: Watched): boolean {
		const answer = this.#answers.get(key);
		return answer !== undefined && (changed || answer !== saved);
	}

	#saveSoon(): void {
		if (this.#closed) return;
		this.#saveTimer ??= this.#browser.setTimeout(this.#save, SAVE_DELAY_MS);
	}

	/**
	 * Save the queries whose own answer this page got, dated by that answer. A row
	 * of theirs that another answer or a command changed is saved too, and leaves
	 * the date as it is.
	 */
	readonly #save = (): void => {
		this.#browser.clearTimeout(this.#saveTimer);
		this.#saveTimer = undefined;
		const unsaved = [...this.#watched].filter(([key, watched]) => this.#unsaved(key, watched));
		const { scope } = this.#replica;
		if (unsaved.length === 0 || scope === undefined) return;
		this.#saveTimer = this.#browser.setTimeout(this.#save, SAVE_EVERY_MS);
		const cache = this.#host.engine.extract();
		const entries = [];
		for (const [key, watched] of unsaved) {
			const answer = this.#answers.get(key)!;
			const fresh = answer !== watched.saved;
			watched.changed = false;
			watched.saved = answer;
			if (!this.#confirmed(watched).complete) continue;
			const query = {
				key,
				confirmedAt: answer.at,
				cache: reachableConfirmedState(cache, new Map([[key, watched.operation]]), () => undefined)
					.cache
			};
			entries.push({ query, fresh });
		}
		if (entries.length > 0) this.#write(this.#owner(this.#options.user!, scope), entries);
	};

	/* The page and its end. */

	readonly #visibilityChanged = (): void => {
		// A page may end without another event than this one.
		this.#save();
		// One that was frozen heard nothing, and its timers stood still.
		this.#expire();
		this.#look();
	};

	/**
	 * Ask for what was on the screen from the copy, until the server answers: only
	 * live queries ask again by themselves.
	 *
	 * And ask for what is on the screen without an answer that may be stored: the
	 * server rendered it, its rows came with other queries, or the store was
	 * opened later. So too if that answer was asked for half a lifetime ago, as
	 * on a page with a live query that is open for days. The page itself needs
	 * none of these, so it does not hear of them.
	 */
	readonly #ask = (): void => {
		this.#browser.clearTimeout(this.#askTimer);
		this.#askTimer = undefined;
		this.#prune();
		let lent = false;
		const quietly = new Set<string>();
		const recent = this.#browser.Date.now() - this.#options.lifetimeMs / 2;
		for (const [key, watched] of this.#watched) {
			const whole = this.#whole(watched);
			lent ||= watched.lent && !whole;
			if (this.#seen === undefined || watched.asked || !whole) continue;
			if ((this.#answers.get(key)?.at ?? -Infinity) > recent) continue;
			watched.asked = true;
			quietly.add(key);
		}
		if (quietly.size > 0) this.#host.ask(quietly);
		if (lent) {
			this.#askLater();
			this.#host.ask();
		} else if (quietly.size === 0) this.#asks = 0;
	};

	#askLater(): void {
		if (this.#askTimer !== undefined) return;
		this.#asks += 1;
		this.#askTimer = this.#browser.setTimeout(this.#ask, backoffDelay(this.#asks, ASK_AGAIN));
	}

	/** Queue database work; nothing runs if the database could not be opened. */
	#run(work: (database: OfflineDatabase) => Promise<void>): void {
		this.#work = this.#work
			.then(() => (this.#database === undefined ? undefined : work(this.#database)))
			.catch((error: unknown) => this.#storageFailed(error));
	}

	/** The copy stays as it is, until its lifetime ends. */
	#storageFailed(error: unknown): void {
		this.#close('storage-failed', error);
	}

	/** Stop for good: nothing of the copy stays on the screen. */
	#close(reason: OfflineOffReason, error?: unknown): void {
		if (this.#closed) return;
		this.#closed = true;
		this.#opened();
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
	}

	/**
	 * Delete the copy (`OfflineDatabase.erase`) and tell the other tabs. What
	 * this store still has under way finds another epoch.
	 */
	async #erase(user?: string): Promise<void> {
		try {
			const database = await OfflineDatabase.open(
				this.#browser,
				this.#name,
				this.#options.lifetimeMs,
				() => undefined
			);
			try {
				await database.erase(user);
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
