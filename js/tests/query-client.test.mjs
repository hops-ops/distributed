import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { setImmediate as tick } from 'node:timers/promises';
import {
	createQueryClient,
	createQueryTransport,
	executeQuery,
	QueryError
} from '@hops-ops/distributed/query';
import { createQueryLoad, watchQueryIsland } from '@hops-ops/distributed/query/sveltekit';
import {
	defineDistributedBoundaryBinding,
	defineDistributedBoundaryOperation
} from '@hops-ops/distributed/sveltekit';
import { GraphqlHttpError } from '@hops-ops/distributed';
import { TodosArtifact } from './fixtures/adapter-conformance.mjs';

const operation = JSON.parse(
	readFileSync(
		new URL('../../distributed_cli/tests/fixtures/runtime-bridge-operation.json', import.meta.url),
		'utf8'
	)
);
const variables = { id: 7, tenantId: 'alpha' };
const scope = 'account-generation-1';
const answer = (title) => ({
	data: {
		todo: {
			id: '7',
			title,
			_distributed_tenantId: 'alpha',
			_distributed_typename: 'todo'
		}
	}
});

function client(t, transport, options = {}) {
	const value = createQueryClient({ scope, transport, ...options });
	t.after(() => value.dispose());
	return value;
}

test('ordinary HTTP uses the generated role, canonical inputs and public fields only', async () => {
	let requests = 0;
	const transport = createQueryTransport({
		url: '/query',
		getAuth: () => ({ accessToken: 'token' }),
		fetch: async (url, init) => {
			requests++;
			assert.equal(url, '/query');
			assert.equal(new Headers(init.headers).get('authorization'), 'Bearer token');
			assert.deepEqual(JSON.parse(init.body), {
				query: operation.document,
				variables: { id: '7', tenantId: 'alpha' },
				extensions: {
					distributed: {
						client: {
							surface: operation.protocol.surface,
							schemaHash: operation.protocol.schemaHash
						}
					}
				}
			});
			return Response.json(answer('first'));
		}
	});
	const data = await executeQuery(transport, operation, variables);
	assert.deepEqual(data, { todo: { id: '7', title: 'first' } });
	assert.ok(Object.isFrozen(data.todo));
	await assert.rejects(executeQuery(transport, operation, {}), /required/);
	await assert.rejects(executeQuery(transport, operation, variables, AbortSignal.abort()), {
		name: 'AbortError'
	});
	assert.equal(requests, 1);
});

test('aliases, embedded results, nullable objects and lists retain their declared shape', async () => {
	const root = TodosArtifact.roots[0];
	const branch = {
		...root,
		kind: 'branch',
		semantic: 'aggregate_nodes',
		responseKey: 'items'
	};
	const nested = {
		...TodosArtifact,
		roots: [
			{
				...root,
				selection: {
					typename: 'Group',
					storage: { kind: 'embedded' },
					members: [branch, { ...branch, responseKey: 'best', cardinality: 'one', nullable: true }]
				}
			}
		]
	};
	const items = [{ id: '1', title: 'todo', status: 'active' }];
	const data = await executeQuery(
		async () => ({
			data: { todos: [{ items, best: null, extra: true }] }
		}),
		nested,
		{}
	);
	assert.deepEqual(data, { todos: [{ items, best: null }] });
	await assert.rejects(
		executeQuery(async () => ({ data: { todos: [{ items: [] }] } }), nested, {}),
		/Incomplete/
	);
});

test('partial and refused results never populate the cache', async (t) => {
	const replies = [
		Response.json({ ...answer('partial'), errors: [{ message: 'denied' }] }),
		Response.json({ error: 'expired' }, { status: 401 }),
		Response.json(answer('complete'))
	];
	const c = client(t, createQueryTransport({ url: '/', fetch: async () => replies.shift() }));
	await assert.rejects(c.query(operation, variables), QueryError);
	await assert.rejects(c.query(operation, variables), GraphqlHttpError);
	assert.equal((await c.query(operation, variables)).todo.title, 'complete');
});

test('prefetch, query and Svelte subscribers share a flight across equivalent variables', async (t) => {
	let count = 0;
	const c = client(t, async () => answer(String(++count)));
	const pending = c.prefetch(operation, variables);
	const watch = c.watch(operation, { tenantId: 'alpha', id: '7' });
	const snapshots = [];
	const unsubscribe = watch.subscribe((state) => snapshots.push(state));
	const data = await c.query(operation, variables);
	await pending;
	assert.equal(snapshots[0].loading, true);
	assert.equal(snapshots.at(-1).data, data);
	assert.equal(count, 1);
	const other = { ...variables, id: 8 };
	await c.query(operation, other);
	c.invalidate(operation, variables);
	await tick();
	assert.equal(snapshots.at(-1).data.todo.title, '3');
	assert.equal((await c.query(operation, other)).todo.title, '2');
	unsubscribe();
	c.invalidate(operation);
	await tick();
	assert.equal(count, 3);
	assert.equal((await watch.refresh()).todo.title, '4');
});

test('invalidating an in-flight read fences late answers even if transport ignores cancellation', async (t) => {
	const requests = [];
	const c = client(t, ({ signal }) => new Promise((resolve) => requests.push({ resolve, signal })));
	const states = [];
	const watch = c.watch(operation, variables);
	const stop = watch.subscribe((state) => states.push(state));
	await tick();
	c.invalidate();
	await tick();
	assert.equal(requests[0].signal.aborted, true);
	requests[1].resolve(answer('new'));
	await tick();
	requests[0].resolve(answer('old'));
	await tick();
	assert.deepEqual(
		states.filter((s) => s.data).map((s) => s.data.todo.title),
		['new']
	);
	const pending = watch.refresh();
	await tick();
	c.dispose();
	assert.equal(states.at(-1).data, undefined);
	requests[2].resolve(answer('after logout'));
	await assert.rejects(pending, { name: 'AbortError' });
	await assert.rejects(c.query(operation, variables), /disposed/);
	stop();
});

test('stale snapshots revalidate on subscribe and unused results expire', async (t) => {
	let count = 0;
	const c = client(t, async () => answer(String(++count)), { staleTimeMs: 0 });
	await c.prefetch(operation, variables);
	const states = [];
	const stop = c.watch(operation, variables).subscribe((state) => states.push(state));
	assert.equal(states[0].loading, true);
	assert.equal(states[0].data.todo.title, '1');
	await tick();
	assert.equal(states.at(-1).data.todo.title, '2');
	stop();
	const ephemeral = client(t, async () => answer(String(++count)), { retentionMs: 0 });
	await ephemeral.query(operation, variables);
	await new Promise((resolve) => setTimeout(resolve, 5));
	assert.equal((await ephemeral.query(operation, variables)).todo.title, '4');
});

function boundary(route, kind = 'page') {
	return defineDistributedBoundaryOperation(
		{ route, kind, operation: 'Todo', discovery: 'component' },
		operation,
		defineDistributedBoundaryBinding(operation, {
			id: { kind: 'route_param', name: 'id' },
			tenantId: { kind: 'trusted_session', path: ['tenant'] }
		})
	);
}
const event = {
	route: { id: '/todos/[id]' },
	params: { id: '7' },
	locals: { tenant: 'alpha' }
};

test('SSR deduplicates promoted islands per request and seeds only a matching cold client', async (t) => {
	let calls = 0;
	const load = createQueryLoad({
		boundaries: [boundary('/todos', 'layout'), boundary('/todos/[id]')],
		async prepare({ locals }) {
			return {
				session: locals,
				scope: locals.tenant,
				transport: async (request) => {
					calls++;
					return answer(request.variables.tenantId);
				}
			};
		}
	});
	const [a, b] = await Promise.all([load(event), load({ ...event, locals: { tenant: 'beta' } })]);
	assert.equal(calls, 2);
	assert.equal(b.queries.results[0][1].todo.title, 'beta');
	assert.equal(JSON.stringify(a).includes('_distributed'), false);
	const seed = JSON.parse(JSON.stringify(a.queries));
	const c = client(t, async () => assert.fail('duplicate hydration read'), {
		seed,
		scope: 'alpha'
	});
	const states = [];
	c.invalidate(operation, { ...variables, id: 8 });
	const store = watchQueryIsland(c, boundary('/todos/[id]'), {
		params: event.params,
		search: {},
		props: {},
		session: event.locals
	});
	const stop = store.subscribe((state) => states.push(state));
	assert.equal(states[0].data.todo.title, 'alpha');
	assert.equal(states[0].loading, false);
	stop();
	const other = client(t, async () => answer('fresh'), { seed, scope: 'other' });
	assert.equal((await other.query(operation, variables)).todo.title, 'fresh');
	assert.deepEqual((await load({ ...event, route: { id: '/other' } })).queries.results, []);
});

test('SSR abort interrupts even an uncooperative transport', async () => {
	const controller = new AbortController();
	const load = createQueryLoad({
		boundaries: [boundary('/todos/[id]')],
		async prepare() {
			return { scope, session: event.locals, transport: () => new Promise(() => {}) };
		}
	});
	const pending = load({ ...event, request: { signal: controller.signal } });
	await tick();
	controller.abort();
	await assert.rejects(pending, { name: 'AbortError' });
});

test('a store discards stale data on refusal and can recover via explicit refresh', async (t) => {
	const responses = [answer('ok'), { errors: [{ message: 'expired' }] }, answer('again')];
	const c = client(t, async () => responses.shift());
	const store = c.watch(operation, variables);
	const states = [];
	const stop = store.subscribe((value) => states.push(value));
	await tick();
	assert.equal(states.at(-1).data.todo.title, 'ok');
	await assert.rejects(store.refresh(), QueryError);
	assert.equal(states.at(-1).data, undefined);
	assert.equal(states.at(-1).error.message, 'expired');
	await store.refresh();
	assert.equal(states.at(-1).data.todo.title, 'again');
	stop();
});

test('freshness and invalidation are independent across schema generations', async (t) => {
	const newer = { ...operation, protocol: { ...operation.protocol, schemaHash: 'new-schema' } };
	let reads = 0;
	const c = client(t, async () => answer(String(++reads)));
	await c.prefetch(operation, variables);
	await c.prefetch(newer, variables);
	c.invalidate(operation);
	assert.equal((await c.query(newer, variables)).todo.title, '2');
	assert.equal((await c.query(operation, variables)).todo.title, '3');
});

test('a failed island cancels its peers and returns no partial server seed', async () => {
	let peer;
	const other = {
		...operation,
		id: 'peer',
		protocol: { ...operation.protocol, operation: 'peer' }
	};
	const original = boundary('/todos/[id]');
	const load = createQueryLoad({
		boundaries: [
			original,
			defineDistributedBoundaryOperation(
				{ ...original.plan, operation: 'Other' },
				other,
				defineDistributedBoundaryBinding(other, original.binding.sources)
			)
		],
		async prepare() {
			return {
				session: event.locals,
				scope,
				transport: async ({ signal }) => {
					if (peer) return { errors: [{ message: 'denied' }] };
					peer = signal;
					return new Promise(() => {});
				}
			};
		}
	});
	await assert.rejects(load(event), QueryError);
	assert.equal(peer.aborted, true);
});

test('throwing subscribers cannot break delivery or disposal for others', async (t) => {
	const errors = [];
	const c = client(t, async () => answer('done'), { onObserverError: (e) => errors.push(e) });
	const watch = c.watch(operation, variables);
	watch.subscribe(() => {
		throw new Error('broken');
	});
	const received = [];
	watch.subscribe((state) => received.push(state));
	await tick();
	c.dispose();
	assert.equal(received[1].data.todo.title, 'done');
	assert.equal(received.at(-1).data, undefined);
	assert.equal(errors.length, 3);
});
