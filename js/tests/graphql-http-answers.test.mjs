/**
 * What the client makes of what comes back for a request over HTTP: no answer
 * at all, an answer that is no GraphQL result, or a redirect.
 */
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { test } from 'node:test';
import { GraphqlHttpError, GraphqlNetworkError, requestGraphql } from '../dist/index.js';
import { createReplicaGraphqlTransport } from '../dist/replica/index.js';

const request = (fetch, variables = {}, options = {}) =>
	requestGraphql('/graphql', 'query { ok }', {}, variables, { fetch, ...options });
const answering = (body, status) => async () => Response.json(body, { status });

test('a request that gets no answer says so, and why', async () => {
	const cause = new TypeError('Failed to fetch');
	const lost = async () => {
		throw cause;
	};
	await assert.rejects(request(lost), (error) => {
		assert.ok(error instanceof GraphqlNetworkError);
		assert.deepEqual([error.name, error.message], ['GraphqlNetworkError', cause.message]);
		assert.equal(error.cause, cause);
		return true;
	});
	const transport = createReplicaGraphqlTransport({
		getUrl: () => '/graphql',
		getAuth: () => ({}),
		fetch: lost
	});
	await assert.rejects(transport.query('query { ok }', {}), GraphqlNetworkError);
});

test('nothing else that goes wrong is a missing network', async () => {
	// The page itself took the request back.
	const controller = new AbortController();
	const reason = new DOMException('left', 'AbortError');
	const aborted = request(
		(_, { signal }) =>
			new Promise((_, reject) => signal.addEventListener('abort', () => reject(signal.reason))),
		{},
		{ signal: controller.signal }
	);
	controller.abort(reason);
	await assert.rejects(aborted, (error) => error === reason);
	// It was never sent.
	let sent = 0;
	await assert.rejects(
		request(async () => void (sent += 1), { limit: 1n }),
		(error) => error instanceof TypeError
	);
	assert.equal(sent, 0);
	// The credential could not be read.
	const transport = createReplicaGraphqlTransport({
		getUrl: () => '/graphql',
		getAuth: async () => {
			throw new TypeError('Failed to fetch');
		},
		fetch: async () => void (sent += 1)
	});
	await assert.rejects(
		transport.query('query { ok }', {}),
		(error) => !(error instanceof GraphqlNetworkError)
	);
	assert.equal(sent, 0);
});

const MALFORMED = ['session ended', 5, {}, { message: 'no' }, ['no'], [null], [{}], [{ message: 5 }]];

test('errors that are no list of errors do not hide the status of an answer', async () => {
	const codes = { 401: 'UNAUTHENTICATED', 403: 'FORBIDDEN', 500: 'UNAVAILABLE' };
	for (const [status, code] of Object.entries(codes)) {
		for (const errors of [...MALFORMED, null, []]) {
			const result = await request(answering({ errors }, Number(status)));
			assert.equal(result.status, Number(status));
			assert.deepEqual(result.errors.map(({ extensions }) => extensions), [{ code }]);
			assert.equal(typeof result.errors[0].message, 'string');
		}
		const refused = await request(answering({ error: { reason: 'ended' } }, Number(status)));
		assert.equal(typeof refused.errors[0].message, 'string');
	}
	const said = await request(answering({ errors: [{ message: 'blocked' }] }, 403));
	assert.deepEqual(said.errors, [{ message: 'blocked', extensions: { code: 'FORBIDDEN' } }]);
});

test('with a status that says all is well they are a broken protocol', async () => {
	for (const errors of MALFORMED) {
		const result = await request(answering({ data: { ok: true }, errors }, 200));
		assert.equal(result.data, undefined);
		assert.deepEqual(result.errors.map(({ extensions }) => extensions.code), [
			'DISTRIBUTED_PROTOCOL_INVALID'
		]);
	}
	const none = await request(answering({ data: { ok: true }, errors: null }, 200));
	assert.deepEqual([none.data, none.errors], [{ ok: true }, undefined]);
});

/** A service and, on another origin, a sign-in page; both count who comes. */
async function redirecting(context, answer) {
	const visits = { service: 0, signIn: 0 };
	const listen = async (name, handle) => {
		const server = createServer((request, response) => {
			visits[name] += 1;
			request.resume().on('end', () => handle(request, response));
		});
		await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
		context.after(() => server.close());
		return `http://127.0.0.1:${server.address().port}`;
	};
	const signIn = await listen('signIn', (_, response) => response.end('<html>Sign in'));
	const service = await listen('service', (request, response) => answer(request, response, signIn));
	return { url: `${service}/graphql`, visits };
}

test('a redirect is not followed: whoever sends one refuses the session', async (context) => {
	let status = 302;
	const { url, visits } = await redirecting(context, (_, response, signIn) =>
		response.writeHead(status, { location: signIn }).end('<html>Moved')
	);
	for (status of [301, 302, 303, 307, 308]) {
		const result = await requestGraphql(url, 'query { ok }', { accessToken: 'one' });
		assert.deepEqual([result.status, result.data], [401, undefined]);
		assert.deepEqual(result.errors.map(({ extensions }) => extensions.code), ['UNAUTHENTICATED']);
		assert.match(result.errors[0].message, /redirect/);
	}
	assert.deepEqual(visits, { service: 5, signIn: 0 });
	// A browser does not say more of one than that it was one.
	const opaque = { type: 'opaqueredirect', status: 0, text: async () => '' };
	assert.equal((await request(async () => opaque)).status, 401);
	const transport = createReplicaGraphqlTransport({ getUrl: () => url, getAuth: () => ({}) });
	await assert.rejects(
		transport.query('query { ok }', {}),
		(error) => error instanceof GraphqlHttpError && error.status === 401
	);
});

test('so the credential is renewed, once, and the request sent again', async (context) => {
	let token = 'one';
	const { url, visits } = await redirecting(context, ({ headers }, response, signIn) => {
		if (headers.authorization !== 'Bearer two') {
			return response.writeHead(302, { location: signIn }).end();
		}
		response.setHeader('content-type', 'application/json');
		response.end(JSON.stringify({ data: { ok: true } }));
	});
	const transport = createReplicaGraphqlTransport({
		getUrl: () => url,
		getAuth: () => ({ accessToken: token }),
		renewAuth: async () => {
			token = 'two';
			return true;
		}
	});
	assert.deepEqual((await transport.query('query { ok }', {})).data, { ok: true });
	assert.deepEqual(visits, { service: 2, signIn: 0 });
});
