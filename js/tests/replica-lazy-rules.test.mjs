/**
 * The filter, order and placement rules arrive with the lazily loaded command
 * code. Each story is told twice: to a page that has the rules and the
 * commands from the start, and to one that waits for its command chunk. Once
 * the chunk is there, both must show the same lists; before that, the waiting
 * page must show the lists as the server confirmed them, and no prediction.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedReplica as createClientReplica } from '../dist/replica/distributed-replica/index.js';
import { createDistributedReplica, createReplicaDiagnostics } from '../dist/replica/index.js';
import { createLazyReplicaCommandRuntime } from '../dist/replica/lazy.js';
import {
	commandArtifact,
	commandId,
	commandRuntime,
	eventualResponse,
	projectionObservation
} from './fixtures/replica-commands.mjs';
import { FakeScheduler, flush } from './fixtures/game-harness.mjs';
import {
	Ascending,
	Descending,
	Posted,
	SCOPE,
	listed,
	titled,
	writeList,
	writeTodo
} from './fixtures/replica-lists.mjs';
import { Todo } from './fixtures/replica-todos.mjs';

const ARTIFACT = commandArtifact({ model: Todo });
const STATUS_HASH = `sha256:${'9'.repeat(64)}`;
const HOLD_MS = 30_000;

const unanswered = () => new Promise(() => {});
const accepted = (request) => eventualResponse(request, SCOPE, { model: Todo });

/**
 * The runtime `provideDistributedLazy` binds. Its command chunk is
 * requested by the first command or `preload()`, and `arrive()` or `fail()`
 * settles the request.
 */
function lazyRuntime(replica, respond) {
	const requests = [];
	const chunk = { loads: 0 };
	const runtime = createLazyReplicaCommandRuntime(
		replica,
		{
			dispatch(request) {
				requests.push(request);
				return Promise.resolve().then(() => respond(request));
			},
			status: unanswered
		},
		{
			commands: {
				'record.change': { operationHash: ARTIFACT.operationHash, hasInput: true }
			},
			status: {
				name: 'CommandStatus',
				document: 'query CommandStatus { commandStatus { state } }',
				operationHash: STATUS_HASH,
				protocol: { ...ARTIFACT.protocol, operation: STATUS_HASH }
			}
		},
		() => {
			chunk.loads += 1;
			return new Promise((resolve, reject) => {
				chunk.arrive = async () => {
					resolve({ entries: { 'record.change': ARTIFACT } });
					await runtime.preload();
					await flush();
				};
				chunk.fail = (error) => reject(error);
			});
		}
	);
	return { runtime, requests, run: runtime.commands.record.change, chunk };
}

/** The runtime `provideDistributed` binds: there is no chunk to wait for. */
function eagerRuntime(replica, respond) {
	return {
		...commandRuntime(replica, ARTIFACT, respond),
		chunk: { arrive: flush }
	};
}

function page(lazy, { respond = unanswered } = {}) {
	const scheduler = new FakeScheduler();
	const diagnostics = createReplicaDiagnostics();
	const replica = (lazy ? createClientReplica : createDistributedReplica)({
		scheduler,
		diagnostics,
		transport: { fetch: unanswered }
	});
	const bind = () => (lazy ? lazyRuntime : eagerRuntime)(replica, respond);
	return {
		lazy,
		replica,
		scheduler,
		bind,
		layers: () => diagnostics.snapshot().layers.length,
		...bind()
	};
}

/** Tell `story` to both pages and return the views both ended with. */
async function sameViews(story, options) {
	const views = [];
	for (const waiting of [false, true]) {
		const told = page(waiting, options);
		views.push(await story(told));
		told.runtime.dispose();
	}
	assert.deepEqual(views[1], views[0], 'the page that waited shows the same lists');
	return views[1];
}

function open(replica, list, frame) {
	const release = replica.retainOperation(list, {});
	writeList(replica, list, { position: '1', ids: [], ...frame });
	return release;
}

/** The chunk loads without a command, as `client.preloadCommands()` asks. */
async function preload(runtime, chunk) {
	const loaded = runtime.preload();
	await flush();
	await chunk.arrive();
	await loaded;
}

/** A command whose answer the story does not wait for. */
function send(run, input, n = 1) {
	const sent = run(input, { commandId: commandId(n) });
	sent.catch(() => undefined);
	return sent;
}

test('a query opened before the chunk loads is maintained once it is there', async () => {
	const views = await sameViews(async ({ replica, run, runtime, chunk, lazy }) => {
		open(replica, Ascending, { ids: ['todo-1', 'todo-3'] });
		open(replica, Posted);
		const watch = replica.watch(Ascending, {}, { live: false });
		const emitted = [];
		watch.subscribe(({ data }) => emitted.push(data.todos.map(({ id }) => id)));
		emitted.length = 0;
		assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-3']);

		if (lazy) await preload(runtime, chunk);
		assert.deepEqual(emitted, [], 'the rules alone change no list');

		send(run, { id: 'todo-2', title: 'posted' });
		await flush();
		watch.destroy();
		return [listed(replica, Ascending), listed(replica, Posted), emitted.at(-1)];
	});
	assert.deepEqual(views, [
		['todo-1', 'todo-2', 'todo-3'],
		['todo-2'],
		['todo-1', 'todo-2', 'todo-3']
	]);
});

test('a command issued before the chunk loads predicts nothing until it arrives, then in place', async () => {
	const views = await sameViews(async ({ replica, run, chunk, layers, requests, lazy }) => {
		open(replica, Descending, { ids: ['todo-3', 'todo-1'] });
		open(replica, Posted);
		send(run, { id: 'todo-2', title: 'posted' });
		await flush();
		if (lazy) {
			assert.equal(chunk.loads, 1);
			assert.equal(layers(), 0);
			assert.equal(requests.length, 0, 'nothing was sent that is not shown');
			assert.deepEqual(listed(replica, Descending), ['todo-3', 'todo-1']);
			assert.deepEqual(listed(replica, Posted), []);
		}
		await chunk.arrive();
		assert.equal(layers(), 1);
		assert.equal(requests.length, 1);
		return [listed(replica, Descending), listed(replica, Posted)];
	});
	assert.deepEqual(views, [['todo-3', 'todo-2', 'todo-1'], ['todo-2']]);
});

test('server frames between a command and its chunk are shown, and the prediction applies to them', async () => {
	const views = await sameViews(async ({ replica, run, chunk, lazy }) => {
		open(replica, Ascending, { ids: ['todo-1', 'todo-3'] });
		open(replica, Posted);
		// The command moves todo-1 into the filtered list ...
		send(run, { id: 'todo-1', title: 'posted' });
		await flush();
		// ... while the server renames that row, drops todo-3 and adds todo-2.
		writeList(replica, Ascending, {
			position: '2',
			ids: ['todo-1', 'todo-2'],
			titles: { 'todo-1': 'renamed' },
			live: true
		});
		writeList(replica, Posted, { position: '2', ids: ['todo-2'], live: true });
		if (lazy) {
			assert.deepEqual(titled(replica, Ascending), ['todo-1:renamed', 'todo-2:posted']);
			assert.deepEqual(listed(replica, Posted), ['todo-2']);
		}
		await chunk.arrive();
		return [titled(replica, Ascending), listed(replica, Posted)];
	});
	assert.deepEqual(views, [
		['todo-1:posted', 'todo-2:posted'],
		['todo-1', 'todo-2']
	]);
});

test('queries opened and closed while the chunk loads are the ones maintained', async () => {
	const views = await sameViews(async ({ replica, run, chunk }) => {
		const close = open(replica, Ascending, { ids: ['todo-1'] });
		send(run, { id: 'todo-2', title: 'posted' });
		await flush();
		close();
		open(replica, Posted);
		await chunk.arrive();
		return [listed(replica, Posted), listed(replica, Ascending)];
	});
	assert.deepEqual(views, [['todo-2'], ['todo-1']], 'a closed query is no longer maintained');
});

test('a confirmed command stays listed for its 30 seconds while a later runtime waits for its chunk', async () => {
	const views = await sameViews(
		async ({ replica, scheduler, run, runtime, bind, chunk, layers, lazy }) => {
			open(replica, Ascending, { ids: ['todo-1'] });
			const sent = run({ id: 'todo-2', title: 'posted' }, { commandId: commandId(1) });
			await flush();
			await chunk.arrive();
			const receipt = await sent;
			writeTodo(replica, {
				position: '2',
				observations: [projectionObservation(receipt.metadata, Todo)]
			});
			assert.equal((await receipt.projected).state, 'atomic');
			assert.equal(layers(), 0);

			// The runtime goes; the next one has not loaded its chunk.
			runtime.dispose();
			const next = bind();
			const views = [];
			// The list's own projector is behind the confirmed command.
			writeList(replica, Ascending, { position: '2', ids: ['todo-1'], live: true });
			views.push(listed(replica, Ascending));
			open(replica, Posted);
			writeList(replica, Posted, { position: '2', ids: [], live: true });
			views.push(listed(replica, Posted));
			await scheduler.advance(HOLD_MS - 1);
			views.push(listed(replica, Ascending));
			await scheduler.advance(1);
			views.push(listed(replica, Ascending), listed(replica, Posted));
			if (lazy) assert.equal(next.chunk.loads, 0);
			next.runtime.dispose();
			return views;
		},
		{ respond: accepted }
	);
	assert.deepEqual(views, [
		['todo-1', 'todo-2'],
		['todo-2'],
		['todo-1', 'todo-2'],
		['todo-1'],
		[]
	]);
});

test('a page loaded within those 30 seconds starts from the confirmed lists', async () => {
	const views = await sameViews(
		async ({ lazy, replica, run, chunk }) => {
			open(replica, Ascending, { ids: ['todo-1'] });
			const sent = run({ id: 'todo-2', title: 'posted' }, { commandId: commandId(1) });
			await flush();
			await chunk.arrive();
			const receipt = await sent;
			writeTodo(replica, {
				position: '2',
				observations: [projectionObservation(receipt.metadata, Todo)]
			});
			const next = page(lazy);
			next.replica.retainOperation(Ascending, {});
			assert.equal(next.replica.hydrate(replica.dehydrate(), replica.scope), true);
			const views = [listed(replica, Ascending), listed(next.replica, Ascending)];
			next.runtime.dispose();
			return views;
		},
		{ respond: accepted }
	);
	assert.deepEqual(views, [['todo-1', 'todo-2'], ['todo-1']]);
});

test('a chunk that does not load fails the command, predicts nothing, and is asked for again', async () => {
	const { replica, run, runtime, chunk, layers, requests } = page(true);
	open(replica, Ascending, { ids: ['todo-1'] });
	const failed = run({ id: 'todo-2', title: 'posted' }, { commandId: commandId(1) });
	const seen = assert.rejects(failed, /Failed to fetch dynamically imported module/);
	await flush();
	chunk.fail(new TypeError('Failed to fetch dynamically imported module'));
	await seen;
	assert.equal(layers(), 0);
	assert.equal(requests.length, 0);
	assert.deepEqual(listed(replica, Ascending), ['todo-1']);

	// The page keeps reading: the lists still follow the server.
	writeList(replica, Ascending, { position: '2', ids: ['todo-1', 'todo-3'], live: true });
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-3']);

	send(run, { id: 'todo-2', title: 'posted' }, 2);
	await flush();
	assert.equal(chunk.loads, 2);
	await chunk.arrive();
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2', 'todo-3']);
	assert.deepEqual(
		requests.map((request) => request.commandId),
		[commandId(2)],
		'the failed command is not replayed'
	);
	runtime.dispose();
});

test('the rules outlive the authorization generation they arrived in', async () => {
	const views = await sameViews(async ({ replica, run, runtime, chunk, lazy }) => {
		open(replica, Ascending, { ids: ['todo-1'] });
		if (lazy) await preload(runtime, chunk);
		replica.invalidateAuthorization();
		writeList(replica, Ascending, { position: '1', ids: ['todo-1', 'todo-3'] });
		send(run, { id: 'todo-2', title: 'posted' });
		await flush();
		return [listed(replica, Ascending)];
	});
	assert.deepEqual(views, [['todo-1', 'todo-2', 'todo-3']]);
});

test('a layer made by hand is refused until the rules are there, and changes nothing', async () => {
	const { replica, runtime, chunk, layers } = page(true);
	open(replica, Ascending, { ids: ['todo-1', 'todo-3'] });
	const before = replica.read(Ascending, {});
	const create = () =>
		replica.createOptimisticLayer('by-hand', (writer) =>
			writer.writeRecord(Todo, 'todo-2', { fields: { id: 'todo-2', title: 'posted' } })
		);
	assert.throws(create, /await client\.preloadCommands\(\) first/);
	assert.equal(layers(), 0);
	assert.deepEqual(replica.read(Ascending, {}), before);

	await preload(runtime, chunk);
	create();
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2', 'todo-3']);
	assert.equal(replica.rejectOptimisticLayer('by-hand'), true);
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-3']);
	runtime.dispose();
});

test('a query the rules cannot plan fails the load instead of going unmaintained', async () => {
	const { replica, run, runtime, chunk, layers } = page(true);
	open(replica, Ascending, { ids: ['todo-1'] });
	// The compiler never emits this: a default page beyond the largest one.
	const [root] = Descending.roots;
	const close = replica.retainOperation(
		{
			...Descending,
			roots: [{ ...root, coverage: { kind: 'offset', defaultLimit: 2, maxLimit: 1 } }]
		},
		{}
	);
	await assert.rejects(preload(runtime, chunk), /defaultLimit must not exceed maxLimit/);
	assert.throws(() => replica.createOptimisticLayer('by-hand', () => undefined), /list rules/);

	close();
	await preload(runtime, chunk);
	send(run, { id: 'todo-2', title: 'posted' });
	await flush();
	assert.equal(layers(), 1);
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	runtime.dispose();
});
