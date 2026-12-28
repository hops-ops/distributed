import assert from 'node:assert/strict';
import test from 'node:test';
import { cacheRoomLayouts } from '../src/mobpit/room-layout.ts';

test('room layouts share repeat visits, separate seeds and floors, and evict the least recent room', () => {
	let calls = 0;
	const read = cacheRoomLayouts(at => ({ ...at, call: ++calls }));
	const home = { seed: 1, x: -1, y: 0 };
	const first = read(home);
	assert.equal(read({ ...home }), first);
	assert.notEqual(read({ ...home, seed: 2 }), first);
	assert.notEqual(read({ ...home, y: -1 }), first);
	for (let x = 0; x < 22; x++) read({ ...home, x });
	assert.equal(calls, 25);
	assert.equal(read(home), first);
	read({ ...home, x: 22 });
	assert.equal(read(home), first);
	assert.equal(read({ ...home, seed: 2 }).call, 27);
});

test('a layout requested before Wasm is ready can be retried', () => {
	let ready = false;
	const read = cacheRoomLayouts(() => {
		if (!ready) throw new Error('loading');
		return { open: 1 };
	});
	const at = { seed: 0, x: 0, y: 0 };
	assert.throws(() => read(at), /loading/);
	ready = true;
	assert.equal(read(at).open, 1);
});
