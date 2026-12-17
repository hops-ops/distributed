import { freezeRecord } from '../lib/freeze-record.js';
import { isPlainRecord } from '../lib/is-plain-record.js';
import { cloneJsonValue } from '../replica/identity/clone.js';
import { canonicalizeOperationVariables } from '../replica/identity/codec.js';
import {
	runtimeRoot,
	type RuntimeRootSelection,
	type RuntimeObjectBranch
} from '../replica/selection.js';
import type { ReplicaOperationArtifact } from '../replica/types.js';
import { GraphqlHttpError, requestGraphql, type FetchLike } from '../request.js';
import type { GqlAuth, GqlError, GraphqlVariables } from '../types.js';

export type QueryOperation<T, V extends GraphqlVariables> = ReplicaOperationArtifact<T, V>;

export type QueryTransport = (
	request: Readonly<{
		document: string;
		variables: GraphqlVariables;
		extensions: Readonly<Record<string, unknown>>;
		signal: AbortSignal;
	}>
) => Promise<{ data?: unknown; errors?: readonly GqlError[] }>;

export function createQueryTransport(options: {
	url: string;
	fetch?: FetchLike;
	getAuth?: () => GqlAuth | Promise<GqlAuth>;
}): QueryTransport {
	return async ({ document, variables, extensions, signal }) => {
		const auth = await options.getAuth?.();
		signal.throwIfAborted();
		const result = await requestGraphql(options.url, document, auth, variables, {
			fetch: options.fetch,
			extensions,
			signal
		});
		if (result.status < 200 || result.status >= 300) {
			throw new GraphqlHttpError(result.status, result.errors);
		}
		return result;
	};
}

export class QueryError extends Error {
	constructor(readonly errors: readonly GqlError[]) {
		super(errors.map((error) => error.message).join('; '));
		this.name = 'QueryError';
	}
}

// Keep the compiler's aliases and public shape. A partial response must never
// become a complete cache entry. Wire-only identity fields stay off the page.
function project(branch: RuntimeRootSelection | RuntimeObjectBranch, value: unknown): unknown {
	if (value === null && branch.nullable) return null;
	const object = (row: unknown) => {
		if (!isPlainRecord(row)) throw new TypeError('Expected object at ' + branch.responseKey);
		const fields: [string, unknown][] = [];
		for (const member of branch.selection.members) {
			if (member.expose === false) continue;
			const key = member.responseKey;
			const field = Object.hasOwn(row, key) ? row[key] : undefined;
			if (field === undefined || (field === null && !member.nullable)) {
				throw new TypeError('Incomplete query response at ' + key);
			}
			fields.push([key, member.kind === 'branch' ? project(member, field) : cloneJsonValue(field)]);
		}
		return freezeRecord(fields);
	};
	if (branch.cardinality === 'one') return object(value);
	if (!Array.isArray(value)) throw new TypeError('Expected list at ' + branch.responseKey);
	return Object.freeze(value.map(object));
}

// A prefix also identifies all variable variants of one generated operation.
export function operationPrefix(operation: QueryOperation<unknown, GraphqlVariables>): string {
	const { schemaHash, surface } = operation.protocol;
	return JSON.stringify([schemaHash, surface.name, operation.id]) + ':';
}

export function prepareQuery<T, V extends GraphqlVariables>(
	operation: QueryOperation<T, V>,
	input: V
) {
	const variables = canonicalizeOperationVariables(operation, input);
	const { schemaHash, surface } = operation.protocol;
	if (surface.kind !== 'role' || operation.roots.length !== 1) {
		throw new TypeError('Ordinary queries require a single root and a role surface');
	}
	const root = runtimeRoot(operation.roots[0]!);
	const decode = (data: unknown): T => {
		if (!isPlainRecord(data) || !Object.hasOwn(data, root.responseKey)) {
			throw new TypeError('Missing query root ' + root.responseKey);
		}
		return freezeRecord([[root.responseKey, project(root, data[root.responseKey])]]) as T;
	};
	return {
		key: operationPrefix(operation) + JSON.stringify(variables),
		decode,
		async execute(transport: QueryTransport, signal: AbortSignal) {
			signal.throwIfAborted();
			const result = await transport({
				document: operation.document,
				variables,
				signal,
				extensions: { distributed: { client: { schemaHash, surface } } }
			});
			signal.throwIfAborted();
			if (result.errors?.length) throw new QueryError(result.errors);
			return decode(result.data);
		}
	};
}

/** One stateless read. No shared cache, command runtime or WebSocket. */
export async function executeQuery<T, V extends GraphqlVariables>(
	transport: QueryTransport,
	operation: QueryOperation<T, V>,
	variables: NoInfer<V>,
	signal: AbortSignal = new AbortController().signal
): Promise<T> {
	return prepareQuery(operation, variables).execute(transport, signal);
}
