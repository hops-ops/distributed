import { reportSafely, reportUnhandledError } from '../lib/report.js';
import type { GraphqlVariables } from '../types.js';
import {
	operationPrefix,
	prepareQuery,
	type QueryOperation,
	type QueryTransport
} from './execute.js';

export type QuerySnapshot<T> = Readonly<{
	data?: T;
	error?: unknown;
	loading: boolean;
}>;

export type QueryWatch<T> = Readonly<{
	subscribe(run: (value: QuerySnapshot<T>) => void): () => void;
	refresh(): Promise<T>;
}>;

export type QuerySeed = Readonly<{
	version: 1;
	scope: string;
	results: readonly (readonly [string, unknown])[];
}>;

export type QueryClientOptions = Readonly<{
	/** Public, opaque identifier of this authorization generation. Never a credential. */
	scope: string;
	transport: QueryTransport;
	staleTimeMs?: number;
	retentionMs?: number;
	/** Trusted server results for a cold client only. */
	seed?: QuerySeed;
	onObserverError?: (error: AggregateError) => void;
}>;

export interface QueryClient {
	query<T, V extends GraphqlVariables>(
		operation: QueryOperation<T, V>,
		variables: NoInfer<V>
	): Promise<T>;
	prefetch<T, V extends GraphqlVariables>(
		operation: QueryOperation<T, V>,
		variables: NoInfer<V>
	): Promise<void>;
	watch<T, V extends GraphqlVariables>(
		operation: QueryOperation<T, V>,
		variables: NoInfer<V>
	): QueryWatch<T>;
	/** Drop matching snapshots and refresh active subscribers. Omit variables for every variant. */
	invalidate<V extends GraphqlVariables>(
		operation?: QueryOperation<unknown, V>,
		variables?: NoInfer<V>
	): void;
	dispose(): void;
}

type Entry = {
	state: QuerySnapshot<unknown>;
	updated: number;
	listeners: Set<(value: QuerySnapshot<unknown>) => void>;
	load(force: boolean): Promise<unknown>;
	flight?: { controller: AbortController; promise: Promise<unknown> };
	timer?: ReturnType<typeof setTimeout>;
};

function duration(value: number): number {
	if (!Number.isSafeInteger(value) || value < 0 || value > 2_147_483_647) {
		throw new RangeError('Expected a nonnegative duration within the timer range');
	}
	return value;
}

/** One independent result cache per client. No cross-operation row merging. */
export function createQueryClient(options: QueryClientOptions): QueryClient {
	const { scope, transport, seed, onObserverError = reportUnhandledError } = options;
	if (!scope?.trim()) throw new TypeError('A query authorization scope is required');
	const staleTime = duration(options.staleTimeMs ?? 30_000);
	const retention = duration(options.retentionMs ?? 60_000);
	const entries = new Map<string, Entry>();
	const initial = new Map(seed?.version === 1 && seed.scope === scope ? seed.results : []);
	const seededAt = Date.now();
	const expireSeed = initial.size ? setTimeout(() => initial.clear(), retention) : undefined;
	expireSeed?.unref?.();
	let disposed = false;

	function checkOpen() {
		if (disposed) throw new Error('Query client disposed');
	}

	function publish(entry: Entry, state: QuerySnapshot<unknown>) {
		entry.state = Object.freeze(state);
		for (const listener of [...entry.listeners]) {
			if (entry.state !== state) break;
			if (entry.listeners.has(listener)) listener(state);
		}
	}

	function release(key: string, entry: Entry) {
		clearTimeout(entry.timer);
		if (entry.listeners.size || entry.flight || entries.get(key) !== entry) return;
		entry.timer = setTimeout(() => entries.delete(key), retention);
		entry.timer.unref?.();
	}

	function load(
		key: string,
		entry: Entry,
		execute: (transport: QueryTransport, signal: AbortSignal) => Promise<unknown>,
		force: boolean
	) {
		if (entry.flight) return entry.flight.promise;
		if (!force && entry.state.data !== undefined && Date.now() - entry.updated < staleTime) {
			release(key, entry);
			return Promise.resolve(entry.state.data);
		}
		clearTimeout(entry.timer);
		const controller = new AbortController();
		// Install the flight before notifying subscribers or invoking user transport.
		const promise = Promise.resolve()
			.then(() => execute(transport, controller.signal))
			.then(
				(data) => {
					controller.signal.throwIfAborted();
					entry.updated = Date.now();
					publish(entry, { data, loading: false });
					return data;
				},
				(error) => {
					if (!controller.signal.aborted) publish(entry, { error, loading: false });
					throw error;
				}
			)
			.finally(() => {
				if (entry.flight?.controller !== controller) return;
				entry.flight = undefined;
				release(key, entry);
			});
		entry.flight = { controller, promise };
		publish(entry, { data: entry.state.data, loading: true });
		return promise;
	}

	function entryFor<T, V extends GraphqlVariables>(operation: QueryOperation<T, V>, variables: V) {
		const prepared = prepareQuery(operation, variables);
		const { key } = prepared;
		function acquire(): Entry {
			checkOpen();
			const found = entries.get(key);
			if (found) return found;
			const data = initial.has(key) ? prepared.decode(initial.get(key)) : undefined;
			initial.delete(key);
			const entry: Entry = {
				state: Object.freeze({ data, loading: false }),
				updated: seededAt,
				listeners: new Set(),
				load: (force) => load(key, entry, prepared.execute, force)
			};
			entries.set(key, entry);
			return entry;
		}
		return { key, acquire };
	}

	async function query<T, V extends GraphqlVariables>(
		operation: QueryOperation<T, V>,
		variables: V
	) {
		return entryFor(operation, variables).acquire().load(false) as Promise<T>;
	}

	return {
		query,
		async prefetch(operation, variables) {
			await query(operation, variables);
		},
		watch<T, V extends GraphqlVariables>(operation: QueryOperation<T, V>, variables: V) {
			const { key, acquire } = entryFor(operation, variables);
			return {
				subscribe(run: (value: QuerySnapshot<T>) => void) {
					const entry = acquire();
					clearTimeout(entry.timer);
					const listen = (value: QuerySnapshot<unknown>) => {
						try {
							run(value as QuerySnapshot<T>);
						} catch (error) {
							reportSafely(onObserverError, new AggregateError([error], 'Query observer failed'));
						}
					};
					entry.listeners.add(listen);
					const previous = entry.state;
					// Watch errors are delivered through the store. Explicit reads reject.
					void entry.load(false).catch(() => {});
					if (previous === entry.state) listen(previous);
					return () => {
						if (entry.listeners.delete(listen)) release(key, entry);
					};
				},
				async refresh() {
					return acquire().load(true) as Promise<T>;
				}
			};
		},
		invalidate(operation, variables) {
			checkOpen();
			const exact = operation && variables ? prepareQuery(operation, variables).key : undefined;
			const prefix = operation ? operationPrefix(operation) : '';
			const matches = (key: string) => (exact ? key === exact : key.startsWith(prefix));
			for (const key of initial.keys()) if (matches(key)) initial.delete(key);
			for (const [key, entry] of [...entries]) {
				if (!matches(key)) continue;
				entry.flight?.controller.abort();
				entry.flight = undefined;
				if (entry.listeners.size) {
					entry.state = { loading: false };
					void entry.load(true).catch(() => {});
				} else {
					clearTimeout(entry.timer);
					entries.delete(key);
				}
			}
		},
		dispose() {
			if (disposed) return;
			disposed = true;
			clearTimeout(expireSeed);
			initial.clear();
			for (const entry of entries.values()) {
				clearTimeout(entry.timer);
				entry.flight?.controller.abort();
				publish(entry, { loading: false });
				entry.listeners.clear();
			}
			entries.clear();
		}
	};
}
