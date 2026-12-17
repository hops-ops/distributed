import type { GraphqlVariables } from '../types.js';
import type { FetchLike } from '../request.js';
import type { ReplicaOperationArtifact } from '../replica/types.js';
import {
	DISTRIBUTED_BOUNDARY_BINDING_VERSION,
	resolveDistributedBoundaryVariables,
	type DistributedBoundaryOperation,
	type DistributedBoundaryVariableContext
} from './boundary-variables.js';
import { boundaryOperationIdentity } from './operation-identity.js';

export type SveltekitServerLoadEventLike<TLocals = unknown> = Readonly<{
	locals: TLocals;
	route?: Readonly<{ id?: string | null }>;
	url?: URL;
	params?: Readonly<Record<string, string | undefined>>;
	parent?(): Promise<Readonly<Record<string, unknown>>>;
	request?: Readonly<{ signal: AbortSignal }>;
	fetch?: FetchLike;
	/** SvelteKit client navigation and hover preload (`__data.json`). */
	isDataRequest?: boolean;
}>;

export type Scheduled = Readonly<{
	identity: string;
	operation: string;
	artifact: ReplicaOperationArtifact<unknown, GraphqlVariables>;
	variables: GraphqlVariables;
}>;

type Boundary<T> = DistributedBoundaryOperation<unknown, GraphqlVariables, T>;

export function selectBoundaries<T>(
	boundaries: readonly Boundary<T>[], event: SveltekitServerLoadEventLike
) {
	const routeId = routeIdentity(event);
	return boundaries
		.filter(({ plan }) =>
			plan.kind === 'page'
				? plan.route === routeId
				: layoutOwnsRoute(plan.route, routeId)
		)
		.sort(compareBoundaryOperations);
}

export async function scheduleBoundaries<TSession>(
	selectedBoundaries: readonly Boundary<TSession>[],
	event: SveltekitServerLoadEventLike,
	session: TSession | null
): Promise<Scheduled[]> {
	const requestSignal = event.request?.signal;
	const needsParent = selectedBoundaries.some(({ binding }) =>
		Object.values(binding.sources).some(
			(source) => source?.kind === 'forwarded_prop'
		)
	);
	const props =
		needsParent && event.parent !== undefined
			? await settleWithRequestAbort(() => event.parent!(), requestSignal)
			: Object.freeze({});
	if (requestSignal?.aborted) throw requestAborted();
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
		if (requestSignal?.aborted) throw requestAborted();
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
	return [...scheduled.values()];
}

export function validateBoundaryOperations<TSession>(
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

export function validateConcurrency(value: number): number {
	if (!Number.isSafeInteger(value) || value < 1 || value > 32) {
		throw new TypeError('Distributed SvelteKit maxConcurrency must be an integer from 1 through 32');
	}
	return value;
}

export async function mapBounded<TInput, TResult>(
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

export function requestAborted(): Error {
	const error = new Error('Distributed SvelteKit request was aborted');
	error.name = 'AbortError';
	return error;
}

export async function settleWithRequestAbort<T>(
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
