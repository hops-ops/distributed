import assert from 'node:assert/strict';
import test from 'node:test';
import { AIRFIELD_ZONE, BUTTON, PIT_RULES, PIT_WORLD } from '#mobpit';
import { settled, waitsForRoom } from '../src/mobpit/idle-input.ts';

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
