/** Isomorphic HTTP GraphQL request helper with injectable URL and authentication. */
import { buildAuthHeaders } from './auth-headers.js';
import {
	DistributedProtocolError,
	parseGraphqlResponseExtensions
} from './protocol.js';
import type {
	GqlAuth,
	GqlError,
	GqlResult,
	GraphqlVariables
} from './types.js';

/** Fetch-compatible transport, including SvelteKit's request-scoped `fetch`. */
export type FetchLike = typeof globalThis.fetch;

export type RequestGraphqlOptions = {
	/** Override the runtime's global fetch implementation. */
	fetch?: FetchLike;
	/** Framework-owned GraphQL request extensions. */
	extensions?: Readonly<Record<string, unknown>>;
	/** Mutation admission is checked after any credential lookup or renewal. */
	beforeSend?: () => void;
	contractId?: string;
	/** Cancel the underlying HTTP request when its authorization generation closes. */
	signal?: AbortSignal;
};

type GraphqlResponseBody<TData> = {
	data?: TData;
	errors?: GqlError[];
	error?: string;
	extensions?: unknown;
};

type ParsedResponseBody<TData> = {
	body: GraphqlResponseBody<TData>;
	rawText?: string;
};

async function readResponseBody<TData>(response: Response): Promise<ParsedResponseBody<TData>> {
	let rawText: string | undefined;
	if (typeof response.text === 'function') {
		try {
			rawText = await response.text();
		} catch {
			// A fetch-compatible test double may only implement json().
		}
	}

	if (rawText !== undefined) {
		try {
			return { body: asResponseBody<TData>(JSON.parse(rawText)) };
		} catch {
			return { body: {}, rawText };
		}
	}

	try {
		return { body: asResponseBody<TData>(await response.json()) };
	} catch {
		return { body: {} };
	}
}

function asResponseBody<TData>(value: unknown): GraphqlResponseBody<TData> {
	return value !== null && typeof value === 'object' && !Array.isArray(value)
		? (value as GraphqlResponseBody<TData>)
		: {};
}

function httpFailureMessage(
	response: Response,
	body: GraphqlResponseBody<unknown>,
	rawText: string | undefined
): string {
	const jsonDetail = typeof body.error === 'string' ? body.error.trim() : '';
	if (jsonDetail) return jsonDetail;

	const statusText = response.statusText?.trim();
	const status = `HTTP ${response.status}${statusText ? ` ${statusText}` : ''}`;
	const textDetail = rawText?.trim() ?? '';
	if (
		!textDetail ||
		/^<(?:!doctype\s+html|html|head|body)(?:\s|>)/i.test(textDetail)
	) {
		return status;
	}

	const maxDetailLength = 500;
	const boundedDetail =
		textDetail.length > maxDetailLength
			? `${textDetail.slice(0, maxDetailLength - 1)}…`
			: textDetail;
	return `${status}: ${boundedDetail}`;
}

/** POST a GraphQL document to `url`. */
export async function requestGraphql<
	TData = Record<string, unknown>,
	TVariables extends GraphqlVariables = GraphqlVariables
>(
	url: string,
	document: string,
	auth: GqlAuth = {},
	variables: TVariables = {} as TVariables,
	options: RequestGraphqlOptions = {}
): Promise<GqlResult<TData>> {
	const fetchImpl = options.fetch ?? globalThis.fetch;
	if (typeof fetchImpl !== 'function') {
		throw new Error(
			'requestGraphql requires a fetch implementation in this runtime; pass { fetch } as the final argument'
		);
	}

	const token = auth.accessToken?.trim() ?? '';
	const headers = buildAuthHeaders(auth);
	if (options.contractId !== undefined) headers['x-distributed-contract'] = options.contractId;
	const request = {
		method: 'POST',
		headers,
		body: JSON.stringify({
			query: document,
			variables,
			...(options.extensions === undefined
				? {}
				: { extensions: options.extensions })
		}),
		...(options.signal === undefined ? {} : { signal: options.signal })
	};
	options.beforeSend?.();
	const response = await fetchImpl(url, request);

	const { body, rawText } = await readResponseBody<TData>(response);
	const status = response.status;
	// A refusal or failure is classified by its status: it carries no protocol
	// envelope, so its body is only read for messages, never for extensions.
	if (status < 200 || status >= 300) {
		const code = graphqlHttpErrorCode(status);
		const errors: GqlError[] = body.errors?.length
			? body.errors.map((error) => ({
					...error,
					extensions: { ...error.extensions, code: error.extensions?.code ?? code }
				}))
			: [
					{
						message:
							status === 401
								? (body.error ??
									(token
										? 'Bearer rejected (audience/issuer/expiry) — sign out and back in'
										: 'no access token — re-login; check OIDC scopes include the project audience'))
								: httpFailureMessage(response, body, rawText),
						extensions: { code }
					}
				];
		return { data: body.data, errors, status };
	}

	let extensions;
	try {
		extensions = parseGraphqlResponseExtensions(body.extensions);
	} catch (error) {
		if (error instanceof DistributedProtocolError) {
			return {
				data: undefined,
				errors: [
					...(body.errors ?? []),
					{
						message: error.message,
						extensions: { code: error.code }
					}
				],
				status
			};
		}
		throw error;
	}

	return {
		data: body.data,
		errors: body.errors,
		...(extensions === undefined ? {} : { extensions }),
		status
	};
}

/**
 * `extensions.code` of a non-2xx GraphQL HTTP answer: `UNAUTHENTICATED` (401:
 * no credential, or one refused), `FORBIDDEN` (403: a valid credential without
 * access), `RATE_LIMITED` (429), `UNAVAILABLE` (5xx) or `HTTP_ERROR`.
 */
export type GraphqlHttpErrorCode =
	| 'UNAUTHENTICATED'
	| 'FORBIDDEN'
	| 'RATE_LIMITED'
	| 'UNAVAILABLE'
	| 'HTTP_ERROR';

export function graphqlHttpErrorCode(status: number): GraphqlHttpErrorCode {
	if (status === 401) return 'UNAUTHENTICATED';
	if (status === 403) return 'FORBIDDEN';
	if (status === 429) return 'RATE_LIMITED';
	if (status >= 500 && status < 600) return 'UNAVAILABLE';
	return 'HTTP_ERROR';
}

/**
 * A GraphQL request the server answered with a non-2xx status: nothing was
 * executed and no result exists. `status` is the HTTP status, `code` its
 * classification and `errors` what the body said.
 */
export class GraphqlHttpError extends Error {
	readonly status: number;
	readonly code: GraphqlHttpErrorCode;
	readonly errors: readonly GqlError[];

	constructor(status: number, errors: readonly GqlError[] = []) {
		super(errors.map(({ message }) => message).join('; ') || `HTTP ${status}`);
		this.name = 'GraphqlHttpError';
		this.status = status;
		this.code = graphqlHttpErrorCode(status);
		this.errors = Object.freeze([...errors]);
	}
}

/** Retry metadata from a GraphQL `RATE_LIMITED` command refusal. */
export type RateLimitRetry = Readonly<{
	retryAfter: number;
	remaining: number;
	limit: number;
}>;

/**
 * Read retry metadata from GraphQL errors. Returns undefined unless one
 * error is `RATE_LIMITED`, `retryable`, and carries a positive `retryAfter`.
 */
export function rateLimitRetry(
	errors: readonly GqlError[] | undefined
): RateLimitRetry | undefined {
	const error = errors?.find((entry) => entry.extensions?.code === 'RATE_LIMITED');
	const extensions = error?.extensions;
	if (
		extensions === undefined ||
		extensions.retryable !== true ||
		typeof extensions.retryAfter !== 'number' ||
		extensions.retryAfter < 1
	) {
		return undefined;
	}
	return Object.freeze({
		retryAfter: extensions.retryAfter,
		remaining: typeof extensions.remaining === 'number' ? extensions.remaining : 0,
		limit: typeof extensions.limit === 'number' ? extensions.limit : 0
	});
}

export { buildAuthHeaders } from './auth-headers.js';
