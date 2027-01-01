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
	/**
	 * An offline store is open: a redirect is not followed, and refuses the
	 * session (401). Followed to a sign-in page of another origin, it would
	 * look like a missing network.
	 */
	refuseRedirects?: boolean;
	/** The server has answered: its status is there, and nothing was done about it yet. */
	onAnswer?: () => void;
	/**
	 * The body of a successful answer broke off: why, as if `fetch` had said it. The
	 * result is what it is without this, one of an empty body. (If it was a command,
	 * it probably ran.)
	 */
	onCut?: (error: unknown) => void;
	/** Cancel the underlying HTTP request when its authorization generation closes. */
	signal?: AbortSignal;
};

type GraphqlResponseBody<TData> = {
	data?: TData;
	errors?: unknown;
	error?: unknown;
	extensions?: unknown;
};

type ParsedResponseBody<TData> = {
	body: GraphqlResponseBody<TData>;
	rawText?: string;
	/** Why it could not be read. */
	cut?: unknown;
};

async function readResponseBody<TData>(response: Response): Promise<ParsedResponseBody<TData>> {
	let rawText: string | undefined;
	let cut: unknown;
	if (typeof response.text === 'function') {
		try {
			rawText = await response.text();
		} catch (error) {
			// A fetch-compatible test double may only implement json().
			cut = error;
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
		return { body: {}, cut };
	}
}

function asResponseBody<TData>(value: unknown): GraphqlResponseBody<TData> {
	return value !== null && typeof value === 'object' && !Array.isArray(value)
		? (value as GraphqlResponseBody<TData>)
		: {};
}

function isErrorList(value: unknown): value is GqlError[] {
	return (
		Array.isArray(value) &&
		value.every((error) => typeof (error as Partial<GqlError> | null)?.message === 'string')
	);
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

/**
 * With a `TypeError` `fetch` says that there is no network. What else it throws is
 * an abort, or of an application's own `fetch`, and is for whoever threw it.
 */
function unanswered(error: unknown, signal: AbortSignal | undefined): unknown {
	return error instanceof TypeError && !signal?.aborted ? new GraphqlNetworkError(error) : error;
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
		...(options.refuseRedirects ? { redirect: 'manual' as const } : {}),
		...(options.signal === undefined ? {} : { signal: options.signal })
	};
	options.beforeSend?.();
	let response: Response;
	try {
		response = await fetchImpl(url, request);
	} catch (error) {
		throw unanswered(error, options.signal);
	}
	options.onAnswer?.();

	const { body, rawText, cut } = await readResponseBody<TData>(response);
	const listed = isErrorList(body.errors) ? body.errors : undefined;
	const redirected =
		options.refuseRedirects === true &&
		(response.type === 'opaqueredirect' || (response.status >= 300 && response.status < 400));
	const status = redirected ? 401 : response.status;
	// A refusal or failure is classified by its status: it carries no protocol
	// envelope, so its body is only read for messages, never for extensions.
	if (status < 200 || status >= 300) {
		const code = graphqlHttpErrorCode(status);
		const errors: GqlError[] = listed?.length
			? listed.map((error) => ({
					...error,
					extensions: { ...error.extensions, code: error.extensions?.code ?? code }
				}))
			: [
					{
						message: redirected
							? 'the GraphQL URL redirected, and redirects are not followed while offline use is on — sign in again, or name the URL that answers by itself'
							: status !== 401
								? httpFailureMessage(response, body, rawText)
								: typeof body.error === 'string'
									? body.error
									: token
										? 'Bearer rejected (audience/issuer/expiry) — sign out and back in'
										: 'no access token — re-login; check OIDC scopes include the project audience',
						extensions: { code }
					}
				];
		return { data: body.data, errors, status };
	}
	if (cut !== undefined) options.onCut?.(unanswered(cut, options.signal));

	let extensions;
	try {
		if (listed === undefined && body.errors != null) {
			throw new DistributedProtocolError('DISTRIBUTED_PROTOCOL_INVALID', 'errors');
		}
		extensions = parseGraphqlResponseExtensions(body.extensions);
	} catch (error) {
		if (error instanceof DistributedProtocolError) {
			return {
				data: undefined,
				errors: [
					...(listed ?? []),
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
		errors: listed,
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
 * A GraphQL request to which no answer came: `fetch` rejected with `cause`, a
 * `TypeError`, which is what the Fetch standard has for a network error. (An
 * offline store is told so also of an answer whose body broke off with one.) It does
 * not say why: there is no network, the server is down, or the browser kept the
 * request or its answer back (CORS, a blocker, a redirect to an origin that does
 * not expect it).
 */
export class GraphqlNetworkError extends Error {
	constructor(cause: unknown) {
		super(cause instanceof Error ? cause.message : String(cause), { cause });
		this.name = 'GraphqlNetworkError';
	}
}

/**
 * A GraphQL request the server answered with a non-2xx status: nothing was
 * executed and no result exists. `status` is the HTTP status, `code` its
 * classification and `errors` what the body said. While an offline store is
 * open a redirect is one too, with the status 401.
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

export { buildAuthHeaders } from './auth-headers.js';
