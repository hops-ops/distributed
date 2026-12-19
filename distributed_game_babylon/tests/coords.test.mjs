import assert from 'node:assert/strict';
import test from 'node:test';

import { fromWorld, toWorld } from '../src/coords.ts';

test('toWorld maps the game floor to Babylon Y-up', () => {
	const v = toWorld(3, 5, 1.5);
	assert.equal(v.x, 3);
	assert.equal(v.y, 1.5);
	assert.equal(v.z, 5);
	assert.deepEqual(fromWorld(v), { x: 3, y: 5, height: 1.5 });
});

test('toWorld defaults height to the floor', () => {
	const v = toWorld(-2, 4);
	assert.equal(v.y, 0);
	assert.equal(v.z, 4);
});
