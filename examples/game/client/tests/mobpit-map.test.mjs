import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { createMobpitPures, PIT_WORLD } from '../src/generated/mobpit/index.ts';
import { atlasName, chartRoom, rasterTopography, surveyPoint, surveyableRoom, MAP_TILE_SIZE } from '../src/mobpit/map-topography.ts';
import { floorAt, parkedRides, rideNear } from '../src/mobpit/map-city.ts';
import { guestCityTravel, marketBearing } from '../src/mobpit/coppercross.ts';
import { TerrainMap } from '../src/mobpit/map-tiles.ts';
import { cutProfileAt, drawPassage, nearestPassage, passageProfile } from '../src/mobpit/map-passage.ts';

test('the guest map can leave a practice site without losing the named character or camera options', () => {
	const { market, entrance } = guestCityTravel('https://game.test/mobpit/webgpu/?name=Road%20Trip&range=1&zone=pit.8.12&camera=close&creator=1');
	for (const [url, zone] of [[market, 'pit.20.-60'], [entrance, 'pit.0.0']]) {
		const { pathname, searchParams: p } = new URL(url);
		assert.equal(pathname, '/mobpit/webgpu/');
		assert.equal(p.get('zone'), zone);
		assert.equal(p.get('name'), 'Road Trip');
		assert.equal(p.get('camera'), 'close');
		assert.ok(!p.has('range') && !p.has('creator'));
	}
	assert.equal(new URL(market).searchParams.get('world'), 'habitats');
});

test('the Coppercross compass guides from spawn and points back after an overshoot', () => {
	const here = (x, y) => marketBearing(x, y, PIT_WORLD.roomSize);
	assert.equal(here(0, 0).label, 'SSE · 2.53 km');
	assert.equal(here(800, -2400).label, 'Market');
	assert.equal(here(810, -2400).label, 'W · 10 m');
	assert.equal(here(800, -2425).angle, 0);
});

const water = (pixels, col, row) => {
	const k = (row * MAP_TILE_SIZE + col) * 4;
	return pixels[k + 2] - pixels[k] > 25;
};

test('topography uses the shared triangle diagonal and leaves missing cells dry', () => {
	const terrain = { minX: 0, minY: 0, cell: 1, nx: 2, ny: 2, heights: [0, 1, 2, 4] };
	assert.equal(surveyPoint(terrain, 1, 1).height, 4);
	assert.equal(surveyPoint(terrain, 1.01, 1), undefined);
	assert.equal(surveyPoint({ ...terrain, cell: 0 }, 0, 0), undefined);
	assert.equal(surveyPoint({ ...terrain, heights: [0] }, 0, 0), undefined);
	assert.deepEqual(surveyPoint(terrain, 0.75, 0.25), { height: 1.5, dx: 1, dy: 3 });
	assert.deepEqual(surveyPoint(terrain, 0.25, 0.75), { height: 2, dx: 2, dy: 2 });
	assert.equal(surveyPoint({ ...terrain, heights: [-1000, 1, 2, 4] }, 0.75, 0.25), undefined);
});

test('printed names stay on their seed and the minimap uses the atlas bed at unlisted addresses', async () => {
	const pures = createMobpitPures(readFileSync(new URL('../src/generated/mobpit/wasm/mobpit.wasm', import.meta.url)));
	await pures.ready;
	const seed = PIT_WORLD.defaultSeed;
	for (const [x, y, expected] of [
		[20, -60, 'Coppercross'], [21, -60, 'Market Quarter'], [22, -16, 'Meadow Ford'], [-16, 29, 'Reef Garden'], [6, 8, 'Open Channel'],
		[6, 9, 'Open Water'], [-7, -12, 'Shoreline'], [4, 20, 'Wetlands'], [0, 0, 'Forest']
	]) {
		const job = { seed, x, y };
		const atlas = chartRoom(pures, job, true);
		const mini = chartRoom(pures, job);
		assert.equal(atlas.guide.name, expected);
		assert.equal(mini.name, expected);
		assert.equal(mini.guide, undefined);
		assert.equal(atlasName({ ...job, seed: seed + 1 }), undefined);
	}
});

test('street markers follow live parking, including signed positions and a car moved to another block', () => {
	// V1 rows from a nonzero packet offset. Avoid assuming aligned coordinates.
	const packet = new Uint8Array([88, 1, 121, 12, 8, 26, 34, 0, 16, 127, 182, 244, 214, 26, 0, 48, 99]);
	const spots = parkedRides(packet.subarray(1, -1));
	assert.deepEqual(spots, [
		{ name: 'Car', x: 2.06, y: 8.73, yaw: Math.PI / 2 },
		{ name: 'Inline skates', x: -2.89, y: 6.87, yaw: Math.PI * 1.5 }
	]);
	assert.equal(rideNear(spots, -1, 7, 4), spots[1]);
	assert.equal(rideNear(spots, 0, 0, 2), undefined);
	assert.equal(rideNear(undefined, 0, 0, 2), undefined);
	for (const bad of [[], [1], [2], [1, 121, 0]]) assert.deepEqual(parkedRides(new Uint8Array(bad)), []);
	const taxi = [130, 44, 227, 4, 252, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 225, 2, 128, 0];
	const block = parkedRides(new Uint8Array([5, ...taxi, 121, ...Array(18).fill(0)]));
	assert.deepEqual(block.map(v => v.name), ['Taxi', 'Car']);
	assert.equal(rideNear(block, -7.38, -1.02, 0.01).name, 'Taxi');
	assert.deepEqual(parkedRides(new Uint8Array([5, ...taxi.slice(1)])), []);
	const occupied = parkedRides(new Uint8Array([4, 128, 12, 8, 26, 34, 0, 16, 0, 0, 0, 0, 0, 0, 9]));
	assert.deepEqual(occupied, [spots[0]]);
	const parked = parkedRides(new Uint8Array([1, 121, 12, 8, 64, 193, 0, 16]));
	assert.equal(rideNear(parked, 2, -16, 2).name, 'Car');
	assert.equal(rideNear(parked, 2, 9, 2), undefined);
});

test('the indoor map follows the gallery, every stair and its damage, including rotated shops', async () => {
	const pures = createMobpitPures(readFileSync(new URL('../src/generated/mobpit/wasm/mobpit.wasm', import.meta.url)));
	await pures.ready;
	const seed = PIT_WORLD.defaultSeed;
	const missing = member => {
		const damage = new Uint8Array((member >> 2) + 1);
		damage[member >> 2] = 3 << ((member & 3) * 2);
		return damage;
	};
	for (const [x, y] of [[20, -60], [21, -60], [18, -62]]) {
		const ctx = { x, y, seed };
		const { lots } = pures.cityDirectory(ctx);
		const { city } = pures.pitRoom(ctx);
		assert.equal(floorAt(lots, undefined, 0, 0, 0), undefined);
		for (const lot of lots) {
			const { bounds: b, stairs } = lot;
			const at = (z, damage) => floorAt(lots, damage, (b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2, z);
			assert.equal(at(0).label, 'Ground');
			assert.equal(at(0, missing(b.member)), undefined);
			for (const [i, stair] of stairs.entries()) {
				const from = at(stair.base);
				const to = at(stair.top);
				assert.equal(from.up, stair);
				assert.equal(to.down, stair);
				assert.equal(to.up, stairs[i + 1]);
				if (!stair.floor) assert.equal(to.label, 'Gallery');
				const gone = missing(stair.member);
				assert.equal(at(stair.base, gone).up, undefined);
				if (stair.member !== stair.landing) {
					const cutOff = at(stair.top, gone);
					assert.equal(cutOff.label, to.label);
					assert.equal(cutOff.down, undefined);
				}
				// Both ends of every marker touch actual collision treads.
				for (const [px, py] of [[stair.fromX, stair.fromY], [stair.toX, stair.toY]]) {
					assert.ok(city.some(p => p.member === stair.member && p.x0 <= px && p.x1 >= px && p.y0 <= py && p.y1 >= py));
				}
			}
		}
	}
});

test('canonical meadow and its east neighbour show a continuous flooded doorway', async () => {
	const pures = createMobpitPures(readFileSync(new URL('../src/generated/mobpit/wasm/mobpit.wasm', import.meta.url)));
	await pures.ready;
	const source = { seed: PIT_WORLD.defaultSeed, x: -1, y: -2 };
	const destination = { ...source, x: 0 };
	const east = pures.terrain(source), west = pures.terrain(destination);
	const a = rasterTopography(east, pures.pitRoom(source).biome);
	const b = rasterTopography(west, pures.pitRoom(destination).biome);
	for (const y of [-1, 0, 1]) {
		const z = surveyPoint(east, PIT_WORLD.half, y).height;
		assert.equal(z, surveyPoint(west, -PIT_WORLD.half, y).height);
		assert.ok(z < PIT_WORLD.waterLevel, 'the doorway bed is submerged');
		const row = Math.floor((PIT_WORLD.half - y) / PIT_WORLD.roomSize * MAP_TILE_SIZE);
		assert.ok(water(a, MAP_TILE_SIZE - 1, row) && water(b, 0, row), 'the same water is visible on both sides of the tile edge');
	}
	for (const y of [-4, 4]) {
		const row = Math.floor((PIT_WORLD.half - y) / PIT_WORLD.roomSize * MAP_TILE_SIZE);
		assert.ok(!water(a, MAP_TILE_SIZE - 1, row) && !water(b, 0, row), 'dry land beside the passage remains dry');
	}
	for (const [terrain, pixels] of [[east, a], [west, b]]) {
		// Every displayed pixel is classified from the authoritative plane at
		// its centre, with no arbitrary noise-based water beyond that cut.
		for (let row = 0; row < MAP_TILE_SIZE; row++) for (let col = 0; col < MAP_TILE_SIZE; col++) {
			const x = -PIT_WORLD.half + (col + 0.5) / MAP_TILE_SIZE * PIT_WORLD.roomSize;
			const y = PIT_WORLD.half - (row + 0.5) / MAP_TILE_SIZE * PIT_WORLD.roomSize;
			const h = surveyPoint(terrain, x, y)?.height;
			assert.equal(water(pixels, col, row), h !== undefined && h < PIT_WORLD.waterLevel);
		}
	}
});

test('nearest passage uses world metres and both boundary orientations', () => {
	for (const [point, gate] of [
		[[18, 3], { x: 20, y: 0, axis: 'x' }],
		[[2, 22], { x: 0, y: 20, axis: 'y' }],
		[[-18, -83], { x: -20, y: -80, axis: 'x' }],
		[[-43, -58], { x: -40, y: -60, axis: 'y' }],
		[[63, -39], { x: 60, y: -40, axis: 'x' }],
		[[7, -97], { x: 0, y: -100, axis: 'y' }],
	]) {
		assert.deepEqual(nearestPassage(...point), gate);
	}
});

test('passage sections sample both axes in increasing world metres at half-metre intervals', () => {
	const offsets = Array.from({ length: 21 }, (_, i) => i / 2 - 5);
	const heightAt = (x, y) => x + 100 * y;
	for (const gate of [
		{ x: -20, y: -80, axis: 'x' },
		{ x: -40, y: -60, axis: 'y' },
	]) {
		const xCut = offsets.map(d => heightAt(gate.x + d, gate.y));
		const yCut = offsets.map(d => heightAt(gate.x, gate.y + d));
		const profile = passageProfile(gate, heightAt);
		assert.deepEqual(profile.along.heights, gate.axis === 'x' ? xCut : yCut);
		assert.deepEqual(profile.across.heights, gate.axis === 'x' ? yCut : xCut);
	}
});

test('water classification depends on the entire through-passage bed', () => {
	const gate = { x: -20, y: -80, axis: 'x' };
	const below = PIT_WORLD.waterLevel - 0.25;
	const above = PIT_WORLD.waterLevel + 0.25;
	const scenarios = [
		['flooded', (x, y) => y === gate.y ? below : above],
		['flooded', (x, y) => y === gate.y ? below : null],
		['mixed', (x, y) => x === gate.x - 5 ? PIT_WORLD.waterLevel : below],
		['mixed', (x, y) => x === gate.x + 5 ? above : below],
		['dry', () => PIT_WORLD.waterLevel],
		['dry', (x, y) => y === gate.y ? above : below],
		['gap', (x, y) => x === gate.x + 0.5 ? null : below],
		['gap', () => null],
		[undefined, (x, y) => x === gate.x + 5 ? undefined : below],
		[undefined, (x, y) => y === gate.y - 5 ? undefined : below],
	];
	for (const [classification, heightAt] of scenarios) {
		assert.equal(passageProfile(gate, heightAt)?.water, classification);
	}
});

test('only legal room pairs are passages, including at the limits of the world', () => {
	const { roomSize, half, maxRoom } = PIT_WORLD;
	for (const sign of [-1, 1]) {
		const centre = sign * roomSize * maxRoom;
		const outer = centre + sign * (half - 1);
		const inward = centre - sign * half;
		assert.equal(surveyableRoom(sign * maxRoom, -maxRoom), true);
		assert.equal(nearestPassage(outer + sign * 2, 0), undefined);
		assert.deepEqual(nearestPassage(outer, 0), { x: centre, y: half, axis: 'y' });
		assert.deepEqual(nearestPassage(outer, outer), { x: centre, y: inward, axis: 'y' });
	}
});

test('the last intact half metre extends up to the rim of a missing cell', () => {
	// The vertex at x=21.5 invalidates the two cells touching it. Their
	// left edge begins at x=21 on a section through the gate at x=20.
	const gate = nearestPassage(20, 0);
	const heights = Array.from({ length: 21 * 21 }, (_, i) => i % 21);
	heights[10 * 21 + 13] = -1000;
	const terrain = { minX: 15, minY: -5, cell: 0.5, nx: 21, ny: 21, heights };
	const { water, along } = passageProfile(gate, (x, y) => surveyPoint(terrain, x, y)?.height ?? null);
	assert.equal(water, 'gap');
	assert.deepEqual(along.heights.slice(11, 15), [11, null, null, 14]);
	assert.deepEqual([...along.rims], [[12, 12]]);
});

test('a passage on the map edge requests the far tile once and stops after a failed survey', async () => {
	const jobs = [];
	const done = Promise.withResolvers();
	// Without a browser worker the cache uses the same incremental fallback
	// as a WebGL-only installation. Reject both tiles before canvas upload.
	const map = new TerrainMap({
		loaded: () => true,
		terrain(job) {
			jobs.push(job);
			if (job.x === 1) done.resolve();
			throw new Error('no survey available');
		}
	});
	try {
		const { defaultSeed: seed, roomSize, half } = PIT_WORLD;
		map.prepare(seed, 0, 0, roomSize);
		for (let i = 0; i < 3; i++) assert.equal(map.heightAt(seed, half + 1, 0), undefined);
		assert.equal(map.surveying, true);
		await done.promise;
		assert.equal(map.heightAt(seed, half + 1, 0), undefined);
		assert.equal(map.surveying, false);
		assert.deepEqual(jobs, [{ seed, x: 0, y: 0 }, { seed, x: 1, y: 0 }]);
	} finally {
		map.dispose();
	}
});

test('generated meadow and two northbound passages stay submerged on both owners', async () => {
	const pures = createMobpitPures(readFileSync(new URL('../src/generated/mobpit/wasm/mobpit.wasm', import.meta.url)));
	await pures.ready;
	const { defaultSeed: seed, roomSize: size, half } = PIT_WORLD;
	for (const [rx, ry, dx, dy] of [[-1, -2, 1, 0], [-11, -12, 0, 1], [-11, -11, 0, 1]]) {
		const a = pures.terrain({ seed, x: rx, y: ry });
		const b = pures.terrain({ seed, x: rx + dx, y: ry + dy });
		const gate = nearestPassage(rx * size + dx * half, ry * size + dy * half);
		const profile = passageProfile(gate, (x, y) => {
			const ax = x - rx * size, ay = y - ry * size;
			const first = surveyPoint(a, ax, ay), next = surveyPoint(b, ax - dx * size, ay - dy * size);
			if (first && next) assert.equal(first.height, next.height, 'overlapping surveys agree');
			return ((ax * dx + ay * dy < half) ? first : next)?.height ?? null;
		});
		assert.equal(profile.water, 'flooded');
		const { heights: along } = profile.along, { heights: across } = profile.across;
		assert.equal(along.length, 21);
		assert.equal(across.length, 21);
		assert.ok(along.every(h => h !== null && h < PIT_WORLD.waterLevel));
		assert.equal(along[10], across[10]);
		if (dx) assert.ok(across[0] >= PIT_WORLD.waterLevel && across[20] >= PIT_WORLD.waterLevel);
	}
});

test('resident survey corners, ice cells and landmarks use north-up world metres', async () => {
	const { parseRoomSurveys, waterLevel, iceAt, landmarks, owner } = await import('../src/mobpit/map-survey.ts');
	const { roomSize: size, half } = PIT_WORLD;
	const cellMask = '1' + '0'.repeat(62) + '1';
	const raw = { x: -2, y: -3, levels: [-0.8, -0.4, 0, 0.4], ice: cellMask, garden: [1,-2], vent: [0,half+1] };
	const [survey] = parseRoomSurveys(JSON.stringify([raw, { ...raw, x: 2.5 }, { ...raw, y: 8, ice: '' }]));
	assert.deepEqual(survey.levels, raw.levels);
	assert.equal(waterLevel(survey, -half, -half), -0.8);
	assert.equal(waterLevel(survey, half, -half), -0.4);
	assert.equal(waterLevel(survey, -half, half), 0);
	assert.equal(waterLevel(survey, half, half), 0.4);
	assert.ok(Math.abs(waterLevel(survey, 0, 0) + 0.2) < 1e-9);
	assert.equal(iceAt(survey, -half + 1, -half + 1), true);
	assert.equal(iceAt(survey, half - 1, half - 1), true);
	assert.equal(iceAt(survey, -half + 1, half - 1), false);
	assert.deepEqual(owner(-2 * size + half, -3 * size), [-1,-3]);
	assert.deepEqual(landmarks([survey]), [{ kind:'garden', x: -2 * size + 1, y: -3 * size - 2 }]);
	assert.equal(parseRoomSurveys('{'), undefined);
});

test('a dry cut changes the relief without inventing water and a breach floods the same triangle', async () => {
	const { parseRoomSurveys, rasterKey } = await import('../src/mobpit/map-survey.ts');
	const base = { minX: -20, minY: -20, cell: 20, nx: 3, ny: 3, heights: Array(9).fill(0) };
	const read = earth => parseRoomSurveys(JSON.stringify([
		{ x: 0, y: 0, levels: [-0.3, -0.3, -0.3, -0.3], ice: '0'.repeat(64), earth }
	]))[0];
	const dry = read([[4, -1.4]]), wet = read([[4, 1.4]]);
	assert.notEqual(rasterKey(dry), rasterKey(wet));
	assert.equal(surveyPoint(base, 0, 0, dry.earth).height, Math.fround(-1.4));
	assert.equal(surveyPoint(base, 5, -5, dry.earth).dry, true);
	assert.equal(surveyPoint(base, 15, -15, dry.earth).height, 0);
	assert.equal(surveyPoint(base, 0, 0).height, 0);
	const center = MAP_TILE_SIZE / 2;
	const raster = survey => rasterTopography(base, 3, MAP_TILE_SIZE, survey);
	assert.equal(water(raster(dry), center, center), false);
	assert.equal(water(raster(wet), center, center), true);
	assert.equal(read([[4, 44]]).earth, undefined);
});

test('a roof-only change opens the right half-metre of a tunnel on the chart', async () => {
	const { parseRoomSurveys, rasterKey } = await import('../src/mobpit/map-survey.ts');
	const bed = { minX: -20, minY: -20, cell: 0.5, nx: 81, ny: 81, heights: Array(81 * 81).fill(0) };
	const k = 40 * 81 + 39;
	const read = roofs => parseRoomSurveys(JSON.stringify([{
		x: 0, y: 0, levels: Array(4).fill(-0.3), ice: '0'.repeat(64),
		earth: [k, k + 1, k + 81, k + 82].map(i => [i, -2.8]), roofs
	}]))[0];
	const tunnel = read([[k, -0.6, 0]]), open = read([]);
	const here = cutProfileAt(-0.01, 0.49);
	assert.deepEqual([here.x, here.y], [-0.25, 0.25]);
	assert.notEqual(rasterKey(tunnel), rasterKey(open));
	assert.equal(rasterKey(read([[k, 0, -0.6]])), rasterKey(open));
	const at = (survey, x, y) => surveyPoint(bed, x, y, survey.earth);
	const p = at(tunnel, here.x, here.y);
	assert.deepEqual(p.roof, { base: -0.6, top: 0 });
	assert.equal(p.height, at(open, here.x, here.y).height);
	assert.equal(at(tunnel, 0, here.y).roof, undefined);
	assert.notDeepEqual(rasterTopography(bed, 1, 128, tunnel), rasterTopography(bed, 1, 128, open));
	for (const survey of [tunnel, open]) {
		const profile = passageProfile(here, (x, y) => at(survey, x, y).height,
			() => ({ level: -3, ice: false, live: true }), (x, y) => at(survey, x, y).roof);
		for (const side of [profile.along, profile.across]) {
			assert.equal(side.heights[20], p.height);
			assert.deepEqual([...side.roofs.keys()], survey === tunnel ? [19, 20] : []);
		}
		const panel = {};
		drawPassage(panel, here, profile, p.cut);
		assert.match(panel.innerHTML, survey === tunnel ? /Tunnel.*2\.20 m clear.*0\.60 m roof/ : /Open cut.*2\.80 m removed · Dry/);
	}
});

test('rising live water recolors the exact bed, and ice cells never cover dry land or holes', () => {
	const half = PIT_WORLD.half;
	const terrain = { minX:-half, minY:-half, cell:half, nx:3, ny:3,
		heights: [-0.45,-0.45,0.8,-0.45,-0.45,0.8,-0.45,-0.45,-1000] };
	const low = { x:0,y:0,levels:[-0.5,-0.5,-0.5,-0.5],ice:'1'.repeat(64) };
	const high = { ...low, levels: [-0.3, 0.1, -0.3, 0.1], ice: '0'.repeat(32)+'1'.repeat(32) };
	const a = rasterTopography(terrain,3,MAP_TILE_SIZE,low);
	const b = rasterTopography(terrain,3,MAP_TILE_SIZE,high);
	const top = (8 * MAP_TILE_SIZE + 8)*4;
	const bottom = (112 * MAP_TILE_SIZE + 8)*4;
	assert.equal(water(a,8,8),false);
	assert.equal(water(b,8,8),true);
	assert.equal(water(b,8,112),true);
	assert.ok(b[top] > b[bottom] + 80, 'the northern ice cell has a pale surface');
	assert.equal(water(b,112,112),false);
	assert.equal(water(b,112,8),false);
});

test('passages report rising water and patchy ice along their measured bed', () => {
	const gate = { x:20, y:0, axis:'x' };
	const bed = () => -0.5;
	const field = (x,y) => ({ level: -0.4 + (x-20)*0.02, ice:x>=20, live:true });
	const profile = passageProfile(gate,bed,field);
	assert.equal(profile.water,'mixed');
	assert.equal(profile.ice,'mixed');
	assert.equal(profile.along.surface[0].level,-0.5);
	assert.ok(Math.abs(profile.along.surface[20].level + 0.3) < 1e-9);
	const frozen = passageProfile(gate,bed,()=>({ level:-0.3, ice:true, live:true }));
	assert.equal(frozen.water,'flooded');
	assert.equal(frozen.ice,'frozen');
});

test('fire anchors follow room origins, cool to scars and never rerasterize the bed', async () => {
	const { parseRoomSurveys } = await import('../src/mobpit/map-survey.ts');
	const tile = { x: -2, y: 3, levels: [-0.4, -0.4, -0.4, -0.4], ice: '0'.repeat(64) };
	const map = new TerrainMap({ loaded: () => false });
	try {
		const apply = burns => map.setSurvey(parseRoomSurveys(JSON.stringify([{ ...tile, burns }])));
		apply([[[19, -5], 7, 2], [[21, 0], 3, 3], [[1, 2], -1, 6], [[2, 4], 8, 1], null]);
		const revision = map.surveyVersion;
		const raster = map.rasterVersion;
		const x = 19 - 2 * PIT_WORLD.roomSize, y = 3 * PIT_WORLD.roomSize - 5;
		assert.deepEqual(map.liveBurns, [{ x, y, heat: 7, char: 2 }]);
		apply([[[19, -5], 0, 5]]);
		assert.deepEqual(map.liveBurns, [{ x, y, heat: 0, char: 5 }]);
		apply([]);
		assert.deepEqual(map.liveBurns, []);
		assert.equal(map.surveyVersion, revision);
		assert.equal(map.rasterVersion, raster);
		apply(Array(101).fill([[1, 1], 5, 6]));
		assert.equal(map.liveBurns.length, 0);
		apply([[[19, -5], 6, 4]]);
		map.setSurvey([]);
		assert.equal(map.liveBurns.length, 0);
	} finally { map.dispose(); }
});

test('resident snapshots update water readings without terrain and reset across seeds', () => {
	const map = new TerrainMap({ loaded: () => false });
	const { defaultSeed: seed, roomSize: size } = PIT_WORLD;
	try {
		map.prepare(seed,-size,-size,size);
		const frozen = { x:-1,y:-1,levels:[-0.2,-0.2,-0.2,-0.2],ice:'1'.repeat(64) };
		map.setSurvey([frozen]);
		assert.deepEqual(map.waterAt(seed,-size,-size), { level:-0.2,ice:true,live:true });
		assert.deepEqual(map.waterAt(seed,-2*size,-size), { level:PIT_WORLD.waterLevel,ice:false,live:false });
		const revision = map.surveyVersion;
		const raster = map.rasterVersion;
		map.setSurvey([frozen]);
		assert.equal(map.surveyVersion,revision);
		assert.equal(map.rasterVersion,raster);
		map.setSurvey([{ ...frozen, levels:[-0.3,-0.3,-0.3,-0.3] }]);
		assert.equal(map.surveyVersion,revision+1);
		assert.equal(map.rasterVersion,raster+1);
		assert.equal(map.waterAt(seed,-size,-size).level,-0.3);
		map.prepare(seed+1,-size,-size,size);
		assert.equal(map.hasSurvey,false);
		assert.equal(map.waterAt(seed+1,-size,-size).live,false);
	} finally { map.dispose(); }
});


test('pool-only resident surveys preserve exact readings without repainting sub-centimetre changes', async () => {
	const { parseRoomSurveys, rasterKey } = await import('../src/mobpit/map-survey.ts');
	const raw = { x: 0, y: 0, levels: Array(4).fill(-0.48), ice: '0'.repeat(64) };
	const read = (pools, earth) => parseRoomSurveys(JSON.stringify([{ ...raw, pools, earth }]))[0];
	const a = read([[4, -2.001]], []), b = read([[4, -2.004]]), c = read([[4, -2.006]]);
	assert.equal(a.earth.cuts.size, 0);
	assert.equal(a.earth.pools.get(4), -2.001);
	assert.equal(b.earth.pools.get(4), -2.004);
	assert.equal(rasterKey(a), rasterKey(b));
	assert.notEqual(rasterKey(b), rasterKey(c));
	assert.equal(read([[4, -15]]).earth, undefined);
	assert.equal(read([[4, null]]).earth.pools.get(4), null);
	const map = new TerrainMap({ loaded: () => false });
	const seed = PIT_WORLD.defaultSeed;
	try {
		map.prepare(seed, 0, 0, PIT_WORLD.roomSize);
		map.tiles.set(`${seed}:0:0`, { bed: { minX: -20, minY: -20, cell: 20, nx: 3, ny: 3, heights: Array(9).fill(-3) } });
		map.setSurvey([a]);
		const revision = map.surveyVersion, raster = map.rasterVersion;
		map.setSurvey([b]);
		assert.equal(map.waterAt(seed, 0, 0).level, -2.004);
		assert.equal(map.surveyVersion, revision + 1);
		assert.equal(map.rasterVersion, raster);
		map.setSurvey([b]);
		assert.equal(map.surveyVersion, revision + 1);
		map.setSurvey([c]);
		assert.equal(map.waterAt(seed, 0, 0).level, -2.006);
		assert.equal(map.rasterVersion, raster + 1);
		map.setSurvey([{ ...c, ice: '1'.repeat(64) }]);
		assert.equal(map.waterAt(seed, 0, 0).ice, true, 'a drained pool can refreeze below the regional level');
		map.setSurvey([{ ...read([[4, null]]), ice: '1'.repeat(64) }]);
		assert.equal(map.waterAt(seed, 0, 0).ice, false, 'dry ground cannot support ice');
	} finally { map.dispose(); }
});

test('pond water on an intact slab leaves the lower passage dry on the map', async () => {
	const { parseRoomSurveys } = await import('../src/mobpit/map-survey.ts');
	const nx = 81, bed = { minX: -20, minY: -20, cell: 0.5, nx, ny: nx, heights: Array(nx * nx).fill(0) };
	const k = 40 * nx + 40, posts = [k, k + 1, k + nx, k + nx + 1];
	const read = (level, roofs = [[k, -2.5, -1]]) => parseRoomSurveys(JSON.stringify([{
		x: 0, y: 0, levels: Array(4).fill(-0.48), ice: '0'.repeat(64),
		earth: posts.map(i => [i, 5]), pools: posts.map(i => [i, level]), roofs
	}]))[0];
	const pond = read(-0.48), stream = read(-3), breach = read(-0.48, []);
	const sample = surveyPoint(bed, 0.25, 0.25, pond.earth);
	assert.equal(sample.dry, true);
	assert.equal(sample.water, -5);
	assert.deepEqual(sample.above, { level: -0.48, bed: -1 });
	assert.equal(surveyPoint(bed, 0.25, 0.25, stream.earth).water, -3);
	assert.equal(surveyPoint(bed, 0.25, 0.25, breach.earth).water, -0.48);
	assert.notDeepEqual(rasterTopography(bed, 1, MAP_TILE_SIZE, pond),
		rasterTopography(bed, 1, MAP_TILE_SIZE, read(null)));
	const map = new TerrainMap({ loaded: () => false });
	const seed = PIT_WORLD.defaultSeed;
	try {
		map.prepare(seed, 0, 0, PIT_WORLD.roomSize);
		map.tiles.set(`${seed}:0:0`, { bed });
		map.setSurvey([pond]);
		assert.equal(map.waterAt(seed, 0.25, 0.25).level, -5);
		assert.deepEqual(map.waterAt(seed, 0.25, 0.25).above, sample.above);
		const gate = cutProfileAt(0.25, 0.25);
		const profile = passageProfile(gate, (x, y) => map.heightAt(seed, x, y),
			(x, y) => map.waterAt(seed, x, y), (x, y) => map.sampleAt(seed, x, y)?.roof);
		const panel = {};
		drawPassage(panel, gate, profile, sample.cut);
		assert.match(panel.innerHTML, /Tunnel.*2\.50 m clear.*1\.50 m roof · Water above/);
		assert.doesNotMatch(panel.innerHTML, /452 cm water/);
	} finally { map.dispose(); }
});
