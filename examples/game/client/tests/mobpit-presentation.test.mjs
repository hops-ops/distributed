import assert from 'node:assert/strict';
import test from 'node:test';
import { createMobpitPures, PIT_WORLD, WEATHER } from '../src/generated/mobpit/index.ts';
import { arrivalBearing, arrivalShoulderBearing, needsActor, roomSkyAt, SKY } from '../src/mobpit/presentation.ts';
import { weatherModes, weatherPhases } from '../src/mobpit/sky-settings.ts';

test('local sky presets preserve authoritative weather indices', () => {
	assert.deepEqual(weatherPhases.slice(0, WEATHER.length), WEATHER);
	assert.deepEqual([...weatherPhases].sort(), weatherModes.filter(m => m !== 'live').sort());
	for (const [i, weather] of weatherPhases.entries())
		assert.deepEqual(roomSkyAt(i, 6), { ...SKY[weather], near: 0 });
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

test('an untouched shoulder camera arrives behind the actual on-foot character', () => {
	const initial = new Float64Array([0, .135, 1.95, 0, 0, 0, 0, 0, 1, 0, 1.41, .35, 0, 0, 1, 4]);
	for (const face of [0, Math.PI / 2, Math.PI, -Math.PI / 2, 1.35]) {
		const yaw = arrivalShoulderBearing({ face, dead: false }, initial, initial.slice());
		assert.ok(Math.abs(Math.cos(yaw) + Math.cos(face)) < 1e-8);
		assert.ok(Math.abs(Math.sin(yaw) + Math.sin(face)) < 1e-8);
	}
	const body = { face: 0, dead: false };
	for (const changed of [{ dead: true }, { airborne: true }, { drive: 1 }, { travel: 1 }, { travel: 32 }]) {
		assert.equal(arrivalShoulderBearing({ ...body, ...changed }, initial, initial), undefined);
	}
	for (const index of [0, 1, 2, 3, 4, 5, 6, 7, 15]) {
		const current = initial.slice();
		current[index] += 0.1;
		assert.equal(arrivalShoulderBearing(body, initial, current), undefined, 'changed orbit control ' + index);
	}
	// Follow and wall clearance can settle before the first player frame.
	const settled = initial.slice();
	settled[12] = 0.03;
	settled[14] = 0.8;
	assert.equal(arrivalShoulderBearing(body, initial, settled), -Math.PI);
});

test('a vehicle behind the eye can illuminate the road even when its occupants are off screen', () => {
	const body = { rx: 20, ry: -60, x: -6, y: 0, z: 0, kind: 'player', dead: false };
	const eye = body.rx * PIT_WORLD.roomSize;
	const view = { visible: (x, _up, _y, radius) => x + radius >= eye };
	for (const kind of ['player', 'resident']) {
		const rider = { ...body, kind, drive: 0x80000001, dents: 0xf000 };
		assert.equal(needsActor(view, rider), true);
		assert.equal(needsActor(view, { ...rider, dead: true }), false);
		assert.equal(needsActor(view, { ...rider, drive: 0 }), false);
		assert.equal(needsActor(view, { ...rider, drive: 0x80000000 }), false);
	}
	assert.equal(needsActor(view, body), false);
	assert.equal(needsActor(view, { ...body, kind: 'mob', teleRadius: 7 }), true);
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
