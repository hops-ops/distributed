import { sameAuthCredential } from '../identity.js';
import {
	GraphqlHttpError,
	GraphqlNetworkError,
	requestGraphql,
	type FetchLike,
	type RequestGraphqlOptions
} from '../request.js';
import type { GqlAuth, GqlResult, GraphqlVariables } from '../types.js';
import type { Scheduler } from '../lib/backoff.js';
import {
	createGraphqlWsConnection,
	type GraphqlWsConnection,
	type WebSocketConstructor
} from '../websocket.js';
import type {
	ReplicaCommandStatusRequest,
	ReplicaCommandTransport,
	ReplicaCommandTransportRequest,
	ReplicaCommandTransportResult
} from './command-runtime/types.js';
import type {
	ReplicaLiveObserver,
	ReplicaResultEnvelope,
	ReplicaTransport,
	ReplicaTransportRequest
} from './types.js';

export type ReplicaGraphqlTransportOptions = Readonly<{
	/** GraphQL HTTP endpoint. Same-origin paths and absolute URLs are supported. */
	getUrl: () => string;
	/** One injected credential source shared by HTTP, command, and WebSocket work. */
	getAuth: () => GqlAuth | Promise<GqlAuth>;
	/**
	 * The server refused `refused` (HTTP 401, WebSocket 4401): renew it.
	 * Resolves `true` when a different credential is now current. A refused
	 * request is sent again once with it; a refused socket's subscriptions
	 * end retryable. Default: whether `getAuth` now returns a different one.
	 */
	renewAuth?: (refused: GqlAuth) => Promise<boolean>;
	/** The server answered something that is not for the replica, whatever it says. */
	onAnswer?: () => void;
	/** Request-scoped SvelteKit fetch on the server, or a test/browser override. */
	fetch?: FetchLike;
	/** Browser/test WebSocket constructor override. */
	webSocket?: WebSocketConstructor;
	/** Clock and timers of the WebSocket redial delay (tests). */
	scheduler?: Scheduler;
	/** Jitter source of the WebSocket redial delay (tests). */
	random?: () => number;
}>;

/**
 * Documents that never enter the replica cache (server-ranked leaderboards):
 * the same endpoint, credentials and WebSocket as replica work, without a
 * replica artifact.
 */
export type ReplicaDocumentTransport = {
	/**
	 * The session every answer belongs to. It aborts when the authorization
	 * generation ends, and the next one takes its place: what was answered
	 * before may be another user's.
	 */
	readonly session: AbortSignal;
	/** Run one query document. */
	query<
		TData = Record<string, unknown>,
		TVariables extends GraphqlVariables = GraphqlVariables
	>(
		document: string,
		variables: TVariables,
		signal?: AbortSignal
	): Promise<ReplicaResultEnvelope<TData>>;
	/** Run one subscription document; returns its close function. */
	live<
		TData = Record<string, unknown>,
		TVariables extends GraphqlVariables = GraphqlVariables
	>(
		document: string,
		variables: TVariables,
		observer: ReplicaLiveObserver<TData>
	): () => void;
};

/**
 * One concrete GraphQL transport for generated replica reads, live operations,
 * command dispatch, command-status recovery, and replica-free documents.
 *
 * The transport is intentionally framework-neutral. Framework adapters inject
 * their request/session lifecycle but never duplicate GraphQL protocol logic.
 */
export type ReplicaGraphqlTransport = ReplicaTransport &
	ReplicaCommandTransport &
	ReplicaDocumentTransport;

export function createReplicaGraphqlTransport(
	options: ReplicaGraphqlTransportOptions
): ReplicaGraphqlTransport {
	if (typeof options.getUrl !== 'function') {
		throw new TypeError('replica GraphQL transport requires getUrl');
	}
	if (typeof options.getAuth !== 'function') {
		throw new TypeError('replica GraphQL transport requires getAuth');
	}

	const renewAuth =
		options.renewAuth ??
		(async (refused: GqlAuth): Promise<boolean> =>
			!sameAuthCredential(refused, await options.getAuth()));

	// Every live operation and live document of this transport shares it.
	const connection = createGraphqlWsConnection({
		getUrl: options.getUrl,
		getAuth: options.getAuth,
		renewAuth,
		...(options.webSocket === undefined ? {} : { webSocket: options.webSocket }),
		...(options.scheduler === undefined ? {} : { scheduler: options.scheduler }),
		...(options.random === undefined ? {} : { random: options.random })
	});

	let session = new AbortController();
	let refuseRedirects = false;

	/**
	 * POST one document with the current credential. A 401 refused it before
	 * anything ran, so it is sent once more if the credential was renewed.
	 */
	const post = async <TData, TVariables extends GraphqlVariables>(
		document: string,
		variables: TVariables,
		requestOptions: RequestGraphqlOptions,
		onWire?: (state: 'waiting' | 'sending') => void
	): Promise<GqlResult<TData>> => {
		const send = async (auth: GqlAuth) =>
			requestGraphql<TData, TVariables>(
				options.getUrl(),
				document,
				auth,
				variables,
				{
					...(options.fetch === undefined ? {} : { fetch: options.fetch }),
					...requestOptions,
					refuseRedirects,
					beforeSend: () => onWire?.('sending')
				}
			);
		onWire?.('waiting');
		const auth = await options.getAuth();
		const result = await send(auth);
		if (result.status !== 401) return result;
		onWire?.('waiting');
		if (!(await renewAuth(auth).catch(() => false))) return result;
		return send(await options.getAuth());
	};

	/**
	 * POST one read. A non-2xx answer is not a result (it carries no protocol
	 * envelope): it rejects with a {@link GraphqlHttpError}. An answer to what
	 * was asked in a session that has ended since is none either.
	 *
	 * One that got no answer may have followed a redirect. If redirects are refused
	 * by now, it is sent once more to find out.
	 */
	const read = async <TData, TVariables extends GraphqlVariables>(
		document: string,
		variables: TVariables,
		requestOptions: RequestGraphqlOptions,
		onAnswer?: () => void
	): Promise<ReplicaResultEnvelope<TData>> => {
		let asked = session.signal;
		let refused = refuseRedirects;
		const send = () =>
			post<TData, TVariables>(document, variables, requestOptions, () => {
				asked = session.signal;
				refused = refuseRedirects;
			});
		const result = await send().catch((error: unknown) => {
			if (refused || !refuseRedirects || !(error instanceof GraphqlNetworkError)) throw error;
			return send();
		});
		onAnswer?.();
		if (result.status < 200 || result.status >= 300) {
			throw new GraphqlHttpError(result.status, result.errors);
		}
		asked.throwIfAborted();
		return Object.freeze({
			...(result.data === undefined ? {} : { data: result.data }),
			...(result.errors === undefined ? {} : { errors: result.errors }),
			...(result.extensions === undefined ? {} : { extensions: result.extensions })
		});
	};

	const execute = async (
		request: ReplicaCommandTransportRequest | ReplicaCommandStatusRequest,
		onWire?: (state: 'waiting' | 'sending') => void
	): Promise<ReplicaCommandTransportResult> => {
		const { document, variables, extensions, signal } = request;
		const result = await post<Record<string, unknown>, GraphqlVariables>(document, variables, {
			extensions,
			...(request.operation === 'mutation' ? { contractId: request.contractId } : {}),
			...(signal === undefined ? {} : { signal })
		}, onWire);
		options.onAnswer?.();
		return Object.freeze({
			...(result.data === undefined ? {} : { data: result.data }),
			...(result.errors === undefined ? {} : { errors: result.errors }),
			...(result.extensions === undefined
				? {}
				: { extensions: result.extensions }),
			status: result.status
		});
	};

	return Object.freeze({
		get session(): AbortSignal {
			return session.signal;
		},

		disconnect(): void {
			const ended = session;
			session = new AbortController();
			connection.disconnect();
			ended.abort();
		},

		newConnection: connection.newConnection,

		refuseRedirects(refuse: boolean): void {
			refuseRedirects = refuse;
		},

		async fetch<
			TData = Record<string, unknown>,
			TVariables extends GraphqlVariables = GraphqlVariables
		>(
			request: ReplicaTransportRequest<TData, TVariables>
		): Promise<ReplicaResultEnvelope<TData>> {
			return read<TData, TVariables>(request.document, request.variables, {
				...(request.extensions === undefined ? {} : { extensions: request.extensions }),
				...(request.signal === undefined ? {} : { signal: request.signal })
			});
		},

		subscribe<
			TData = Record<string, unknown>,
			TVariables extends GraphqlVariables = GraphqlVariables
		>(
			request: ReplicaTransportRequest<TData, TVariables>,
			observer: ReplicaLiveObserver<TData>
		): () => void {
			return subscribeReplicaOperation(connection, { differences: true, ...request }, observer);
		},

		async query<
			TData = Record<string, unknown>,
			TVariables extends GraphqlVariables = GraphqlVariables
		>(
			document: string,
			variables: TVariables,
			signal?: AbortSignal
		): Promise<ReplicaResultEnvelope<TData>> {
			return read<TData, TVariables>(
				document,
				variables,
				signal === undefined ? {} : { signal },
				options.onAnswer
			);
		},

		live<
			TData = Record<string, unknown>,
			TVariables extends GraphqlVariables = GraphqlVariables
		>(
			document: string,
			variables: TVariables,
			observer: ReplicaLiveObserver<TData>
		): () => void {
			return subscribeReplicaOperation<TData, TVariables>(
				connection,
				{ document, variables },
				observer,
				options.onAnswer
			);
		},

		dispatch: execute,
		status: execute
	});
}

type LiveRequest<TVariables extends GraphqlVariables> = {
	readonly document: string;
	readonly variables: TVariables;
	readonly extensions?: ReplicaTransportRequest<unknown, TVariables>['extensions'];
	readonly resume?: ReplicaTransportRequest<unknown, TVariables>['resume'];
	readonly differences?: boolean;
	readonly signal?: AbortSignal;
};

function subscribeReplicaOperation<
	TData,
	TVariables extends GraphqlVariables
>(
	connection: GraphqlWsConnection,
	request: LiveRequest<TVariables>,
	observer: ReplicaLiveObserver<TData>,
	onAnswer?: () => void
): () => void {
	if (request.signal?.aborted) return () => undefined;
	let closed = false;
	const end = (): boolean => {
		if (closed) return false;
		closed = true;
		request.signal?.removeEventListener('abort', close);
		return true;
	};
	const unsubscribe = connection.subscribe<TData, TVariables>(
		request.document,
		{
			onNext: (result) => {
				if (closed) return;
				onAnswer?.();
				observer.next(result);
			},
			onError: (error) => {
				if (end()) observer.error(error);
			},
			onComplete: () => {
				if (end()) observer.complete();
			}
		},
		{
			variables: request.variables,
			differences: request.differences === true,
			...(request.extensions === undefined
				? {}
				: { extensions: request.extensions }),
			...(request.resume === undefined ? {} : { resume: request.resume })
		}
	);
	function close(): void {
		if (end()) unsubscribe();
	}
	request.signal?.addEventListener('abort', close, { once: true });
	return close;
}
