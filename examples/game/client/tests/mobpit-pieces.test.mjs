import assert from 'node:assert/strict';
import test from 'node:test';
import { createMobpitPures, PIT_WORLD } from '../src/generated/mobpit/index.ts';
import { pieces } from '../src/mobpit/pieces.ts';

function block(zoneId) {
	return { zoneId, kind: 4, fields: {
		ruin: Uint8Array.of(1), city_damage: Uint8Array.of(2), parking: Uint8Array.of(3)
	} };
}

test('unchanged blocks stay cached on long drives and are restored on a handoff or remount', () => {
	const calls = [];
	const view = { observePieces: packet => { calls.push(JSON.parse(packet)); } };
	const sync = pieces(() => assert.fail('no changes to prediction'));
	const [a, b] = [block('pit.20.-60'), block('pit.20.-59')];
	const frame = (now, here = a, rooms = [a, b], renderer = view, seed = 1) =>
		sync.refresh(renderer, rooms, now, here.zoneId, seed);
	for (let t = 0; t < 30_000; t += 16) frame(t);
	assert.equal(calls.length, 1);
	assert.equal(calls[0].length, 2);
	frame(30000, b);
	assert.deepEqual(calls.at(-1).map(row => row.ry), [-59]);
	b.fields.parking[0] = 4;
	frame(30100, b);
	assert.deepEqual(calls.at(-1).map(row => row.parking), [[4]]);
	frame(30200, b, [b]);
	frame(30300, b);
	assert.deepEqual(calls.at(-1).map(row => row.ry), [-60]);
	const restored = { ...view };
	frame(30301, b, [a, b], restored);
	frame(30302, b, [a, b], restored, 2);
	assert.deepEqual(calls.map(rows => rows.length), [2, 1, 1, 1, 2, 2]);
});

test('falling and removed pieces still reach the predictor while parked', () => {
	const updates = [];
	const view = { observePieces(packet) {
		const [room] = JSON.parse(packet);
		return JSON.stringify({ ...room, seed: 1, x: room.rx, y: room.ry, loose: room.loose.map(l => l.at[2]) });
	} };
	const sync = pieces(report => updates.push([...report.loose]));
	const room = block('pit.20.-60');
	const stone = { zoneId: room.zoneId, id: 1, kind: 6, fields: { still: false, pieces: Uint8Array.of(1), z: 4 } };
	sync.refresh(view, [room, stone], 0, room.zoneId, 1);
	stone.fields.z = 2;
	sync.refresh(view, [room, stone], 16, room.zoneId, 1);
	sync.refresh(view, [room], 32, room.zoneId, 1);
	assert.deepEqual(updates, [[4], [2], []]);
});

test('the same aiming cache sees a parked car leave and return to the market', async () => {
	const walls = createMobpitPures();
	await walls.ready;
	const seed = PIT_WORLD.defaultSeed;
	const shot = { seed, roomX: 20, roomY: -60, x: 4.5, y: 4.5, z: 0.6, dx: -0.38268343, dy: 0.9238795, dz: 0 };
	const empty = new Uint8Array();
	const report = { seed, x: 20, y: -60, damage: empty, city: empty, loose: empty };
	const parked = walls.laserPath(shot);
	assert.ok(parked[0].y > 8 && parked[0].y < 9);
	// An explicit v1 inventory with zero rows clears the bays. No inventory
	// means the default local vehicles are present again.
	walls.tellPieces({ ...report, parking: Uint8Array.of(1) });
	assert.ok(walls.laserPath(shot)[0].y > 10);
	walls.tellPieces({ ...report, parking: empty });
	assert.deepEqual(walls.laserPath(shot), parked);
});
