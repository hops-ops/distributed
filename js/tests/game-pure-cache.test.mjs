import assert from 'node:assert/strict';
import { test } from 'node:test';
import { PersistentPureCache, contentHash, pureCacheKey, pureCacheSlot } from '../dist/game/preparation.js';

function store(overrides = {}) {
	const records = new Map();
	return {
		records,
		store: {
			async read(slot) { return records.get(slot); },
			async write(slot, value) { records.set(slot, structuredClone(value)); },
			close() {}, ...overrides
		}
	};
}
function make(storage, options = {}) {
	// The default limit is 60 ms of real time. Only the test of the limit keeps
	// a short one: a busy machine must not decide the others.
	return new PersistentPureCache({ identity: () => 'revision', slots: 1, maxBytes: 4, timeout: 60_000, open: async () => storage.store,
		encode: value => new Uint32Array([value]).buffer,
		decode: bytes => bytes.byteLength === 4 ? new Uint32Array(bytes)[0] : undefined,
		...options });
}
function reported(storage, options = {}) {
	let complete;
	const written = new Promise(resolve => complete = resolve);
	return { written, cache: make(storage, { report: complete, ...options }) };
}

test('cache checks exact revision/input and slot collisions are ordinary misses', async () => {
	const db = store();
	const first = reported(db);
	assert.equal(await first.cache.get('original', true, () => 7), 7);
	await first.written;
	assert.equal(db.records.size, 1);
	const second = make(db);
	assert.equal(await second.get('original', true, () => assert.fail('cache missed')), 7);
	assert.equal(second.stats.hits, 1);
	const collision = reported(db);
	assert.equal(await collision.cache.get('other', true, () => 8), 8);
	await collision.written;
	assert.equal(collision.cache.stats.misses, 1);
	assert.equal(collision.cache.stats.corrupt, 0);
	const revision = reported(db, { identity: () => 'changed' });
	assert.equal(await revision.cache.get('other', true, () => 9), 9);
	await revision.written;
	assert.equal(revision.cache.stats.hits, 0);
	assert.equal(db.records.size, 1);
	assert.notEqual(pureCacheKey('a:b', 'c'), pureCacheKey('a', 'b:c'));
	assert.equal(pureCacheKey(undefined, 'input'), undefined);
	assert.equal(pureCacheKey('revision', 'x'.repeat(5000)), undefined);
	assert.ok(pureCacheSlot('key', 4) >= 0 && pureCacheSlot('key', 4) < 4);
});

test('checksum binds record bytes and key; malformed payloads are regenerated', async () => {
	const db = store();
	const first = reported(db);
	await first.cache.get('input', true, () => 1);
	await first.written;
	const good = structuredClone(db.records.get(0));
	for (const damaged of [
		{ ...good, bytes: new Uint32Array([2]).buffer },
		{ ...good, bytes: new ArrayBuffer(500) },
		{ ...good, bytes: 'invalid' },
		{ ...good, key: pureCacheKey('revision', 'input2') },
	]) {
		db.records.set(0, damaged);
		const cache = reported(db);
		const input = damaged.key === good.key ? 'input' : 'input2';
		assert.equal(await cache.cache.get(input, true, () => 3), 3);
		assert.equal(cache.cache.stats.corrupt, 1);
		await cache.written;
	}
	const invalidBytes = new Uint8Array([1]);
	const prefix = new TextEncoder().encode(good.key);
	const combined = new Uint8Array(prefix.length + 2);
	combined.set(prefix);
	combined.set(invalidBytes, prefix.length + 1);
	db.records.set(0, { key: good.key, bytes: invalidBytes.buffer, checksum: await contentHash(combined.buffer) });
	const invalid = reported(db);
	assert.equal(await invalid.cache.get('input', true, () => 4), 4);
	assert.equal(invalid.cache.stats.corrupt, 1);
	await invalid.written;
});

test('unavailable identity, denied storage, deadline and disposal fall back to generation', async () => {
	let opens = 0;
	const unavailable = make(store(), { identity: () => undefined, open: () => assert.fail('unexpected storage open') });
	assert.equal(await unavailable.get('input', true, () => 1), 1);
	assert.equal(await unavailable.get('input', false, () => 2), 2);
	assert.deepEqual([unavailable.stats.fallbacks, unavailable.stats.bypasses], [1, 1]);
	const denied = make(store(), { open: async () => { opens++; throw Error('denied'); } });
	assert.equal(await denied.get('input', true, () => 3), 3);
	assert.equal(await denied.get('input', true, () => 4), 4);
	assert.equal(opens, 1);
	assert.equal(denied.stats.fallbacks, 2);
	let resolveOpen;
	let closed = 0;
	const slow = make(store(), { timeout: 5, open: () => new Promise(resolve => resolveOpen = resolve) });
	assert.equal(await slow.get('input', true, () => 5), 5);
	resolveOpen(store({ close() { closed++; } }).store);
	await new Promise(resolve => setImmediate(resolve));
	assert.equal(closed, 1);
	assert.equal(await slow.get('input', true, () => 6), 6);
	denied.dispose();
	await assert.rejects(denied.get('input', true, () => { throw Error('generation failure'); }), /generation failure/);
});

test('cache writes are bounded in size and concurrency and quota failures disable storage', async () => {
	const oversized = reported(store(), { encode: () => new ArrayBuffer(5) });
	assert.equal(await oversized.cache.get('input', true, () => 9), 9);
	await oversized.written;
	assert.equal(oversized.cache.stats.writes, 0);
	let failWrite;
	let reportStarted;
	const started = new Promise(resolve => reportStarted = resolve);
	let writes = 0;
	const db = store({ write() { writes++; reportStarted(); return new Promise((_, reject) => failWrite = reject); } });
	const cache = reported(db);
	assert.equal(await cache.cache.get('input', true, () => 7), 7);
	await started;
	assert.equal(await cache.cache.get('other', true, () => 8), 8);
	assert.equal(writes, 1);
	failWrite(Error('quota exceeded'));
	await cache.written;
	assert.equal(cache.cache.stats.writeFailures, 1);
	assert.equal(await cache.cache.get('input', true, () => 10), 10);
	assert.equal(cache.cache.stats.fallbacks, 1);
});
