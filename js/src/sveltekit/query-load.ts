import { prepareQuery, type QueryTransport } from '../query/execute.js';
import type { QueryClient, QuerySeed, QueryWatch } from '../query/client.js';
import type {
	DistributedBoundaryOperation,
	DistributedBoundaryVariableContext
} from './boundary-variables.js';
import type { GraphqlVariables } from '../types.js';
import {
	mapBounded,
	scheduleBoundaries,
	selectBoundaries,
	settleWithRequestAbort,
	validateBoundaryOperations,
	validateConcurrency,
	type SveltekitServerLoadEventLike
} from './server-boundaries.js';

/**
 * Ordinary @load islands. The caller supplies credentials and a public scope
 * for this request. No session, transport or cache survives the server load.
 */
export function createQueryLoad<TSession, TEvent extends SveltekitServerLoadEventLike>(options: {
	boundaries: readonly DistributedBoundaryOperation<unknown, GraphqlVariables, TSession>[];
	maxConcurrency?: number;
	prepare(event: TEvent): Promise<{
		session: TSession | null;
		scope: string;
		transport: QueryTransport;
	}>;
}): (event: TEvent) => Promise<{ queries: QuerySeed }> {
	const boundaries = validateBoundaryOperations(options.boundaries);
	const concurrency = validateConcurrency(options.maxConcurrency ?? 8);
	return async (event) => {
		const selected = selectBoundaries(boundaries, event);
		const controller = new AbortController();
		const signal = event.request?.signal
			? AbortSignal.any([event.request.signal, controller.signal])
			: controller.signal;
		try {
			const { session, scope, transport } = await settleWithRequestAbort(
				() => options.prepare(event),
				signal
			);
			if (!scope?.trim()) throw new TypeError('A query authorization scope is required');
			const scheduled = await scheduleBoundaries(selected, event, session);
			const results = await mapBounded(scheduled, concurrency, async ({ artifact, variables }) => {
				const query = prepareQuery(artifact, variables);
				const data = await settleWithRequestAbort(() => query.execute(transport, signal), signal);
				return [query.key, data] as const;
			});
			return { queries: { version: 1, scope, results } };
		} finally {
			controller.abort();
		}
	};
}

/** A Svelte readable using the exact same compiled variable binding as @load. */
export function watchQueryIsland<T, V extends GraphqlVariables, Session, Props>(
	client: QueryClient,
	island: DistributedBoundaryOperation<T, V, Session, Props>,
	context: DistributedBoundaryVariableContext<Session, Props>
): QueryWatch<T> {
	return client.watch(island.artifact, island.binding.resolve(context));
}
