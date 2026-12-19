import assert from 'node:assert/strict';
import test from 'node:test';

import { DEFAULT_LOD_AT, DEFAULT_LOD_BAND, lodLevel } from '../src/lod.ts';

test('lodLevel stays put inside the hysteresis band', () => {
	const near = DEFAULT_LOD_AT[0];
	assert.equal(lodLevel(0, near, 3), 0);
	assert.equal(lodLevel(0, near * (1 + DEFAULT_LOD_BAND) - 0.01, 3), 0);
	assert.equal(lodLevel(1, near * (1 - DEFAULT_LOD_BAND) + 0.01, 3), 1);
});

test('lodLevel steps coarser past the outer band and finer inside the inner band', () => {
	const near = DEFAULT_LOD_AT[0];
	const far = DEFAULT_LOD_AT[1];
	assert.equal(lodLevel(0, near * (1 + DEFAULT_LOD_BAND) + 0.01, 3), 1);
	assert.equal(lodLevel(1, far * (1 + DEFAULT_LOD_BAND) + 0.01, 3), 2);
	assert.equal(lodLevel(2, far * (1 - DEFAULT_LOD_BAND) - 0.01, 3), 1);
	assert.equal(lodLevel(1, near * (1 - DEFAULT_LOD_BAND) - 0.01, 3), 0);
});

test('lodLevel can jump two levels when the camera teleports', () => {
	assert.equal(lodLevel(0, 100, 3), 2);
	assert.equal(lodLevel(2, 0, 3), 0);
});
