import { backoffDelay } from '../lib/backoff.js';
import { reportUnhandledError } from '../lib/report.js';
import { ReplicaCommandRuntimeError } from '../replica/command-runtime/errors.js';
import { replicaCommandQueue, replicaCommandSession } from '../replica/command-runtime/symbols.js';
import type { ReplicaCommandAuthorityHost } from '../replica/command-runtime/types.js';
import { refused } from '../replica/distributed-replica/helpers.js';
import {
	reachableConfirmedState,
	sameScope,
	sameSession
} from '../replica/distributed-replica/hydration.js';
import type { RenderedOperation } from '../replica/distributed-replica/types.js';
import { materializeReplicaOperation } from '../replica/materialize.js';
import {
	replicaOffline,
	type ReplicaOfflineHost,
	type ReplicaOfflineObserver,
	type ReplicaOfflineTurn as Turn
} from '../replica/offline-hook.js';
import { runtimeRoot, type RuntimeObjectSelection } from '../replica/selection.js';
import type { DistributedReplica, ReplicaAuthoritativeScope } from '../replica/types.js';
import { GraphqlNetworkError } from '../request.js';
import { ASK_AGAIN, CommandQueue, type Left, type Waiting } from './commands.js';
import {
	OfflineDatabase,
	randomName,
	sameEpoch,
	sameOwner,
	type OfflineBrowser,
	type KeptCommand,
	type OfflineHead,
	type OfflineOwner,
	type OfflineSession,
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
/**
 * How long a turn stays that came while the page did not show its query. After that a
 * schedule that begins anew asks no more often in all than one that had gone on.
 */
const TURN_KEPT_MS = 5 * ASK_AGAIN.maxMs;
/** How long a navigation may take. A browser does not say that one came to nothing. */
const LEAVING_MS = 30_000;

/**
 * The database work of each replica, one after the other, whichever store it is for: so
 * what one has still to write is there when the next one reads.
 */
const works = new WeakMap<DistributedReplica, Promise<void>>();
/** What the stores of a replica have left on the disk that none has read since. */
const left = new WeakMap<DistributedReplica, { commands: Left[] }>();

/**
 * What the disk said to this page last, and it writes as long as that is so.
 * Only a transaction that is done changes this: it never says what will be.
 */
type Seen = {
	head: OfflineHead;
	/** This page has written. */
	held: boolean;
};

/**
 * When this page asked for something, and what it had seen of the disk then. The
 * session that answers began later than that (`#see`).
 */
type Asked = Readonly<{ seen: Seen | undefined; at: number }>;

/** Where the state that the replica is taking in comes from. */
type Source =
	/** An answer that names its user, to a request sent after the epoch was read. */
	| Readonly<{ kind: 'answer'; at: number }>
	/** One to an earlier request, or before there was a store: it may be older than a sign-out. */
	| Readonly<{ kind: 'early' }>
	/** It does not say whose rows it brings, as a page that the server rendered. */
	| Readonly<{ kind: 'nameless' }>;

type Watched = {
	readonly operation: RenderedOperation;
	readonly stop: () => void;
	/** Its confirmed rows changed since they were saved. */
	changed: boolean;
	/** How many requests for it found no network since anything was answered. */
	lost: number;
	/** It was shown from the copy, until something else was answered. */
	withdrawn: boolean;
	/** The store has asked for it, and there is no use in asking again. */
	asked: boolean;
	/** When the store began its live stream anew, for the date of the copy. */
	begun: number;
};

/**
 * Keeps the copy on disk up to date, and shows it while there is no network.
 * `index.ts` states the rules.
 *
 * The copy never enters the replica. It is shown under the server's rows
 * (`graph.ts`), each field and list of it marked stale, while `replica.scope`
 * stays what the server said, so nothing of the copy is compared, dehydrated or
 * saved again. Commands are kept beside it (`commands.ts`), and predicted over it.
 */
export class OfflineStore implements OfflineCopy {
	readonly #replica: DistributedReplica;
	readonly #browser: OfflineBrowser;
	readonly #options: OfflineOptions;
	readonly #name: string;
	readonly #page = randomName();
	readonly #models: readonly string[];
	#host!: ReturnType<ReplicaOfflineHost[typeof replicaOffline]>;
	#state: OfflineState = { status: 'opening', unconfirmed: false };
	readonly #listeners = new Set<Readonly<{ run: (state: OfflineState) => void }>>();

	/**
	 * Whose session this store is for, once a server has said so, or the copy has for it:
	 * the user may be in one tenant or in another. In another one it ends.
	 */
	#session: OfflineSession | undefined;
	/** The credential changed, and no server has said yet whose it is now. */
	#nobody = false;
	/** A request found no network, and nothing was answered since. */
	#offline = false;
	/** Commands are prepared under what the copy says of this user (`#lend`). */
	#lent: OfflineOwner | undefined;
	/** And some of them predict what is computed from a row, which is one of the copy then. */
	#guessed = false;
	#commands: CommandQueue | undefined;
	/** What the disk had for this user last, in any tenant; `undefined` until it is read. */
	#kept: readonly KeptCommand[] | undefined;
	#closed = false;

	#seen: Seen | undefined;
	/** What the replica is taking in at this moment. */
	#source: Source | undefined;
	/** The rendered queries that may be stored, and those that wait for their turn. */
	readonly #watched = new Map<string, Watched>();
	/** Of the same queries, and of those that were lost, here or in a store before this. */
	#turns = new Map<string, Turn>();
	/**
	 * The last answer to each query that may be stored: when it was asked for, and
	 * whether it was given to the disk. It stays when the page leaves the query: if
	 * it comes back soon, the replica still has the rows.
	 */
	readonly #answers = new Map<string, { readonly at: number; given: boolean }>();
	/** What is shown under the server's rows, and the rights that the disk had it under. */
	readonly #copy = new Map<
		string,
		Readonly<{ query: StoredQuery; rights: ReplicaAuthoritativeScope }>
	>();
	/** The latest time this page knows of: its clock does not go back. */
	#now = 0;

	#database: OfflineDatabase | undefined;
	#channel: BroadcastChannel | undefined;
	/** Lets the requests go that wait for the epoch. */
	#opened: () => void = () => undefined;
	/** Hear of no more answers; redirects are followed again. */
	#unhear: () => void = () => undefined;
	#filling = false;
	#saveTimer: ReturnType<typeof setTimeout> | undefined;
	#checkTimer: ReturnType<typeof setTimeout> | undefined;
	/** Runs while the page is about to be left. */
	#leaving: ReturnType<typeof setTimeout> | undefined;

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
			host(undefined).before?.replaced();
			this.#close('no-user');
			return;
		}
		const opened = new Promise<void>((resolve) => {
			const waiting = browser.setTimeout(resolve, OPENING_MS);
			this.#opened = () => {
				browser.clearTimeout(waiting);
				resolve();
			};
		});
		const commands = this.#queue(opened);
		this.#commands = commands;
		this.#host = host({
			opened,
			commands,
			callable: () => this.#callable(),
			predicts: () => {
				if (this.#lent !== undefined) this.#guessed = true;
				return this.#lent !== undefined;
			},
			asked: (): Asked => ({ seen: this.#seen, at: this.#browser.Date.now() }),
			rendered: (key, operation) => this.#rendered(key, operation),
			released: (key) => this.#released(key),
			scoped: (scope, asked) => this.#scoped(scope, asked as Asked | undefined),
			answered: (key) => this.#answered(key),
			admitted: (key, live) => this.#admitted(key, live),
			failed: (error, key) => this.#failed(error, key),
			unanswered: (error, key) => this.#unanswered(error, key),
			waits: (key) => !this.#closed && this.#turns.get(key)?.missed === true,
			purged: () => this.#purged(),
			replaced: () => {
				this.#close('replaced');
				// At once: what the next store is given from now on was issued later.
				commands.begin();
			}
		});
		this.#turns = this.#host.turns;
		this.#host.before?.replaced();
		// Whoever heard of that may have opened a third.
		if (this.#closed) return;
		try {
			this.#start();
		} catch (error) {
			this.#close('closed');
			throw error;
		}
	}

	#start(): void {
		this.#unhear = this.#host.onAnswer(() => this.#reached());
		// This page may have rows already: whose are they?
		const named = sessionOf(this.#replica.scope);
		if (named !== undefined && !this.#meets(named)) return this.#close('user-mismatch');
		this.#browser.addEventListener('visibilitychange', this.#visibilityChanged);
		this.#browser.addEventListener('online', this.#online);
		this.#browser.addEventListener('beforeunload', this.#unload);
		this.#follow(() => this.#open());
		for (const [key, operation] of this.#host.rendered) this.#rendered(key, operation);
		// What was lost before there was a store is sent once more too.
		this.#host.ask();
		this.#callable();
	}

	/** The code of the commands has to be there before the network is gone. */
	#callable(): void {
		if (this.#closed) return;
		this.#host.caller()?.preload().catch(() => undefined);
		this.#commands!.prepare();
	}

	#queue(opened: Promise<void>): CommandQueue {
		const replica = this.#replica;
		if (!left.has(replica)) left.set(replica, { commands: [] });
		return new CommandQueue({
			user: this.#options.user!,
			left: left.get(replica)!,
			browser: this.#browser,
			name: this.#name,
			opened,
			random: () => this.#host.random(),
			current: () => (replica as Partial<ReplicaCommandAuthorityHost>)[replicaCommandQueue],
			keeps: (tables) => {
				const listed = tables.length > 0 && tables.every((table) => this.#models.includes(table));
				if (!listed && this.#lent !== undefined) {
					throw new ReplicaCommandRuntimeError('REPLICA_COMMAND_AUTHORITY_UNAVAILABLE');
				}
				return listed && this.#authorized;
			},
			named: () => replica.scope?.user === this.#options.user,
			authorized: () => this.#host.caller() !== undefined && this.#authorized,
			caller: () => this.#host.caller(),
			moved: (envelope) =>
				(replica as Partial<ReplicaCommandAuthorityHost>)[replicaCommandSession]?.(envelope),
			refetch: (plan) => void replica.revalidate(plan).catch(() => undefined),
			save: () =>
				this.#ask(async (database) => {
					// By then it has taken in what it was given just now.
					await database.read([]);
					this.#save();
					return true;
				}),
			keep: (command, begins) =>
				this.#ask(async (database, head) =>
					begins() ? database.keep(head, command) : 'withdrawn'
				),
			take: async (sends) => {
				const session = this.#session;
				if (session === undefined) return undefined;
				return this.#ask((database, head) => database.commands(head, session, sends));
			},
			settle: (order, how) =>
				this.#ask(async (database) => {
					const done = await database.settle(order, how);
					// Who has it from the disk shows it on.
					if (done && how === 'unsent') this.#channel?.postMessage('look');
					return done;
				}),
			tell: (message) => {
				if (!this.#closed) this.#channel?.postMessage(message);
			}
		});
	}

	/** The server has named this user to this page, or, while it cannot be reached, once. */
	get #authorized(): boolean {
		return this.#lent !== undefined || this.#replica.scope?.user === this.#options.user;
	}

	/** Whether this is whose session the store is for, or may be, as long as that is open. */
	readonly #mine = (of: Partial<OfflineSession>): boolean =>
		sameSession(of, this.#session ?? { user: this.#options.user!, tenant: of.tenant });

	/** So it is the session of the store from now on, unless that is for another one. */
	#meets(named: OfflineSession): boolean {
		if (!this.#mine(named)) return false;
		if (this.#session === undefined) {
			this.#session = named;
			this.#adopt();
			// That may be from long ago, and it need not have heard of what came since.
			this.#commands?.wake();
		}
		return true;
	}

	/** Take what is kept for this session. Until it is known which that is, all of it waits. */
	#adopt(): void {
		const commands = this.#kept?.filter(this.#mine);
		if (commands === undefined) return;
		// It has read what was left here of this session, and not what somebody else has left.
		const rest = left.get(this.#replica)!;
		rest.commands = rest.commands.filter(({ session }) => !this.#mine(session));
		if (this.#session !== undefined) return this.#commands!.adopt(commands);
		rest.commands.push(
			...commands
				.filter(({ refused }) => refused === undefined)
				.map((session) => ({ session, rows: undefined }))
		);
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
		const waiting: Waiting = this.#commands?.close(false) ?? new Map();
		this.#close('signed-out');
		let deleted: readonly KeptCommand[] | undefined;
		try {
			deleted = supported(this.#browser) ? await this.#erase(this.#options.user, false) : [];
			const rest = left.get(this.#replica);
			if (rest) rest.commands = rest.commands.filter(({ session }) => session.user !== this.#options.user);
		} finally {
			for (const { commandId, order, sent, refused } of deleted ?? []) {
				if (refused !== undefined && this.#commands?.tells(commandId, order)) continue;
				const error = new ReplicaCommandRuntimeError(
					sent ? 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS' : 'REPLICA_COMMAND_ABORTED',
					{ commandId, cause: new Error('the user signed out') }
				);
				(waiting.get(commandId)?.reject ?? reportUnhandledError)(error);
			}
			void abandon(waiting, deleted && []);
		}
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
		this.#channel.onmessage = ({ data }: MessageEvent) => {
			if (data === 'look') this.#look();
			else this.#commands!.heard(data);
		};
		await this.#see(database);
		this.#opened();
		this.#update({ status: 'on' });
	}

	/* What the replica reports. */

	#rendered(key: string, operation: RenderedOperation): void {
		if (this.#closed) return;
		const stored = mayStore(operation, this.#models);
		if (stored || this.#turns.has(key)) this.#askLater(key);
		if (!stored) return;
		this.#saveSoon();
		if (this.#watched.has(key)) return;
		const { artifact, variables } = operation;
		const stop = this.#host.engine.watch(
			(visible) => {
				// Reading the visible rows subscribes to every row and list of the
				// query; only what the server confirmed counts as a change.
				materializeReplicaOperation(visible, artifact, variables);
				const { complete, data } = this.#confirmed(operation);
				return { complete, data };
			},
			() => {
				watched.changed = true;
				// What may not be stored is not stored with another answer either.
				if (this.#tainted) this.#answers.delete(key);
			}
		);
		const watched: Watched = {
			operation,
			stop,
			changed: true,
			lost: Number(this.#turns.get(key)!.lost),
			withdrawn: false,
			asked: false,
			begun: -Infinity
		};
		this.#watched.set(key, watched);
	}

	/**
	 * What the store knows of it stays until its next turn, for the page may show it
	 * again at once: in another view, and maybe because of what the store says.
	 */
	#released(key: string): void {
		if (this.#closed) return;
		const watched = this.#watched.get(key);
		if (watched !== undefined && this.#unsaved(key, watched)) this.#save();
		this.#askLater(key);
	}

	#leave(key: string): void {
		this.#watched.get(key)?.stop();
		if (this.#watched.delete(key)) this.#prune();
	}

	/**
	 * Only the server says whose rows these are, and whose the copy is. If that is
	 * somebody else than the application says, or the same user in another tenant than
	 * before, the copy becomes theirs, empty, and this page has none.
	 */
	#scoped(
		scope: Parameters<ReplicaOfflineObserver['scoped']>[0],
		asked: Asked | undefined
	): void {
		if (this.#closed) return;
		const named = sessionOf(scope);
		const counts = asked?.seen !== undefined && asked.seen === this.#seen;
		if (named === undefined) this.#source = { kind: 'nameless' };
		else if (counts) this.#source = { kind: 'answer', at: asked.at };
		else this.#source = { kind: 'early' };
		if (named !== undefined && !this.#meets(named)) {
			if (this.#source.kind === 'answer') {
				this.#write(this.#owner(named, scope, scope.trustedPresets), []);
			}
			return this.#close('user-mismatch');
		}
		if (this.#tainted) {
			// Nobody would notice that it changes a query that is not on the screen.
			for (const key of this.#answers.keys()) {
				if (!this.#watched.has(key)) this.#answers.delete(key);
			}
		}
		// The same user under other rights: the copy's rows may not be theirs any more.
		this.#prune(scope);
	}

	/** Whether the replica is taking in rows that may not be stored. */
	get #tainted(): boolean {
		return this.#source !== undefined && this.#source.kind !== 'answer';
	}

	#answered(key: string): void {
		if (this.#source?.kind === 'answer') {
			this.#answers.set(key, { at: this.#source.at, given: false });
		}
	}

	/** The replica holds what the server said. */
	#admitted(key?: string, live?: boolean): void {
		const source = this.#source;
		this.#source = undefined;
		// No store is open, but the next one need not wait for this query.
		if (this.#closed && key !== undefined && !live) this.#turns.delete(key);
		const { scope } = this.#replica;
		if (this.#closed || source === undefined || scope === undefined) return;
		const guessed = this.#guessed;
		this.#lent = undefined;
		this.#guessed = false;
		const watched = key === undefined ? undefined : this.#watched.get(key);
		if (watched !== undefined) {
			watched.withdrawn = false;
			// A server that names nobody would not do so if it were asked once more.
			watched.asked = source.kind === 'nameless';
		}
		const turn = key === undefined ? undefined : this.#turns.get(key);
		if (turn !== undefined) {
			turn.missed = false;
			// A stream may answer while every request is lost, and an answer that does
			// not count has the store ask once more.
			if (!live && !this.#owed(key!)) turn.pause = 1;
		}
		if (source.kind === 'answer') {
			this.#nobody = false;
			this.#write(this.#owner(this.#session!, scope), []);
			// What was computed from the copy is now from what the server said, or not at all.
			if (guessed) this.#prepareAnew();
			else this.#commands!.prepare();
		}
		this.#update({ unconfirmed: false });
		this.#saveSoon();
		this.#askAllLater();
	}

	/**
	 * There is a network. So nothing of the copy stays on the screen, not even for
	 * the queries that have no answer yet: each of them is asked for in its turn.
	 */
	#reached(): void {
		if (this.#closed) return;
		this.#offline = false;
		for (const watched of this.#watched.values()) watched.lost = 0;
		for (const turn of this.#turns.values()) turn.lost = false;
		for (const key of this.#copy.keys()) this.#watched.get(key)!.withdrawn = true;
		this.#drop();
	}

	/**
	 * Not reaching the server says nothing about the copy; being refused does. And
	 * what is neither, as when the application gives up on a request, or the browser
	 * takes it back, says nothing of the server or the network: what is on the
	 * screen stays as it is.
	 */
	#unanswered(error: unknown, key: string): void {
		if (this.#closed) return;
		this.#askLater(key, true);
		const watched = this.#watched.get(key);
		if (watched !== undefined) watched.asked = false;
		if (!(error instanceof GraphqlNetworkError) || this.#leaving !== undefined) return;
		this.#offline = true;
		if (watched !== undefined) {
			watched.lost += 1;
			this.#turns.get(key)!.lost = watched.lost > Number(watched.withdrawn);
		}
		this.#fill();
	}

	#failed(error: unknown, key?: string): void {
		if (this.#closed) return;
		const watched = key === undefined ? undefined : this.#watched.get(key);
		if (watched !== undefined) watched.asked = false;
		// A page that no server has told anything yet has nothing else that asks again, and
		// without an answer no command can be prepared.
		const first = this.#replica.scope === undefined;
		if (key !== undefined && (first || watched !== undefined)) this.#askLater(key, first);
		if (!refused(error)) return;
		this.#close('refused');
		// A failure is in the state.
		this.#erase(this.#options.user, true).catch(() => undefined);
	}

	/** Until a server answers, nobody knows whose the new credential is. */
	#purged(): void {
		this.#nobody = true;
		this.#lent = undefined;
		this.#guessed = false;
		this.#commands!.restart();
		// To another session these are other questions.
		const turns = [...this.#turns];
		this.#turns.clear();
		for (const [key, turn] of turns) this.#endTurn(key, turn);
		this.#forget();
	}

	/** Nothing that this page was told so far counts any more. */
	#forget(): void {
		this.#answers.clear();
		this.#drop();
		this.#commands!.doubt();
	}

	/* What is on the disk. */

	#owner(
		session: OfflineSession,
		scope: ReplicaAuthoritativeScope,
		trustedPresets = this.#host.trustedPresets()
	): OfflineOwner {
		// Of an answer only what makes the scope, and not its rows.
		const { protocolVersion, schemaHash, authorizationGeneration, cacheScope } = scope;
		return {
			...session,
			models: this.#models,
			scope: { protocolVersion, schemaHash, authorizationGeneration, cacheScope },
			trustedPresets
		};
	}

	/**
	 * Read the epoch. If it is another than this page knows, somebody signed out,
	 * and then this page ends here, or the copy changed hands. Then too, if it had
	 * written; else it begins anew, and its next answer decides.
	 *
	 * Only a session that begins after this may do so. A request is of the one that
	 * there is when it is sent, but a socket stays the one it was opened in.
	 */
	async #see(database: OfflineDatabase): Promise<void> {
		const { head, expired, commands } = await database.look(this.#options.user!);
		if (this.#closed) return;
		if (expired && head.owner && this.#mine(head.owner)) this.#update({ reason: 'expired' });
		if (this.#seen === undefined || !sameEpoch(head, this.#seen.head)) {
			if (this.#seen !== undefined) {
				const { head: known, held } = this.#seen;
				if (held || head.id !== known.id || head.erased > known.count) return this.#close('replaced');
			}
			this.#seen = { head, held: false };
			this.#forget();
			this.#lend(undefined);
			this.#host.reconnect();
			this.#fill();
			this.#askAllLater();
		}
		this.#kept = commands;
		this.#adopt();
	}

	readonly #look = (): void => void this.#run((database) => this.#see(database));

	/** Save queries, or none, in the copy, which is `owner`'s from then on. */
	#write(owner: OfflineOwner, entries: Parameters<OfflineDatabase['write']>[2]): void {
		const seen = this.#seen!;
		void this.#run(async (database) => {
			const held = seen.head.owner;
			if (entries.length === 0 && held !== undefined && sameOwner(held, owner)) return;
			const written = await database.write(seen.head, owner, entries);
			if (written === undefined) return this.#see(database);
			const { head, dropped } = written;
			if (!sameEpoch(head, seen.head)) this.#channel?.postMessage('look');
			seen.head = head;
			seen.held = true;
			if (dropped !== undefined) this.#update({ reason: dropped });
		});
	}

	/* From disk to the screen. */

	/**
	 * Show what is stored of the queries that lack it, if the copy is this user's.
	 * That is what the transaction that read the rows says, and what the page knows
	 * once it has them: nothing that either was before decides.
	 */
	#fill(): void {
		if (this.#filling) return;
		this.#filling = true;
		void this.#run(async (database) => {
			this.#filling = false;
			const wanted = [...this.#watched].filter(
				([key, watched]) => !this.#copy.has(key) && this.#lacks(watched)
			);
			const unable = this.#offline && !this.#nobody && this.#replica.scope === undefined;
			if (wanted.length === 0 && !(unable && this.#lent === undefined)) return;
			const { head, queries } = await database.read(wanted.map(([key]) => key));
			if (this.#closed) return;
			if (!sameEpoch(head, this.#seen!.head)) return this.#see(database);
			const owner = head!.owner;
			// Without an answer it is the application's word who this user is, and the copy's
			// in which tenant.
			if (owner === undefined || !this.#mine(owner)) return;
			const [rendered] = this.#host.rendered.values();
			if (rendered === undefined) return;
			if (owner.scope.schemaHash !== rendered.artifact.protocol.schemaHash) {
				// A deployment changed the schema, and with it what every stored row
				// and list means: nothing is shown under a contract it was not
				// stored for.
				return this.#update({ reason: 'schema-changed' });
			}
			const shown = this.#copy.size;
			for (const query of queries) {
				const watched = this.#watched.get(query.key);
				if (watched === undefined || !this.#mayShow(watched, owner.scope)) continue;
				this.#copy.set(query.key, { query, rights: owner.scope });
			}
			this.#expire(this.#copy.size > shown);
			if (unable && this.#lent === undefined) this.#lend(owner);
		});
	}

	/**
	 * Before the server has answered, commands are prepared under what it last said
	 * to this user: for it cannot be reached, and the copy is shown on the same word.
	 */
	#lend(owner: OfflineOwner | undefined): void {
		if (this.#replica.scope !== undefined || (owner ?? this.#lent) === undefined) return;
		if (owner === undefined) this.#guessed = false;
		else this.#meets(owner);
		this.#lent = owner;
		this.#prepareAnew();
	}

	/** For another authority, or because the rows have changed that something is computed from. */
	#prepareAnew(): void {
		this.#commands!.restart();
		const { scope, trustedPresets, user, tenant } = this.#lent ?? {};
		this.#host.lend(scope && { scope: { ...scope, user, tenant }, trustedPresets: trustedPresets! });
		this.#commands!.prepare();
	}

	/**
	 * Whether there is nothing better than the copy: no network, and not all of the
	 * query from before. Never after the credential changed, until an answer that
	 * counts has named its user.
	 *
	 * Whether there is a network each query finds out for itself. One whose copy an
	 * answer took away has to be lost twice in a row, with no answer in between, or
	 * the copy would come and go where some requests are lost and others answered.
	 */
	#lacks({ operation, lost, withdrawn }: Watched): boolean {
		return lost > Number(withdrawn) && !this.#nobody && !this.#whole(operation);
	}

	/** Once a server has told the rights of this user, only what was stored under them. */
	#mayShow(watched: Watched, rights: ReplicaAuthoritativeScope, told = this.#replica.scope): boolean {
		return this.#lacks(watched) && (told === undefined || sameScope(told, rights));
	}

	/** Whether the server has given this page all of it: nothing of the copy is needed. */
	#whole(operation: RenderedOperation): boolean {
		return this.#confirmed(operation).complete;
	}

	/** What the server itself has given this page of a query. */
	#confirmed({ artifact, variables }: RenderedOperation) {
		return this.#host.engine.readConfirmed((reader) =>
			materializeReplicaOperation(reader, artifact, variables)
		);
	}

	/** Show `#copy`, all of it and nothing else. */
	#show(): void {
		const { engine } = this.#host;
		const copied = [...this.#copy.values()].map(({ query }) => query);
		// The rows are marked before they are shown, and until they are gone.
		if (copied.length > 0) this.#update({ unconfirmed: this.#replica.scope === undefined });
		else this.#browser.clearTimeout(this.#checkTimer);
		engine.setUnderlay(copied.length > 0 ? copyUnder(copied) : undefined);
		if (this.#guessed) this.#prepareAnew();
		if (copied.length === 0) this.#update({ unconfirmed: false });
	}

	#drop(): void {
		if (this.#copy.size === 0) return;
		this.#copy.clear();
		this.#show();
	}

	/** Take off the screen what may not be shown any more, now that a server `told` this. */
	#prune(told = this.#replica.scope): void {
		const shown = this.#copy.size;
		for (const [key, { rights }] of this.#copy) {
			const watched = this.#watched.get(key);
			if (watched === undefined || !this.#mayShow(watched, rights, told)) this.#copy.delete(key);
		}
		if (this.#copy.size < shown) this.#show();
	}

	/** Take what is past its lifetime off the screen, and look again in time. */
	#expire(added = false): void {
		this.#browser.clearTimeout(this.#checkTimer);
		this.#now = Math.max(this.#now, this.#browser.Date.now());
		let ended = false;
		let due = this.#now + CHECK_EVERY_MS;
		for (const [key, { query }] of this.#copy) {
			const ends = query.confirmedAt + this.#options.lifetimeMs;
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

	/** What changes once the page has left a query, its user has not seen. */
	#unsaved(key: string, { changed }: Watched): boolean {
		const answer = this.#answers.get(key);
		return this.#host.rendered.has(key) && answer !== undefined && (changed || !answer.given);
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
			const fresh = !answer.given;
			watched.changed = false;
			answer.given = true;
			if (!this.#whole(watched.operation)) continue;
			const query = {
				key,
				page: this.#page,
				confirmedAt: answer.at,
				cache: reachableConfirmedState(cache, new Map([[key, watched.operation]]), () => undefined)
					.cache
			};
			entries.push({ query, fresh });
		}
		if (entries.length > 0) this.#write(this.#owner(this.#session!, scope), entries);
	};

	/* The page and its end. */

	readonly #visibilityChanged = (): void => {
		// A page may end without another event than this one.
		this.#save();
		this.#commands!.leave();
		// One that was frozen heard nothing, and its timers stood still.
		this.#expire();
		this.#look();
	};

	/**
	 * A navigation begins. WebKit rejects every request from now on as if there were
	 * no network, new ones too, until the next page is there or none comes.
	 */
	readonly #unload = (): void => {
		this.#browser.clearTimeout(this.#leaving);
		this.#leaving = this.#browser.setTimeout(() => (this.#leaving = undefined), LEAVING_MS);
	};

	/**
	 * Ask for a query, if it got no answer, whether the copy has it or not, or if
	 * one is `#owed`: only live queries ask again by themselves. `pause` is the one that
	 * follows. After a turn with nothing to ask for, and no answer to come, the next
	 * schedule begins anew.
	 *
	 * If the page has left the query, the turn is for when it shows it again, and that
	 * may be soon, because the copy goes now: so a page that comes and goes with the
	 * copy asks no more often than one that stays.
	 */
	#take(key: string, turn: Turn, pause = turn.pause + 1): void {
		const { rendered, ask } = this.#host;
		const operation = rendered.get(key);
		this.#endTurn(key, turn);
		if (operation === undefined) return this.#forgetTurns();
		turn.due = undefined;
		const watched = this.#watched.get(key);
		const owed = this.#owed(key);
		if (!owed && !turn.missed) {
			if (!watched?.asked) turn.pause = 1;
			return;
		}
		turn.pause = pause;
		if (turn.missed) this.#askLater(key);
		// A stream goes on answering to the request that opened it, so only another
		// one renews the date of the copy. Once is enough, whatever becomes of its frames.
		const anew = owed && watched!.begun <= this.#recent;
		if (owed) watched!.asked = true;
		if (anew) watched!.begun = this.#browser.Date.now();
		ask(key, anew ? 'anew' : this.#whole(operation) ? 'quietly' : undefined);
	}

	/** Of the queries that the page has left, what has waited for it long enough. */
	#forgetTurns(): void {
		const now = this.#browser.Date.now();
		for (const [key, { missed, due, timer }] of this.#turns) {
			if (timer !== undefined || this.#host.rendered.has(key)) continue;
			if (!missed || due! + TURN_KEPT_MS <= now) this.#turns.delete(key);
		}
	}

	/**
	 * Whether a query is on the screen without an answer that may be stored: the
	 * server rendered it, its rows came with other queries, or the store was opened
	 * later. So too if that answer was asked for half a lifetime ago, as on a page
	 * with a live query that is open for days. The page itself needs none of these,
	 * so it does not hear of them.
	 */
	#owed(key: string): boolean {
		const watched = this.#watched.get(key);
		return (
			watched !== undefined &&
			!watched.asked &&
			this.#seen !== undefined &&
			(this.#answers.get(key)?.at ?? -Infinity) <= this.#recent &&
			this.#whole(watched.operation)
		);
	}

	/** What was asked for up to then has to be asked for again. */
	get #recent(): number {
		return this.#browser.Date.now() - this.#options.lifetimeMs / 2;
	}

	/** Every schedule begins again, with a turn now: the network may take a moment. */
	readonly #online = (): void => {
		this.#commands!.online();
		for (const [key, turn] of [...this.#turns]) {
			this.#take(key, turn, 1);
			if (!this.#host.rendered.has(key)) this.#turns.delete(key);
		}
	};

	/**
	 * Give a query its next turn, if it waits for none. A `missed` one is asked for
	 * in its turns, and at no other time (`waits`), until the server has answered
	 * this very query: whatever else is answered or lost, and whatever is on the
	 * screen.
	 */
	#askLater(key: string, missed = false): void {
		let turn = this.#turns.get(key);
		if (turn === undefined) {
			turn = { missed: false, pause: 1, due: undefined, timer: undefined, lost: false };
			this.#turns.set(key, turn);
		}
		if (missed && !turn.missed) {
			this.#browser.clearTimeout(turn.timer);
			Object.assign(turn, { missed, due: undefined, timer: undefined });
		}
		if (turn.timer !== undefined) return;
		const now = this.#browser.Date.now();
		turn.due ??= now + backoffDelay(turn.pause, { ...ASK_AGAIN, random: this.#host.random });
		// No longer than the longest pause, should the clock have been set back.
		const pause = Math.min(Math.max(turn.due - now, 0), ASK_AGAIN.maxMs);
		turn.timer = this.#browser.setTimeout(() => this.#take(key, turn), pause);
	}

	#askAllLater(): void {
		for (const key of this.#watched.keys()) this.#askLater(key);
	}

	/** What is known of a query that the page has left waits for its turn, and ends with it. */
	#endTurn(key: string, turn: Turn): void {
		this.#browser.clearTimeout(turn.timer);
		turn.timer = undefined;
		if (!this.#host.rendered.has(key)) this.#leave(key);
	}

	/** Queue database work; nothing runs if the database could not be opened. */
	#run(work: (database: OfflineDatabase) => Promise<void>): Promise<void> {
		return this.#follow(() => (this.#database === undefined ? undefined : work(this.#database)));
	}

	/** Yields when it is done, which it is in any case. */
	#follow(work: () => Promise<void> | undefined): Promise<void> {
		const done = (works.get(this.#replica) ?? Promise.resolve())
			.then(work)
			.catch((error: unknown) => this.#storageFailed(error));
		works.set(this.#replica, done);
		return done;
	}

	/**
	 * The same for work that compares the epoch, and yields `undefined` if it is
	 * another: then it is done under that one, unless the store has ended.
	 */
	#ask<T>(
		work: (database: OfflineDatabase, head: OfflineHead) => Promise<T | undefined>
	): Promise<T | undefined> {
		return new Promise((resolve) => {
			void this.#run(async (database) => {
				while (this.#seen !== undefined) {
					const done = await work(database, this.#seen.head);
					if (done !== undefined) return resolve(done);
					if (this.#closed) return;
					await this.#see(database);
				}
			}).then(() => resolve(undefined));
		});
	}

	/** The copy stays as it is, until its lifetime ends. */
	#storageFailed(error: unknown): void {
		this.#close('storage-failed', error);
	}

	/** Stop for good: nothing of the copy stays on the screen. */
	#close(reason: OfflineOffReason, error?: unknown): void {
		if (this.#closed) return;
		this.#closed = true;
		const waiting: Waiting = this.#commands?.close(reason === 'storage-failed') ?? new Map();
		this.#unhear();
		this.#opened();
		this.#browser.clearTimeout(this.#saveTimer);
		this.#browser.clearTimeout(this.#leaving);
		const ended = reason === 'signed-out' || reason === 'refused' || reason === 'user-mismatch';
		for (const [key, turn] of this.#turns) {
			this.#browser.clearTimeout(turn.timer);
			turn.timer = undefined;
			// To another session these are other questions.
			if (ended || !turn.missed) this.#turns.delete(key);
		}
		// A store that is opened now, and not later, shows the copy where this one did.
		queueMicrotask(() => {
			for (const turn of this.#turns.values()) turn.lost = false;
		});
		this.#browser.removeEventListener?.('visibilitychange', this.#visibilityChanged);
		this.#browser.removeEventListener?.('online', this.#online);
		this.#browser.removeEventListener?.('beforeunload', this.#unload);
		for (const { stop } of this.#watched.values()) stop();
		this.#watched.clear();
		this.#drop();
		if (this.#lent !== undefined) this.#host.lend(undefined);
		if (waiting.size > 0) {
			// What was on its way to the disk is there then, or never will be.
			void this.#ask((database) => database.look(this.#options.user!)).then((found) =>
				abandon(waiting, found?.commands.filter(this.#mine))
			);
		}
		this.#state = { status: 'off', unconfirmed: false, reason, ...(error === undefined ? {} : { error }) };
		this.#notify();
		void this.#follow(async () => {
			// Whatever it has still written is for another page to send.
			this.#channel?.postMessage('look');
			this.#channel?.close();
			this.#database?.close();
		});
	}

	/**
	 * Delete the copy (`OfflineDatabase.erase`) and tell the other tabs. What
	 * this store still has under way finds another epoch. If a later version of the
	 * application has the database, that is done in there. Only one that cannot be used
	 * is deleted, with everybody's commands. But not for a refusal: nobody can say then
	 * whose the copy is.
	 */
	async #erase(user: string | null, refused: boolean): Promise<readonly KeptCommand[]> {
		try {
			const open = (any: boolean): Promise<OfflineDatabase> =>
				OfflineDatabase.open(
					this.#browser,
					this.#name,
					this.#options.lifetimeMs,
					() => undefined,
					any
				);
			const database = await open(false).catch((error: unknown) => {
				if (refused) throw error;
				return open(true).catch(() => OfflineDatabase.delete(this.#browser, this.#name));
			});
			let commands: readonly KeptCommand[] = [];
			try {
				commands = (await database?.erase(user, refused)) ?? commands;
			} finally {
				database?.close();
			}
			const channel = new this.#browser.BroadcastChannel(this.#name);
			channel.postMessage('look');
			channel.close();
			return commands;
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

/** Whose session an answer names, if it does. */
function sessionOf(
	scope: Partial<OfflineSession> | undefined
): OfflineSession | undefined {
	return scope?.user === undefined ? undefined : { user: scope.user, tenant: scope.tenant };
}

/** Who waits for these commands hears that they stay on the disk, or what has become of them. */
async function abandon(
	waiting: Waiting,
	there: readonly KeptCommand[] | undefined
): Promise<void> {
	for (const [commandId, { reject, kept }] of waiting) {
		const had = await kept;
		// One that was refused is the one before it, which it was to replace.
		const stays =
			there?.some((one) => one.commandId === commandId && (had || one.refused === undefined)) ?? had;
		// Another page has deleted it, and knows more, or the disk never had it.
		const gone = had ? 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS' : 'REPLICA_COMMAND_ABORTED';
		reject(
			new ReplicaCommandRuntimeError(stays ? 'REPLICA_COMMAND_OUTCOME_PENDING' : gone, { commandId })
		);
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
