/**
 * The copy under the server's rows, one key at a time: which of the two is
 * shown, what is marked, and that the confirmed state never learns of it.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { cacheIndexKey, createCacheEngine } from '../dist/internal/cache-engine.js';
import { copyUnder } from '../dist/offline/graph.js';

const LIST = cacheIndexKey({ field: 'todos', arguments: {} });
const metadata = {
	field: 'todos',
	arguments: {},
	coverage: { kind: 'complete' },
	dependencies: ['todos']
};

/** What a page saved: `write` is what the server had told it. */
function stored(saved, write) {
	const engine = createCacheEngine();
	engine.batch(write);
	return { key: `query:${saved}`, saved, cache: engine.extract() };
}

const row = (key, incarnation, revision, fields) => ({ key, incarnation, revision, fields });
const list = (records, revision = '1') => ({
	key: LIST,
	revision,
	records,
	complete: true,
	metadata
});

const copy = [
	stored(2, (writer) => {
		writer.writeRecord(row('a', '1', '3', { title: 'a3' }));
		writer.writeRecord(row('b', '2', '1', { title: 'b2.1' }));
		writer.writeIndex(list(['a', 'b']));
	}),
	stored(1, (writer) => {
		writer.writeRecord(row('a', '1', '2', { title: 'a2', done: 'a2' }));
		writer.writeRecord(row('b', '1', '9', { title: 'b1.9', done: 'b1.9' }));
		writer.writeIndex(list(['a'], '7'));
	})
];

function shown(engine) {
	return engine.read((reader) => ({
		field: (key, name) => {
			const { present, value, stale = false } = reader.field(key, name);
			return present ? [value, stale] : undefined;
		},
		list: () => {
			const index = reader.index(LIST);
			return index && [index.records.join(), index.metadata.staleReason];
		}
	}));
}

test('of the stored queries the latest is shown, column by column', () => {
	for (const queries of [copy, [...copy].reverse()]) {
		const engine = createCacheEngine();
		engine.setUnderlay(copyUnder(queries));
		const { field, list } = shown(engine);
		assert.deepEqual(field('a', 'title'), ['a3', true]);
		assert.deepEqual(field('a', 'done'), ['a2', true]);
		assert.deepEqual(field('b', 'title'), ['b2.1', true]);
		assert.equal(field('b', 'done'), undefined, 'of another life of the row');
		assert.deepEqual(list(), ['a,b', 'offline-copy']);
		// A command finds the lists its prediction changes by these.
		assert.deepEqual(engine.read((reader) => [...reader.indexKeys()]), [LIST]);
	}
});

test('a query that was answered earlier may hold the later state of a row', () => {
	// Another answer changed the row; the query itself was not answered again.
	const queries = [
		stored(1, (writer) => {
			writer.writeRecord(row('a', '1', '5', { title: 'a5', done: 'a5' }));
			writer.writeRecord(row('b', '2', '1', { title: 'b2.1' }));
		}),
		stored(2, (writer) => {
			writer.writeRecord(row('a', '1', '4', { title: 'a4' }));
			writer.writeRecord(row('b', '1', '9', { title: 'b1.9', done: 'b1.9' }));
		})
	];
	const engine = createCacheEngine();
	engine.setUnderlay(copyUnder(queries));
	const { field } = shown(engine);
	assert.deepEqual(field('a', 'title'), ['a5', true]);
	assert.deepEqual(field('b', 'title'), ['b2.1', true]);
	assert.equal(field('b', 'done'), undefined);
});

test('the word of the server wins, and the copy fills in the rest', () => {
	const engine = createCacheEngine();
	engine.setUnderlay(copyUnder(copy));
	engine.batch((writer) => writer.writeRecord(row('a', '1', '1', { title: 'server' })));
	let { field } = shown(engine);
	assert.deepEqual(field('a', 'title'), ['server', false]);
	assert.deepEqual(field('a', 'done'), ['a2', true]);

	engine.batch((writer) => writer.writeRecord(row('a', '2', '1', { title: 'again' })));
	({ field } = shown(engine));
	assert.deepEqual(field('a', 'title'), ['again', false]);
	assert.equal(field('a', 'done'), undefined, 'the row was deleted and created again');

	engine.batch((writer) => writer.tombstoneRecord('b', '2', '2'));
	assert.equal(shown(engine).field('b', 'title'), undefined);
	assert.deepEqual(shown(engine).list(), ['a', 'offline-copy'], 'a deleted row stays in the list');
	engine.createOptimisticLayer('create', (writer) =>
		writer.writeRecord({ key: 'b', fields: { done: 'predicted' } })
	);
	assert.equal(shown(engine).field('b', 'title'), undefined, 'of the life that was deleted');
	engine.rejectOptimisticLayer('create');

	engine.batch((writer) => writer.markIndexStale(LIST, 'graphql-partial-error', '1'));
	assert.deepEqual(shown(engine).list(), ['a', 'offline-copy'], 'a list that failed to load is no word');
	const keys = () => engine.read((reader) => [...reader.indexKeys()]);
	assert.deepEqual(keys(), [LIST]);
	engine.batch((writer) => writer.writeIndex(list([], '2')));
	assert.deepEqual(shown(engine).list(), ['', undefined]);
	assert.deepEqual(keys(), [LIST]);
});

test('the confirmed state never learns of the copy', () => {
	const engine = createCacheEngine();
	const seen = [];
	engine.watch((reader) => reader.field('a', 'title').value, (title) => seen.push(title));
	engine.setUnderlay(copyUnder(copy));
	engine.createOptimisticLayer('edit', (writer) =>
		writer.writeRecord({ key: 'a', fields: { done: 'predicted' } })
	);
	assert.equal(shown(engine).field('a', 'done')[0], 'predicted');
	assert.deepEqual(shown(engine).field('a', 'title'), ['a3', true]);
	assert.equal(engine.readConfirmed((reader) => reader.index(LIST)), undefined);
	const { records, indexes } = engine.extract();
	assert.deepEqual([records, indexes], [[], []]);
	engine.replaceOptimisticLayer('edit', (reader, writer) =>
		writer.writeRecord({ key: 'a', fields: { done: `${reader.field('a', 'title').value}, edited` } })
	);
	assert.equal(shown(engine).field('a', 'done')[0], 'undefined, edited');

	engine.setUnderlay(undefined);
	assert.equal(shown(engine).field('a', 'title'), undefined, 'also under a prediction');
	engine.setUnderlay(copyUnder(copy));
	assert.deepEqual(shown(engine).field('a', 'title'), ['a3', true]);
	engine.rejectOptimisticLayer('edit');

	engine.setUnderlay(undefined);
	assert.equal(shown(engine).list(), undefined);
	engine.setUnderlay(copyUnder(copy));
	engine.restore(createCacheEngine().extract());
	assert.deepEqual(shown(engine).list(), ['a,b', 'offline-copy'], 'another base, the same copy');
	assert.deepEqual(seen, ['a3', undefined, 'a3', undefined, 'a3']);
});

test('a list that the copy has is kept up to date with the predictions over it', () => {
	const engine = createCacheEngine();
	engine.setDerivedIndexReconciler((known, layers) => {
		const index = known.index(LIST);
		if (index === undefined || layers.length === 0) return [];
		const { records, metadata } = index;
		return [
			{ kind: 'write', write: { key: LIST, records: [...records, 'c'], complete: true, metadata } }
		];
	});
	engine.createOptimisticLayer('create', (writer) =>
		writer.writeRecord({ key: 'c', fields: { title: 'predicted' } })
	);
	assert.equal(shown(engine).list(), undefined);
	engine.setUnderlay(copyUnder(copy));
	assert.deepEqual(shown(engine).list(), ['a,b,c', 'offline-copy']);
	engine.setUnderlay(undefined);
	assert.equal(shown(engine).list(), undefined);
});

test('a prediction is computed from the server\'s word and other predictions', () => {
	const engine = createCacheEngine();
	const known = (key) => engine.readPredicted((reader) => reader.record(key)?.fields);
	engine.setUnderlay(copyUnder(copy));
	assert.equal(known('a'), undefined, 'only the copy has it');
	engine.batch((writer) => writer.writeRecord(row('a', '1', '4', { title: 'a4' })));
	assert.deepEqual(shown(engine).field('a', 'done'), ['a2', true]);
	assert.deepEqual({ ...known('a') }, { title: 'a4' });
	engine.createOptimisticLayer('edit', (writer) => {
		writer.writeRecord({ key: 'a', fields: { done: 'predicted' } });
		writer.writeRecord({ key: 'b', fields: { done: 'predicted' }, ifPresent: true });
	});
	assert.deepEqual({ ...known('a') }, { title: 'a4', done: 'predicted' });
	assert.equal(shown(engine).field('b', 'done')[0], 'predicted');
	assert.equal(known('b'), undefined, 'a change to a row only the copy has');
	engine.setUnderlay(undefined);
	assert.deepEqual({ ...known('a') }, { title: 'a4', done: 'predicted' });
});
