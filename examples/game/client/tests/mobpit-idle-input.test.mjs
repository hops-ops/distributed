import assert from 'node:assert/strict';
import test from 'node:test';
import { AIRFIELD_ZONE, BUTTON, PIT_RULES, PIT_WORLD } from '#mobpit';
import { idleFightKey, settled, startupIdleKey, streetIdleBacklog, waitsForRoom } from '../src/mobpit/idle-input.ts';
import { WRESTLE, MODIFIER } from '../src/mobpit/sparring/field-input.ts';
import { LEFT, RIGHT, UP, DOWN, LIGHT, HEAVY, GRAB, GUARD, EVADE } from '../src/mobpit/sparring/moves.ts';

const still = {
	vx: 0, vy: 0, vz: 0, dash: 0, cd: 0, air: 0, held: false,
	buf: 0, travel: 0, dead: false
};
const idle = { mx: 0, my: 0, yaw: 0, pitch: 0, buttons: BUTTON.explore, shot: 0, delayMs: 0 };
test('only a settled player without pending actions can reserve a step', () => {
	assert.equal(settled(still, idle), true);
	for (const field of Object.keys(still)) {
		assert.equal(settled({ ...still, [field]: 1 }, idle), false, field);
	}
	for (const diff of [
		{ mx: 1 }, { my: -1 }, { shot: 1 }, { delayMs: 10 },
		...Object.values(BUTTON).filter(bit => bit !== BUTTON.explore).map(bit => ({ buttons: idle.buttons | bit }))
	]) {
		const changed = { ...idle, ...diff };
		assert.equal(settled(still, changed), false);
	}
});

const room = 'pit.4.20';

test('only neutral paired fight frames can coalesce while the room advances on its own clock', () => {
	const play = { ...idle, mx: 1, buttons: BUTTON.bedOne | BUTTON.bedTwo | BUTTON.noComp | BUTTON.aim,
		shot: WRESTLE, delayMs: 1 };
	const key = idleFightKey(still, play, room);
	assert.equal(typeof key, 'string');
	assert.equal(idleFightKey(still, { ...play, yaw: 2 }, room), key);
	assert.notEqual(idleFightKey(still, { ...play, shot: 0 }, room), key);
	assert.notEqual(idleFightKey(still, { ...play, delayMs: 2 }, room), key);
	assert.notEqual(idleFightKey(still, play, 'pit.4.21'), key);
	for (const action of [LEFT, RIGHT, UP, DOWN, LIGHT, HEAVY, GRAB, GUARD, EVADE, MODIFIER]) {
		assert.equal(idleFightKey(still, { ...play, shot: WRESTLE | action }, room), undefined);
	}
	for (const mx of [0, 2, 3]) {
		assert.equal(idleFightKey(still, { ...play, mx }, room), undefined);
	}
	assert.equal(idleFightKey(still, { ...play, my: 1 }, room), undefined);
	assert.equal(idleFightKey(still, { ...play, delayMs: 0 }, room), undefined);
	const waiting = idleFightKey(still, idle, room);
	assert.equal(typeof waiting, 'string');
	assert.notEqual(waiting, key);
	assert.equal(idleFightKey({ ...still, vx: 1 }, idle, room), undefined);
	assert.equal(idleFightKey(still, { ...idle, mx: 120 }, room), undefined);
	assert.equal(idleFightKey(still, { ...idle, buttons: BUTTON.jump }, room), undefined);
});

test('a new arrival, fitting screen or active motor must send a fresh stance', () => {
	const body = { ...still, drive: 0, motor: 0 };
	const arrival = { id: 1, kind: 'initial', status: 'pending' };
	const loading = startupIdleKey(body, undefined, arrival, false);
	assert.equal(typeof loading, 'string', 'coalesce even before the first room snapshot');
	assert.equal(startupIdleKey(body, body, arrival, false), loading);
	assert.notEqual(startupIdleKey(body, body, arrival, true), loading);
	assert.notEqual(startupIdleKey(body, body, { ...arrival, status: 'playable' }, true), startupIdleKey(body, body, arrival, true));
	const reconnect = { id: 2, kind: 'reconnect', status: 'pending' };
	assert.equal(startupIdleKey(body, undefined, reconnect, false), undefined);
	assert.notEqual(startupIdleKey(body, body, reconnect, false), loading);
	for (const field of Object.keys(body)) {
		const moving = { ...body, [field]: 1 };
		assert.equal(startupIdleKey(moving, body, arrival, false), undefined, field);
		assert.equal(startupIdleKey(body, moving, arrival, false), undefined, field);
	}
	assert.equal(startupIdleKey(body, body, undefined, false), undefined);
	assert.equal(startupIdleKey(body, body, { ...arrival, kind: 'handoff' }, true), undefined);
	assert.equal(startupIdleKey(body, body, { ...arrival, status: 'cancelled' }, true), undefined);
});

test('a playable street stance leaves space for the next command only when both motors are settled', () => {
	const body = { ...still, drive: 0, motor: 0 };
	const playable = { status: 'playable' };
	assert.equal(streetIdleBacklog(body, body, idle, playable), 0);
	assert.equal(streetIdleBacklog(body, body, { ...idle, buttons: 0 }, playable), 0);
	assert.equal(streetIdleBacklog(body, undefined, idle, playable), undefined);
	assert.equal(streetIdleBacklog(body, body, idle, undefined), undefined);
	assert.equal(streetIdleBacklog(body, body, idle, { status: 'pending' }), undefined);
	assert.equal(streetIdleBacklog(body, body, idle, { status: 'cancelled' }), undefined);
	for (const field of Object.keys(body)) {
		const moving = { ...body, [field]: 1 };
		assert.equal(streetIdleBacklog(moving, body, idle, playable), undefined, field);
		assert.equal(streetIdleBacklog(body, moving, idle, playable), undefined, field);
	}
	for (const input of [
		{ ...idle, mx: 1 }, { ...idle, my: 1 }, { ...idle, shot: 1 }, { ...idle, delayMs: 1 },
		...Object.values(BUTTON).filter(bit => bit !== BUTTON.explore).map(bit => ({ ...idle, buttons: idle.buttons | bit }))
	]) {
		assert.equal(streetIdleBacklog(body, body, input, playable), undefined);
	}
});

test('a player stopped at the end of the passage waits, but only while the room owes an answer', () => {
	const end = PIT_WORLD.roomSize / 2 + PIT_WORLD.passage;
	for (const at of [{ x: 0, y: end }, { x: 0, y: -end }, { x: end, y: 1 }, { x: -end, y: 1 }]) {
		const player = { vx: 0, vy: 0, ...at };
		assert.equal(waitsForRoom(player, room, 3), true);
		assert.equal(waitsForRoom(player, room, 0), false, 'a room that refuses the crossing still gets the next step');
	}
	assert.equal(waitsForRoom({ x: 0, y: end - 0.2, vx: 0, vy: 5 }, room, 3), false, 'the last steps of the passage are sent');
	assert.equal(waitsForRoom({ x: 0, y: end + 0.7, vx: 0, vy: 15 }, room, 3), false, 'a car drives on');
});

test('the airfield is larger than a room and has no doorway to wait at', () => {
	const parked = { x: -25, y: 1, vx: 0, vy: 0 };
	assert.equal(waitsForRoom(parked, AIRFIELD_ZONE, 3), false);
	assert.equal(waitsForRoom(parked, AIRFIELD_ZONE, PIT_RULES.inputCapacity), true);
});

test('at the input limit a command frame is left out before it takes a tap', () => {
	const walking = { x: 0, y: 0, vx: 0, vy: 5 };
	assert.equal(waitsForRoom(walking, room, PIT_RULES.inputCapacity - 1), false);
	assert.equal(waitsForRoom(walking, room, PIT_RULES.inputCapacity), true);
});
