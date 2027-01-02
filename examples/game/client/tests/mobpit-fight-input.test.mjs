import assert from 'node:assert/strict';
import test from 'node:test';
import { LEFT, RIGHT, UP, DOWN, LIGHT, HEAVY, GRAB, GUARD, EVADE } from '../src/mobpit/sparring/moves.ts';
import { approachBlocked, approachLimit, attemptDisposition, choosePerson, contactInput, cyclePerson, entryStrength, gripCorrection, orbitStep, pairedOrbitRate, redirectStrike, refuseAttempt, runningToward, shoulderAngle, throwHeading } from '../src/mobpit/sparring/street-focus.ts';
import { fightChoice } from '../src/mobpit/sparring/destination.ts';
import { FieldInput, WRESTLE, MODIFIER } from '../src/mobpit/sparring/field-input.ts';

const pad = (pressed = [], x = 0, y = 0, rt = 0, mapping = 'standard') => ({
	mapping, axes: [x, y, 0, 0], buttons: Array.from({ length: 16 }, (_, i) => ({ pressed: pressed.includes(i), value: i === 7 ? rt : Number(pressed.includes(i)), touched: pressed.includes(i) }))
});
const tap = (input, code) => {
	assert.equal(input.keyDown(code), true);
	assert.equal(input.keyUp(code), true);
};
const padTap = (input, pressed, x = 0, y = 0, rt = 0) => {
	input.pad(pad(pressed, x, y, rt));
	input.pad(pad());
};

test('field keyboard keeps the wrestling scheme and captures directions and chords at press time', () => {
	const input = new FieldInput();
	assert.equal(input.read(false, false), WRESTLE);
	assert.equal(input.read(true, false), 0);
	assert.equal(input.keyDown('Space'), false);
	assert.equal(input.keyUp('Tab'), false);
	assert.equal(input.keyDown('toString'), false);
	input.keyDown('KeyA');
	assert.equal(input.read(false, false), WRESTLE | LEFT);
	assert.equal(input.read(false, false), WRESTLE | LEFT);
	input.keyUp('KeyA');
	tap(input, 'ArrowRight');
	assert.equal(input.read(false, false), WRESTLE | RIGHT);
	assert.equal(input.read(false, false), WRESTLE);
	input.keyDown('ShiftLeft');
	input.keyDown('KeyW');
	tap(input, 'KeyJ');
	input.keyUp('KeyW');
	input.keyUp('ShiftLeft');
	assert.equal(input.read(false, true), WRESTLE | MODIFIER | UP | LIGHT);
	assert.equal(input.read(false, true), WRESTLE);
	for (const [key, bits] of [['KeyJ', LIGHT], ['KeyK', HEAVY], ['KeyL', GRAB], ['KeyE', EVADE]]) {
		tap(input, key);
		assert.equal(input.read(false, true), WRESTLE | bits);
	}
});

test('combat presses are fresh edges and rapid followups survive several reads', () => {
	const input = new FieldInput();
	input.keyDown('KeyJ');
	assert.equal(input.read(false, false), WRESTLE | LIGHT);
	input.keyDown('KeyJ'); // OS repeat cannot turn a hold into a new attack.
	assert.equal(input.read(false, false), WRESTLE);
	assert.equal(input.read(false, true), WRESTLE);
	input.keyUp('KeyJ');
	tap(input, 'KeyL');
	input.keyDown('KeyS');
	tap(input, 'KeyK');
	input.keyUp('KeyS');
	tap(input, 'KeyJ');
	assert.equal(input.read(false, false), WRESTLE | GRAB);
	assert.equal(input.read(false, true), WRESTLE | DOWN | HEAVY);
	assert.equal(input.read(false, true), WRESTLE | LIGHT);
	tap(input, 'KeyJ');
	tap(input, 'KeyJ');
	assert.equal(input.read(false, true), WRESTLE); // Release before the next edge.
	assert.equal(input.read(false, true), WRESTLE | LIGHT);
	assert.equal(input.read(false, true), WRESTLE);
	assert.equal(input.read(false, true), WRESTLE | LIGHT);
	assert.equal(input.read(false, true), WRESTLE);
});

test('guard holds for dodge timing, a quick tap reverses, and Shift is kit specific', () => {
	const input = new FieldInput();
	tap(input, 'KeyU');
	assert.equal(input.read(false, true), WRESTLE | GUARD);
	assert.equal(input.read(false, true), WRESTLE);
	input.keyDown('KeyU');
	for (let tick = 0; tick < 8; tick++) assert.equal(input.read(false, false), WRESTLE | GUARD);
	input.keyUp('KeyU');
	assert.equal(input.read(false, false), WRESTLE);
	input.keyDown('ShiftRight');
	assert.equal(input.read(false, false), WRESTLE | MODIFIER);
	input.keyUp('ShiftRight');
	assert.equal(input.read(false, false), WRESTLE);
	input.keyDown('ShiftLeft');
	assert.equal(input.read(true, false), GUARD);
	assert.equal(input.read(true, false), GUARD);
	input.keyUp('ShiftLeft');
	assert.equal(input.read(true, false), 0);
	input.keyDown('KeyJ');
	assert.equal(input.read(true, false), LIGHT);
	assert.equal(input.read(true, false), LIGHT); // Normal armed slash hold.
	input.keyUp('KeyJ');
	assert.equal(input.read(true, false), 0);
	input.keyDown('KeyJ');
	assert.equal(input.read(false, false), WRESTLE | LIGHT);
	assert.equal(input.read(true, false), 0); // A held unarmed strike cannot arm a sword swing.
	input.keyUp('KeyJ');
});

test('standard pad dead zones, D-pad and standing combat chords match Meridian', () => {
	const input = new FieldInput();
	input.pad(pad([], 0.35, -0.43));
	assert.equal(input.read(false, false), WRESTLE);
	input.pad(pad([], -0.8, 0.7));
	assert.equal(input.read(false, false), WRESTLE | LEFT | DOWN);
	input.pad(pad([12, 15]));
	assert.equal(input.read(false, false), WRESTLE | UP | RIGHT);
	input.pad(pad());
	assert.equal(input.read(false, false), WRESTLE);
	for (const [button, rt, expected] of [
		[2, 0, LIGHT], [2, 0.34, LIGHT], [2, 0.8, HEAVY], [3, 0.8, MODIFIER | LIGHT],
		[5, 0.8, MODIFIER | HEAVY], [1, 0.8, MODIFIER | GRAB], [4, 0, 0], [0, 0, 0], [5, 0, EVADE]
	]) {
		padTap(input, [button], 0, 0, rt);
		assert.equal(input.read(false, false), WRESTLE | expected);
		assert.equal(input.read(false, false), WRESTLE);
	}
	input.pad(pad([2], 1, 0, 1, ''));
	assert.equal(input.read(false, false), WRESTLE);
});

test('the weapon wheel shoulder cannot dodge, and the other shoulder evades or releases a grip', () => {
	const input = new FieldInput();
	for (const grappling of [false, true]) {
		for (const rt of [0, 0.8]) {
			padTap(input, [4], 0, 0, rt);
			assert.equal(input.read(false, grappling), WRESTLE);
			padTap(input, [5], 0, 0, rt);
			assert.equal(input.read(false, grappling), WRESTLE | (rt && !grappling ? HEAVY | MODIFIER : EVADE));
			assert.equal(input.read(false, grappling), WRESTLE);
		}
	}
	input.pad(pad([5], -0.8));
	assert.equal(input.read(false, false), WRESTLE | LEFT | EVADE);
	assert.equal(input.read(false, false), WRESTLE | LEFT);
	input.pad(pad());
	assert.equal(input.read(false, false), WRESTLE);
});

test('grapple pad followups preserve stick direction and RT before the grip is acknowledged', () => {
	const input = new FieldInput();
	padTap(input, [1]);
	padTap(input, [0], 0, -0.8, 0.8);
	assert.equal(input.read(false, false), WRESTLE | GRAB);
	assert.equal(input.read(false, false), WRESTLE | UP | MODIFIER | HEAVY);
	// A confirmed grapple dispatches each stick direction and trigger chord.
	for (const [button, x, y, rt, expected] of [
		[2, -0.8, 0, 0, LEFT | LIGHT], [0, 0, 0.9, 0, DOWN | HEAVY],
		[2, 0, 0, 0.8, MODIFIER | LIGHT], [1, 0.8, 0, 0, RIGHT | GRAB],
		[3, 0, 0, 0.8, GUARD]
	]) {
		padTap(input, [button], x, y, rt);
		assert.equal(input.read(false, true), WRESTLE | expected);
		assert.equal(input.read(false, true), WRESTLE);
	}
	// Holding A while standing cannot morph into a grapple attack.
	input.pad(pad([0]));
	assert.equal(input.read(false, false), WRESTLE);
	assert.equal(input.read(false, true), WRESTLE);
	input.pad(pad());
	padTap(input, [0]);
	assert.equal(input.read(false, true), WRESTLE | HEAVY);
	input.clear();
	padTap(input, [1]);
	assert.equal(input.read(false, false), WRESTLE | GRAB);
	for (let i = 0; i < 22; i++) assert.equal(input.read(false, false), WRESTLE);
	padTap(input, [0]);
	assert.equal(input.read(false, false), WRESTLE); // A missed grab can't consume jump indefinitely.
});

test('armed pad maps basic attacks and guard without wrestling specials', () => {
	const input = new FieldInput();
	for (const [button, rt, expected] of [[2, 0, LIGHT], [2, 0.9, HEAVY], [1, 0.9, GRAB], [3, 0.9, GUARD], [4, 0, 0], [0, 0, 0], [5, 0.9, EVADE]]) {
		padTap(input, [button], 0, 0, rt);
		assert.equal(input.read(true, false), expected);
		assert.equal(input.read(true, false), 0);
	}
	input.pad(pad([3]));
	for (let tick = 0; tick < 8; tick++) assert.equal(input.read(true, false), GUARD);
	input.pad(undefined);
	assert.equal(input.read(true, false), 0);
});

test('touch pulses and focus clearing cannot leave stale attacks, modifiers or held pad guards', () => {
	const input = new FieldInput();
	input.touch(DOWN | GRAB);
	assert.equal(input.read(false, false), WRESTLE | DOWN | GRAB);
	input.touch(GUARD);
	assert.equal(input.read(false, false), WRESTLE | GUARD);
	input.touch(LIGHT | MODIFIER);
	assert.equal(input.read(false, false), WRESTLE | LIGHT | MODIFIER);
	input.keyDown('ShiftLeft');
	input.keyDown('KeyJ');
	input.pad(pad([3]));
	input.clear();
	assert.equal(input.read(false, false), WRESTLE);
	input.pad(pad([3])); // A physically held button must be released after focus clears.
	assert.equal(input.read(false, false), WRESTLE);
	input.pad(pad());
	input.pad(pad([3]));
	assert.equal(input.read(false, false), WRESTLE | GUARD);
	assert.equal(input.read(false, false), WRESTLE | GUARD);
	input.clear();
	assert.equal(input.read(false, false), WRESTLE);
});

test('holding touch controls walks and guards until each pointer releases', () => {
	const input = new FieldInput();
	input.touch(RIGHT, 2);
	input.touch(GUARD, 7);
	for (let i = 0; i < 10; i++) assert.equal(input.read(false, false), WRESTLE | RIGHT | GUARD);
	input.touch(0, 7);
	assert.equal(input.read(false, false), WRESTLE | RIGHT);
	input.touch(0, 2);
	assert.equal(input.read(false, false), WRESTLE);
	input.touch(LIGHT, 5);
	input.touch(0, 5);
	assert.equal(input.read(false, false), WRESTLE | LIGHT);
	assert.equal(input.read(false, false), WRESTLE);
});


test('RT+Y prioritizes a fresh reversal in the authoritative contact window', () => {
	const input = new FieldInput();
	input.pad(pad([2, 3], 0, 0, .8));
	assert.equal(input.read(false, false, true), WRESTLE | GUARD);
	input.pad(pad());
	assert.equal(input.read(false, false), WRESTLE | HEAVY);
	assert.equal(input.read(false, false), WRESTLE);
	input.pad(pad([3], 0, 0, .8));
	assert.equal(input.read(false, false, true), WRESTLE | GUARD);
	assert.equal(input.read(false, false, false), WRESTLE | GUARD); // A held reversal does not morph into a special.
	input.pad(pad());
	assert.equal(input.read(false, false), WRESTLE);
	padTap(input, [3], 0, 0, .8);
	assert.equal(input.read(false, false, false), WRESTLE | MODIFIER | LIGHT);

	// Even a release sample between guard taps must preserve the reversal
	// selected during the contact window instead of changing it into RT+Y.
	tap(input, 'KeyU');
	assert.equal(input.read(false, false), WRESTLE | GUARD);
	padTap(input, [3], 0, 0, .8);
	assert.equal(input.read(false, false, true), WRESTLE);
	assert.equal(input.read(false, false, false), WRESTLE | GUARD);
});

test('idle and blocked pad samples remember physical edges without starting combat', () => {
	const input = new FieldInput();
	input.pad(pad([2]));
	assert.equal(input.read(false, false), WRESTLE | LIGHT);
	input.clear(); // End of the previous fight while X is still held.
	input.pad(pad(), false); // Release occurs outside combat.
	input.pad(pad([2])); // New engagement opens with this fresh X press.
	assert.equal(input.read(false, false), WRESTLE | LIGHT);

	input.pad(pad([1], 1, 0, .8), false);
	input.clear(); // Stats/menu acquired while B and stick are held.
	input.pad(pad([1], 1, 0, .8), false);
	assert.equal(input.read(false, false), WRESTLE);
	input.pad(pad([1])); // The same held B must not replay on resume.
	assert.equal(input.read(false, false), WRESTLE);
	input.pad(pad());
	input.pad(pad([1]));
	assert.equal(input.read(false, false), WRESTLE | GRAB);
});

test('an authoritative grab approach keeps contextual A available beyond the local grace period', () => {
	const input = new FieldInput();
	padTap(input, [1]);
	assert.equal(input.read(false, false), WRESTLE | GRAB);
	for (let i = 0; i < 35; i++) assert.equal(input.read(false, true), WRESTLE);
	padTap(input, [0]);
	assert.equal(input.read(false, true), WRESTLE | HEAVY);
});

function person(id, x, y, options = {}) {
	return { id, x, y, distance: Math.hypot(x, y), available: true, visible: true, ...options };
}
const origin = { x: 0, y: 0 };
const ahead = { x: 1, y: 0 };

test('turning into a new punch switches only after confirmed contact and a clear change of direction', () => {
	const hit = (move, lead = null) => ({ lead, action: [move, 'Hit'], event: { kind: 'Landed', who: 0, action: move } });
	const first = person(7, 1, 0), next = person(2, 0, 1.85);
	const people = [first, person(9, 0.7, 0.4), next, person(11, 0, 1, { knockdown: 21 })];
	const turn = (s, keys = LIGHT, x = 0, y = 127) => redirectStrike(s, keys, first.id, people, origin, { x, y });
	for (const action of ['Jab', 'Cross', 'Hook']) {
		const s = hit(action);
		assert.equal(turn(s), next);
		assert.equal(turn(s, LIGHT, 117, 35), undefined);
		assert.equal(turn(s, LIGHT, 0, 24), undefined);
		assert.equal(turn({ ...s, action: ['Hit'] }), undefined);
		assert.equal(turn({ ...s, event: { ...s.event, who: 1 } }), undefined);
	}
	const slam = hit('Slam', 0);
	assert.equal(turn(slam, HEAVY), next);
	assert.equal(turn(slam, GRAB), undefined);
	assert.equal(turn({ ...slam, mount: true }), undefined);
	assert.equal(turn({ ...slam, event: { ...slam.event, kind: 'Gripped' } }), undefined);
	for (const move of ['Clinch', 'Ground', 'Control', 'Knee']) assert.equal(turn(hit(move, 0)), undefined);
	next.available = false;
	assert.equal(turn(slam), undefined);
});

test('a look toward the crowd and a directed attack choose real, available pedestrians', () => {
	const side = person(1, 0, 1), front = person(2, 3, 0), rear = person(3, -2, 0, { visible: false });
	const crowd = [person(4, 0.1, 0, { available: false }), side, front, rear];
	assert.equal(choosePerson(crowd, origin, ahead), front);
	assert.equal(choosePerson(crowd, origin, { x: 0, y: 100 }, 2.5, true), side);
	assert.equal(choosePerson(crowd, origin, { x: -1, y: 0 }, 2.5, true), rear);
	assert.equal(choosePerson([rear], origin, ahead, 2.5, true), undefined);
	assert.equal(choosePerson([rear], origin, ahead), undefined);
	assert.equal(choosePerson([person(1, 5.01, 0)], origin, ahead), undefined);
	assert.equal(choosePerson([person(1, 0.9, 0, { available: false })], origin, ahead, 2, true), undefined);
});

test('focus cycles in both directions around the player and keeps the current distant focus', () => {
	const far = person(1, 7, 0), right = person(2, 0, -2), left = person(3, 0, 2);
	const crowd = [far, right, left, person(4, 1, 1, { available: false }), person(5, 7, -1)];
	assert.equal(cyclePerson(crowd, origin, 1, 1), right);
	assert.equal(cyclePerson(crowd, origin, 1, -1), left);
	assert.equal(cyclePerson(crowd, origin, 3, -1), right);
	assert.equal(cyclePerson([], origin, 1, 1), undefined);
});

test('portrait focus keeps a walker inside the frame while the wide camera still clears the shoulder', () => {
	for (const aspect of [320 / 620, 410 / 844, 3 / 4, 16 / 10]) {
		for (const distance of [0.85, 1.25, 2.7, 3.77, 5, 7, 9.5]) {
			const desired = Math.min(0.84, 1.75 / distance);
			const offset = shoulderAngle(desired, distance, 4.5, aspect);
			const depth = Math.cos(0.26) * (4.5 + distance * Math.cos(offset));
			const fraction = distance * Math.sin(offset) / (depth * Math.tan(0.4) * aspect);
			assert.ok(fraction > 0 && fraction < 0.68);
			if (aspect > 1) assert.equal(offset, desired);
		}
	}
	const close = shoulderAngle(0.84, 0.85, 4.5, 410 / 844);
	assert.ok(close > 0.55);
	assert.ok(Math.abs(gripCorrection(Math.PI, 0, 1, close) - close) < 1e-10);
});

test('grip framing clears the nearer shoulder and preserves a clear view across the yaw seam', () => {
	for (const heading of [0, 1.9, -2.8, 4 * Math.PI]) {
		const back = heading + Math.PI;
		assert.ok(gripCorrection(back, heading, 1) > 0);
		assert.ok(gripCorrection(back, heading, -1) < 0);
		assert.ok(gripCorrection(back + 0.3, heading, -1) > 0);
		assert.ok(gripCorrection(back - 0.3, heading, 1) < 0);
		assert.equal(gripCorrection(back + 1, heading, -1), 0);
	}
});

test('focused punches clear the shoulder by the jab without steering an unfocused strike', () => {
	for (const action of ['Jab', 'Cross', 'Hook', 'Uppercut', 'BodyShot', 'Knee', 'Kick']) {
		assert.equal(pairedOrbitRate(action, 0, false), 0);
		const rate = pairedOrbitRate(action, 0, true);
		assert.ok(rate > 0 && rate < 4.5);
		// A target change after a slam put the next punch five degrees
		// off axis. The jab has seven 30 Hz ticks before impact.
		for (const side of [-1, 1]) {
			let yaw = Math.PI + 0.087 * side;
			const offset = shoulderAngle(0.84, 0.885, 4.5, 16 / 10);
			for (let i = 0; i < 12; i++) {
				const step = orbitStep(gripCorrection(yaw, 0, side, offset), rate, 1 / 60);
				assert.ok(step * side >= 0 && Math.abs(step) <= 0.06);
				yaw += step;
			}
			assert.ok(0.885 * Math.abs(Math.sin(yaw)) > 0.50);
		}
	}
	assert.equal(orbitStep(gripCorrection(1.2, 0, 1), 3, 1 / 60), 0);
});

test('a turned landing keeps the person underneath visible from either end without following the pivot', () => {
	const grip = 1.85, landing = grip + 0.87;
	for (const end of [0, Math.PI]) {
		// A lamppost turns this slam 50 degrees, putting the player
		// directly between the camera and the pedestrian on the floor.
		const yaw = grip + 0.83 + end;
		assert.equal(pairedOrbitRate('Slam', 9), 0);
		const rate = pairedOrbitRate('Slam', 15);
		assert.ok(rate > 0 && rate < pairedOrbitRate('Clinch', 15));
		const turn = gripCorrection(yaw, landing, 1);
		assert.ok(turn > 0 && turn < rate);
		assert.equal(gripCorrection(yaw + turn + 0.01, landing, 1), 0);
	}
	for (const action of ['Reap', 'Mount', 'Control', 'Ground', 'Bridge']) assert.ok(pairedOrbitRate(action, 20) > 0);
	for (const action of ['Ready', 'Whip', 'Clothesline', 'Rise']) assert.equal(pairedOrbitRate(action, 20), 0);
});

test('a whip keeps the camera-relative heading including diagonals', () => {
	for (const [dir, yaw] of [[UP, 0], [LEFT, Math.PI / 2], [RIGHT, -Math.PI / 2],
		[DOWN, Math.PI], [RIGHT | UP, -Math.PI / 4], [LEFT | DOWN, 3 * Math.PI / 4]]) {
		for (const view of [0, 1.5, -2.8]) {
			const sent = throwHeading(dir | GRAB, { x: Math.cos(view), y: Math.sin(view) });
			assert.ok(Math.cos(sent - view - yaw) > 0.99999);
		}
	}
});

test('direct street visits and old combat links are ordinary city visits', () => {
	for (const name of ['street', 'spar', 'practice', 'counter', 'sword', 'waves']) {
		assert.equal(fightChoice(new URLSearchParams({ fight: name })), true);
	}
	for (const params of ['', 'fight=other', 'city=1', 'world=habitats']) {
		assert.equal(fightChoice(new URLSearchParams(params)), false);
	}
});

test('a running strike needs prior speed, a nearby target and continued forward input', () => {
	const runner = { ...origin, vx: 4.9, vy: 0 }, target = { x: 1.55, y: 0.32 };
	assert.equal(runningToward(runner, target, { x: 127, y: 0 }), true);
	assert.equal(runningToward(runner, target, { x: 0, y: 127 }), false);
	assert.equal(runningToward(runner, target, { x: 42, y: 0 }), false);
	assert.equal(runningToward(origin, target, { x: 127, y: 0 }), false);
	assert.equal(runningToward(runner, { x: 0.68, y: 0 }), false);
	assert.equal(runningToward(runner, { x: -1.3, y: 0 }), false);
	assert.equal(runningToward(runner, { x: 3, y: 0 }), false);
	for (const flag of ['knockdown', 'stumble']) {
		const down = person(3, 1, 0, { [flag]: 12 });
		const next = person(4, 2, 0.4);
		assert.equal(choosePerson([down, next], origin, ahead), next);
		assert.equal(cyclePerson([down, next], origin, 3, 1), next);
	}
});

test('an approach closes the gap on a departing walker and stays cancellable by a dodge', () => {
	const a = { keys: LIGHT, running: false };
	for (const [vx, expected] of [[-2, .95], [0, .95], [1.2, .83], [4.3, .8]]) {
		const p = person(1, 1, 0, { vx, vy: -3 });
		assert.equal(entryStrength(a, p, ahead, expected), 0);
		assert.ok(entryStrength(a, p, ahead, expected + 0.01) > 0);
	}
	const run = { ...a, running: true };
	assert.equal(entryStrength(run, person(1, 1, 0), ahead, 1.48), 0);
	assert.equal(entryStrength(run, person(1, 1, 0), ahead, 1.49), 127);
	const input = new FieldInput();
	tap(input, 'KeyL');
	assert.ok(!input.evading);
	padTap(input, [4]);
	assert.ok(!input.evading);
	padTap(input, [5]);
	assert.ok(input.evading);
	input.discardActions();
	assert.ok(!input.evading);
	assert.equal(input.read(false, false), WRESTLE);
});

test('switching after a hit closes the last step on a pedestrian making room', () => {
	const a = { keys: LIGHT, running: false };
	// stand_clear walks at 2.9 m/s. The old brake settled at the same
	// speed. Start at the final quarter metre of the approach.
	const p = person(1, 1, 0, { vx: 2.9, vy: 0 });
	let gap = 1.05;
	for (let i = 0; i < 6; ++i) {
		const drive = entryStrength(a, p, ahead, gap);
		if (!drive) break;
		assert.ok(drive <= 127);
		gap -= (Math.round(drive) * 5 / 127 - p.vx) / 30;
	}
	assert.equal(entryStrength(a, p, ahead, gap), 0);
	assert.ok(gap > .7);
	// A lateral step or a person coming toward us should still brake.
	assert.equal(entryStrength(a, { ...p, vx: 0, vy: 2.9 }, ahead, 1), 79);
	assert.equal(entryStrength(a, { ...p, vx: -2.9 }, ahead, 1), 79);
});

test('a pause between approach samples is not time spent walking into a wall', () => {
	const a = { id: 12, keys: LIGHT, running: false, until: 2400 };
	assert.equal(approachBlocked(a, origin, 0), false);
	assert.equal(approachBlocked(a, { x: 0.23, y: 0 }, 97), false);
	// We saw no new movement commands during the one-second frame gap.
	assert.equal(approachBlocked(a, { x: 0.26, y: 0 }, 1156), false);
	assert.equal(approachBlocked(a, { x: 0.32, y: 0 }, 1189), false);
	assert.equal(approachBlocked(a, { x: 0.46, y: 0 }, 1222), false);
});

test('a car blocking the approach returns control even when the walker is still moving', () => {
	const a = {id: 12, keys: GRAB, running: false, until: 2400};
	assert.equal(approachBlocked(a, origin, 0), false);
	assert.equal(approachBlocked(a, { x: 0.21, y: 0.1 }, 360), false);
	for (let t = 400; t <= 800; t += 40) {
		assert.equal(approachBlocked(a, { x: 0.22, y: 0.08 }, t), false);
	}
	assert.equal(approachBlocked(a, { x: 0.20, y: 0.07 }, 840), true);
	// A distance correction can start a fresh approach.
	const retry = refuseAttempt(2, { ...a, sent: 860 }, 875, { discardActions() { assert.fail(); } });
	assert.equal(approachBlocked(retry, { x: 0.2, y: 0.08 }, 920), false);
});

test('holding forward stops short of a focused person and leaves the other axis alone', () => {
	const focus = person(9, 0.8, 0);
	const walk = (x, y) => approachLimit(origin, [focus], 9, x, y);
	assert.deepEqual(walk(127, 0), { mx: 0, my: 0 });
	assert.deepEqual(walk(70, -92), { mx: 0, my: -92 });
	assert.deepEqual(walk(-127, 0), { mx: -127, my: 0 });
	assert.deepEqual(approachLimit(origin, [person(1, 0.38, 0.38)], 0, 89, 89), { mx: 0, my: 0 });
	assert.deepEqual(approachLimit(origin, [person(4, 0, 0.75, { available: false })], 0, 0, 127), { mx: 0, my: 127 });
});

test('cancelling an approach discards a queued throw but preserves normal directions', () => {
	const input = new FieldInput();
	input.keyDown('KeyW');
	tap(input, 'KeyL');
	tap(input, 'KeyK');
	assert.equal(input.read(false, false), WRESTLE | UP | GRAB);
	input.discardActions();
	assert.equal(input.read(false, false), WRESTLE | UP);
	padTap(input, [0]);
	assert.equal(input.read(false, false), WRESTLE | UP);
	input.keyUp('KeyW');
	assert.equal(input.read(false, false), WRESTLE);
});

test('RT+Y belongs to combat across delayed command ticks, plain Y stays available to the city', () => {
	const input = new FieldInput();
	input.pad(pad([3]));
	assert.equal(input.modifiedY, false);
	input.pad(pad());
	input.discardActions();
	input.pad(pad([3], 0, 0, .8));
	assert.equal(input.modifiedY, true);
	input.pad(pad());
	assert.equal(input.modifiedY, true);
	assert.equal(input.read(false, false), WRESTLE | MODIFIER | LIGHT);
	assert.equal(input.modifiedY, false);
});


test('an unsent approach survives its own mobile windup and can still commit', () => {
	const input = new FieldInput();
	tap(input, 'KeyL');
	tap(input, 'KeyK');
	const attempt = { id: 6, keys: input.read(false, false), running: false, until: 2400 };
	const windup = { rival: 6, action: 17, mobile: true };
	assert.equal(attempt.keys, WRESTLE | GRAB);
	assert.equal(attemptDisposition(attempt, windup), 'keep');
	assert.equal(contactInput(windup, attempt, 6, 0, undefined), 'approach');
	// The outgoing approach sends the saved press; the next snapshot
	// acknowledges it and leaves the buffered throw available to play.
	const sent = { ...attempt, sent: 120 };
	assert.equal(attemptDisposition(sent, windup), 'accepted');
	assert.equal(input.read(false, true), WRESTLE | HEAVY);
	assert.equal(attemptDisposition(attempt, { ...windup, mobile: false }), 'accepted');
	assert.equal(attemptDisposition(attempt, { ...windup, rival: 2 }), 'keep');
	assert.equal(attemptDisposition(attempt, { ...windup, rival: 2, mobile: false }), 'abandon');
	assert.equal(contactInput(windup, undefined, 2, LIGHT, undefined), 'approach');
	assert.equal(contactInput(windup, undefined, 2, GUARD, undefined), 'play');
});

test('refusing an already acknowledged throw drops follow-ups without cancelling movement', () => {
	const input = new FieldInput();
	input.keyDown('KeyW');
	tap(input, 'KeyL');
	tap(input, 'KeyK');
	assert.equal(input.read(false, false), WRESTLE | UP | GRAB);
	// The opening has already been acknowledged, so no attempt exists.
	// A failed landing must still wipe the queued heavy attack.
	assert.equal(refuseAttempt(3, undefined, 80, input), undefined);
	assert.equal(input.read(false, false), WRESTLE | UP);
	padTap(input, [0]);
	assert.equal(input.read(false, false), WRESTLE | UP);
	// A single reach retry is different: the original command and its
	// follow-up survive until the same target accepts or refuses again.
	tap(input, 'KeyL');
	tap(input, 'KeyK');
	const attempt = { id: 6, keys: input.read(false, false), running: false, until: 1300, sent: 100 };
	const retry = refuseAttempt(2, attempt, 120, input);
	assert.deepEqual(retry, { ...attempt, running: false, sent: undefined, retried: true, until: 880 });
	assert.equal(input.read(false, true), WRESTLE | UP | HEAVY);
	tap(input, 'KeyJ');
	assert.equal(refuseAttempt(2, { ...retry, sent: 180 }, 200, input), undefined);
	assert.equal(input.read(false, false), WRESTLE | UP);
});

test('releasing a guard during a mobile windup sends one explicit neutral play frame', () => {
	const input = new FieldInput();
	const windup = { rival: 6, action: 17, mobile: true };
	input.keyDown('KeyU');
	const held = input.read(false, false);
	assert.equal(held, WRESTLE | GUARD);
	assert.equal(contactInput(windup, undefined, 0, held, undefined), 'play');
	// The authoritative action may already be planted, even though its
	// last received row still says mobile.
	input.keyUp('KeyU');
	const released = input.read(false, false);
	assert.equal(released, WRESTLE);
	assert.equal(contactInput(windup, undefined, 0, released, 17), 'play');
	assert.equal(contactInput(windup, undefined, 0, released, undefined), 'walk');
	assert.equal(contactInput({ ...windup, action: 18 }, undefined, 0, released, 17), 'walk');
	assert.equal(contactInput({ ...windup, mobile: false }, undefined, 0, released, undefined), 'play');
});

test('a distance retry keeps one directional follow-up if the new reply beats the next sample', () => {
	const input = new FieldInput();
	tap(input, 'KeyL');
	const attempt = { id: 8, keys: input.read(false, false), running: false, until: 1300, sent: 100, opener: 72 };
	input.keyDown('KeyW');
	tap(input, 'KeyK');
	input.keyUp('KeyW');
	attempt.queued = { keys: input.followUp(true), yaw: 0.3 };
	const retry = refuseAttempt(2, attempt, 140, input);
	assert.ok(retry && !retry.opener && !retry.queued);
	assert.equal(input.read(false, true), WRESTLE);
	assert.equal(input.read(false, true), WRESTLE | UP | HEAVY);
	assert.equal(input.read(false, true), WRESTLE);
	tap(input, 'KeyJ');
	assert.equal(input.read(false, false), WRESTLE | LIGHT);
	input.keyDown('ShiftLeft');
	tap(input, 'KeyK');
	assert.equal(input.followUp(false), WRESTLE | MODIFIER | HEAVY);
});

test('an unconfirmed entry forwards a fresh throw or combo but preserves defense', () => {
	const input = new FieldInput();
	padTap(input, [1]);
	padTap(input, [0], 0, -1);
	assert.equal(input.read(false, false), WRESTLE | GRAB);
	assert.equal(input.followUp(true), WRESTLE | UP | HEAVY);
	assert.equal(input.followUp(true), 0);
	tap(input, 'KeyJ');
	tap(input, 'KeyJ');
	assert.equal(input.read(false, false), WRESTLE | LIGHT);
	assert.equal(input.followUp(false), WRESTLE | LIGHT);
	assert.equal(input.followUp(false), 0);
	tap(input, 'KeyU');
	assert.equal(input.followUp(false), 0);
	assert.equal(input.read(false, false), WRESTLE | GUARD);
});

test('a reply between the opener and repeated taps never loses a release on the wire', () => {
	for (const [key, button] of [['KeyJ', LIGHT], ['KeyL', GRAB], ['KeyK', HEAVY]]) {
		for (const delay of [0, 1, 2, 3]) {
			const input = new FieldInput();
			for (let i = 0; i < 3; i++) tap(input, key);
			const grip = button === GRAB;
			const received = [input.read(false, false)];
			for (let i = 0; i < delay; i++) {
				const second = input.followUp(grip);
				if (second) {
					// A tagged Follow inserts a release in the room. An idle
					// movement packet before acknowledgement sends no fight keys.
					received.push(WRESTLE, second);
					break;
				}
			}
			for (let i = 0; i < 6; i++) received.push(input.read(false, grip));
			const edges = received.filter((x, i) => (x & button) && !(received[i - 1] & button));
			assert.equal(edges.length, 3, key + ' delay ' + delay + ' received ' + received);
		}
	}
});

test('a continued stride clears a grounded opponent on either side', () => {
	for (const y of [0, -0.15, 0.15]) {
		const me = { ...origin };
		const down = person(7, 1.25, y, { knockdown: 18 });
		for (let i = 0; i < 20; i++) {
			const { mx, my } = approachLimit(me, [down], 0, 127, 0);
			assert.ok(Math.abs(Math.hypot(mx, my) - 127) < 1);
			me.x += mx / 127 / 6;
			me.y += my / 127 / 6;
			assert.ok(Math.hypot(down.x - me.x, down.y - me.y) > 0.75);
		}
		assert.ok(me.x > down.x + 1);
		if (y) assert.ok(me.y * y < 0);
	}
});
