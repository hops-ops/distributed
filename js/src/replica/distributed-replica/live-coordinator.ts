import type { GqlError, GraphqlVariables } from '../../types.js';
import type { DistributedProtocolEnvelope } from '../../protocol.js';
import { backoffDelay, unrefTimer, type Scheduler } from '../../lib/backoff.js';
import { GraphqlHttpError, GraphqlNetworkError } from '../../request.js';
import type {
	ReplicaOperationArtifact,
	ReplicaResultEnvelope,
	ReplicaTransport,
	ReplicaWriteSource
} from '../types.js';
import type { ReplicaOfflineObserver } from '../offline-hook.js';
import {
	EMPTY_ERRORS,
	LIVE_FAILURE_RETRY_BASE_MS,
	LIVE_FAILURE_RETRY_JITTER,
	LIVE_FAILURE_RETRY_MAX_MS,
	LIVE_SILENCE_MS,
	SCOPE_HOLD_MS
} from './constants.js';
import {
	graphqlError,
	isGraphqlFailurePayload,
	refused,
	replicaClientRequestExtensions,
	stableErrors,
	type ReplicaIndexMembership,
	type ReplicaIndexMemberships
} from './helpers.js';
import { compareDistributedDecimal } from '../../protocol.js';
import { deepEqual } from './clocks.js';
import type { ReplicaAuthority } from './authority.js';
import type { DiagnosticsReporter } from './diagnostics.js';
import type { OperationProtocols } from './operation-protocols.js';
import type { RecordClocks } from './record-clocks.js';
import type { ReplicaLiveConnection } from '../types.js';
import type { LiveDoubt, LiveEntry, ProtocolGeneration, QueryState } from './types.js';
import type { ReplicaWatchState } from './watch.js';

/**
 * Whether a live stream ended for a reason a later subscription can outlive.
 * The transport classifies what the server sent (`GraphqlWsError.retryable`);
 * an error it did not mark (a refused credential, a protocol violation, a
 * rejected operation) is terminal and never reopened here.
 */
/**
 * Whether a service refused the scope that a request names, as its session has another
 * one. It does not say which: whoever names none is told.
 */
function refusesScope({ errors }: { readonly errors?: readonly GqlError[] }): boolean {
	return errors?.some(({ extensions }) => extensions?.code === 'FRESHNESS_SCOPE_CHANGED') === true;
}

function liveErrorIsRetryable(error: unknown): boolean {
	return (
		error !== null &&
		typeof error === 'object' &&
		(error as { retryable?: unknown }).retryable === true
	);
}

type Watch = ReplicaWatchState<unknown, GraphqlVariables>;

/** A request that is under way. */
type Flight = {
	readonly done: Promise<void>;
	readonly controller: AbortController;
	/** Nobody on the page asked for it: see {@link LiveCoordinator.fetch}. */
	quiet: boolean;
	/** One of its lists was written meanwhile, so its answer may lack something. */
	overtaken: boolean;
	/** A command asked for it, or joined: see {@link LiveCoordinator.brings}. */
	command: boolean;
	/** How many answers to it have been left: see {@link LiveCoordinator.fetch}. */
	left: number;
};

/** Admit one transport result into the replica; returns its envelope. */
type WriteResult = <TData, TVariables extends GraphqlVariables>(
	artifact: ReplicaOperationArtifact<TData, TVariables>,
	stableVariables: TVariables,
	envelope: ReplicaResultEnvelope<TData>,
	source: ReplicaWriteSource,
	requestRevision?: string,
	responseProjectionGeneration?: number,
	asked?: unknown
) => DistributedProtocolEnvelope;

/**
 * The watches of every operation and the transport work done for them: the
 * deduplicated HTTP request per operation, its live subscription with reopen
 * backoff, and the fetching/error/live state watches render.
 *
 * It fences each response against the authorization generation and the
 * operation generation current when the request began, then hands it to
 * `write`.
 */
export class LiveCoordinator {
	readonly #transport: ReplicaTransport | undefined;
	readonly #scheduler: Scheduler;
	readonly #random: () => number;
	readonly #authority: ReplicaAuthority;
	readonly #operations: OperationProtocols;
	readonly #clocks: RecordClocks;
	readonly #diagnostics: DiagnosticsReporter;
	readonly #write: WriteResult;
	readonly #freshness: (
		artifact: ReplicaOperationArtifact<unknown, GraphqlVariables>,
		key: string
	) => Readonly<Record<string, unknown>> | undefined;
	readonly #offline: () => ReplicaOfflineObserver | undefined;
	readonly #watches = new Map<string, Set<Watch>>();
	readonly #queryStates = new Map<string, QueryState>();
	readonly #inFlight = new Map<string, Flight>();
	readonly #lives = new Map<string, LiveEntry>();
	readonly #connectionListeners = new Set<
		(connection: ReplicaLiveConnection) => void
	>();
	#connection: ReplicaLiveConnection = 'online';
	/** When a request was last answered in the scope in force. */
	#answeredAt = -Infinity;
	/** A scope that the service has refused to be asked in. */
	#refusedScope: ProtocolGeneration | undefined;

	constructor(options: {
		transport: ReplicaTransport | undefined;
		scheduler: Scheduler;
		random: () => number;
		authority: ReplicaAuthority;
		operations: OperationProtocols;
		clocks: RecordClocks;
		diagnostics: DiagnosticsReporter;
		write: WriteResult;
		/** The causal delivery context a request for this operation carries. */
		freshness: (
			artifact: ReplicaOperationArtifact<unknown, GraphqlVariables>,
			key: string
		) => Readonly<Record<string, unknown>> | undefined;
		/** The offline store, if there is one. */
		offline: () => ReplicaOfflineObserver | undefined;
	}) {
		this.#transport = options.transport;
		this.#scheduler = options.scheduler;
		this.#random = options.random;
		this.#authority = options.authority;
		this.#operations = options.operations;
		this.#clocks = options.clocks;
		this.#diagnostics = options.diagnostics;
		this.#write = options.write;
		this.#freshness = options.freshness;
		this.#offline = options.offline;
	}

	addWatch(watch: Watch): void {
		let watches = this.#watches.get(watch.key);
		if (!watches) {
			watches = new Set();
			this.#watches.set(watch.key, watches);
		}
		watches.add(watch);
	}

	/** `reconnecting` while a watched operation is reopening a lost stream. */
	get connection(): ReplicaLiveConnection {
		return this.#connection;
	}

	subscribeConnection(
		listener: (connection: ReplicaLiveConnection) => void
	): () => void {
		this.#connectionListeners.add(listener);
		return () => {
			this.#connectionListeners.delete(listener);
		};
	}

	#noteConnection(): void {
		let connection: ReplicaLiveConnection = 'online';
		for (const key of this.#watches.keys()) {
			if (this.#queryStates.get(key)?.live === 'reconnecting') {
				connection = 'reconnecting';
				break;
			}
		}
		if (connection === this.#connection) return;
		this.#connection = connection;
		for (const listener of [...this.#connectionListeners]) {
			try {
				listener(connection);
			} catch {
				// A listener's failure is its own; the others still hear.
			}
		}
	}

	removeWatch(watch: Watch): void {
		const watches = this.#watches.get(watch.key);
		watches?.delete(watch);
		if (watches?.size === 0) this.#watches.delete(watch.key);
		this.#noteConnection();
	}

	/** One watch of every watched operation. */
	*watchedOperations(): IterableIterator<Watch> {
		for (const watches of this.#watches.values()) {
			const watch = watches.values().next().value;
			if (watch !== undefined) yield watch;
		}
	}

	request(key: string): Promise<void> | undefined {
		return this.#inFlight.get(key)?.done;
	}

	/** An operation's query state, created on first use. */
	state(key: string): QueryState {
		let state = this.#queryStates.get(key);
		if (!state) {
			state = { fetching: false, errors: EMPTY_ERRORS, live: 'off' };
			this.#queryStates.set(key, state);
		}
		return state;
	}

	/** Whether an operation's live stream is open and delivering frames. */
	streaming(key: string): boolean {
		return this.#queryStates.get(key)?.live === 'active';
	}

	/** The query state an operation has, if anything created one. */
	peekState(key: string): QueryState | undefined {
		return this.#queryStates.get(key);
	}

	clearStates(): void {
		this.#queryStates.clear();
		this.#noteConnection();
	}

	/** Tell an operation's watches its state changed. */
	emit(key: string, allowFetch: boolean): void {
		for (const watch of this.#watches.get(key) ?? []) {
			watch._stateChanged(allowFetch);
		}
		this.#noteConnection();
	}

	/** Tell every watch its state changed; each may start a request. */
	refreshWatches(): void {
		for (const key of this.#watches.keys()) this.emit(key, true);
	}

	/** Abandon a collected operation: its request and its query state. */
	forget(key: string): void {
		const flight = this.#inFlight.get(key);
		this.#inFlight.delete(key);
		flight?.controller.abort();
		this.#queryStates.delete(key);
		this.#noteConnection();
	}

	/**
	 * An operation that had a stream is collected, a while after the page closed it. What
	 * has changed since its index was written nobody has told, unless another operation
	 * on the page that has it has a stream too, or was asked for later, or will be. Else
	 * one of those is asked for now.
	 */
	askAfter(key: string): void {
		for (const indexKey of this.#operations.group(key)?.live?.indexKeys ?? []) {
			const fence = this.#operations.fence(indexKey) ?? '0';
			const shown = [...this.watchedOperations()].filter((watch) => {
				const { query, live } = this.#operations.group(watch.key) ?? {};
				return query?.indexKeys.has(indexKey) || live?.indexKeys.has(indexKey);
			});
			const told = shown.some((watch) => {
				const stream = this.#lives.get(watch.key);
				const { query = '0' } = this.#operations.written(watch.key);
				return (
					stream?.active ||
					stream?.retry !== undefined ||
					this.#offline()?.waits(watch.key) ||
					this.#operations.compare(key, watch.key, 'query') === 'equal' ||
					compareDistributedDecimal(query, fence) >= 0
				);
			});
			if (!told && shown[0] !== undefined) void this.fetch(shown[0], true);
		}
	}

	/**
	 * Whether an open stream brings an index, so that an answer for the operation
	 * `key` leaves it, unless it is what was said last. Embedded rows each operation has
	 * of its own, so one with a stream leaves none of them: no other stream says when
	 * they are wrong. An answer that a command asked for leaves no index: the frame may
	 * be from before that.
	 */
	brings(indexKey: string, key: string, answer: ReplicaIndexMembership | null): boolean {
		if (this.#inFlight.get(key)?.command) return false;
		if (deepEqual(this.#lastOf(indexKey)?.[1].said!.get(indexKey), answer)) return false;
		const own = this.#lives.has(key);
		for (const { said } of this.#lives.values()) {
			const membership = said?.get(indexKey);
			if (membership && !(own && membership.embedded)) return true;
		}
		return false;
	}

	/** The request that an operation waits for was sent after a command. */
	askedByCommand(key: string): void {
		const flight = this.#inFlight.get(key);
		if (flight !== undefined) flight.command = true;
	}

	/** An operation's stream has sent a frame, which has been written. */
	heard(key: string, said: ReplicaIndexMemberships): void {
		const entry = this.#lives.get(key);
		if (entry === undefined) return;
		this.#say(key, entry, said);
		entry.heardAt = this.#scheduler.now();
		const doubts = this.state(key).doubts;
		for (const [indexKey, { by, other, before }] of [...entry.others]) {
			const now = said.get(indexKey);
			if (before !== undefined && deepEqual(now, before)) continue;
			entry.others.delete(indexKey);
			const about = JSON.stringify([by, indexKey]);
			if (deepEqual(now, other)) doubts?.delete(about);
			// A stream that began anew for that: whether they still differ an answer says.
			else if (before === undefined) this.#refresh(by);
		}
	}

	/**
	 * Note what a stream says from now on: nothing, once it has ended. What it wrote
	 * last of an index that it brings no more may be from before what an open stream
	 * said, which says nothing more unless that changes. So the index is written again
	 * as the last of those said it. If there is none, answers write it, and so does now
	 * the one that was left to this stream last.
	 */
	#say(key: string, entry: LiveEntry, said?: ReplicaIndexMemberships): void {
		const before = entry.said;
		const { lists, others } = entry;
		entry.previous = before;
		entry.said = said;
		entry.lists = this.#operations.lists(said);
		const gone = [...(before ?? [])].filter(
			([indexKey, membership]) => membership && !said?.get(indexKey)
		);
		if (gone.length === 0) return;
		const last = this.#operations.group(key)?.live?.indexRevision;
		// Streams that share a connection end together, one after the other.
		queueMicrotask(() => {
			if (this.#authority.sequence !== entry.protocolGeneration) return;
			for (const [indexKey, membership] of gone) {
				const list = lists!.get(indexKey);
				// Nobody has written it since, or it is gone with what this stream wrote.
				const fence = this.#operations.fence(indexKey);
				const isLast = [list?.revision, last].includes(fence);
				const other = this.#lastOf(indexKey);
				if (other === undefined) {
					const left = others.get(indexKey)?.left;
					if (list && left && (isLast || left.fence === fence)) {
						this.#operations.rewrite(list, left.said, left.revision);
					}
					continue;
				}
				const [streamKey, stream] = other;
				if (!deepEqual(stream.said!.get(indexKey), membership)) {
					const left = stream.others.get(indexKey)?.left;
					this.#doubt(streamKey, stream, indexKey, key, membership!, left);
				}
				if (isLast && this.#operations.compare(key, streamKey, 'live') !== 'lower') {
					this.#restore(indexKey, stream);
				}
			}
		});
	}

	/** The open stream that was the last one to say something of an index. */
	#lastOf(indexKey: string): readonly [string, LiveEntry] | undefined {
		let last: readonly [string, LiveEntry] | undefined;
		for (const [key, entry] of this.#lives) {
			const list = entry.lists?.get(indexKey);
			const other = last?.[1].lists!.get(indexKey);
			if (
				list !== undefined &&
				(other === undefined ||
					compareDistributedDecimal(list.revision, other.revision) > 0)
			) {
				last = [key, entry];
			}
		}
		return last;
	}

	/** Write an index again as an open stream said it. */
	#restore(indexKey: string, { lists }: LiveEntry): void {
		lists!.set(indexKey, this.#operations.rewrite(lists!.get(indexKey)!));
	}

	/**
	 * Compare a result of the operation `by`, which no position says is older, with what
	 * the open streams said last. If that is something else, the stream says so itself
	 * soon, or `by` has a stream that does.
	 */
	answered(by: string, memberships: ReplicaIndexMemberships, revision: string): void {
		const stream = this.#lives.get(by);
		const frame = stream?.said === memberships;
		for (const [key, entry] of this.#lives) {
			if (entry.said === memberships) continue;
			for (const [indexKey, other] of memberships) {
				const said = entry.said?.get(indexKey);
				if (!other || !said) continue;
				if (deepEqual(said, other)) {
					entry.others.delete(indexKey);
					this.state(key).doubts?.delete(JSON.stringify([by, indexKey]));
				} else {
					// A frame is known to be later only if both said the same before it.
					const left =
						frame && !deepEqual(said, stream.previous?.get(indexKey))
							? undefined
							: { said: other, revision, fence: this.#operations.fence(indexKey) };
					this.#doubt(key, entry, indexKey, by, other, left);
				}
			}
		}
	}

	/** A result of `by` said something else than this stream last did. */
	#doubt(
		key: string,
		entry: LiveEntry,
		indexKey: string,
		by: string,
		other: ReplicaIndexMembership,
		left: LiveDoubt['left']
	): void {
		const before = entry.said?.get(indexKey);
		// Embedded rows of two operations do not compare.
		if (by !== key && other.embedded && before?.embedded) return;
		entry.others.set(indexKey, { by, other, before, left });
		if (entry.look === undefined) {
			this.#lookAfter(LIVE_SILENCE_MS, key, entry);
		}
	}

	/**
	 * Take a stream for lost that has said nothing for so long while a result of an
	 * operation has other rows. It may be right: the rows have come and gone, or the
	 * service gives the two operations other ones. So this is done once for what the two
	 * say, until they agree.
	 */
	#lookAfter(wait: number, key: string, entry: LiveEntry): void {
		entry.look = this.#scheduler.setTimeout(() => {
			entry.look = undefined;
			if (entry.others.size === 0) return;
			const rest = entry.heardAt + LIVE_SILENCE_MS - this.#scheduler.now();
			if (rest > 0) this.#lookAfter(rest, key, entry);
			else this.#beginAnew(key, entry);
		}, wait);
		unrefTimer(entry.look);
	}

	/**
	 * Begin a stream anew for what differs from it, unless it was for just that. Its
	 * first frame is compared with that.
	 */
	#beginAnew(key: string, entry: LiveEntry): void {
		const doubts = (this.state(key).doubts ??= new Map());
		let lost = false;
		for (const [indexKey, { by, other, before }] of entry.others) {
			const about = JSON.stringify([by, indexKey]);
			const doubt = JSON.stringify([before, other]);
			lost ||= doubts.get(about) !== doubt;
			// Without a watch it cannot be asked whether they still differ.
			if (this.#watches.has(by)) doubts.set(about, doubt);
		}
		if (!lost) return;
		this.restartLive(key);
		const replacement = this.#lives.get(key);
		for (const [indexKey, doubt] of entry.others) {
			replacement?.others.set(indexKey, { ...doubt, before: undefined });
		}
	}

	/** One of an operation's lists was written since it was asked for. */
	overtaken(key: string): void {
		const flight = this.#inFlight.get(key);
		if (flight !== undefined) flight.overtaken = true;
	}

	closeTransports(): void {
		for (const { controller } of this.#inFlight.values()) controller.abort();
		for (const [key, entry] of this.#lives) this.#close(key, entry);
		this.#lives.clear();
		this.#inFlight.clear();
		this.#answeredAt = -Infinity;
	}

	disconnect(): void {
		this.#transport?.disconnect?.();
	}

	/**
	 * Ask for an operation over HTTP, unless it is up to date or being asked for.
	 * A `quiet` request is no business of the page: its state does not tell of
	 * it, and only an answer without errors changes anything.
	 *
	 * Two servers that do not agree on the scope of a session, as while a change of it is
	 * rolled out, would have the page cleared by each answer. So it goes back to a scope it
	 * was moved off only if none of its requests has been answered in the other for a
	 * while. Until then such an answer is left, and asked for again after a pause.
	 */
	fetch<TData, TVariables extends GraphqlVariables>(
		watch: ReplicaWatchState<TData, TVariables>,
		force: boolean,
		quiet = false,
		/** The request whose answer was left. */
		before?: Flight
	): Promise<void> {
		if (!this.#transport) return Promise.resolve();
		if (!force && watch.materialized.complete && !watch.materialized.stale) {
			if (this.#diagnostics.enabled) {
				this.#diagnostics.event(
					Object.freeze({
						kind: 'revalidation',
						operation: watch.artifact.id,
						action: 'skipped-complete',
						reason: 'watch'
					})
				);
			}
			return Promise.resolve();
		}
		if (!force && this.#offline()?.waits(watch.key)) return Promise.resolve();
		const state = this.state(watch.key);
		const existing = this.#inFlight.get(watch.key);
		if (existing) {
			if (existing.quiet && !quiet) {
				existing.quiet = false;
				state.fetching = true;
				this.emit(watch.key, false);
			}
			if (this.#diagnostics.enabled) {
				this.#diagnostics.event(
					Object.freeze({
						kind: 'revalidation',
						operation: watch.artifact.id,
						action: 'deduplicated',
						reason: force
							? ('refresh' as const)
							: watch.materialized.stale
								? ('stale' as const)
								: ('watch' as const)
					})
				);
			}
			return existing.done;
		}

		if (this.#diagnostics.enabled) {
			this.#diagnostics.event(
				Object.freeze({
					kind: 'revalidation',
					operation: watch.artifact.id,
					action: 'requested',
					reason: force
						? ('refresh' as const)
						: watch.materialized.stale
							? ('stale' as const)
							: ('watch' as const)
				})
			);
		}
		if (!quiet) {
			state.fetching = true;
			this.emit(watch.key, false);
		}
		const operationGeneration = this.#operations.generation(watch.key);
		const authorizationGeneration = this.#authority.sequence;
		const scope = this.#authority.scope;
		const projectionGeneration = this.#clocks.projectionGeneration;
		/*
		 * Reserve local index ordering and the projection-fence generation when
		 * the request starts, not when it finishes. Distinct operation artifacts
		 * may share the same semantic index key; a slower earlier request must
		 * not replace a later-started result merely because its response arrived
		 * last, nor may it supersede a direct projection installed in between.
		 */
		const requestRevision = this.#operations.allocateIndexRevision();
		const controller = new AbortController();
		/** Why the server has not answered, or not all of it. */
		let cut: unknown;
		const request = Object.freeze({
			operation: 'query' as const,
			operationId: watch.artifact.id,
			document: watch.artifact.document,
			variables: watch.variables,
			artifact: watch.artifact,
			extensions: this.#requestExtensions(watch.artifact, watch.key),
			signal: controller.signal,
			onCut: (error: unknown) => void (cut = error)
		});
		let seenBy: ReplicaOfflineObserver | undefined;
		let asked: unknown;
		const done = Promise.resolve(this.#offline()?.opened)
			.then(() => {
				seenBy = this.#offline();
				asked = seenBy?.asked();
				return this.#transport!.fetch(request);
			})
			.then((result) => {
				if (this.#authority.sequence !== authorizationGeneration) {
					if (this.#diagnostics.enabled) {
						this.#diagnostics.event(
							Object.freeze({
								kind: 'response-fenced',
								operation: watch.artifact.id,
								transport: 'http',
								reason: 'authorization-generation'
							})
						);
					}
					return;
				}
				if (this.#inFlight.get(watch.key) !== flight) {
					if (this.#diagnostics.enabled) {
						this.#diagnostics.event(
							Object.freeze({
								kind: 'response-fenced',
								operation: watch.artifact.id,
								transport: 'http',
								reason: 'superseded'
							})
						);
					}
					return;
				}
				// An answer that is for another user than it was asked for is never left unread.
				const named = result.extensions?.distributed as
					| Partial<ProtocolGeneration>
					| undefined;
				const another =
					scope !== undefined &&
					named?.cacheScope !== undefined &&
					named.cacheScope !== scope.cacheScope;
				if (
					!another &&
					this.#operations.generation(watch.key) !== operationGeneration
				) {
					flight.overtaken = true;
					if (this.#diagnostics.enabled) {
						this.#diagnostics.event(
							Object.freeze({
								kind: 'response-fenced',
								operation: watch.artifact.id,
								transport: 'http',
								reason: 'operation-generation'
							})
						);
					}
					return;
				}
				if (
					!another &&
					flight.quiet &&
					result.extensions?.distributed !== undefined &&
					result.errors?.length
				) {
					return;
				}
				if (request.extensions.gatewayFreshness !== undefined && refusesScope(result)) {
					this.#refusedScope = scope;
					return this.#askAgain(watch, flight);
				}
				if (
					this.#scheduler.now() - this.#answeredAt < SCOPE_HOLD_MS &&
					this.#authority.contradicts(watch.artifact.protocol.schemaHash, named)
				) {
					flight.left += 1;
					return this.#askAgain(
						watch,
						flight,
						backoffDelay(flight.left, {
							baseMs: LIVE_FAILURE_RETRY_BASE_MS,
							maxMs: LIVE_FAILURE_RETRY_MAX_MS
						})
					);
				}
				this.#write(
					watch.artifact,
					watch.variables,
					result,
					'network',
					requestRevision,
					projectionGeneration,
					asked
				);
				this.#answeredAt = this.#scheduler.now();
				// Its stream has said whole what failed here, and says it again when it begins:
				// from after a command, if that asked. One that has not, or that the service
				// has ended, would begin without end.
				const stream = this.#lives.get(watch.key);
				if (result.errors?.length && stream?.active && stream.whole) {
					this.restartLive(watch.key);
				}
			}, (error: unknown) => {
				cut = error instanceof GraphqlHttpError || refused(error) ? undefined : error;
				throw error;
			})
			.catch((error: unknown) => {
				if (this.#inFlight.get(watch.key) !== flight) return;
				if (controller.signal.aborted) return;
				const offline = this.#offline();
				// The store hears why there is no answer. The page is shown what it got.
				if (cut === undefined) offline?.failed(error, watch.key);
				// Unless the live stream has answered meanwhile, which would fence it.
				else if (this.#operations.generation(watch.key) === operationGeneration) {
					// It left before this store was open, and may have followed a redirect to
					// a sign-in page, which looks the same. So it is sent once more, in its
					// turn if it waits for one.
					const unseen = offline !== seenBy && cut instanceof GraphqlNetworkError;
					const again = unseen && !offline?.waits(watch.key);
					offline?.unanswered(unseen ? undefined : cut, watch.key);
					if (again) {
						this.#inFlight.delete(watch.key);
						return this.fetch(watch, true, flight.quiet);
					}
				}
				if (flight.quiet) return;
				// The reopen owns recovery: it refreshes again once it is back.
				if (state.live === 'reconnecting') return;
				state.errors = stableErrors(state.errors, [graphqlError(error)]);
			})
			.finally(() => {
				if (this.#inFlight.get(watch.key) !== flight) return;
				this.#inFlight.delete(watch.key);
				state.fetching = false;
				this.emit(watch.key, flight.overtaken);
			});
		const flight: Flight = {
			done,
			controller,
			quiet,
			overtaken: false,
			command: before?.command ?? false,
			left: before?.left ?? 0
		};
		this.#inFlight.set(watch.key, flight);
		return done;
	}

	/** Ask what `flight` asked once more, unless the page has given it up meanwhile. */
	async #askAgain<TData, TVariables extends GraphqlVariables>(
		watch: ReplicaWatchState<TData, TVariables>,
		flight: Flight,
		pause = 0
	): Promise<void> {
		if (pause > 0) {
			await new Promise<void>((resolve) => {
				unrefTimer(this.#scheduler.setTimeout(resolve, pause));
				flight.controller.signal.addEventListener('abort', () => resolve());
			});
		}
		if (this.#inFlight.get(watch.key) !== flight) return;
		this.#inFlight.delete(watch.key);
		return this.fetch(watch, true, flight.quiet, flight);
	}

	retainLive<TData, TVariables extends GraphqlVariables>(
		watch: ReplicaWatchState<TData, TVariables>
	): void {
		if (!watch.artifact.live || !this.#transport?.subscribe) return;
		const existing = this.#lives.get(watch.key);
		if (existing) {
			existing.count += 1;
			return;
		}
		const state = this.state(watch.key);
		// A reopened stream is reconnecting until it delivers again.
		if (state.live !== 'reconnecting') state.live = 'connecting';
		const entry: LiveEntry = {
			count: 1,
			unsubscribe: () => undefined,
			active: true,
			protocolGeneration: this.#authority.sequence,
			heardAt: -Infinity,
			others: new Map()
		};
		this.#lives.set(watch.key, entry);
		const offline = this.#offline();
		if (offline === undefined) return this.#openLive(watch, entry);
		void offline.opened.then(() => {
			if (entry.active) this.#openLive(watch, entry);
		});
	}

	#openLive<TData, TVariables extends GraphqlVariables>(
		watch: ReplicaWatchState<TData, TVariables>,
		entry: LiveEntry
	): void {
		if (!watch.artifact.live || !this.#transport?.subscribe) return;
		const state = this.state(watch.key);
		const asked = this.#offline()?.asked();
		const resume = this.#operations.resumeCursors(watch.key);
		try {
			const unsubscribe = this.#transport.subscribe(
				Object.freeze({
					operation: 'live' as const,
					operationId: watch.artifact.live.id,
					document: watch.artifact.live.document,
					variables: watch.variables,
					artifact: watch.artifact,
					extensions: this.#requestExtensions(watch.artifact, watch.key),
					// The reopened stream starts with a complete result, so another
					// misfit is no accident and would come again.
					differences: (state.misfits ?? 0) < 2,
					...(resume === undefined || resume.length === 0
						? {}
						: { resume })
				}),
				{
					next: (result) => {
						// A live frame begins at this synchronous ingress boundary.
						const projectionGeneration = this.#clocks.projectionGeneration;
						if (
							entry.protocolGeneration !== this.#authority.sequence
						) {
							if (this.#diagnostics.enabled) {
								this.#diagnostics.event(
									Object.freeze({
										kind: 'response-fenced',
										operation: watch.artifact.live!.id,
										transport: 'live',
										reason: 'authorization-generation'
									})
								);
							}
							return;
						}
						if (
							entry.operationGeneration !== undefined &&
							entry.operationGeneration !==
								this.#operations.generation(watch.key)
						) {
							if (this.#diagnostics.enabled) {
								this.#diagnostics.event(
									Object.freeze({
										kind: 'response-fenced',
										operation: watch.artifact.live!.id,
										transport: 'live',
										reason: 'operation-generation'
									})
								);
							}
							return;
						}
						if (
							!entry.active ||
							this.#lives.get(watch.key) !== entry
						) {
							if (this.#diagnostics.enabled) {
								this.#diagnostics.event(
									Object.freeze({
										kind: 'response-fenced',
										operation: watch.artifact.live!.id,
										transport: 'live',
										reason: 'superseded'
									})
								);
							}
							return;
						}
						const unwanted = refusesScope(result);
						if (unwanted) this.#refusedScope = this.#authority.scope;
						if (
							unwanted ||
							this.#authority.contradicts(
								watch.artifact.protocol.schemaHash,
								result.extensions?.distributed
							)
						) {
							// Whether the session is another one a request tells, as the stream reopens.
							this.#failLive(watch, entry, undefined);
							return;
						}
						try {
							const distributed = this.#write(
								watch.artifact,
								watch.variables,
								result,
								'live',
								undefined,
								projectionGeneration,
								asked
							);
							// Accepted without a snapshot, an error-only frame is the
							// receipt-only failure frame: it admitted nothing.
							if (
								distributed.snapshot === undefined &&
								isGraphqlFailurePayload(result)
							) {
								this.#failLive(watch, entry, result.errors);
								return;
							}
							const reconnected = state.live === 'reconnecting';
							state.live = 'active';
							// Not the stream's first frame: a difference that fits.
							if (state.misfits === 1 && entry.operationGeneration !== undefined) {
								state.misfits = 0;
							}
							entry.failures = undefined;
							entry.whole = !result.errors?.length;
							if (reconnected) this.emit(watch.key, false);
						} catch (error) {
							this.#say(watch.key, entry);
							this.#offline()?.failed(error);
							state.live = 'error';
							state.errors = stableErrors(state.errors, [graphqlError(error)]);
							this.emit(watch.key, false);
						}
						entry.operationGeneration = this.#operations.generation(watch.key);
					},
					error: (error) => {
						if (!entry.active || this.#lives.get(watch.key) !== entry) return;
						if (liveErrorIsRetryable(error)) {
							if ((error as { misfit?: unknown }).misfit === true) {
								state.misfits = (state.misfits ?? 0) + 1;
								if (state.misfits === 2 && this.#diagnostics.enabled) {
									this.#diagnostics.event(
										Object.freeze({
											kind: 'differences-refused',
											operation: watch.artifact.live!.id
										})
									);
								}
							}
							// Lost, not failed: keep the data, reopen, and say so once
							// through the replica's live connection.
							this.#failLive(watch, entry, undefined);
							return;
						}
						this.#offline()?.failed(error);
						this.#lives.delete(watch.key);
						this.#close(watch.key, entry);
						state.live = 'error';
						state.errors = stableErrors(state.errors, [graphqlError(error)]);
						this.emit(watch.key, false);
					},
					complete: () => {
						if (!entry.active || this.#lives.get(watch.key) !== entry) return;
						this.#fallbackFromLive(watch, entry);
					}
				}
			);
			entry.unsubscribe = unsubscribe;
			if (!entry.active || this.#lives.get(watch.key) !== entry) {
				entry.unsubscribe = () => undefined;
				try {
					unsubscribe();
				} catch {
					// A closed/superseded subscription is already fenced.
				}
				return;
			}
			if (state.live !== 'reconnecting') state.live = 'active';
		} catch (error) {
			this.#lives.delete(watch.key);
			this.#close(watch.key, entry);
			state.live = 'error';
			state.errors = stableErrors(state.errors, [graphqlError(error)]);
		}
		this.emit(watch.key, false);
	}

	#fallbackFromLive<TData, TVariables extends GraphqlVariables>(
		watch: ReplicaWatchState<TData, TVariables>,
		entry: LiveEntry
	): void {
		if (this.#lives.get(watch.key) !== entry) {
			void this.fetch(watch, true);
			return;
		}
		this.#operations.releaseLiveOwnership(watch.key);
		this.#close(watch.key, entry);
		const state = this.state(watch.key);
		state.live = 'off';
		this.emit(watch.key, false);
		const authorizationGeneration = this.#authority.sequence;
		const supersededFlight =
			entry.operationGeneration === undefined
				? undefined
				: this.request(watch.key);
		const refresh = (): void => {
			if (
				this.#authority.sequence !== authorizationGeneration ||
				this.#lives.get(watch.key) !== entry ||
				entry.active
			) {
				return;
			}
			void this.fetch(watch, true);
		};
		/*
		 * Keep the inactive entry as an authorization-generation-scoped
		 * sentinel. Query ingestion calls resumeLiveWatches(); deleting this
		 * entry would otherwise reopen a completed stream
		 * immediately. Authorization invalidation clears it and may retry.
		 *
		 * An accepted live frame advances the operation generation. Any HTTP
		 * request that was already running is therefore doomed by its response
		 * fence; drain it before starting the authoritative fallback. A stream
		 * that completed before its first frame can reuse the in-flight query.
		 */
		if (supersededFlight === undefined) {
			refresh();
		} else {
			void supersededFlight.then(refresh, refresh);
		}
	}

	/**
	 * Have an operation answered to a request that is sent now, quietly. Its live
	 * stream begins anew too: the one before would go on answering to the request
	 * that opened it, and overtake this one with every frame.
	 */
	askAnew(watch: Watch): void {
		void this.fetch(watch, true, true);
		if (this.streaming(watch.key)) this.restartLive(watch.key);
	}

	/** Begin every live stream anew, on a connection that begins after this call. */
	reconnect(): void {
		this.#transport?.newConnection?.();
		for (const [key, { active }] of [...this.#lives]) if (active) this.restartLive(key);
	}

	onAnswer(answered: () => void): () => void {
		if (this.#transport === undefined) return () => undefined;
		if (this.#transport.onAnswer === undefined) {
			throw new TypeError('openOffline requires a transport with onAnswer');
		}
		return this.#transport.onAnswer(answered);
	}

	restartLive(key: string): void {
		const previous = this.#lives.get(key);
		if (previous === undefined) return;
		const count = previous.count;
		this.#lives.delete(key);
		this.#close(key, previous);
		const watch = [...(this.#watches.get(key) ?? [])].find(
			(candidate) => candidate.liveRequested
		);
		if (watch === undefined) {
			this.state(key).live = 'off';
			this.#noteConnection();
			return;
		}
		this.retainLive(watch);
		const replacement = this.#lives.get(key);
		if (replacement !== undefined) replacement.count = count;
	}

	resumeLive(): void {
		if (this.#authority.scope === undefined) return;
		for (const [key, watches] of this.#watches) {
			if (this.#lives.has(key)) continue;
			const liveWatches = [...watches].filter(
				(watch) => watch.liveRequested
			);
			const first = liveWatches[0];
			if (first === undefined) continue;
			this.retainLive(first);
			const entry = this.#lives.get(key);
			if (entry !== undefined) entry.count = liveWatches.length;
		}
	}

	releaseLive(key: string): void {
		const entry = this.#lives.get(key);
		if (!entry) return;
		entry.count -= 1;
		if (entry.count > 0) return;
		this.#lives.delete(key);
		this.#close(key, entry);
		this.state(key).live = 'off';
		this.emit(key, false);
	}

	/**
	 * Surface a failed live stream and reopen it after a backoff
	 * (`docs/live-query-delivery.md`). Both a failure frame and a retryable
	 * transport error end here: neither admitted anything, so no data, cursor,
	 * operation generation or ownership changed. The inactive entry stays
	 * registered, as in fallbackFromLive, so ingestion's resumeLiveWatches cannot
	 * bypass the backoff; the timer reopens the operation's current watches.
	 *
	 * Frames may have been missed while the stream was down. The reopen
	 * therefore also reads the operation over HTTP, started before the new
	 * stream so the stream may take the result over. Whichever answers first is
	 * admitted: an admitted live frame fences the HTTP response by operation
	 * generation, and a live frame behind an admitted HTTP result is ordered by
	 * its index and record clocks like any other.
	 */
	#failLive<TData, TVariables extends GraphqlVariables>(
		watch: ReplicaWatchState<TData, TVariables>,
		entry: LiveEntry,
		/** The failure frame's errors; absent when the stream was lost. */
		errors: readonly GqlError[] | undefined
	): void {
		if (!entry.active || this.#lives.get(watch.key) !== entry) return;
		const key = watch.key;
		this.#close(key, entry);
		const failures = (entry.failures ?? 0) + 1;
		entry.failures = failures;
		const delay = backoffDelay(failures, {
			baseMs: LIVE_FAILURE_RETRY_BASE_MS,
			maxMs: LIVE_FAILURE_RETRY_MAX_MS,
			jitter: LIVE_FAILURE_RETRY_JITTER,
			random: this.#random
		});
		entry.retry = this.#scheduler.setTimeout(() => {
			entry.retry = undefined;
			if (
				this.#lives.get(key) !== entry ||
				entry.active ||
				entry.protocolGeneration !== this.#authority.sequence
			) {
				return;
			}
			this.#refresh(key);
			this.restartLive(key);
			const replacement = this.#lives.get(key);
			if (replacement !== undefined && replacement !== entry) {
				replacement.failures = failures;
			}
		}, delay);
		const state = this.state(key);
		if (errors === undefined) {
			state.live = 'reconnecting';
		} else {
			state.live = 'error';
			state.errors = stableErrors(state.errors, errors);
		}
		this.emit(key, false);
	}

	/**
	 * Read an operation over HTTP for its current watches. A request that is
	 * already running may predate an admitted live frame, which fences its
	 * response, so the authoritative read starts once that request has settled.
	 */
	#refresh(key: string): void {
		const authorizationGeneration = this.#authority.sequence;
		const refresh = (): void => {
			if (this.#authority.sequence !== authorizationGeneration) return;
			const watch = this.#watches.get(key)?.values().next().value;
			if (watch !== undefined) void this.fetch(watch, true);
		};
		const running = this.request(key);
		if (running === undefined) {
			refresh();
		} else {
			void running.then(refresh, refresh);
		}
	}

	/** End a stream, whatever the reason is. It is fenced before its transport is told. */
	#close(key: string, entry: LiveEntry): void {
		entry.active = false;
		for (const timer of ['retry', 'look'] as const) {
			if (entry[timer] !== undefined) this.#scheduler.clearTimeout(entry[timer]);
			entry[timer] = undefined;
		}
		const unsubscribe = entry.unsubscribe;
		entry.unsubscribe = () => undefined;
		try {
			unsubscribe();
		} catch {
			// Nothing of it is heard any more; transport cleanup is best effort.
		}
		this.#say(key, entry);
	}

	#requestExtensions(
		artifact: ReplicaOperationArtifact<unknown, GraphqlVariables>,
		key: string
	): Readonly<Record<string, unknown>> {
		const freshness =
			this.#authority.scope === this.#refusedScope
				? undefined
				: this.#freshness(artifact, key);
		return Object.freeze({
			...replicaClientRequestExtensions(artifact).extensions,
			...(freshness === undefined ? {} : { gatewayFreshness: freshness })
		});
	}
}
