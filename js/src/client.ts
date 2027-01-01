import { defaultScheduler, newPace, nextDelay, unrefTimer, type Pace } from './lib/backoff.js';
import {
	createAuthRenewal,
	sameAuthCredential,
	snapshotAuthCredential
} from './identity.js';
import {
	LIVE_FAILURE_RETRY_BASE_MS,
	LIVE_FAILURE_RETRY_JITTER,
	LIVE_FAILURE_RETRY_MAX_MS
} from './replica/distributed-replica/constants.js';
import { createDistributedReplica } from './replica/distributed-replica/index.js';
import { createReplicaGraphqlTransport, type ReplicaGraphqlTransport } from './replica/graphql-transport.js';
import {
	replicaRefused,
	replicaSession,
	type ReplicaOfflineHost
} from './replica/offline-hook.js';
import type {
	ReplicaCommandRuntime,
	ReplicaCommandRuntimeOptions
} from './replica/command-runtime/types.js';
import type {
	DistributedReplica,
	DistributedReplicaOptions,
	ReplicaAuthoritativeScope,
	ReplicaDehydratedState,
	ReplicaOperationArtifact
} from './replica/types.js';
import type { GqlAuth, GraphqlVariables } from './types.js';
import type { WebSocketConstructor } from './websocket.js';
import { GraphqlHttpError, type FetchLike } from './request.js';

// Framework adapters publish these contracts under their own entry point;
// the SvelteKit entry names them `Sveltekit*`.

type UnknownCommandEntries = Readonly<Record<string, never>>;

type SessionHydration = Readonly<{
	hydration: DistributedHydration;
	authority: DistributedHydrationAuthority;
}>;

export type DistributedSessionSource = Readonly<{
	/**
	 * Current credential. HTTP, WS, and commands all call this exact source.
	 *
	 * When it rejects, what is on screen is dropped, `onAuthError` is told, and
	 * requests fail with its error. It is asked again after a delay that grows
	 * from 1 s to 30 s, and at once on a notification or `invalidateAuthorization()`.
	 * `onAuthError` is told once after each delay, not when one of these has it asked.
	 *
	 * Give the same credential until there is a reason for another: each other one is
	 * another session. A source that gives another one each time is treated as one that
	 * rejects.
	 */
	getAuth(): GqlAuth | Promise<GqlAuth>;
	/**
	 * Fresh server page data received together with the current credential.
	 * Only independently authorized, same-scope hydration permits reuse during
	 * credential rotation. Never synthesize this from a token or cached state.
	 */
	getHydration?(): SessionHydration | undefined;
	/**
	 * Notify on token, logout, role, tenant, or session changes.
	 *
	 * The client re-reads `getAuth`; callers never label a cache scope.
	 */
	subscribe?(listener: () => void): () => void;
	/**
	 * The server refused the current credential (HTTP 401, WebSocket 4401):
	 * obtain a fresh one. Resolve once `getAuth` returns it; resolve without
	 * changing it, or reject, when the session cannot be renewed (ending the
	 * session is the application's: the refused work then fails).
	 *
	 * Called at most once at a time, and once per refused credential: work
	 * refused while a renewal runs waits for it.
	 *
	 * When the server refuses what it obtained each time, the calls after the
	 * second wait for the delays of a `getAuth` that rejects. Nothing else does:
	 * what is on screen is dropped, and requests fail meanwhile.
	 */
	renew?(): Promise<void>;
}>;

export type DistributedHydration = Readonly<{
	version: 1;
	state: ReplicaDehydratedState;
	readonly operations?: readonly string[];
	/**
	 * Exact variable-binding fingerprints used to create this SSR seed; the
	 * adapter refuses a seed through `acceptsHydration`.
	 */
	readonly bindings?: readonly string[];
}>;

/**
 * Independently trusted SSR/session authority for one hydration transfer.
 *
 * Do not persist this beside replica state. State never authorizes its own
 * scope; the client compares its embedded scope to this server-owned value.
 */
export type DistributedHydrationAuthority = Readonly<{
	version: 1;
	scope: ReplicaAuthoritativeScope;
}>;

export type DistributedCommandRuntimeLike<TCommands> = Pick<
	ReplicaCommandRuntime<UnknownCommandEntries>,
	'dispose' | 'pendingCommandIds'
> & Partial<Pick<ReplicaCommandRuntime<UnknownCommandEntries>, 'recoverPendingCommands'>> &
	Readonly<{
		commands: TCommands;
		preload?(): Promise<void>;
	}>;

export type DistributedCommandRuntimeFactory<TCommands> = (
	replica: DistributedReplica,
	transport: ReplicaGraphqlTransport,
	options: DistributedCommandRuntimeFactoryOptions
) => DistributedCommandRuntimeLike<TCommands>;

export type DistributedCommandRuntimeFactoryOptions = Pick<
	ReplicaCommandRuntimeOptions,
	'diagnostics' | 'lifecycle'
>;

export type CreateDistributedClientOptions<TCommands> = Readonly<{
	session: DistributedSessionSource;
	/** Same-origin `/graphql` by default. */
	url?: string | (() => string);
	fetch?: FetchLike;
	webSocket?: WebSocketConstructor;
	hydration?: DistributedHydration;
	/** Required with `hydration`; must come from current trusted SSR page data. */
	authority?: DistributedHydrationAuthority;
	/**
	 * Adapter veto on a seed, initial or carried by a session refresh. A refused
	 * seed is treated as a mismatched one: the generation closes.
	 */
	acceptsHydration?: (hydration: DistributedHydration) => boolean;
	createCommands?: DistributedCommandRuntimeFactory<TCommands>;
	replica?: Omit<DistributedReplicaOptions, 'transport'>;
	onAuthError?: (error: unknown) => void;
	/**
	 * Page lifecycle participation (the browser reload transaction). Read after
	 * hydration; `register` runs transactionally with construction and its
	 * disposer runs on `destroy`.
	 */
	lifecycle?: Readonly<{
		commands(): NonNullable<DistributedCommandRuntimeFactoryOptions['lifecycle']>;
		register(
			replica: DistributedReplica,
			runtime: DistributedCommandRuntimeLike<TCommands> | undefined
		): () => void;
	}>;
}>;

/**
 * The framework-neutral client one adapter wraps: transport, replica, command
 * runtime, authorization fence, hydration, and the observers destroyed with
 * it. Adapters add their reactive bindings and component ownership.
 */
export type DistributedClient<TCommands> = Readonly<{
	replica: DistributedReplica;
	transport: ReplicaGraphqlTransport;
	commands: TCommands;
	alive(): boolean;
	/** Destroy `observer` with the client unless it is released first. */
	track(observer: Readonly<{ destroy(): void }>): void;
	release(observer: Readonly<{ destroy(): void }>): void;
	hydrate(
		hydration: DistributedHydration,
		authority: DistributedHydrationAuthority
	): boolean;
	prefetch(
		artifact: ReplicaOperationArtifact<unknown, GraphqlVariables>,
		variables: GraphqlVariables
	): Promise<void>;
	preloadCommands(): Promise<void>;
	invalidateAuthorization(): void;
	destroy(): void;
}>;

export function createDistributedClient<TCommands>(
	options: CreateDistributedClientOptions<TCommands>
): DistributedClient<TCommands> {
	if (
		options.session === null ||
		typeof options.session !== 'object' ||
		typeof options.session.getAuth !== 'function'
	) {
		throw new TypeError('Distributed client requires one session source');
	}
	if (
		(options.hydration === undefined) !==
		(options.authority === undefined)
	) {
		throw new TypeError(
			'Distributed client hydration requires separate trusted SSR authority'
		);
	}

	let replica: DistributedReplica | undefined;
	const accepts = (hydration: DistributedHydration): boolean =>
		options.acceptsHydration?.(hydration) ?? true;
	const auth = createAuthorizationFence(
		options.session,
		() => replica?.invalidateAuthorization(),
		() => (replica as Partial<ReplicaOfflineHost> | undefined)?.[replicaRefused]?.(),
		() => (replica as Partial<ReplicaOfflineHost> | undefined)?.[replicaSession]?.(),
		options,
		(transfer) => {
			const active = replica?.scope;
			if (
				active === undefined ||
				!sameReplicaScope(active, validatedHydrationAuthority(transfer.authority))
			) return false;
			if (!accepts(transfer.hydration)) return false;
			return transfer.hydration.version === 1 && replica!.reauthorize(
				transfer.hydration.state,
				validatedHydrationAuthority(transfer.authority)
			);
		}
	);
	const configuredUrl = options.url;
	const transport = createReplicaGraphqlTransport({
		getUrl:
			typeof configuredUrl === 'function'
				? configuredUrl
				: () => configuredUrl ?? '/graphql',
		getAuth: auth.read,
		renewAuth: auth.renew,
		...(options.replica?.scheduler === undefined
			? {}
			: { scheduler: options.replica.scheduler }),
		...(options.replica?.random === undefined
			? {}
			: { random: options.replica.random }),
		...(options.fetch === undefined ? {} : { fetch: options.fetch }),
		...(options.webSocket === undefined
			? {}
			: { webSocket: options.webSocket })
	});
	replica = createDistributedReplica({ transport, ...(options.replica ?? {}) });

	const observers = new Set<Readonly<{ destroy(): void }>>();
	let destroyed = false;
	const hydrate = (
		hydration: DistributedHydration,
		authority: DistributedHydrationAuthority
	): boolean => {
		let accepted = false;
		try {
			const expected = validatedHydrationAuthority(authority);
			const active = replica!.scope;
			accepted =
				(active === undefined || sameReplicaScope(active, expected)) &&
				hydration?.version === 1 &&
				accepts(hydration) &&
				replica!.hydrate(hydration.state, expected);
		} catch {
			accepted = false;
		}
		if (!accepted) replica!.invalidateAuthorization();
		return accepted;
	};
	if (options.hydration !== undefined && options.authority !== undefined) {
		hydrate(options.hydration, options.authority);
	}

	// Hydration must precede command authority registration: trusted presets are
	// server-derived and restored only as part of an exact authoritative seed.
	const commandRuntime = options.createCommands?.(
		replica,
		transport,
		Object.freeze({
			...(options.replica?.diagnostics === undefined
				? {}
				: { diagnostics: options.replica.diagnostics }),
			...(options.lifecycle === undefined
				? {}
				: { lifecycle: options.lifecycle.commands() })
		})
	);
	let unregister: (() => void) | undefined;
	try {
		unregister = options.lifecycle?.register(replica, commandRuntime);
	} catch (error) {
		// Client construction is transactional: a malformed lifecycle declaration
		// must not retain its session subscription or command authority.
		try {
			commandRuntime?.dispose();
		} catch {
			// Preserve the construction failure; disposal is best effort here.
		}
		try {
			auth.dispose();
		} catch {
			// Preserve the construction failure; disposal is best effort here.
		}
		throw error;
	}
	const commands =
		commandRuntime === undefined
			? (Object.freeze({}) as TCommands)
			: commandRuntime.commands;
	return Object.freeze({
		replica,
		transport,
		commands,
		alive: () => !destroyed,
		track(observer) {
			observers.add(observer);
		},
		release(observer) {
			observers.delete(observer);
		},
		hydrate,
		prefetch(artifact, variables) {
			return prefetchReplicaOperation(replica!, artifact, variables);
		},
		preloadCommands(): Promise<void> {
			if (destroyed) return Promise.reject(new Error('Distributed client is destroyed'));
			return commandRuntime?.preload?.() ?? Promise.resolve();
		},
		invalidateAuthorization(): void {
			if (!destroyed) auth.restart();
		},
		destroy(): void {
			if (destroyed) return;
			destroyed = true;
			auth.dispose();
			for (const observer of [...observers]) observer.destroy();
			observers.clear();
			unregister?.();
			commandRuntime?.dispose();
		}
	});
}

/** Warm one operation unless the replica already holds a complete, fresh snapshot. */
export function prefetchReplicaOperation<TData, TVariables extends GraphqlVariables>(
	replica: DistributedReplica,
	artifact: ReplicaOperationArtifact<TData, TVariables>,
	variables: TVariables
): Promise<void> {
	const snapshot = replica.read(artifact, variables);
	if (snapshot.complete && !snapshot.stale) return Promise.resolve();
	const watch = replica.watch(artifact, variables, { live: false });
	return watch.refresh().finally(() => watch.destroy());
}

/** Why a request fails while a renewal waits: a refusal, but not the last word on the session. */
const refusedForNow = () =>
	Object.assign(
		new GraphqlHttpError(401, [{ message: 'the service refuses each credential that is renewed' }]),
		{ retryable: true }
	);

/**
 * With another credential the page asks for everything again, and for the credential as
 * well. If it gets yet another one so soon (answers may be slow), this often in a row, it
 * would never come to rest.
 */
const SOON_MS = 10_000;
const TOO_MANY_IN_A_ROW = 2;

function createAuthorizationFence(
	source: DistributedSessionSource,
	invalidate: () => void,
	refused: () => void,
	another: () => void,
	{ onAuthError, replica: { scheduler = defaultScheduler, random } = {} }: Pick<
		CreateDistributedClientOptions<unknown>,
		'onAuthError' | 'replica'
	>,
	refresh: (transfer: SessionHydration) => boolean
): Readonly<{
	read(): Promise<GqlAuth>;
	renew(refused: GqlAuth): Promise<boolean>;
	/** Everything on screen asks again, and so asks the source, now. */
	restart(): void;
	dispose(): void;
}> {
	let current: Readonly<GqlAuth> | undefined;
	/** Counts the sessions: another credential or `invalidateAuthorization()` begins one. */
	let session = 0;
	/** The session of each credential given, and the last one given. */
	const sessions = new WeakMap<GqlAuth, number>();
	let latest: Readonly<GqlAuth> | undefined;
	const seenHydrations = new WeakSet<DistributedHydration>();
	const seenAuthorities = new WeakSet<DistributedHydrationAuthority>();
	let queue = Promise.resolve();
	let disposed = false;
	/**
	 * While set, there is no credential to send: the source rejected, or the server
	 * `refused` what it gave. Each request fails with `error` until `timer` is over.
	 */
	let waiting: Readonly<{ error: unknown; refused?: GqlAuth; timer: unknown }> | undefined;
	/** Done when the source has answered whoever had it asked last, also while `waiting`. */
	let asked: Promise<unknown> | undefined;
	/** Between the questions to a source that rejects. */
	const rejections = newPace();
	/** Between the renewals of credentials that are refused, until there is one from elsewhere. */
	let renewals = newPace();
	/** When there was another credential last, and how many in a row came soon after one. */
	let changedAt = -Infinity;
	let inARow = 0;
	/** Between those of these delays that are cut short. */
	const cuts = newPace();
	/** The session whose credential was renewed last: what comes after it is what that gave. */
	let renewedIn: number | undefined;
	let renewing = false;
	/** The session whose credential is refused and was not renewed. */
	let overIn: number | undefined;
	const delay = (of: Pace, first: 0 | 1): number =>
		nextDelay(
			of,
			scheduler.now(),
			{
				baseMs: LIVE_FAILURE_RETRY_BASE_MS,
				maxMs: LIVE_FAILURE_RETRY_MAX_MS,
				jitter: LIVE_FAILURE_RETRY_JITTER,
				...(random === undefined ? {} : { random })
			},
			first
		);
	const wait = (error: unknown, ms: number, then: () => void, refused?: GqlAuth): void => {
		scheduler.clearTimeout(waiting?.timer);
		const timer = scheduler.setTimeout(() => {
			waiting = undefined;
			then();
		}, ms);
		unrefTimer(timer);
		waiting = { error, timer, ...(refused === undefined ? {} : { refused }) };
		// Whatever it waits for, what was shown goes now.
		invalidate();
	};
	const rejects = (): boolean => waiting !== undefined && waiting.refused === undefined;
	const endWait = (): void => {
		scheduler.clearTimeout(waiting?.timer);
		waiting = undefined;
		invalidate();
	};
	/** Whether a delay may be cut short: not each of them, or there would be none. */
	const mayCut = (): boolean => {
		if (scheduler.now() < cuts.due) return false;
		delay(cuts, 1);
		return true;
	};
	/** There is no credential to send. The source is asked again later. */
	const rejected = (error: unknown): void => {
		// Whoever is told may be who has it asked `now`, each time they are told.
		if (rejects() || disposed) return;
		current = undefined;
		wait(error, delay(rejections, 1), invalidate);
		onAuthError?.(error);
	};
	/** `now`: somebody said that there may be another one. */
	const ask = (now = false): Promise<GqlAuth> => {
		const begun = scheduler.now();
		const candidate = (async () => {
			// Capture the credential and its independent server transfer together,
			// synchronously at notification time. A queued read would observe a
			// later seedless page update and lose the refresh's scope evidence.
			const credential = source.getAuth();
			const transfer = source.getHydration?.();
			return { auth: await credential, transfer };
		})();
		const transition = queue.then(async () => {
			const { auth, transfer } = await candidate;
			const next = snapshotAuthCredential(auth);
			if (latest !== undefined && !sameAuthCredential(latest, next)) {
				const renewed = renewing || session === renewedIn;
				if (!renewed) {
					// Somebody signed in, or another tab has renewed it.
					renewals = newPace();
					another();
				}
				session += 1;
				inARow = !renewed && !now && begun - changedAt < SOON_MS ? inARow + 1 : 0;
				changedAt = scheduler.now();
				if (inARow >= TOO_MANY_IN_A_ROW) {
					inARow = 0;
					latest = next;
					const error = new Error(
						'getAuth gives another credential each time it is asked, and each is taken for another session'
					);
					rejected(error);
					throw error;
				}
			}
			latest = next;
			sessions.set(next, session);
			if (waiting !== undefined) {
				if (!rejects() && !sameAuthCredential(waiting.refused!, next)) endWait();
			} else if (
				current !== undefined &&
				!sameAuthCredential(current, next)
			) {
				const freshTransfer = transfer !== undefined &&
					!seenHydrations.has(transfer.hydration) &&
					!seenAuthorities.has(transfer.authority);
				if (!freshTransfer || !refresh(transfer)) invalidate();
			}
			current = next;
			if (transfer !== undefined) {
				seenHydrations.add(transfer.hydration);
				seenAuthorities.add(transfer.authority);
			}
			return next;
		});
		queue = transition.then(
			() => undefined,
			() => undefined
		);
		return transition;
	};
	/** Somebody says that there may be a credential to send again. */
	const askNow = (): void => {
		if (rejects()) invalidate();
		asked = read(true).catch(() => undefined);
	};
	const read = async (now = false): Promise<GqlAuth> => {
		if (waiting !== undefined && !now) {
			await asked;
			if (waiting !== undefined) throw waiting.error;
		}
		try {
			const auth = await ask(now);
			// It may reject every other time, so that does not end each delay.
			if (now && rejects() && !disposed && mayCut()) endWait();
			return auth;
		} catch (error) {
			rejected(error);
			throw error;
		}
	};
	/** The credential is refused, and there is no other. */
	const isOver = (): void => {
		if (disposed) return;
		overIn = session;
		refused();
	};
	// Not `read`: the refused request fails with its 401, and the next one
	// finds out that the source rejects.
	const renewOnce = createAuthRenewal(
		ask,
		source.renew === undefined
			? undefined
			: async () => {
					if (disposed) return;
					renewedIn = session;
					renewing = true;
					// What it gives may be refused too, and be renewed at once: that tells
					// whether the session is over. The one after that waits (see `renew`).
					delay(renewals, 0);
					try {
						await source.renew!();
					} catch (error) {
						// It took its time: somebody else may have signed in.
						await ask().catch(() => undefined);
						// Before the application hears of it, which may begin another session.
						if (session === renewedIn) isOver();
						renewedIn = undefined;
						throw error;
					} finally {
						renewing = false;
					}
				},
		// Of what `rejected` it has been told.
		(error) => waiting?.error !== error && onAuthError?.(error)
	);
	const renewNow = async (credential: GqlAuth): Promise<boolean> => {
		const renewed = await renewOnce(credential);
		// One that was renewed belongs to a session that is over.
		if (sessions.get(credential) === session) isOver();
		return renewed;
	};
	const renew = async (credential: GqlAuth): Promise<boolean> => {
		const ms = renewals.due - scheduler.now();
		if (
			ms <= 0 ||
			source.renew === undefined ||
			renewing ||
			rejects() ||
			session === overIn ||
			sessions.get(credential) !== session
		) {
			return renewNow(credential);
		}
		// What the last renewal gave is refused as well. Only the next renewal waits:
		// what was shown goes now, and nothing more is sent with this credential.
		if (waiting === undefined && !disposed) {
			const again = (next: GqlAuth) => sameAuthCredential(credential, next) && renewNow(next);
			wait(refusedForNow(), ms, () => void read().then(again, () => undefined), credential);
		}
		return false;
	};
	const unsubscribe = source.subscribe?.(() => {
		if (!disposed) askNow();
	});
	// Snapshot the bind-time credential so a later first request can fence a
	// token refresh that retained the same unverified JWT subject.
	read().catch(() => undefined);
	return Object.freeze({
		read,
		renew,
		restart(): void {
			session += 1;
			another();
			if (rejects()) askNow();
			else if (waiting !== undefined && mayCut()) {
				renewals.due = scheduler.now();
				endWait();
			} else invalidate();
		},
		dispose(): void {
			if (disposed) return;
			disposed = true;
			scheduler.clearTimeout(waiting?.timer);
			unsubscribe?.();
		}
	});
}

function validatedHydrationAuthority(
	value: DistributedHydrationAuthority
): ReplicaAuthoritativeScope {
	const scope = value?.scope;
	if (
		value?.version !== 1 ||
		scope === null ||
		typeof scope !== 'object' ||
		scope.protocolVersion !== 1 ||
		typeof scope.schemaHash !== 'string' ||
		scope.schemaHash.length === 0 ||
		typeof scope.authorizationGeneration !== 'string' ||
		scope.authorizationGeneration.length === 0 ||
		typeof scope.cacheScope !== 'string' ||
		scope.cacheScope.length === 0
	) {
		throw new TypeError('Distributed client hydration authority is invalid');
	}
	return scope;
}

function sameReplicaScope(
	left: ReplicaAuthoritativeScope,
	right: ReplicaAuthoritativeScope
): boolean {
	return (
		left.protocolVersion === right.protocolVersion &&
		left.schemaHash === right.schemaHash &&
		left.authorizationGeneration === right.authorizationGeneration &&
		left.cacheScope === right.cacheScope
	);
}
