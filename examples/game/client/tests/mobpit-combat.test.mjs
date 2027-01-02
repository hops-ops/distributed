import assert from 'node:assert/strict';
import test from 'node:test';
import { BUTTON, PIT_RULES } from '#mobpit';
import { chargeButtons, chargeFireTime } from '../src/mobpit/charges.ts';
import { InputSampler } from '../src/shared/input.ts';
import { pitButtons, SPRINT, SwingCue } from '../src/mobpit/combat.ts';

test('a confirmed swing between frames draws once at the same footing, never after a fall or handoff', () => {
	const body = { x: -1.5, y: 4.5, z: -2.8, face: 0, swing: 0, dead: false };
	const cue = new SwingCue();
	const begin = () => cue.observe({ ...body, face: -Math.PI, swing: PIT_RULES.swingFrames }, 0);
	begin();
	cue.observe({ ...body, swing: 1 }, 167);
	cue.observe(body, 200);
	assert.equal(cue.missedFace(body, 420), -Math.PI);
	assert.equal(cue.missedFace(body, 430), undefined);
	begin();
	assert.equal(cue.missedFace({ ...body, swing: 4 }, 67), undefined);
	cue.observe({ ...body, swing: 1 }, 167);
	assert.equal(cue.missedFace(body, 201), undefined);
	for (const change of [{ z: 0 }, { x: -2 }, { dead: true }, { delay: 1200 }, { handoff: true }]) {
		cue.reset();
		begin();
		cue.observe(body, 200);
		if (change.handoff) cue.reset();
		assert.equal(cue.missedFace({ ...body, ...change }, change.delay ?? 420), undefined);
	}
});

test('ground charges override a held guard, preserve movement and share one fire cooldown', () => {
	const held = BUTTON.jump | BUTTON.dash | BUTTON.bedOne | BUTTON.aim | BUTTON.noComp;
	const base = BUTTON.jump | BUTTON.dash | BUTTON.bedTwo | BUTTON.fire;
	for (const [charge, modifier] of [['blast', 0], ['bore', BUTTON.bedOne], ['bomb', BUTTON.noComp]]) {
		assert.equal(chargeButtons(held, charge, false), base | modifier);
		assert.equal(chargeButtons(held, charge, true), base | modifier | BUTTON.aim);
		const cooldown = charge === 'bomb' ? PIT_RULES.bombCooldown : PIT_RULES.fireCooldown;
		const next = chargeFireTime(700, charge) + PIT_RULES.fireCooldown * 1000 / 30;
		assert.ok(Math.abs(next - (700 + cooldown * 1000 / 30)) < 1e-6);
	}
});

const foot = { air: 0, travel: 0, dash: 0, cd: 0, dead: false };
const keys = (target, code, type = 'keydown') => target.dispatchEvent(Object.assign(new Event(type), { code }));

test('a quick guard tap survives one command frame, never attacks, and clears on blur or pause', () => {
	const target = new EventTarget();
	let paused = false;
	const sampler = new InputSampler(target, () => paused, 'melee');
	const buttons = () => pitButtons(sampler.sample(), foot, false, false);
	keys(target, 'ShiftLeft');
	keys(target, 'ShiftLeft', 'keyup');
	assert.equal(buttons(), BUTTON.bedOne | BUTTON.aim);
	assert.equal(buttons(), 0);
	keys(target, 'ShiftRight');
	assert.equal(buttons(), BUTTON.bedOne | BUTTON.aim);
	assert.equal(buttons(), BUTTON.bedOne | BUTTON.aim);
	target.dispatchEvent(new Event('blur'));
	assert.equal(buttons(), 0);
	target.dispatchEvent(new Event('focus'));
	keys(target, 'Space');
	keys(target, 'KeyE');
	paused = true;
	assert.equal(buttons(), 0);
	paused = false;
	assert.equal(buttons(), 0);
	sampler.dispose();
});

test('standard gamepad LT guards, X attacks, LB is left to the wheel and background tabs release the pad', t => {
	const target = new EventTarget();
	const sampler = new InputSampler(target, undefined, 'melee');
	const pad = { mapping: 'standard', connected: true, axes: [], buttons: { 6: { value: 0.8 } } };
	Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => [pad] });
	t.after(() => { delete navigator.getGamepads; sampler.dispose(); });
	assert.equal(pitButtons(sampler.sample(), foot, false, false), BUTTON.bedOne | BUTTON.aim);
	target.dispatchEvent(new Event('blur'));
	assert.equal(sampler.sample().guard, false);
	target.dispatchEvent(new Event('focus'));
	pad.buttons = { 2: { pressed: true } };
	assert.equal(pitButtons(sampler.sample(), foot, false, false), BUTTON.attack);
	pad.buttons = { 4: { pressed: true } };
	assert.equal(pitButtons(sampler.sample(), foot, false, false), 0);
	assert.equal(sampler.sample('drive').alt, true);
	pad.buttons[5] = { pressed: true };
	assert.equal(sampler.sample().alt, false, 'no dodge while choosing');
	delete pad.buttons[4];
	assert.equal(pitButtons(sampler.sample(), foot, false, false), BUTTON.dash | BUTTON.aim);
	assert.equal(sampler.sample('drive').action, true);
});

test('a click of the left stick sprints until the stick is back in the middle, or until the next click', t => {
	const sampler = new InputSampler(new EventTarget(), undefined, 'melee');
	const pad = { mapping: 'standard', connected: true, axes: [0, -1], buttons: {} };
	Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => [pad] });
	t.after(() => { delete navigator.getGamepads; sampler.dispose(); });
	const sprints = (click, tilt = 1) => {
		pad.buttons = { 10: { pressed: click } };
		pad.axes = [0, -tilt];
		return pitButtons(sampler.sample(), foot, false, false) === SPRINT;
	};
	assert.deepEqual([sprints(false), sprints(true), sprints(true), sprints(false), sprints(false, 0.4)], [false, true, true, true, true]);
	assert.deepEqual([sprints(false, 0), sprints(false)], [false, false], 'the middle ends it');
	assert.deepEqual([sprints(true), sprints(false), sprints(true), sprints(false)], [true, true, false, false], 'so does a second click');
	// A guard, a strike, a ride and the water do not go with it.
	sprints(true);
	pad.buttons = { 6: { value: 1 } };
	assert.equal(pitButtons(sampler.sample(), foot, false, false), BUTTON.bedOne | BUTTON.aim);
	pad.buttons = { 2: { pressed: true } };
	assert.equal(pitButtons(sampler.sample(), foot, false, false), BUTTON.attack);
	pad.buttons = {};
	assert.equal(pitButtons(sampler.sample(), { ...foot, travel: 1 }, false, false), 0);
	assert.equal(sampler.sample('drive').sprint, false);
});

test('W tapped twice and held sprints, and Shift stays the guard', () => {
	const target = new EventTarget();
	const sampler = new InputSampler(target, undefined, 'melee');
	const press = (type, code, at) => target.dispatchEvent(Object.defineProperty(Object.assign(new Event(type, { cancelable: true }), { code }), 'timeStamp', { value: at }));
	const sprints = () => pitButtons(sampler.sample(), foot, false, false) === SPRINT;
	const taps = (...times) => times.map((at) => {
		press('keydown', 'KeyW', at);
		const now = sprints();
		press('keyup', 'KeyW', at + 60);
		return now;
	});
	assert.deepEqual(taps(1000, 1200), [false, true]);
	assert.equal(sprints(), false, 'only for as long as it is held');
	assert.deepEqual(taps(2000, 2400), [false, false], 'too slow');
	press('keydown', 'KeyW', 3000);
	press('keyup', 'KeyW', 3050);
	press('keydown', 'ArrowUp', 3100);
	assert.equal(sprints(), false, 'another key');
	press('keydown', 'ShiftLeft', 3200);
	assert.equal(pitButtons(sampler.sample(), foot, false, false), BUTTON.bedOne | BUTTON.aim);
	sampler.dispose();
});

test('driving preserves full lock and throttle together, then returns to a unit walking vector', () => {
	const target = new EventTarget();
	const sampler = new InputSampler(target, undefined, 'melee');
	for (const key of ['KeyA', 'KeyW', 'ShiftLeft']) keys(target, key);
	const car = sampler.sample('drive');
	assert.deepEqual([car.x, car.y], [-1, 1]);
	assert.equal(pitButtons(car, { ...foot, travel: 5 }, false, false), BUTTON.dash);
	const walking = sampler.sample();
	assert.ok(Math.abs(Math.hypot(walking.x, walking.y) - 1) < 1e-7);
	assert.ok(walking.guard && !walking.alt);
	sampler.dispose();
});

test('standard pad can take a ride, steer and meter either pedal without guard or fire', t => {
	const target = new EventTarget();
	const sampler = new InputSampler(target, undefined, 'melee');
	const pad = { mapping: 'standard', connected: true, axes: [-0.92, 0.09], buttons: { 3: { pressed: true } } };
	Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => [pad] });
	t.after(() => { delete navigator.getGamepads; sampler.dispose(); });
	assert.equal(pitButtons(sampler.sample(), foot, false, false, { interact: false }), BUTTON.interact);
	assert.ok(sampler.usingPad);
	pad.buttons = {};
	pad.axes = [0, 0];
	sampler.sample('drive');
	assert.ok(sampler.usingPad);
	pad.axes = [-0.92, -0.38];
	assert.equal(sampler.sample('drive').y, 0, 'diagonal steering never presses a pedal');
	keys(target, 'KeyW');
	assert.equal(sampler.usingPad, false);
	pad.buttons = { 7: { value: 0.67 } };
	const gas = sampler.sample('drive');
	assert.deepEqual([gas.x, gas.y, gas.fire, gas.guard], [-0.92, 0.67, false, false]);
	pad.buttons[6] = { value: 0.88 };
	const braking = sampler.sample('drive');
	assert.deepEqual([braking.x, braking.y, braking.fire, braking.guard], [-0.92, -0.88, false, false]);
	target.dispatchEvent(new Event('blur'));
	assert.equal(sampler.sample('drive').y, 0);
});

test('what is tapped while commands wait for the room is sent once, and never after a pause', t => {
	const pad = { mapping: 'standard', connected: true, axes: [0, 0], buttons: [] };
	Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => [pad] });
	t.after(() => { delete navigator.getGamepads; });
	for (const bindings of ['standard', 'melee']) {
		const target = new EventTarget();
		let paused = false;
		const sampler = new InputSampler(target, () => paused, bindings);
		const tap = () => {
			keys(target, 'KeyQ');
			pad.buttons[2] = pad.buttons[7] = { pressed: true, value: 1 };
			sampler.keep();
			keys(target, 'KeyQ', 'keyup');
			pad.buttons = [];
			sampler.keep();
		};
		tap();
		const { jump, action, fire, alt, kept } = sampler.sample();
		assert.deepEqual([jump, action, fire, alt, [...kept]], [true, true, true, false, [2, 7]], bindings);
		const next = sampler.sample();
		assert.deepEqual([next.jump, next.action, next.fire, next.kept.size], [false, false, false, 0], bindings);
		tap();
		paused = true;
		sampler.keep();
		paused = false;
		const resumed = sampler.sample();
		assert.deepEqual([resumed.jump, resumed.action, resumed.fire], [false, false, false], bindings);
		sampler.dispose();
	}
});

test('dodge uses camera aim through the last movement frame, preserving travel and exploration', () => {
	const target = new EventTarget();
	const sampler = new InputSampler(target, undefined, 'melee');
	for (const key of ['KeyA', 'KeyE']) {
		keys(target, key);
		keys(target, key, 'keyup');
	}
	const dodge = sampler.sample();
	assert.equal(dodge.x, -1);
	assert.equal(pitButtons(dodge, foot, false, true), BUTTON.dash | BUTTON.aim | BUTTON.explore);
	assert.equal(pitButtons(dodge, { ...foot, cd: 4 }, false, false), BUTTON.dash);
	const released = sampler.sample();
	assert.equal(pitButtons(released, { ...foot, dash: 1, cd: 40 }, false, false), BUTTON.aim);
	assert.equal(pitButtons(released, { ...foot, cd: 39 }, false, false), 0);
	for (const travel of [1, 2, 3, 4]) {
		assert.equal(pitButtons({ ...dodge, guard: true }, { ...foot, travel }, false, false), BUTTON.dash);
	}
	sampler.dispose();
});

test('use and planting own their command frames even with guard held', () => {
	const guard = { guard: true };
	assert.equal(pitButtons(guard, foot, false, false, { interact: true }), BUTTON.interact);
	const occupied = { interact: true, occupied: true };
	assert.equal(pitButtons(guard, foot, false, false, occupied), BUTTON.interact | BUTTON.seedOne);
	assert.equal(pitButtons({}, foot, false, false, occupied), BUTTON.interact);
	// Shift can be released after keydown but before the next command tick.
	assert.equal(pitButtons({}, foot, false, false, { ...occupied, pull: true }), BUTTON.interact | BUTTON.seedOne);
	assert.equal(pitButtons(guard, { ...foot, travel: 6 }, false, false, occupied), BUTTON.interact);
	const sowing = BUTTON.seedTwo | BUTTON.bedTwo;
	assert.equal(pitButtons({ ...guard, action: true, alt: true }, foot, true, true, { sowing }),
		sowing | BUTTON.aim | BUTTON.explore);
});

test('a guard held through a jump cannot become a fresh parry on landing', () => {
	const guard = { guard: true };
	assert.equal(pitButtons(guard, { ...foot, air: 1 }, false, false), BUTTON.bedOne);
	assert.equal(pitButtons(guard, { ...foot, dead: true }, false, false), 0);
});
