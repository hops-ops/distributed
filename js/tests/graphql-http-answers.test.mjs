/**
 * What the client makes of what comes back for a request over HTTP: no answer
 * at all, an answer that is no GraphQL result, or a redirect.
 */
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { test } from 'node:test';
import { GraphqlHttpError, GraphqlNetworkError, requestGraphql } from '../dist/index.js';
import { createReplicaGraphqlTransport } from '../dist/replica/index.js';
import { loadDistributedLeaderboard } from '../dist/sveltekit/index.js';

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
	// Nor when the browser says so with an error of its own, as some do.
	const late = new AbortController();
	const lost = request(
		(_, { signal }) =>
			new Promise((_, reject) => signal.addEventListener('abort', () => reject(new TypeError('x')))),
		{},
		{ signal: late.signal }
	);
	late.abort();
	await assert.rejects(lost, TypeError);
	// The `fetch` of an application throws what it likes, for whoever called.
	const page = { getUrl: () => '/graphql', getAuth: () => ({}) };
	for (const thrown of [
		{ status: 302, location: '/sign-in' },
		new Error('no'),
		new DOMException('slow', 'TimeoutError'),
		'no',
		undefined
	]) {
		const fetch = async () => {
			throw thrown;
		};
		const same = (error) => error === thrown;
		await assert.rejects(request(fetch), same);
		await assert.rejects(
			createReplicaGraphqlTransport({ ...page, fetch }).query('query { ok }', {}),
			same
		);
		await assert.rejects(
			loadDistributedLeaderboard({ document: 'query Top { top }' }, {}, { url: '/graphql', auth: {}, fetch }),
			same
		);
	}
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
			let body = '';
			request.on('data', (part) => (body += part));
			request.on('end', () => handle(request, response, body));
		});
		await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
		context.after(() => server.close());
		return `http://127.0.0.1:${server.address().port}`;
	};
	const signIn = await listen('signIn', (_, response) => response.end('<html>Sign in'));
	const service = await listen('service', (...given) => answer(...given, signIn));
	return { url: `${service}/graphql`, visits };
}

test('a redirect is followed, as by any fetch', async (context) => {
	let status;
	const { url, visits } = await redirecting(context, (request, response, body) => {
		if (request.url === '/graphql') return response.writeHead(status, { location: '/v2' }).end();
		response.setHeader('content-type', 'application/json');
		response.end(JSON.stringify({ data: { asked: JSON.parse(body).query } }));
	});
	const transport = createReplicaGraphqlTransport({ getUrl: () => url, getAuth: () => ({}) });
	for (status of [307, 308]) {
		const { data } = await requestGraphql(url, 'query { ok }');
		assert.deepEqual(data, { asked: 'query { ok }' });
		assert.deepEqual((await transport.query('query { ok }', {})).data, data);
		assert.deepEqual((await transport.dispatch({ document: 'mutation { ok }', variables: {} })).data, {
			asked: 'mutation { ok }'
		});
	}
	assert.deepEqual(visits, { service: 12, signIn: 0 });
	// Nothing about it is said to `fetch`, and a status is what it is.
	let init;
	const { status: said, errors } = await request(async (_, given) => {
		init = given;
		return new Response(null, { status: 304 });
	});
	assert.deepEqual(Object.keys(init), ['method', 'headers', 'body']);
	assert.deepEqual([said, errors[0].extensions.code], [304, 'HTTP_ERROR']);
});

test('one that ends where nothing may be read is a request without an answer', async (context) => {
	const { url, visits } = await redirecting(context, (_, response) =>
		response.writeHead(302, { location: 'http://127.0.0.1:1/' }).end()
	);
	await assert.rejects(requestGraphql(url, 'query { ok }'), GraphqlNetworkError);
	const transport = createReplicaGraphqlTransport({ getUrl: () => url, getAuth: () => ({}) });
	await assert.rejects(transport.query('query { ok }', {}), GraphqlNetworkError);
	assert.equal(visits.service, 2, 'and it is not sent again');
});

test('while redirects are refused, whoever sends one refuses the session', async (context) => {
	let status = 302;
	const { url, visits } = await redirecting(context, (_, response, __, signIn) =>
		response.writeHead(status, { location: signIn }).end('<html>Moved')
	);
	const refuseRedirects = true;
	for (status of [301, 302, 303, 307, 308]) {
		const result = await requestGraphql(url, 'query { ok }', { accessToken: 'one' }, {}, { refuseRedirects });
		assert.deepEqual([result.status, result.data], [401, undefined]);
		assert.deepEqual(result.errors.map(({ extensions }) => extensions.code), ['UNAUTHENTICATED']);
		assert.match(result.errors[0].message, /GraphQL URL redirected.*not followed while offline use is on/);
	}
	assert.deepEqual(visits, { service: 5, signIn: 0 });
	// A browser does not say more of one than that it was one.
	const opaque = { type: 'opaqueredirect', status: 0, text: async () => '' };
	assert.equal((await request(async () => opaque, {}, { refuseRedirects })).status, 401);
	const transport = createReplicaGraphqlTransport({ getUrl: () => url, getAuth: () => ({}) });
	transport.refuseRedirects(true);
	await assert.rejects(
		transport.query('query { ok }', {}),
		(error) =>
			error instanceof GraphqlHttpError && error.status === 401 && /redirected/.test(error.message)
	);
	assert.equal(visits.signIn, 0);
	transport.refuseRedirects(false);
	assert.deepEqual(await transport.query('query { ok }', {}), {}, 'the sign-in page has no result');
	assert.equal(visits.signIn, 1);
});

test('so the credential is renewed, once, and the request sent again', async (context) => {
	let token = 'one';
	const { url, visits } = await redirecting(context, ({ headers }, response, _, signIn) => {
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
	transport.refuseRedirects(true);
	assert.deepEqual((await transport.query('query { ok }', {})).data, { ok: true });
	assert.deepEqual(visits, { service: 2, signIn: 0 });
});

test('a read that got no answer is sent again, once, if redirects are refused by then', async () => {
	const inits = [];
	let lose;
	const transport = createReplicaGraphqlTransport({
		getUrl: () => '/graphql',
		getAuth: () => ({}),
		fetch: (_, init) => {
			inits.push(init.redirect);
			return new Promise((_, reject) => (lose = () => reject(new TypeError('Failed to fetch'))));
		}
	});
	const settle = () => new Promise((resolve) => setImmediate(resolve));
	const lost = async (send) => {
		inits.length = 0;
		transport.refuseRedirects(false);
		const rejected = assert.rejects(send(), GraphqlNetworkError);
		await settle();
		transport.refuseRedirects(true);
		lose();
		await settle();
		lose();
		await rejected;
		return inits;
	};
	assert.deepEqual(await lost(() => transport.query('query { ok }', {})), [undefined, 'manual']);
	// Nobody knows whether a command was carried out: that is for its runtime to find out.
	assert.deepEqual(
		await lost(() => transport.dispatch({ operation: 'mutation', document: 'mutation { ok }', variables: {} })),
		[undefined]
	);
});

test('but not if they were refused by the time it left', async () => {
	let sent = 0;
	const { promise, resolve } = Promise.withResolvers();
	const transport = createReplicaGraphqlTransport({
		getUrl: () => '/graphql',
		getAuth: () => promise,
		fetch: async () => {
			sent += 1;
			throw new TypeError('Failed to fetch');
		}
	});
	const rejected = assert.rejects(transport.query('query { ok }', {}), GraphqlNetworkError);
	transport.refuseRedirects(true);
	resolve({});
	await rejected;
	assert.equal(sent, 1);
});

test('nor if the page took it back', async () => {
	let sent = 0;
	const transport = createReplicaGraphqlTransport({
		getUrl: () => '/graphql',
		getAuth: () => ({}),
		fetch: (_, { signal }) => {
			sent += 1;
			return new Promise((_, reject) =>
				signal.addEventListener('abort', () => reject(signal.reason))
			);
		}
	});
	const controller = new AbortController();
	const reason = new DOMException('left', 'AbortError');
	const rejected = assert.rejects(
		transport.query('query { ok }', {}, controller.signal),
		(error) => error === reason
	);
	await new Promise((resolve) => setImmediate(resolve));
	transport.refuseRedirects(true);
	controller.abort(reason);
	await rejected;
	assert.equal(sent, 1);
});
