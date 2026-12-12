import {
	createDistributedReplica,
	createReplicaGraphqlTransport,
	type ReplicaDehydratedState,
	type ReplicaOperationArtifact,
	type ReplicaWatch
} from '../replica/index.js';
import { GraphqlHttpError, type FetchLike } from '../request.js';
import { buildAuthHeaders } from '../auth-headers.js';
import { createAuthRenewal } from '../identity.js';
import type { GqlAuth, GraphqlVariables } from '../types.js';
import { authFromPageData, type PageGraphqlData } from './auth.js';
import {
	DISTRIBUTED_BOUNDARY_BINDING_VERSION,
	resolveDistributedBoundaryVariables,
	type DistributedBoundaryOperation,
	type DistributedBoundaryVariableContext
} from './boundary-variables.js';
import { boundaryOperationIdentity } from './operation-identity.js';
import type { DistributedHydrationAuthority, DistributedHydration } from '../client.js';
import type { SveltekitDistributedPageData } from './replica.js';

export type SveltekitServerLoadEventLike<TLocals = unknown> = Readonly<{
	locals: TLocals;
	route?: Readonly<{ id?: string | null }>;
	url?: URL;
	params?: Readonly<Record<string, string | undefined>>;
	parent?(): Promise<Readonly<Record<string, unknown>>>;
	request?: Readonly<{ signal: AbortSignal }>;
	fetch?: FetchLike;
	/**
	 * SvelteKit client-side navigation and hover preload (`__data.json`).
	 * Document SSR is `false`/`undefined`; those navigations must not wait on
	 * a fresh GraphQL replica — the browser replica already owns the cache.
	 */
	isDataRequest?: boolean;
}>;

export type CreateDistributedSvelteKitServerOptions<
	TSession extends NonNullable<PageGraphqlData['session']>,
	TEvent extends SveltekitServerLoadEventLike = SveltekitServerLoadEventLike
> = Readonly<{
	/** One executable binding per promoted page/layout island. */
	boundaries: readonly DistributedBoundaryOperation<
		unknown,
		GraphqlVariables,
		TSession,
		Readonly<Record<string, unknown>>
	>[];
	getSession(event: TEvent): Promise<TSession | null>;
	getRole(
		session: TSession | null,
		event: TEvent
	): string | null | undefined;
	getAuth?(pageData: PageGraphqlData, event: TEvent): GqlAuth;
	/**
	 * The API refused this request's credential (HTTP 401): renew it for this
	 * request, as `DistributedSessionSource.renew` does in the browser. Resolve
	 * once `getSession(event)` returns the fresh credential (write it to this
	 * event, its cookies and `locals`, never to module state); resolve without
	 * changing it, or reject, when it cannot be renewed.
	 *
	 * Called at most once at a time per request, and once per refused
	 * credential; each refused query is sent again once. Without it, or when
	 * renewal fails, `load` rejects with a 401 {@link GraphqlHttpError}.
	 */
	renew?(event: TEvent): Promise<void>;
	/** Private API origin or same-origin `/graphql`; defaults to `/graphql`. */
	getUrl?(event: TEvent): string;
	/** Maximum simultaneous SSR island refreshes. Defaults to 8, maximum 32. */
	maxConcurrency?: number;
}>;

export type DistributedSvelteKitServer<TEvent> = Readonly<{
	load(event: TEvent): Promise<SveltekitDistributedPageData & {
		gqlError: string | null;
	}>;
}>;

/**
 * One app-level root layout loader for every compiler-discovered `@load`
 * operation. Each invocation creates a fresh replica and never shares SSR data
 * across requests.
 */
export function createDistributedSvelteKitServer<
	TSession extends NonNullable<PageGraphqlData['session']>,
	TEvent extends SveltekitServerLoadEventLike = SveltekitServerLoadEventLike
>(
	options: CreateDistributedSvelteKitServerOptions<TSession, TEvent>
): DistributedSvelteKitServer<TEvent> {
	const boundaries = validateBoundaryOperations(options.boundaries);
	const maxConcurrency = validateConcurrency(options.maxConcurrency ?? 8);
	return Object.freeze({
		async load(event: TEvent) {
			// This request's session; `renew` replaces it. Nothing here outlives
			// the request, so no other user's request can observe it.
			const resolve = async () => {
				const session = await options.getSession(event);
				const pageData: PageGraphqlData = {
					session,
					accessToken: session?.accessToken ?? null,
					engineRole: options.getRole(session, event) ?? null
				};
				// Data requests may rotate the cookie again after an auth refresh, or
				// observe a credential renewed by a concurrent request. A credential
				// without fresh server authority cannot preserve the browser's scope.
				// Resolve the same bounded route selections for document and data loads;
				// warm same-scope hydration merges without replacing newer command state.
				const auth =
					options.getAuth?.(pageData, event) ?? authFromPageData(pageData);
				return { session, pageData, auth };
			};
			let current = await resolve();
			const { session } = current;
			// Renewal belongs to the first pass over the islands only (see below).
			let renewable = true;
			const routeId = routeIdentity(event);
			const selectedBoundaries = boundaries
				.filter(({ plan }) =>
					plan.kind === 'page'
						? plan.route === routeId
						: layoutOwnsRoute(plan.route, routeId)
				)
				.sort(compareBoundaryOperations);
			if (selectedBoundaries.length === 0) {
				return {
					...current.pageData,
					gqlError: null
				};
			}

			const requestSignal = event.request?.signal;
			// Credentials (as sent) that the API answered with a result.
			const answered = new Set<string>();
			const requestFetch: FetchLike = async (input, init) => {
				const fetchImpl = event.fetch ?? globalThis.fetch;
				const transportSignal = init?.signal ?? undefined;
				const signal =
					requestSignal === undefined
						? transportSignal
						: transportSignal === undefined
							? requestSignal
							: AbortSignal.any([requestSignal, transportSignal]);
				const response = await fetchImpl(input, {
					...init,
					...(signal === undefined ? {} : { signal })
				});
				if (response.status >= 200 && response.status < 300) {
					answered.add(JSON.stringify(init?.headers));
				}
				return response;
			};
			const transport = createReplicaGraphqlTransport({
				getUrl: () => options.getUrl?.(event) ?? '/graphql',
				getAuth: () => current.auth,
				...(options.renew === undefined
					? {}
					: {
							renewAuth: createAuthRenewal(
								() => current.auth,
								async () => {
									if (!renewable) return;
									await options.renew!(event);
									current = await resolve();
								}
							)
						}),
				fetch: requestFetch
			});
			// One request, discarded whole: nothing to collect.
			const replica = createDistributedReplica({
				transport,
				retentionGraceMs: Infinity
			});
			type Scheduled = Readonly<{
				identity: string;
				operation: string;
				artifact: ReplicaOperationArtifact<unknown, GraphqlVariables>;
				variables: GraphqlVariables;
			}>;
			type Execution = Scheduled & Readonly<{ watch: ReplicaWatch<unknown> }>;
			const refresh = async (watch: ReplicaWatch<unknown>): Promise<string | null> => {
				try {
					await watch.refresh();
				} catch {
					return 'Distributed GraphQL island refresh failed';
				}
				return watch.get().errors.length > 0
					? 'Distributed GraphQL island refresh failed'
					: null;
			};
			const activeWatches = new Set<ReplicaWatch<unknown>>();
			const executions: Execution[] = [];
			let aborted = requestSignal?.aborted ?? false;
			const abort = (): void => {
				aborted = true;
				for (const watch of activeWatches) watch.destroy();
			};
			requestSignal?.addEventListener('abort', abort, { once: true });
			try {
				const needsParent = selectedBoundaries.some(({ binding }) =>
					Object.values(binding.sources).some(
						(source) => source?.kind === 'forwarded_prop'
					)
				);
				const props =
					needsParent && event.parent !== undefined
						? await settleWithRequestAbort(() => event.parent!(), requestSignal)
						: Object.freeze({});
				if (aborted) throw requestAborted();
				const boundaryContext: DistributedBoundaryVariableContext<
					TSession,
					Readonly<Record<string, unknown>>
				> = Object.freeze({
					params: event.params ?? Object.freeze({}),
					search: event.url?.searchParams ?? new URLSearchParams(),
					session,
					props
				});
				const scheduled = new Map<string, Scheduled>();
				for (const binding of selectedBoundaries) {
					if (aborted) throw requestAborted();
					const variables = resolveDistributedBoundaryVariables(
						binding.artifact,
						binding.binding.sources,
						boundaryContext
					);
					const identity = boundaryOperationIdentity(binding.artifact, variables);
					if (scheduled.has(identity)) continue;
					scheduled.set(identity, {
						identity,
						operation: binding.plan.operation,
						artifact: binding.artifact,
						variables
					});
				}
				let failures = await mapBounded(
					[...scheduled.values()],
					maxConcurrency,
					async (item) => {
						if (aborted) throw requestAborted();
						const watch = replica.watch(item.artifact, item.variables, { live: false });
						activeWatches.add(watch);
						executions.push(Object.freeze({ ...item, watch }));
						return refresh(watch);
					}
				);
				if (aborted) throw requestAborted();
				const renewed = JSON.stringify(buildAuthHeaders(current.auth));
				if ([...answered].some((sent) => sent !== renewed)) {
					// Renewed mid-render, after the API answered an island under the
					// old credential: that answer is in the replica, or replaced a
					// newer one there. Nothing of the old authorization may be
					// handed over as current: drop it all and read every island
					// again under the renewed credential (not renewed again).
					renewable = false;
					replica.invalidateAuthorization();
					failures = await mapBounded(executions, maxConcurrency, async ({ watch }) => {
						if (aborted) throw requestAborted();
						return refresh(watch);
					});
					if (aborted) throw requestAborted();
				}
				// Refused even after renewal: this request cannot render the page;
				// the application decides what follows (sign in again).
				const refused = executions
					.flatMap(({ watch }) => watch.get().errors)
					.find(({ extensions }) => extensions?.status === 401);
				if (refused !== undefined) throw new GraphqlHttpError(401, [refused]);
				const errors = failures.flatMap((failure) =>
					failure === null ? [] : [failure]
				);
				// The watches hold what was rendered until the transfer is taken;
				// `finally` releases them.
				const transfer =
					replica.scope === undefined
						? undefined
						: hydrationTransfer(
								replica.dehydrate(),
								selectedBoundaries.map(({ plan }) => plan.operation),
								selectedBoundaries.map(({ binding }) => binding.id)
							);
				return {
					...current.pageData,
					...(transfer === undefined
						? {}
						: {
								distributed: transfer.hydration,
								distributedAuthority: transfer.authority
							}),
					gqlError:
						errors[0] ??
						(transfer === undefined
							? 'Distributed GraphQL response did not establish an authoritative cache scope'
							: null)
				};
			} finally {
				requestSignal?.removeEventListener('abort', abort);
				for (const watch of activeWatches) watch.destroy();
				activeWatches.clear();
			}
		}
	});
}

function hydrationTransfer(
	state: ReplicaDehydratedState,
	operations: readonly string[],
	bindings: readonly string[] = []
): Readonly<{
	hydration: DistributedHydration;
	authority: DistributedHydrationAuthority;
}> {
	return Object.freeze({
		hydration: Object.freeze({
			version: 1,
			state,
			operations: Object.freeze([...operations]),
			...(bindings.length === 0
				? {}
				: { bindings: Object.freeze([...new Set(bindings)].sort()) })
		}),
		authority: Object.freeze({
			version: 1,
			scope: state.scope
		})
	});
}

function validateBoundaryOperations<TSession>(
	value: readonly DistributedBoundaryOperation<
		unknown,
		GraphqlVariables,
		TSession,
		Readonly<Record<string, unknown>>
	>[]
): readonly DistributedBoundaryOperation<
	unknown,
	GraphqlVariables,
	TSession,
	Readonly<Record<string, unknown>>
>[] {
	if (!Array.isArray(value)) {
		throw new TypeError('createDistributedSvelteKitServer boundaries must be an array');
	}
	const identities = new Set<string>();
	return Object.freeze(
		value.map((operation, index) => {
			if (
				operation === null ||
				typeof operation !== 'object' ||
				operation.binding?.version !== DISTRIBUTED_BOUNDARY_BINDING_VERSION ||
				operation.binding.artifactId !== operation.artifact?.id
			) {
				throw new TypeError(`invalid Distributed boundary operation at index ${index}`);
			}
			const route = normalizeRoute(operation.plan.route);
			const identity = `${operation.plan.kind}\u0000${route}\u0000${operation.plan.operation}`;
			if (identities.has(identity)) {
				throw new TypeError(
					`duplicate Distributed boundary operation ${operation.plan.operation} at ${route}`
				);
			}
			identities.add(identity);
			return Object.freeze({
				...operation,
				plan: Object.freeze({ ...operation.plan, route })
			});
		})
	);
}

function compareBoundaryOperations(
	left: DistributedBoundaryOperation,
	right: DistributedBoundaryOperation
): number {
	const leftDepth = left.plan.route.split('/').filter(Boolean).length;
	const rightDepth = right.plan.route.split('/').filter(Boolean).length;
	return (
		leftDepth - rightDepth ||
		left.plan.kind.localeCompare(right.plan.kind) ||
		left.plan.route.localeCompare(right.plan.route) ||
		left.plan.operation.localeCompare(right.plan.operation) ||
		left.binding.id.localeCompare(right.binding.id)
	);
}

function layoutOwnsRoute(layout: string, route: string): boolean {
	const owner = normalizeRoute(layout);
	const selected = normalizeRoute(route);
	return owner === '/' || selected === owner || selected.startsWith(`${owner}/`);
}

function validateConcurrency(value: number): number {
	if (!Number.isSafeInteger(value) || value < 1 || value > 32) {
		throw new TypeError('Distributed SvelteKit maxConcurrency must be an integer from 1 through 32');
	}
	return value;
}

async function mapBounded<TInput, TResult>(
	values: readonly TInput[],
	concurrency: number,
	map: (value: TInput, index: number) => Promise<TResult>
): Promise<TResult[]> {
	const results = new Array<TResult>(values.length);
	let next = 0;
	const worker = async (): Promise<void> => {
		while (next < values.length) {
			const index = next;
			next += 1;
			results[index] = await map(values[index]!, index);
		}
	};
	await Promise.all(
		Array.from({ length: Math.min(concurrency, values.length) }, () => worker())
	);
	return results;
}

function requestAborted(): Error {
	const error = new Error('Distributed SvelteKit request was aborted');
	error.name = 'AbortError';
	return error;
}

async function settleWithRequestAbort<T>(
	start: () => Promise<T>,
	signal: AbortSignal | undefined
): Promise<T> {
	if (signal === undefined) return await start();
	if (signal.aborted) throw requestAborted();
	let rejectAbort: ((reason: Error) => void) | undefined;
	const aborted = new Promise<never>((_resolve, reject) => {
		rejectAbort = reject;
	});
	const abort = (): void => rejectAbort?.(requestAborted());
	signal.addEventListener('abort', abort, { once: true });
	try {
		if (signal.aborted) throw requestAborted();
		return await Promise.race([start(), aborted]);
	} finally {
		signal.removeEventListener('abort', abort);
		rejectAbort = undefined;
	}
}

function routeIdentity(event: SveltekitServerLoadEventLike): string {
	const route = event.route?.id;
	if (typeof route === 'string' && route.length > 0) return normalizeRoute(route);
	if (event.url !== undefined) return normalizeRoute(event.url.pathname);
	throw new Error(
		'Distributed SvelteKit route loading requires event.route.id or event.url.pathname'
	);
}

function normalizeRoute(value: string): string {
	const route = nonEmpty(value, 'route');
	if (!route.startsWith('/')) {
		throw new TypeError('Distributed route must start with /');
	}
	if (route.length === 1) return route;
	return route.replace(/\/+$/, '');
}

function nonEmpty(value: unknown, label: string): string {
	if (typeof value !== 'string' || value.trim().length === 0) {
		throw new TypeError(`Distributed ${label} must be a non-empty string`);
	}
	return value.trim();
}
