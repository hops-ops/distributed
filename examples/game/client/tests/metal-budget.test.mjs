import assert from 'node:assert/strict';
import test from 'node:test';
import { checkMetal, distribution } from '../../../../distributed_game_three/benchmarks/metal.mjs';

test('Metal budgets compare the raw p95 even when displayed intervals round to the same value', () => {
	const scene = { architecture: 'metal-3', calls: { beginRenderPass: 2 }, directTriangles: 3 };
	const frames = interval => Array.from({ length: 1080 }, (_, i) => ({ at: i * interval }));
	assert.equal(distribution([16.666]).p95, distribution([16.674]).p95);
	checkMetal(scene, frames(16.666), '16.667');
	assert.throws(() => checkMetal(scene, frames(16.674), '16.67'), /exceeds/);
});
