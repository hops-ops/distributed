import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { createMobpitPures, PIT_WORLD, PIT_RULES } from '../src/generated/mobpit/index.ts';
import { mobFloor, rayCapsule } from '../src/mobpit/ranged-capsule.ts';

const pures = createMobpitPures(readFileSync(new URL('../src/generated/mobpit/wasm/mobpit.wasm', import.meta.url)));
const room = { seed: PIT_WORLD.defaultSeed, x: -1, y: -2 };
const close = (actual, expected) => assert.ok(Math.abs(actual - expected) < 1e-5, `${actual} versus ${expected}`);

test('ranged prediction places a submerged mob on the collision bed', async () => {
	await pures.ready;
	const base = mobFloor(pures, room, 19, 0);
	assert.ok(base < PIT_WORLD.waterLevel);
	const height = PIT_RULES.mobHeights[1];
	const middle = base + height / 2;
	assert.ok(middle < 0);
	assert.equal(rayCapsule([16, 0, middle], [1, 0, 0], 19, 0, 0.5, height, base), 2.5);
	assert.equal(rayCapsule([16, 0, 0.5], [1, 0, 0], 19, 0, 0.5, height, base), undefined);
});

test('pitched shots include both round caps and an origin inside the submerged target', () => {
	const hit = (origin, dir) => rayCapsule(origin, dir, 0, 0, 0.5, 1, -1.2);
	close(hit([0, 0, 1], [0, 0, -1]), 0.7);
	close(hit([0, 0, -3], [0, 0, 1]), 1.3);
	close(hit([-1, 0, 0.1], [1, 0, 0]), 0.6);
	assert.equal(hit([0, 0, -0.9], [1, 0, 0]), 0);
	assert.equal(hit([0, 0, 0.4], [0, 0, 1]), undefined);
});

test('ranged prediction samples the ground under steps and handles absent ground', async () => {
	await pures.ready;
	const { ramps: [ramp], platforms: [platform] } = pures.pitRoom(room);
	for (const { x0, y0, x1, y1, height } of [ramp, platform]) {
		assert.ok(height > 0);
		close(mobFloor(pures, room, (x0 + x1) / 2, (y0 + y1) / 2), 0);
	}
	const rooms = Array.from({ length: 81 }, (_, i) => ({ ...room, x: (i % 9) - 4, y: Math.floor(i / 9) - 4 }));
	const trench = rooms.find((room) => pures.pitRoom(room).holes.length > 0);
	const [hole] = pures.pitRoom(trench).holes;
	const [x, y] = [hole.x0 + 0.5, hole.y0 + 0.5];
	assert.equal(pures.floorPatch({ seed: trench.seed, roomX: trench.x, roomY: trench.y, x, y, radius: 0, rings: 1, segments: 4 })[0], -1000);
	assert.equal(mobFloor(pures, trench, x, y), 0);
	assert.equal(mobFloor(pures, undefined, 19, 0), 0);
	assert.equal(mobFloor({ loaded: () => false, floorPatch: () => assert.fail('pure unavailable') }, room, 19, 0), 0);
});
