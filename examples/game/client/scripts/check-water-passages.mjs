/** Verify the physical Mob Pit shoreline through the generated game Wasm.
 * Run `node scripts/check-water-passages.mjs` from the client directory.
 * Add `--full` for the larger movement survey, or `--sweep` to also
 * check the geometry of 20,736 rooms from 256 further seeds.
 */
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createMobpitPrediction, createMobpitPures, PATTERNS, PIT_WORLD as WORLD } from '../src/generated/mobpit/index.ts';
import { surveyPoint } from '../src/mobpit/map-topography.ts';
import { arrivalBearing } from '../src/mobpit/presentation.ts';
import { cameraRelative, toAxis } from '../src/shared/input.ts';

const sweep = process.argv.includes('--sweep');
const full = sweep || process.argv.includes('--full');
// The optional override permits checking a newly compiled artifact before
// it replaces the generated client asset. The default uses that asset.
const wasm = readFileSync(process.env.MOBPIT_WASM ?? new URL('../src/generated/mobpit/wasm/mobpit.wasm', import.meta.url));
const pures = createMobpitPures(wasm);
const prediction = createMobpitPrediction(wasm);
await Promise.all([pures.ready, prediction.ready]);

const half = WORLD.half;
const size = WORLD.roomSize;
const edge = half + WORLD.passage;
const waterline = WORLD.waterLevel;
const radius = WORLD.playerRadius;
const swimDepth = WORLD.swimDepthMm / 1000;
const draft = WORLD.swimDraftMm / 1000;
const tolerance = 0.02; // Above the position and height wire quantization.
const directions = [[1, 0], [0, 1]];
const rims = [[0, 0], [radius, 0], [-radius, 0], [0, radius], [0, -radius]];
const quickGroups = [
	// A shallow pool on both sides of the east door once hid a dry sill.
	{ seed: WORLD.defaultSeed, x: -6, y: -9, reach: 1 },
	{ seed: WORLD.defaultSeed, x: -3, y: -3, reach: 3 },
	// This eastbound slope enters a swim while the capsule is still
	// descending from knee-deep support. Exercise both travel directions.
	{ seed: 9918772, x: -499, y: 504, reach: 1 },
	{ seed: 0, x: 0, y: 0, reach: 1 },
	{ seed: 17, x: -999986, y: 998910, reach: 1 }
];
const fullGroups = [
	{ seed: WORLD.defaultSeed, x: -1, y: -2, reach: 7 },
	{ seed: 0, x: 0, y: 0, reach: 5 },
	{ seed: 1, x: -31, y: 27, reach: 5 },
	{ seed: 17, x: -999986, y: 998910, reach: 5 },
	{ seed: 0xffffffff, x: 456789, y: -987654, reach: 5 },
	{ seed: 42, x: -101, y: -99, reach: 5 },
	{ seed: 123456789, x: 123, y: -123, reach: 5 },
	{ seed: 0xf00dcafe, x: 999993, y: -999993, reach: 5 },
	{ seed: 0x8867abcd, x: 0, y: -1, reach: 5 },
	{ seed: 9918772, x: -500, y: 500, reach: 5 },
	{ seed: 54687, x: -8, y: 10, reach: 5 },
	{ seed: 98765, x: 200, y: 200, reach: 5 }
];
const report = {
	rooms: 0, edges: 0, overlapSamples: 0, wetSeams: 0, channels: 0,
	wetCells: 0, steepestWetGrade: 0, surfaceProbes: 0, maxSurfaceError: 0,
	pads: 0, maxPadVariation: 0, colliderProbes: 0,
	passages: 0, longerApproaches: 0, bankWalks: 0, wetFrames: 0, swimFrames: 0, floatingHandoffs: 0, maxGroundError: 0, maxFloatError: 0
};
const roomName = ({ seed, x, y }) => `seed ${seed}, pit.${x}.${y}`;
const point = ([dx, dy], along, across) => dx ? [dx * along, across] : [across, dy * along];
const reverse = ([dx, dy]) => [-dx, -dy];
const along = ([dx, dy], state) => dx ? dx * state.x : dy * state.y;
const at = (room, x, y) => surveyPoint(room.terrain, x, y);
function sample(terrain, x, y) {
	const i = Math.round((x - terrain.minX) / terrain.cell);
	const j = Math.round((y - terrain.minY) / terrain.cell);
	return terrain.heights[j * terrain.nx + i];
}
function generate(context) {
	return { ...context, terrain: pures.terrain(context), layout: pures.pitRoom(context) };
}

/** Both owners include the whole passage and the neighbouring corner samples.
 * Test its complete extent, including points outside the rendered square. */
function compareOverlap(a, b, direction) {
	assert.equal(a.terrain.cell, b.terrain.cell);
	const cell = a.terrain.cell;
	for (let d = -WORLD.passage; d <= WORLD.passage; d += cell) {
		for (let lateral = -edge; lateral <= edge; lateral += cell) {
			const left = point(direction, half + d, lateral);
			const right = point(direction, -half + d, lateral);
			const z = sample(a.terrain, ...left);
			const other = sample(b.terrain, ...right);
			if (z !== other) {
				assert.fail(`${roomName(a)} toward ${direction} at ${left}: ${z} differs from ${roomName(b)} at ${right}: ${other}`);
			}
			report.overlapSamples += 1;
		}
	}
	report.edges += 1;
}

const overBox = (room, x, y, margin = 0) => [...room.layout.ramps, ...room.layout.platforms]
	.some(box => x >= box.x0 - margin && x <= box.x1 + margin && y >= box.y0 - margin && y <= box.y1 + margin);

/** Check the actual wet-cell triangles and a collision floor query at a
 * high-curvature wet cell. The map's triangle and the physical floor agree
 * even inside a cell where bilinear interpolation would differ. */
function inspectSurface(room) {
	const t = room.terrain;
	let probe;
	for (let j = 0; j < t.ny - 1; j++) for (let i = 0; i < t.nx - 1; i++) {
		const k = j * t.nx + i;
		const a = t.heights[k], b = t.heights[k + 1], c = t.heights[k + t.nx], d = t.heights[k + t.nx + 1];
		const corners = [a, b, c, d];
		if (corners.some(h => h < -100) || Math.min(...corners) >= waterline) continue;
		const grade = Math.max(Math.hypot(b - a, d - b), Math.hypot(d - c, c - a)) / t.cell;
		if (1 / Math.sqrt(1 + grade * grade) <= 0.7) {
			assert.fail(`${roomName(room)} has a steep wet cell at ${t.minX + i * t.cell}, ${t.minY + j * t.cell}: grade ${grade}`);
		}
		report.wetCells += 1;
		report.steepestWetGrade = Math.max(report.steepestWetGrade, grade);
		const curvature = Math.abs(a + d - b - c);
		const x = t.minX + (i + 0.5) * t.cell, y = t.minY + (j + 0.5) * t.cell;
		if ((!probe || curvature > probe.curvature) && Math.abs(x) < half && Math.abs(y) < half && !overBox(room, x, y)) {
			probe = { x, y, curvature };
		}
	}
	if (probe) {
		const physical = pures.floorPatch({ seed: room.seed, roomX: room.x, roomY: room.y, x: probe.x, y: probe.y, radius: 0, rings: 1, segments: 4 })[0];
		const drawn = at(room, probe.x, probe.y).height;
		const error = Math.abs(physical - drawn);
		assert.ok(error < 0.00001, `${roomName(room)} floor at ${probe.x}, ${probe.y}: collision ${physical}, drawn ${drawn}`);
		report.surfaceProbes += 1;
		report.maxSurfaceError = Math.max(report.maxSurfaceError, error);
	}
}

/** A wet bank must leave the foundations dry, level and consistent with the
 * collider used by the actual Rust laser query. */
function inspectFoundations(room) {
	for (const obstacle of room.layout.obstacles) {
		const base = at(room, obstacle.x, obstacle.y)?.height;
		if (base === undefined) continue;
		assert.ok(base >= waterline, `${roomName(room)} submerged obstacle at ${obstacle.x}, ${obstacle.y}`);
		for (let i = 0; i < 8; i++) {
			const angle = (i + 0.5) * Math.PI / 4;
			const reach = obstacle.r + 0.3;
			const rim = at(room, obstacle.x + Math.cos(angle) * reach, obstacle.y + Math.sin(angle) * reach)?.height;
			if (rim === undefined) continue;
			assert.ok(rim >= waterline, `${roomName(room)} submerged foundation beside ${obstacle.x}, ${obstacle.y}`);
			// Boulders and trees follow the natural hillside. Their bases
			// and rims must still be dry, but only built pads are terraced.
			const natural = obstacle.look === 1 || obstacle.look === 2 || PATTERNS[room.layout.pattern] === 'cavern';
			if (natural && base > 0) continue;
			const variation = Math.abs(rim - base);
			assert.ok(variation < 0.1, `${roomName(room)} uneven foundation beside ${obstacle.x}, ${obstacle.y}: ${variation}m`);
			report.maxPadVariation = Math.max(report.maxPadVariation, variation);
		}
		report.pads += 1;
		// Cover has a collider of one height. A building has one for each of its
		// pieces: from above one meets those, or the ground below an arch.
		const hit = pures.laserPath({ seed: room.seed, roomX: room.x, roomY: room.y, x: obstacle.x, y: obstacle.y, z: base + WORLD.obstacleHeight + 1, dx: 0, dy: 0, dz: -1 })[0];
		assert.ok(hit?.z > base - 0.001, `${roomName(room)} nothing solid at ${obstacle.x}, ${obstacle.y}: ${hit?.z}, ground at ${base}`);
		if (Math.abs(hit.z - base - WORLD.obstacleHeight) < 0.001) report.colliderProbes += 1;
	}
}

/** Test an existing clear path: a deliberate trench, obstacle or ramp may
 * require jumping or steering, so exclude its footprint plus the player rim. */
function clearLane(room, direction, lateral, start) {
	for (let d = start; d <= half; d += room.terrain.cell) {
		const [x, y] = point(direction, d, lateral);
		if (room.layout.obstacles.some(o => Math.hypot(o.x - x, o.y - y) < o.r + radius + tolerance)) return false;
		if (overBox(room, x, y, radius + tolerance)) return false;
		if (rims.some(([dx, dy]) => !at(room, x + dx, y + dy))) return false;
	}
	return true;
}
function clearBoth(a, b, direction, lateral, start) {
	return clearLane(a, direction, lateral, start) && clearLane(b, reverse(direction), lateral, start);
}

/** Walk continuously through the physical door into the other room, using
 * the real Rust prediction function. Changing its context on crossing also
 * makes the first target step rebuild the Rust room-local ground cache. */
function traverse(a, b, direction, { x, y, input, finish, label, ticks = 144 }) {
	const floor = at(a, x, y);
	assert.ok(floor, label);
	let state = { x, y, z: floor.height, vx: 0, vy: 0, vz: 0, dash: 0, cd: 0, air: 0, buf: 0, held: false, travel: 0, ambient: 0 };
	let current = a;
	let transferred = false;
	const wet = [state.z < waterline];
	let handoffDepth;
	prediction.setContext({ seed: a.seed, x: a.x, y: a.y });
	for (let tick = 0; tick < ticks; tick++) {
		const before = state;
		state = prediction.predict(state, input, 1000 / 30);
		if (!transferred && along(direction, state) > half + WORLD.hysteresis) {
			// Exactly the coordinate change in into_neighbour. The next Wasm
			// step snaps the fields again, as the real receiving room does.
			state.x -= direction[0] * size;
			state.y -= direction[1] * size;
			handoffDepth = waterline - state.z;
			if (state.travel === 1) report.floatingHandoffs++;
			current = b;
			transferred = true;
			prediction.setContext({ seed: b.seed, x: b.x, y: b.y });
		}
		const ground = at(current, state.x, state.y);
		assert.ok(ground, `${label}, tick ${tick}: no floor at (${state.x}, ${state.y})`);
		assert.equal(state.air, 0, `${label}, tick ${tick}: airborne at ${JSON.stringify(state)}`);
		// Deep water has a different support model. An unforced swimmer
		// rises at 3.6 m/s or settles from a bank at 2.3 m/s. A crossing
		// must preserve the previous vertical position in either direction.
		const depth = waterline - ground.height;
		if (state.travel === 1) {
			assert.ok(depth >= swimDepth - tolerance, label + ': swimming above a bank');
			const target = waterline - draft;
			const settled = Math.max(before.z - 2.3 / 30, Math.min(target, before.z + 3.6 / 30));
			const support = Math.max(ground.height, settled);
			const error = Math.abs(state.z - support);
			// Swimming support is quantized vertically at 1/2048 m.
			assert.ok(error < 0.0005, `${label}, tick ${tick}: swimming at ${state.z}, expected ${support}`);
			report.swimFrames++;
			report.maxFloatError = Math.max(report.maxFloatError, error);
		} else {
			assert.equal(state.travel, 0, label + ': unexpected movement mode');
			assert.ok(depth <= swimDepth + tolerance, label + ': sinking below swimming depth');
			const error = Math.abs(state.z - ground.height);
			assert.ok(error < tolerance, `${label}, tick ${tick}: feet ${state.z}, floor ${ground.height}`);
			report.maxGroundError = Math.max(report.maxGroundError, error);
		}
		// Quantization can put the state a fraction of a millimetre on the
		// opposite side of the waterline. Away from it, depth must agree.
		if (Math.abs(ground.height - waterline) > 0.002) {
			assert.equal(state.z < waterline, ground.height < waterline, `${label}: physical and visible water disagree`);
		}
		const wading = state.z < waterline;
		if (wet.at(-1) !== wading) wet.push(wading);
		if (wading) report.wetFrames += 1;
		if (transferred && along(direction, state) >= finish) return { wet, handoffDepth };
	}
	assert.fail(`${label}: stalled ${transferred ? 'after handoff' : 'before handoff'} at ${JSON.stringify(state)}`);
}

function walk(a, b, direction, lateral, start, extended) {
	const label = `${roomName(a)} toward ${direction}, lane ${lateral}, ${half - start}m approach`;
	const [x, y] = point(direction, start, lateral);
	const input = { mx: direction[0] * 127, my: direction[1] * 127, buttons: 0 };
	const { wet } = traverse(a, b, direction, { x, y, input, finish: -start, label });
	const seam = sample(a.terrain, ...point(direction, half, lateral));
	if (seam < waterline - 0.08) assert.ok(wet.includes(true), `${label}: skipped submerged passage`);
	if (extended) report.longerApproaches += 1;
	else report.passages += 1;
}

// The documented meadow walk must work for a new player with only W held.
// Use the same initial bearing and quantized stick as the two live clients.
function checkBankWalks() {
	const a = generate({ seed: WORLD.defaultSeed, x: 22, y: -16 });
	const b = generate({ seed: a.seed, x: a.x, y: a.y + 1 });
	const bearing = arrivalBearing('north');
	// All six spawn_point offsets in server/rooms/src/zone.rs.
	const spawns = [[-4.5, -4.5], [4.5, -4.5], [4.5, 4.5], [-4.5, 4.5], [0, -5.5], [0, 5.5]];
	for (const [x, y] of spawns) {
		const label = `${roomName(a)} north from ${x}, ${y}`;
		const yaw = bearing(x, y);
		const move = cameraRelative({ x: 0, y: 1 }, { x: -Math.cos(yaw), y: -Math.sin(yaw) });
		const input = { mx: toAxis(move.x), my: toAxis(move.y), buttons: 0 };
		const { wet, handoffDepth } = traverse(a, b, [0, 1], {
			x, y, input, finish: -half + 14, ticks: 300, label
		});
		assert.deepEqual(wet, [false, true, false], label + ': expected bank, continuous water, bank');
		assert.ok(handoffDepth >= 0.5, label + ': expected at least 50 cm at handoff, got ' + handoffDepth);
		report.bankWalks++;
	}
}

function walkPair(a, b, direction, lateral, start, extended = false) {
	if (!clearBoth(a, b, direction, lateral, start)) return false;
	walk(a, b, direction, lateral, start, extended);
	walk(b, a, reverse(direction), lateral, start, extended);
	return true;
}
// Discover wet approaches from the finished floor independently of the
// inlet classifier. Shallow pools used to pass collision checks on both
// sides even when a dry sill interrupted the visible water at the door.
function wetApproach(room, direction) {
	let count = 0;
	for (const depth of [3, 5, 7]) for (const side of [-1.5, 0, 1.5]) {
		const h = sample(room.terrain, ...point(direction, half - depth, side));
		if (h > -100 && h < waterline) count++;
	}
	return count >= 3;
}
function checkChannel(room, direction) {
	for (let d = 0; d <= 5; d += 0.25) {
		// Require width through the actual doorway as well as a continuous
		// wet path on the approach. Query the same triangles as the map.
		for (const side of d <= 1 ? [-0.5, 0, 0.5] : [0]) {
			const [x, y] = point(direction, half - d, side);
			const bed = at(room, x, y);
			assert.ok(bed && bed.height < waterline, roomName(room) + ' dry channel at ' + [x, y]);
		}
	}
}
function checkEdge(a, b, direction, movement) {
	compareOverlap(a, b, direction);
	if (wetApproach(a, direction) && wetApproach(b, reverse(direction))) {
		checkChannel(a, direction);
		checkChannel(b, reverse(direction));
		report.channels++;
	}
	const wet = (lateral) => {
		const h = sample(a.terrain, ...point(direction, half, lateral));
		return h > -100 && h < waterline;
	};
	if (wet(0)) report.wetSeams++;
	if (!movement) return;
	if (wet(0)) {
		walkPair(a, b, direction, 0, half - 2);
		walkPair(a, b, direction, 0, half - 4, true);
	}
	const open = direction[0] ? a.layout.open & 1 : a.layout.open & 4;
	if (open) {
		// Also exercise open water away from the traditional central door.
		for (const lateral of [-15, -10, -5, 5, 10, 15]) {
			if (wet(lateral) && walkPair(a, b, direction, lateral, half - 2)) break;
		}
	}
}

const began = performance.now();
function survey(group, movement) {
	const grid = new Map();
	for (let y = group.y - group.reach; y <= group.y + group.reach; y++) {
		for (let x = group.x - group.reach; x <= group.x + group.reach; x++) {
			const room = generate({ seed: group.seed, x, y });
			grid.set(`${x},${y}`, room);
			inspectSurface(room);
			inspectFoundations(room);
			report.rooms += 1;
		}
	}
	for (const a of grid.values()) for (const direction of directions) {
		const b = grid.get(`${a.x + direction[0]},${a.y + direction[1]}`);
		if (b) checkEdge(a, b, direction, movement);
	}
}

checkBankWalks();
for (const group of full ? fullGroups : quickGroups) survey(group, true);
if (sweep) {
	// Fixed sequence so any failed room can be reproduced with its seed.
	let state = 0x59eb558f;
	function next() {
		state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
		return state;
	}
	for (let i = 0; i < 256; i++) {
		const x = next() % 1999980 - 999986;
		const y = next() % 1999980 - 999986;
		survey({ x, y, seed: next(), reach: 4 }, false);
	}
}

// The original meadow passage and a formerly blocked steep water approach.
// Exercise additional lanes in both directions, before and after rebasing.
for (const [from, to] of [[[-1, -2], [0, -2]], [[-3, -5], [-2, -5]]]) {
	const a = generate({ seed: WORLD.defaultSeed, x: from[0], y: from[1] });
	const b = generate({ seed: WORLD.defaultSeed, x: to[0], y: to[1] });
	assert.ok(sample(a.terrain, half, 0) < waterline, `${roomName(a)} expected flooded east doorway`);
	for (const lateral of [-1, 0, 1]) {
		assert.ok(walkPair(a, b, [1, 0], lateral, half - 2), `${roomName(a)} expected a clear lane at ${lateral}`);
	}
}
assert.ok(report.channels > 0 && report.wetSeams > 0 && report.passages > 0 && report.longerApproaches > 0 && report.wetFrames > 0);
console.log(`Water passages (${sweep ? 'full + sweep' : full ? 'full' : 'quick'}): ${report.rooms} rooms, ${report.edges} shared edges, ${report.overlapSamples.toLocaleString('en-US')} identical overlap samples.`);
console.log(`${report.channels} continuous 10m channels, ${report.wetSeams} flooded doorway centres, ${report.passages} handoffs, ${report.longerApproaches} longer entry/exit walks, ${report.bankWalks} bank-to-bank spawn walks, ${report.wetFrames.toLocaleString('en-US')} submerged movement frames.`);
console.log(`${report.wetCells.toLocaleString('en-US')} walkable wet cells (maximum grade ${report.steepestWetGrade.toFixed(3)}), ${report.surfaceProbes} matching floor queries (maximum error ${report.maxSurfaceError.toFixed(6)}m).`);
assert.ok(report.swimFrames > 0 && report.floatingHandoffs > 0, 'survey must cover swimming between rooms');
assert.ok(report.colliderProbes > 0, 'survey must cover obstacles of the usual height');
console.log(`${report.swimFrames.toLocaleString('en-US')} swimming frames, ${report.floatingHandoffs} swimming handoffs, maximum flotation error ${report.maxFloatError.toFixed(6)}m.`);
console.log(`${report.pads.toLocaleString('en-US')} dry obstacle pads (maximum variation ${report.maxPadVariation.toFixed(4)}m), ${report.colliderProbes} matching obstacle raycasts. Maximum moving floor error ${report.maxGroundError.toFixed(6)}m.`);
console.log(`PASS in ${((performance.now() - began) / 1000).toFixed(2)}s.`);
