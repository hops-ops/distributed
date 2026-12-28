import assert from 'node:assert/strict';
import test from 'node:test';
import { AIRFIELD_ZONE, BUTTON, PIT_RULES, PIT_WORLD } from '#mobpit';
import { canSkipIdle, waitsForRoom } from '../src/mobpit/idle-input.ts';

const still = {
	vx: 0, vy: 0, vz: 0, dash: 0, cd: 0, air: 0, held: false,
	buf: 0, travel: 0, dead: false
};
const idle = { mx: 0, my: 0, yaw: 0, pitch: 0, buttons: BUTTON.explore, shot: 0, delayMs: 0 };
const waiting = (last, length = 12) => Array.from({ length }, (_, seq) => ({
	seq, input: seq === length - 1 ? last : idle, dtMs: 1000 / 30
}));

test('a stalled room still gets pet orders, the release and periodic idle updates', () => {
	const pending = [];
	const sent = [];
	let last = -Infinity;
	const command = BUTTON.bedTwo | BUTTON.noComp | BUTTON.dive | BUTTON.explore;
	for (let tick = 0; tick <= 150; tick++) {
		const input = tick === 20 ? { ...idle, buttons: command, shot: 5 }
			: tick === 22 ? { ...idle, buttons: command, shot: 3 }
			: tick === 70 ? { ...idle, buttons: command } : idle;
		const now = tick * 1000 / 30;
		if (canSkipIdle(still, input, pending, now - last)) continue;
		sent.push(tick);
		pending.push({ seq: sent.length, input, dtMs: 1000 / 30 });
		last = now;
	}
	assert.deepEqual(sent.slice(0, 12), Array.from({ length: 12 }, (_, i) => i));
	for (const tick of [20, 21, 22, 23, 70, 71]) assert.ok(sent.includes(tick));
	assert.ok(sent.length < 30);
	assert.ok([...sent, 150].every((tick, i) => !i || tick - sent[i - 1] <= 16));
	assert.equal(canSkipIdle(still, idle, waiting(idle, 11), 10), false);
	assert.equal(canSkipIdle(still, idle, undefined, 10), false);
	assert.equal(canSkipIdle(still, idle, waiting(idle), 500), false);
});

test('pending idle frames never suppress input changes, motion or a release', () => {
	const pending = waiting(idle);
	assert.equal(canSkipIdle(still, idle, pending, 35), true);
	for (const field of Object.keys(still)) {
		assert.equal(canSkipIdle({ ...still, [field]: 1 }, idle, pending, 35), false, field);
	}
	for (const diff of [
		{ mx: 1 }, { my: -1 }, { buttons: 0 }, { shot: 1 }, { delayMs: 10 },
		...Object.values(BUTTON).filter(bit => bit !== BUTTON.explore).map(bit => ({ buttons: idle.buttons | bit }))
	]) {
		const changed = { ...idle, ...diff };
		assert.equal(canSkipIdle(still, changed, pending, 35), false);
		assert.equal(canSkipIdle(still, idle, waiting(changed), 35), false);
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
