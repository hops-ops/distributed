import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { createMobpitPures, PIT_WORLD, WEATHER } from '../src/generated/mobpit/index.ts';
import { arrivalBearing, needsActor, recoveryCamera, roomSkyAt, roomWallPieces, SKY, trenchShafts, visibleTerrain } from '../src/mobpit/presentation.ts';
import { carrySky, weatherModes, weatherPhases } from '../src/mobpit/sky-settings.ts';

test('the recovered camera accepts just the orbit or the orbit plus aim, within the WebGL zoom limits', () => {
	for (const text of ['', '#camera=1,0,', '#camera=1,0,8,5', '#camera=NaN,1,7', '#camera=0,1,7,0,-Infinity', '#other=0,1,8'])
		assert.equal(recoveryCamera(text), undefined);
	assert.deepEqual(recoveryCamera('#camera=0,1.13,3.25'), { alpha: 0, beta: 1.13, radius: 6, aim: undefined });
	assert.deepEqual(recoveryCamera('#camera=-1,1.6,80,-2,0.3'),
		{ alpha: -1, beta: 1.45, radius: 60, aim: { yaw: -2, pitch: 0.3 } });
});

test('the recovery sky follows the displayed sun, keeps public presets and ignores unknown parameters', () => {
	const transfer = (values, hour) => {
		const target = new URLSearchParams();
		carrySky(new URLSearchParams(values), target, hour);
		return Object.fromEntries(target);
	};
	assert.deepEqual(weatherPhases.slice(0, WEATHER.length), WEATHER);
	assert.deepEqual([...weatherPhases].sort(), weatherModes.filter(m => m !== 'live').sort());
	for (const [i, weather] of weatherPhases.entries()) {
		const options = { season: 'winter', weather, hour: '15', flashes: '0' };
		assert.deepEqual(transfer({ ...options, ticket: 'private' }, 7), options);
		assert.deepEqual(roomSkyAt(i, 6), { ...SKY[weather], near: 0 });
	}
	assert.deepEqual(transfer({ hour: '10', rate: '360', weather: 'front' }, 18.25),
		{ hour: '18.25', rate: '360', weather: 'storm' });
	assert.deepEqual(transfer({ hour: '0' }), { hour: '0' });
	for (const value of ['', 'constructor', 'NaN', 'Infinity', '-1', '24', '420']) {
		assert.deepEqual(transfer({ weather: value, hour: value, season: value, rate: value }), {});
	}
});

test('a shared preview bearing points from an off-axis spawn to the chosen opening', () => {
	const h = PIT_WORLD.half;
	for (const [side, dx, dy] of [['north', 0, h], ['south', 0, -h], ['east', h, 0], ['west', -h, 0]]) {
		const x = -5, y = 7, yaw = arrivalBearing(side)(x, y);
		const distance = Math.hypot(dx - x, dy - y);
		assert.ok(Math.abs(x - Math.cos(yaw) * distance - dx) < 1e-8);
		assert.ok(Math.abs(y - Math.sin(yaw) * distance - dy) < 1e-8);
	}
	for (const value of [null, '', 'inland', 'constructor', '__proto__']) assert.equal(arrivalBearing(value), undefined);
});

test('a vehicle behind the eye can illuminate the road even when its occupants are off screen', () => {
	const body = { rx: 20, ry: -60, x: -6, y: 0, z: 0, kind: 'player', dead: false };
	const eye = body.rx * PIT_WORLD.roomSize;
	for (const view of [
		{ visible: (x, _up, _y, radius) => x + radius >= eye },
		{ project: x => new Float64Array(x >= eye ? 2 : 0) }
	]) {
		for (const kind of ['player', 'resident']) {
			const rider = { ...body, kind, drive: 0x80000001, dents: 0xf000 };
			assert.equal(needsActor(view, rider), true);
			assert.equal(needsActor(view, { ...rider, dead: true }), false);
			assert.equal(needsActor(view, { ...rider, drive: 0 }), false);
			assert.equal(needsActor(view, { ...rider, drive: 0x80000000 }), false);
		}
		assert.equal(needsActor(view, body), false);
		assert.equal(needsActor(view, { ...body, kind: 'mob', teleRadius: 7 }), true);
	}
});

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
		const edges = { west: [], east: [], south: [], north: [] };
		let minX = Infinity,
			maxX = -Infinity,
			minY = Infinity,
			maxY = -Infinity;
		for (let i = 0; i < mesh.positions.length; i += 3) {
			const [px, up, py] = mesh.positions.slice(i, i + 3);
			assert.ok(Math.abs(px) <= PIT_WORLD.half && Math.abs(py) <= PIT_WORLD.half);
			if (px === -PIT_WORLD.half) edges.west.push([py, up]);
			if (px === PIT_WORLD.half) edges.east.push([py, up]);
			if (py === -PIT_WORLD.half) edges.south.push([px, up]);
			if (py === PIT_WORLD.half) edges.north.push([px, up]);
			minX = Math.min(minX, px + x * PIT_WORLD.roomSize);
			maxX = Math.max(maxX, px + x * PIT_WORLD.roomSize);
			minY = Math.min(minY, py + y * PIT_WORLD.roomSize);
			maxY = Math.max(maxY, py + y * PIT_WORLD.roomSize);
		}
		assert.ok(mesh.uvs.every((uv) => uv >= 0 && uv <= 1));
		assert.ok(mesh.indices.length > 0);
		return { minX, maxX, minY, maxY, edges };
	});
	assert.equal(meshes[0].maxX, meshes[1].minX, 'east seam');
	assert.equal(meshes[0].maxY, meshes[2].minY, 'north seam');
	const { east, north } = meshes[0].edges;
	assert.deepEqual(east, meshes[1].edges.west, 'east edge agrees at every vertex');
	assert.deepEqual(north, meshes[2].edges.south, 'north edge agrees at every vertex');
	assert.ok([...east, ...north].some(([, up]) => up < PIT_WORLD.waterLevel), 'a submerged edge exercises the basin seam');
});

test('trench faces meet every terrain rim segment and close only below the fall floor', async () => {
	const pures = createMobpitPures(readFileSync(new URL('../src/generated/mobpit/wasm/mobpit.wasm', import.meta.url)));
	await pures.ready;
	for (const [x, y] of [[-8, 0], [-1, 5]]) {
		const at = { seed: PIT_WORLD.defaultSeed, x, y };
		const terrain = pures.terrain(at);
		const { holes } = pures.pitRoom(at);
		const { positions, indices, colors } = trenchShafts(terrain, holes);
		assert.ok(holes.length && indices.length);
		assert.equal(colors.length, positions.length / 3 * 4);
		const vertex = (i) => positions.slice(i * 3, i * 3 + 3);
		const edge = (a, b) => [a.join(','), b.join(',')].sort().join('|');
		const edges = new Set();
		let bottoms = 0;
		for (let i = 0; i < indices.length; i += 3) {
			const [a, b, c] = indices.slice(i, i + 3).map(vertex);
			// Left-handed face normal = (c - a) × (b - a).
			const u = c.map((v, k) => v - a[k]);
			const v = b.map((v, k) => v - a[k]);
			const normal = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
			const h = holes.find(h => [a, b, c].every(([x, , y]) => x >= h.x0 && x <= h.x1 && y >= h.y0 && y <= h.y1));
			assert.ok(h, 'nothing outside the trench footprint');
			if ([a, b, c].every(p => p[1] === -4)) {
				assert.ok(normal[1] > 0, 'bottom faces upward');
				bottoms++;
			} else {
				assert.ok([h.x0, h.x1].some(x => [a, b, c].every(p => p[0] === x)) ||
					[h.y0, h.y1].some(y => [a, b, c].every(p => p[2] === y)), 'no surface over the opening');
				assert.ok(normal[0] * ((h.x0 + h.x1) / 2 - a[0]) + normal[2] * ((h.y0 + h.y1) / 2 - a[2]) > 0, 'wall faces inward');
			}
			edges.add(edge(a, b));
			edges.add(edge(b, c));
			edges.add(edge(c, a));
		}
		assert.equal(bottoms, holes.length * 2);
		assert.ok(positions.some((v, i) => i % 3 === 1 && v > 1), 'raised rim');
		const sample = (x, y) => [x, terrain.heights[(y - terrain.minY) / terrain.cell * terrain.nx + (x - terrain.minX) / terrain.cell], y];
		for (const h of holes) {
			for (const y of [h.y0, h.y1]) {
				for (let x = h.x0; x < h.x1; x += terrain.cell) assert.ok(edges.has(edge(sample(x, y), sample(x + terrain.cell, y))));
			}
			for (const x of [h.x0, h.x1]) {
				for (let y = h.y0; y < h.y1; y += terrain.cell) assert.ok(edges.has(edge(sample(x, y), sample(x, y + terrain.cell))));
			}
		}
	}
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
	const pures = createMobpitPures();
	await pures.ready;
	// The same strips are needed on a walled ford, an open coast and
	// a fully offshore room. All four sides support transfers.
	for (const [x, y, open] of [[22, -16, 0], [23, -6, 11], [6, 9, 15]]) {
		const at = { seed: 186474221, x, y };
		assert.equal(pures.pitRoom(at).open, open);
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
	}
});
