import test from 'node:test';
import assert from 'node:assert/strict';
import cases from './range-cases.json' with { type: 'json' };
import {
	RANGE,
	TARGETS,
	rangeCard,
	feet,
	atWall,
	onWall,
	hitLine,
	WallMarks,
	WALL_MARKS,
	BURST_GAP_MS
} from '../src/mobpit/arms/range.ts';
import { destination, travelUrl, trainingZone, RANGE_ZONE, YARD_ZONE } from '../src/mobpit/arms/yard-site.ts';
import { neighbourRooms, reachRooms, parseRoom, roomZone } from '../src/mobpit/client.ts';
import { matchKit } from '../src/mobpit/arms/loadout.ts';
import { armed, enlist } from '../src/mobpit/arms/command.ts';
import { BUTTON } from '../src/generated/mobpit/input.ts';
import { WISH } from '../src/mobpit/arms/match.ts';
import { fit } from '../src/mobpit/arms/attachments.ts';

test('the workbench uses the marked distances, fitted flight, damage cap and reach of one round or pellet', () => {
	for (const [id, parts, station, expected] of [
		['assault', 0, 25, { torso: 27, head: 41, ms: 28, cm: 0.9 }],
		['assault', 4, 25, { torso: 25, head: 37, ms: 31, cm: 1 }],
		['rifle', 0, 100, { torso: 89, head: 100, ms: 132, cm: 10.7 }],
		['shotgun', 0, 10, { torso: 13, head: 17, ms: 25, cm: 0.8 }],
		['shotgun', 0, 50, undefined],
		['pistol', 0, 100, undefined],
		['laser', 0, 100, { torso: 42, head: 63, ms: 0, cm: 0 }]
	]) {
		const card = rangeCard(fit(id, parts));
		assert.deepEqual(card.map((s) => s.metres), [10, 25, 50, 100]);
		assert.deepEqual(card.find((s) => s.metres === station).hit, expected, id);
	}
});

test('Fathom Range has four pairs on shared fixed and fractional ticks', () => {
	assert.equal(TARGETS.length, 8);
	for (const d of [10, 25, 50, 100]) {
		const pair = TARGETS.filter((t) => t.distance === d);
		assert.deepEqual(
			pair.map((t) => t.moving),
			[false, true]
		);
	}
	for (const sample of cases) {
		const actual = feet(sample.target, sample.tick);
		assert.ok(Math.hypot(...actual.map((v, i) => v - sample.feet[i])) < 1e-3);
	}
	assert.deepEqual(hitLine({ target: 7, zone: 1, damage: 100, down: true, distance: 10008, time: 132 }), {
		target: '100 m moving',
		region: 'Head',
		damage: '100',
		down: true,
		distance: '100.1 m',
		time: '132 ms'
	});
	assert.equal(hitLine({ target: 2, zone: 4, time: 0, distance: 2499, damage: 42 }).time, 'instant');
});
test('the recoil board only takes front-face marks and retains two bounded groups', () => {
	const { x, y, thickness } = RANGE.wall;
	assert.ok(atWall(...RANGE.wallStation));
	assert.ok(!atWall(...RANGE.station));
	assert.ok(onWall(x, y - thickness / 2, RANGE.floor + 1));
	assert.ok(!onWall(x, y + thickness / 2, RANGE.floor + 1));
	const marks = new WallMarks();
	for (let i = 0; i < 100; i++) marks.add(0.01 * i, 1.25, i * 10);
	assert.equal(marks.current.length, WALL_MARKS);
	marks.add(0, 1, 1000 + BURST_GAP_MS);
	assert.equal(marks.previous.length, WALL_MARKS);
	assert.deepEqual(marks.current, [[0, 1]]);
	marks.clear();
	assert.deepEqual([marks.current, marks.previous], [[], []]);
});
test('practice is opt-in and a roster request cannot be misread as a pellet or a grenade', () => {
	for (const [query, zone, kind] of [
		['', undefined, 'field'],
		['range=1', RANGE_ZONE, 'range'],
		['yard=1', YARD_ZONE, 'yard']
	]) {
		assert.equal(trainingZone(new URLSearchParams(query)), zone);
		assert.equal(destination(zone), kind);
	}
	for (const wish of [WISH.leave, WISH.practise])
		for (const [smoke, pouch] of [
			[0, 1],
			[1, 0],
			[2, 2],
			[undefined, 0]
		]) {
			const frame = armed(
				{ mx: 0, my: 0, yaw: 0, pitch: 0, buttons: 0, shot: 0, delayMs: 0 },
				{ id: 'rifle', seed: 123, smoke, gear: 10 + wish, parts: 0, stance: 0, lean: 0, delay: 0 }
			);
			assert.equal(frame.buttons & BUTTON.fire, 0);
			assert.equal(frame.shot & 15, 10 + wish);
			assert.equal((frame.shot >> 4) & 15, 3);
			assert.equal((frame.shot >> 8) & 3, pouch);
			assert.ok((frame.shot & 15) > 9);
		}
});

test('a single idle command names the fitted pair, explosive and smoke count', () => {
	const kit = { primary: 'assault', sidearm: 'pistol', parts: { assault: 64, pistol: 64, rifle: 64 }, grenade: 1, smoke: 2 };
	const moving = { mx: -4, my: 23, buttons: BUTTON.fire | BUTTON.attack, pitch: 0.1, yaw: 0, shot: 75, delayMs: 91 };
	for (const w of [WISH.ask, WISH.teams, WISH.free, WISH.edit]) {
		const input = enlist(moving, kit, w + 10);
		assert.deepEqual([input.mx, input.my], [-4, 23]);
		assert.equal(input.buttons, BUTTON.aim | (4 * BUTTON.seedOne));
		assert.equal(input.shot & 1023, (10 + w) | 32 | 128);
		assert.equal(input.delayMs, 0x4040);
	}
	const preferred = { ...kit, sidearm: 'laser', grenade: 0, smoke: 1, parts: { ...kit.parts, assault: 0 } };
	const pulse = enlist(moving, preferred, 15);
	assert.equal(pulse.shot & 1023, 15 | 16 | 64);
	assert.equal(pulse.delayMs, 0);
	assert.deepEqual(matchKit(0x40400524, preferred), kit);
	assert.equal(preferred.parts.assault, 0);
});

test('practice cannot watch the world or wake its neighbours in either direction', () => {
	for (const zone of [YARD_ZONE, RANGE_ZONE]) {
		const [x, y] = parseRoom(zone);
		const next = roomZone(x, y + 1);
		assert.deepEqual(neighbourRooms(zone), []);
		assert.deepEqual(reachRooms([x, y], 15), []);
		assert.ok(!neighbourRooms(next).includes(zone));
		assert.ok(!reachRooms([x, y + 1], 15).includes(zone));
	}
});

test('travel preserves world and identity and clears the private opponent on leaving', () => {
	const yard = travelUrl('https://pit.test/pit?name=Pat&world=habitats&city=1&zone=pit.8.2&range=1&creator=1', 'yard');
	assert.equal(trainingZone(yard.searchParams), YARD_ZONE);
	yard.searchParams.set('warden', '3');
	const field = travelUrl(yard.href, 'field');
	assert.equal(field.pathname, '/pit');
	assert.deepEqual(Object.fromEntries(field.searchParams), { name: 'Pat', world: 'habitats', fps: '1' });
	assert.equal(trainingZone(field.searchParams), undefined);
});
