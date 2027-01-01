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
	LIVE_SILENCE_MS
} from './constants.js';
import {
	graphqlError,
	isGraphqlFailurePayload,
	refused,
	replicaClientRequestExtensions,
	stableErrors,
	type ReplicaIndexMemberships
} from './helpers.js';
import { deepEqual } from './clocks.js';
import type { ReplicaAuthority } from './authority.js';
import type { DiagnosticsReporter } from './diagnostics.js';
import type { OperationProtocols } from './operation-protocols.js';
import type { RecordClocks } from './record-clocks.js';
import type { ReplicaLiveConnection } from '../types.js';
import type { LiveEntry, QueryState } from './types.js';
import type { ReplicaWatchState } from './watch.js';

/**
 * Whether a live stream ended for a reason a later subscription can outlive.
 * The transport classifies what the server sent (`GraphqlWsError.retryable`);
 * an error it did not mark (a refused credential, a protocol violation, a
 * rejected operation) is terminal and never reopened here.
 */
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
	 * Whether an open stream brings an index, so that an answer for the operation
	 * `key` leaves it. Embedded rows only the operation's own answer can replace.
	 */
	brings(indexKey: string, key: string): boolean {
		for (const [streamKey, { active, said }] of this.#lives) {
			const membership = active ? said?.get(indexKey) : undefined;
			if (membership && !(membership.embedded && streamKey === key)) return true;
		}
		return false;
	}

	/** An operation's stream has sent a frame. */
	heard(key: string, said: ReplicaIndexMemberships): void {
		const entry = this.#lives.get(key);
		if (entry === undefined) return;
		entry.said = said;
		entry.heardAt = this.#scheduler.now();
		for (const [indexKey, { before }] of entry.others) {
			if (!deepEqual(said.get(indexKey), before)) entry.others.delete(indexKey);
		}
	}

	/**
	 * What an answer for the operation `by` says of indexes that open streams bring.
	 * If it is not what a stream last said, the stream says so itself soon.
	 */
	answered(
		by: string,
		indexKeys: ReadonlySet<string>,
		memberships: ReplicaIndexMemberships
	): void {
		for (const [key, entry] of this.#lives) {
			if (!entry.active) continue;
			for (const indexKey of indexKeys) {
				const said = entry.said?.get(indexKey);
				const other = memberships.get(indexKey);
				if (!said || !other) continue;
				if (deepEqual(said, other)) entry.others.delete(indexKey);
				else entry.others.set(indexKey, { by, other, before: said });
			}
			if (entry.others.size > 0 && entry.look === undefined) {
				this.#lookAfter(LIVE_SILENCE_MS, key, entry);
			}
		}
	}

	/**
	 * Take a stream for lost that has said nothing for so long while an answer says
	 * other rows. It may be right: the rows have come and gone, or the service gives
	 * the two operations other ones. So this is done once for what the two say.
	 */
	#lookAfter(wait: number, key: string, entry: LiveEntry): void {
		entry.look = this.#scheduler.setTimeout(() => {
			entry.look = undefined;
			if (!entry.active || this.#lives.get(key) !== entry) return;
			const rest = entry.heardAt + LIVE_SILENCE_MS - this.#scheduler.now();
			if (rest > 0) return this.#lookAfter(rest, key, entry);
			const doubts = (this.state(key).doubts ??= new Map());
			let lost = false;
			for (const [indexKey, { by, other, before }] of entry.others) {
				const about = JSON.stringify([by, indexKey]);
				const doubt = JSON.stringify([before, other]);
				lost ||= doubts.get(about) !== doubt;
				doubts.set(about, doubt);
			}
			entry.others.clear();
			if (!lost) return;
			this.#refreshLiveWatch(key);
			this.restartLive(key);
		}, wait);
		unrefTimer(entry.look);
	}

	/** One of an operation's lists was written since it was asked for. */
	overtaken(key: string): void {
		const flight = this.#inFlight.get(key);
		if (flight !== undefined) flight.overtaken = true;
	}

	closeTransports(): void {
		for (const { controller } of this.#inFlight.values()) controller.abort();
		for (const entry of this.#lives.values()) {
			entry.active = false;
			this.#cancelRetry(entry);
			try {
				entry.unsubscribe();
			} catch {
				// The generation fence is already closed; transport cleanup is best effort.
			}
		}
		this.#lives.clear();
		this.#inFlight.clear();
	}

	disconnect(): void {
		this.#transport?.disconnect?.();
	}

	/**
	 * Ask for an operation over HTTP, unless it is up to date or being asked for.
	 * A `quiet` request is no business of the page: its state does not tell of
	 * it, and only an answer without errors changes anything.
	 */
	fetch<TData, TVariables extends GraphqlVariables>(
		watch: ReplicaWatchState<TData, TVariables>,
		force: boolean,
		quiet = false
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
				if (this.#operations.generation(watch.key) !== operationGeneration) {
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
					flight.quiet &&
					result.extensions?.distributed !== undefined &&
					result.errors?.length
				) {
					return;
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
			overtaken: false
		};
		this.#inFlight.set(watch.key, flight);
		return done;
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
						entry.said = undefined;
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
							entry.operationGeneration =
								this.#operations.generation(watch.key);
							entry.failures = undefined;
							if (reconnected) this.emit(watch.key, false);
						} catch (error) {
							this.#offline()?.failed(error);
							state.live = 'error';
							state.errors = stableErrors(state.errors, [graphqlError(error)]);
							this.emit(watch.key, false);
						}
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
						entry.active = false;
						this.#lives.delete(watch.key);
						const unsub = entry.unsubscribe;
						entry.unsubscribe = () => undefined;
						try {
							unsub();
						} catch {
							// The terminal stream is fenced; cleanup is best effort.
						}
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
			entry.active = false;
			this.#lives.delete(watch.key);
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
		entry.active = false;
		const unsubscribe = entry.unsubscribe;
		entry.unsubscribe = () => undefined;
		try {
			unsubscribe();
		} catch {
			// The inactive stream is fenced; transport cleanup is best effort.
		}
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
		previous.active = false;
		this.#cancelRetry(previous);
		this.#lives.delete(key);
		try {
			previous.unsubscribe();
		} catch {
			// The old generation is already fenced; cleanup is best effort.
		}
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
		entry.active = false;
		this.#cancelRetry(entry);
		this.#lives.delete(key);
		entry.unsubscribe();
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
		entry.active = false;
		this.#cancelRetry(entry);
		const unsubscribe = entry.unsubscribe;
		entry.unsubscribe = () => undefined;
		try {
			unsubscribe();
		} catch {
			// The failed stream is fenced; transport cleanup is best effort.
		}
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
			this.#refreshLiveWatch(key);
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
	 * Read a live operation over HTTP for its current watches. A request that is
	 * already running may predate an admitted live frame, which fences its
	 * response, so the authoritative read starts once that request has settled.
	 */
	#refreshLiveWatch(key: string): void {
		const authorizationGeneration = this.#authority.sequence;
		const refresh = (): void => {
			if (this.#authority.sequence !== authorizationGeneration) return;
			const watch = [...(this.#watches.get(key) ?? [])].find(
				(candidate) => candidate.liveRequested
			);
			if (watch !== undefined) void this.fetch(watch, true);
		};
		const running = this.request(key);
		if (running === undefined) {
			refresh();
		} else {
			void running.then(refresh, refresh);
		}
	}

	#cancelRetry(entry: LiveEntry): void {
		if (entry.retry === undefined) return;
		this.#scheduler.clearTimeout(entry.retry);
		entry.retry = undefined;
	}

	#requestExtensions(
		artifact: ReplicaOperationArtifact<unknown, GraphqlVariables>,
		key: string
	): Readonly<Record<string, unknown>> {
		const freshness = this.#freshness(artifact, key);
		return Object.freeze({
			...replicaClientRequestExtensions(artifact).extensions,
			...(freshness === undefined ? {} : { gatewayFreshness: freshness })
		});
	}
}
