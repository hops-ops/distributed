import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { createMobpitPures, PIT_WORLD } from '../src/generated/mobpit/index.ts';
import { roomWallPieces, visibleTerrain } from '../src/mobpit/presentation.ts';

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

test('adjacent wall and corner post footprints meet without overlapping', () => {
	const pieces = [0, 1].flatMap((rx) =>
		[0, 1].flatMap((ry) =>
			roomWallPieces(0).map((p) => ({
				...p,
				x: p.x + rx * PIT_WORLD.roomSize,
				y: p.y + ry * PIT_WORLD.roomSize
			}))
		)
	);
	for (const [i, a] of pieces.entries()) {
		for (const b of pieces.slice(i + 1)) {
			const x = (a.width + b.width) / 2 - Math.abs(a.x - b.x);
			const y = (a.depth + b.depth) / 2 - Math.abs(a.y - b.y);
			assert.ok(x <= 1e-8 || y <= 1e-8, `overlapping faces at ${a.x},${a.y} and ${b.x},${b.y}`);
		}
	}
	for (const dx of [-1, 1]) {
		for (const dy of [-1, 1]) {
			const x = PIT_WORLD.half + (dx * PIT_WORLD.wallThickness) / 2;
			const y = PIT_WORLD.half + (dy * PIT_WORLD.wallThickness) / 2;
			assert.equal(
				pieces.filter((p) => Math.abs(p.x - x) < p.width / 2 && Math.abs(p.y - y) < p.depth / 2).length,
				1,
				'one post per corner quadrant'
			);
		}
	}
	assert.equal(roomWallPieces(15).length, 4, 'posts remain between open sides');
});

test('one five-room strip for each possible doorway, keyed by seed and signed coordinates', async () => {
	const { nextRooms } = await import('../src/mobpit/room-preparation.ts');
	const at = { seed: 186474221, x: 23, y: -6 };
	const pures = createMobpitPures();
	await pures.ready;
	assert.equal(pures.pitRoom(at).open, 0, 'even rooms with four walls have four central doorways');
	const jobs = nextRooms(at, 2);
	assert.equal(jobs.length, 20);
	assert.equal(new Set(jobs.map(({ key }) => key)).size, 20);
	for (const [dx, dy] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
		const strip = jobs.filter(({ job }) => dx * (job.x - at.x) + dy * (job.y - at.y) === 3);
		assert.equal(strip.length, 5);
		assert.equal(strip.filter(j => j.priority() === 0).length, 1);
	}
	const other = new Set(nextRooms({ ...at, seed: at.seed + 1 }, 2).map(j => j.key));
	assert.ok(jobs.every(({ key }) => !other.has(key)));
});
