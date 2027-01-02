import assert from 'node:assert/strict';
import test from 'node:test';
import { createMobpitPures, PIT_WORLD } from '../src/generated/mobpit/index.ts';
import { pieces } from '../src/mobpit/pieces.ts';

function block(zoneId, ruin = 0) {
	return { zoneId, id: 900, kind: 4, fields: { ruin, built: 0, city_damage: Uint8Array.of(2), parking: Uint8Array.of(3) } };
}

test('a building is told only with all of its parts, to who comes late as to who comes back', () => {
	const calls = [], fallen = [];
	const view = { observePieces: packet => { const [room] = JSON.parse(packet); calls.push(room.damage); fallen.push(room.loose.length); } };
	const sync = pieces(() => assert.fail('no changes to prediction'));
	const room = block('pit.-2.2', 2);
	const part = (id, ...damage) => ({ zoneId: room.zoneId, id, kind: 11, fields: { damage: Uint8Array.from(damage) } });
	const frame = (now, ...parts) => sync.refresh(view, [room, ...parts], now, room.zoneId, 1);
	frame(0);
	frame(100, part(7, 7, 7));
	assert.deepEqual(calls, []);
	frame(200, part(7, 7, 7), part(2, 2));
	assert.deepEqual(calls, [[2, 7, 7]]);
	// A new connection starts with none of them.
	frame(300);
	frame(400, part(2, 2));
	frame(500, part(2, 2), part(7, 7, 7));
	assert.equal(calls.length, 1);
	// Another part is hit. What falls does not wait for it.
	room.fields.ruin = 3;
	const stone = { zoneId: room.zoneId, id: 100, kind: 6, fields: { pieces: Uint8Array.of(1), still: false, x: 0, y: 0, z: 2, qx: 0, qy: 0, qz: 0, qw: 1 } };
	frame(600, part(2, 2), part(7, 7, 7), stone);
	assert.deepEqual([calls.at(-1), fallen.at(-1)], [[2, 7, 7], 1]);
	frame(700, part(2, 2), part(5, 5), part(7, 7, 7), stone);
	assert.deepEqual([calls.at(-1), fallen.at(-1)], [[2, 5, 7, 7], 1]);
});

test('what players built is told only with the whole list of it', () => {
	const told = [];
	const view = { observePieces: packet => { const [room] = JSON.parse(packet); told.push(room.built); } };
	const sync = pieces(() => assert.fail('no changes to prediction'));
	const room = block('pit.0.-1');
	const list = (id, ...records) => ({ zoneId: room.zoneId, id, kind: 12, fields: { records: Uint8Array.from(records) } });
	const frame = (now, ...lists) => sync.refresh(view, [room, ...lists], now, room.zoneId, 1);
	frame(0);
	assert.deepEqual(told, [[]]);
	room.fields.built = 2;
	frame(100, list(5, 1, 2));
	assert.equal(told.length, 1);
	frame(200, list(6, 3), list(5, 1, 2));
	assert.deepEqual(told.at(-1), [1, 2, 3]);
	frame(300, list(5, 1, 2), list(6, 3, 4));
	assert.deepEqual(told.at(-1), [1, 2, 3, 4]);
	assert.equal(told.length, 3);
});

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
