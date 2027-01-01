import assert from 'node:assert/strict';
import test from 'node:test';
import { LEFT, RIGHT, UP, DOWN, LIGHT, HEAVY, GRAB, GUARD, EVADE } from '../src/mobpit/sparring/moves.ts';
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
		[5, 0.8, MODIFIER | HEAVY], [1, 0.8, MODIFIER | GRAB], [4, 0, EVADE], [0, 0, 0], [5, 0, 0]
	]) {
		padTap(input, [button], 0, 0, rt);
		assert.equal(input.read(false, false), WRESTLE | expected);
		assert.equal(input.read(false, false), WRESTLE);
	}
	input.pad(pad([2], 1, 0, 1, ''));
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
	for (const [button, rt, expected] of [[2, 0, LIGHT], [2, 0.9, HEAVY], [1, 0.9, GRAB], [3, 0.9, GUARD], [4, 0, EVADE], [0, 0, 0], [5, 0.9, 0]]) {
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
