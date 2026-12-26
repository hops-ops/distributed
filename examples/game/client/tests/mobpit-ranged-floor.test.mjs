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

test('ranged prediction samples ramp and platform tops and handles absent ground', async () => {
	await pures.ready;
	const { ramps: [ramp], platforms: [platform] } = pures.pitRoom(room);
	const centre = ({ x0, y0, x1, y1 }) => [(x0 + x1) / 2, (y0 + y1) / 2];
	close(mobFloor(pures, room, ...centre(ramp)), ramp.height / 2);
	close(mobFloor(pures, room, ...centre(platform)), platform.height);
	const trench = { ...room, x: -3, y: 1 };
	assert.equal(pures.floorPatch({ seed: trench.seed, roomX: trench.x, roomY: trench.y, x: 0, y: -13.25, radius: 0, rings: 1, segments: 4 })[0], -1000);
	assert.equal(mobFloor(pures, trench, 0, -13.25), 0);
	assert.equal(mobFloor(pures, undefined, 19, 0), 0);
	assert.equal(mobFloor({ loaded: () => false, floorPatch: () => assert.fail('pure unavailable') }, room, 19, 0), 0);
});
