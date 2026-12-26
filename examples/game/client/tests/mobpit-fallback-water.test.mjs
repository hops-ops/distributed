import assert from 'node:assert/strict';
import test from 'node:test';
import { WaterWalker } from '../src/mobpit/fallback-water.ts';

const half = 20;
const sample = (room, x, y, depth = 0.42, lift = 0) => ({ room, x, y, depth, lift });

test('local gait carries stride and momentum across room seams and phase wrap', () => {
	for (const [before, after, delta] of [
		[sample([-1, 0], 19.75, 0), sample([0, 0], -19.8, 0), [1, 0]],
		[sample([0, 31], 0, 19.75), sample([0, 32], 0, -19.8), [0, 1]],
		[sample([0, 0], 0, -19.75), sample([0, -1], 0, 19.8), [0, -1]]
	]) {
		const gait = new WaterWalker();
		assert.equal(gait.observe(before, 0, half), undefined);
		const foot = gait.observe(after, 0.2, half);
		assert.ok(foot);
		assert.ok(Math.abs(foot.vx - delta[0] * 2.25) < 1e-6);
		assert.ok(Math.abs(foot.vy - delta[1] * 2.25) < 1e-6);
		assert.ok(foot.x >= 0 && foot.x < 1280 && foot.y >= 0 && foot.y < 1280);
	}
});

test('dry ground, idle samples, teleport and discarded samples create no impacts; wet landings do', () => {
	const gait = new WaterWalker();
	const at = (x, t, depth, lift) => gait.observe(sample([0, 0], x, 0, depth, lift), t, half);
	assert.equal(at(0, 0, 0.42, 0), undefined);
	assert.equal(at(0.5, 0.1, -0.1, 0), undefined);
	assert.equal(at(1, 0.2, 0.42, 0.6), undefined);
	assert.ok(at(1, 0.3, 0.42, 0));
	for (let i = 4; i < 20; i++) assert.equal(at(1, i / 10, 0.42, 0), undefined);
	assert.equal(at(10, 2, 0.42, 0), undefined);
	assert.equal(gait.observe(sample([32, 0], 10, 0), 2.1, half), undefined);
	assert.equal(gait.observe(undefined, 2.2, half), undefined);
	assert.equal(at(0, 2.3, 0.42, 0), undefined);
	assert.equal(at(0.5, 3.0, 0.42, 0), undefined);
});
