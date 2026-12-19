import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { createMobpitPures, PIT_WORLD } from '../src/generated/mobpit/index.ts';
import { visibleTerrain } from '../src/mobpit/presentation.ts';

test('drawn room floors meet at the boundary without overlapping the simulation passages', async () => {
	const pures = createMobpitPures(readFileSync(new URL('../src/generated/mobpit/wasm/mobpit.wasm', import.meta.url)));
	await pures.ready;
	const meshes = [
		[0, 0],
		[1, 0],
		[0, 1]
	].map(([x, y]) => {
		const terrain = pures.terrain({ seed: PIT_WORLD.defaultSeed, x, y });
		assert.ok(terrain.minX < -PIT_WORLD.half, 'simulation retains the passage');
		const mesh = visibleTerrain(terrain);
		let minX = Infinity,
			maxX = -Infinity,
			minY = Infinity,
			maxY = -Infinity;
		for (let i = 0; i < mesh.positions.length; i += 3) {
			const [px, up, py] = mesh.positions.slice(i, i + 3);
			assert.ok(Math.abs(px) <= PIT_WORLD.half && Math.abs(py) <= PIT_WORLD.half);
			if (Math.abs(px) === PIT_WORLD.half || Math.abs(py) === PIT_WORLD.half) assert.equal(Math.abs(up), 0, 'flat seam');
			minX = Math.min(minX, px + x * PIT_WORLD.roomSize);
			maxX = Math.max(maxX, px + x * PIT_WORLD.roomSize);
			minY = Math.min(minY, py + y * PIT_WORLD.roomSize);
			maxY = Math.max(maxY, py + y * PIT_WORLD.roomSize);
		}
		assert.ok(mesh.uvs.every((uv) => uv >= 0 && uv <= 1));
		assert.ok(mesh.indices.length > 0);
		return { minX, maxX, minY, maxY };
	});
	assert.equal(meshes[0].maxX, meshes[1].minX, 'east seam');
	assert.equal(meshes[0].maxY, meshes[2].minY, 'north seam');
});
