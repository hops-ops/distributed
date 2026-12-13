import assert from 'node:assert/strict';
import test from 'node:test';

import { createReplicaDiagnostics } from '../dist/replica/index.js';
import { flush } from './fixtures/game-harness.mjs';
import { scripted as scriptedReplica, Todo, Todos, wireFrame } from './fixtures/replica-todos.mjs';

const GRACE = 30_000;
const rows = (...titles) =>
	titles.map((title, index) => ({ id: `todo-${index + 1}`, title }));
const liveFrame = (position, list, live = {}) =>
	wireFrame({
		operation: 'live:todos',
		position,
		rows: list,
		live: { mode: 'resumable', ...live }
	});

/** A scripted replica whose diagnostics show what its cache holds. */
function scripted(options = {}) {
	const diagnostics = createReplicaDiagnostics();
	const harness = scriptedReplica({ diagnostics, ...options });
	return { ...harness, held: () => held(diagnostics) };
}

/** What the replica holds: records, indexes, optimistic layers, receipts and membership holds. */
function held(diagnostics) {
	const snapshot = diagnostics.snapshot();
	return {
		records: snapshot.records.length,
		indexes: snapshot.indexes.length,
		layers: snapshot.layers.length,
		receipts: snapshot.receipts.length,
		memberships: snapshot.memberships.held + snapshot.memberships.fenced
	};
}

/**
 * A collected operation keeps no protocol position and no record clock: a
 * new watch admits a result older than the one it held before. Within the
 * grace period the same result is rejected as stale.
 */
async function assertForgotten({ replica, fetches }) {
	const watch = replica.watch(Todos, {}, { live: false });
	await flush();
	fetches.at(-1).resolve(wireFrame({ position: '0', revision: '0', rows: rows('older') }));
	await flush();
	assert.deepEqual(watch.get().data.todos, rows('older'), 'older result admitted');
	watch.destroy();
}

/** A second operation over the same model, with its own root index. */
const Archived = Object.freeze({
	...Todos,
	id: 'query:archived',
	document: 'query Archived { archived { id title } }',
	protocol: Object.freeze({ ...Todos.protocol, operation: 'query:archived' }),
	live: undefined,
	roots: Object.freeze([
		Object.freeze({
			...Todos.roots[0],
			responseKey: 'archived',
			field: 'archived',
			dependencies: Object.freeze(['archived'])
		})
	])
});
const archivedFrame = (position, list) => {
	const frame = wireFrame({
		operation: 'query:archived',
		position,
		rows: list,
		snapshotScope: 'snapshot:archived',
		indexScope: 'index:archived'
	});
	return {
		...frame,
		data: { archived: list },
		extensions: {
			distributed: {
				...frame.extensions.distributed,
				snapshot: {
					...frame.extensions.distributed.snapshot,
					records: frame.extensions.distributed.snapshot.records.map(
						(record, index) => ({
							...record,
							path: ['archived', String(index)]
						})
					)
				}
			}
		}
	};
};

/** Watch the list live, admit an HTTP result and live frames, run a command layer. */
async function useTodos({ replica, fetches, subscriptions }) {
	const watch = replica.watch(Todos, {}, { live: true });
	const unsubscribe = watch.subscribe(() => {});
	await flush();
	fetches.at(-1).resolve(wireFrame({ position: '1', rows: rows('one') }));
	await flush();
	const stream = subscriptions.at(-1);
	stream.observer.next(liveFrame('2', rows('one', 'two'), { reset: true }));
	stream.observer.next(liveFrame('3', rows('one', 'two', 'three')));
	replica.createOptimisticLayer('command-1', (writer) => {
		writer.writeRecord(Todo, 'todo-1', { fields: { title: 'optimistic' } });
	});
	assert.equal(watch.get().data.todos[0].title, 'optimistic');
	replica.rejectOptimisticLayer('command-1');
	assert.deepEqual(watch.get().data.todos, rows('one', 'two', 'three'));
	return () => {
		unsubscribe();
		watch.destroy();
	};
}

test('state returns to baseline after the last watch is destroyed and the grace period ends', async () => {
	const harness = scripted();
	const { replica, scheduler, subscriptions, held } = harness;
	const baseline = held();

	const release = await useTodos(harness);
	assert.deepEqual(held(), { records: 3, indexes: 1, layers: 0, receipts: 0, memberships: 0 });

	release();
	assert.equal(subscriptions.at(-1).closed, true, 'the stream closes with the watch');
	assert.equal(held().records, 3, 'the result stays for the grace period');

	await scheduler.advance(GRACE - 1);
	assert.equal(held().records, 3);
	await scheduler.advance(1);
	assert.deepEqual(held(), baseline);
	assert.equal(replica.read(Todos, {}).complete, false);
	assert.deepEqual(held(), baseline, 'a read registers nothing');
	await assertForgotten(harness);
});

test('repeated mount and unmount cycles do not accumulate state', async () => {
	const harness = scripted();
	const baseline = harness.held();
	for (let cycle = 0; cycle < 5; cycle += 1) {
		const release = await useTodos(harness);
		release();
		await harness.scheduler.advance(GRACE);
		assert.deepEqual(harness.held(), baseline, `cycle ${cycle}`);
		assert.equal(
			harness.subscriptions.filter((subscription) => !subscription.closed).length,
			0,
			`cycle ${cycle}: no stream stays open`
		);
	}
	await assertForgotten(harness);
});

test('a remount within the grace period keeps the cached result and restarts nothing early', async () => {
	const harness = scripted();
	const { replica, scheduler, fetches, held } = harness;
	const release = await useTodos(harness);
	release();
	await scheduler.advance(GRACE - 1);

	const watch = replica.watch(Todos, {}, { live: false });
	assert.deepEqual(
		watch.get().data.todos,
		rows('one', 'two', 'three'),
		'the remount renders from the cache'
	);
	await scheduler.advance(GRACE * 2);
	assert.equal(held().records, 3, 'a watched operation is never collected');

	// The grace period starts again from the new last destroy.
	watch.destroy();
	await scheduler.advance(GRACE - 1);
	assert.equal(held().records, 3);
	await scheduler.advance(1);
	assert.deepEqual(held(), { records: 0, indexes: 0, layers: 0, receipts: 0, memberships: 0 });
	for (const fetch of fetches) fetch.resolve(wireFrame({ position: '3' }));
	await flush();
	await assertForgotten(harness);
});

test('collecting one operation keeps the records another operation still lists', async () => {
	const harness = scripted();
	const { replica, scheduler, fetches, held } = harness;
	const archived = replica.watch(Archived, {}, { live: false });
	await flush();
	fetches.at(-1).resolve(
		archivedFrame('1', [{ id: 'todo-1', title: 'one' }])
	);
	await flush();
	assert.equal(archived.get().data.archived[0].title, 'one');
	const alone = held();

	const release = await useTodos(harness);
	assert.equal(held().records, 3);
	release();
	await scheduler.advance(GRACE);

	assert.equal(archived.get().data.archived[0].id, 'todo-1');
	const after = held();
	assert.equal(after.records, 1, 'todo-1 is still listed by the watched operation');
	assert.equal(after.indexes, alone.indexes);
	assert.deepEqual(after, alone);
	archived.destroy();
});

test('a retained operation is held like a watched one until its handle is released', async () => {
	const harness = scripted();
	const { replica, scheduler, held } = harness;
	const baseline = held();
	const hold = replica.retainOperation(Todos, {});
	const release = await useTodos(harness);
	release();
	await scheduler.advance(GRACE * 3);
	assert.equal(held().records, 3);
	assert.equal(replica.dehydrate().payload.cache.records.length, 3);

	hold();
	hold();
	await scheduler.advance(GRACE);
	assert.deepEqual(held(), baseline);
	await assertForgotten(harness);
});

test('a result that arrives during the grace period restarts it', async () => {
	const harness = scripted();
	const { replica, scheduler, held } = harness;
	const baseline = held();
	const release = await useTodos(harness);
	release();
	await scheduler.advance(GRACE - 1);
	// A route seed for a page that is about to mount.
	replica.writeResult(
		Todos,
		{},
		wireFrame({ position: '4', rows: rows('seeded') }),
		'ssr'
	);
	await scheduler.advance(1);
	assert.equal(replica.read(Todos, {}).data.todos[0].title, 'seeded');
	await scheduler.advance(GRACE - 1);
	assert.equal(replica.read(Todos, {}).complete, true, 'the seeded result is still held');
	await scheduler.advance(1);
	assert.deepEqual(held(), baseline);
	await assertForgotten(harness);
});

test('a request still in flight when its operation is collected is aborted and ignored', async () => {
	const harness = scripted();
	const { replica, scheduler, fetches, held } = harness;
	const baseline = held();
	const watch = replica.watch(Todos, {}, { live: false });
	await flush();
	assert.equal(fetches.length, 1);
	watch.destroy();
	await scheduler.advance(GRACE);
	assert.equal(fetches[0].request.signal.aborted, true);
	fetches[0].resolve(wireFrame({ position: '1', rows: rows('late') }));
	await flush();
	assert.deepEqual(held(), baseline);
	assert.equal(replica.read(Todos, {}).complete, false);
});

test('retentionGraceMs: Infinity never collects', async () => {
	const harness = scripted({ retentionGraceMs: Infinity });
	const release = await useTodos(harness);
	release();
	await harness.scheduler.advance(GRACE * 100);
	assert.equal(harness.held().records, 3);
	assert.equal(harness.replica.read(Todos, {}).complete, true);
});
