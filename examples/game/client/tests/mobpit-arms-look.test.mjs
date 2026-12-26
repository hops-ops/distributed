import assert from 'node:assert/strict';
import test from 'node:test';

import { FIELDS, defaults } from '../src/mobpit/arms/arms-settings.ts';
import { COUNT, Latch, focalRatio, horizontalFov, lockPointer, mouseTurn, verticalFov, zoomedFov } from '../src/mobpit/arms/look.ts';

const D = Math.PI / 180;
const close = (a, b, eps = 1e-12) => assert.ok(Math.abs(a - b) <= eps * Math.max(1, Math.abs(b)), `${a} != ${b}`);
const hip = (o = {}) => ({ ...defaults(), ...o });

test('counts_to_angle_is_linear_at_any_speed: the same counts turn the view by the same angle however they arrive', () => {
	const o = hip({ sensitivity: 1.35 });
	// 1200 counts in one movement, as a flick, and as 1200 single counts, as a slow drag; and split at random.
	const one = mouseTurn(1200, -480, o);
	let yaw = 0, pitch = 0;
	for (let i = 0; i < 1200; i++) {
		const t = mouseTurn(1, i < 480 ? -1 : 0, o);
		yaw += t.yaw;
		pitch += t.pitch;
	}
	close(yaw, one.yaw, 1e-9);
	close(pitch, one.pitch, 1e-9);
	let left = 1200;
	let split = 0;
	for (let seed = 7; left > 0; ) {
		seed = (seed * 16807) % 2147483647;
		const n = Math.min(left, 1 + (seed % 97));
		split += mouseTurn(n, 0, o).yaw;
		left -= n;
	}
	close(split, one.yaw, 1e-9);
	// Exactly counts × 0.0024 × sensitivity: no acceleration, smoothing or clamp at any size of movement.
	for (const n of [1, 3, 40, 900, 25000]) close(mouseTurn(n, n, o).yaw / n, -COUNT * 1.35);
	assert.equal(COUNT, 0.0024);
	// No frame time is taken: the turn is a function of the counts and the options alone.
	assert.equal(mouseTurn.length, 3);
});

test('doubling_sensitivity_doubles_the_angle at the hip and behind the sights', () => {
	for (const s of [0.1, 0.5, 1, 2.5]) {
		for (const [aimed, focal] of [[0, 1], [1, 1 / 3.5], [0.4, 0.7]]) {
			const a = mouseTurn(37, -11, hip({ sensitivity: s, sightsMultiplier: 0.6 }), aimed, focal);
			const b = mouseTurn(37, -11, hip({ sensitivity: 2 * s, sightsMultiplier: 0.6 }), aimed, focal);
			close(b.yaw, 2 * a.yaw);
			close(b.pitch, 2 * a.pitch);
		}
	}
	// The sights multiplier and the focal ratio come in only behind the sights, and invert flips pitch alone.
	const at = hip({ sensitivity: 2, sightsMultiplier: 0.5 });
	close(mouseTurn(100, 100, at).yaw, -100 * COUNT * 2);
	close(mouseTurn(100, 100, at, 1, 0.25).yaw, -100 * COUNT * 2 * 0.5 * 0.25);
	const inverted = mouseTurn(100, 100, { ...at, invertY: true });
	close(inverted.yaw, mouseTurn(100, 100, at).yaw);
	close(inverted.pitch, -mouseTurn(100, 100, at).pitch);
});

test('field_of_view_keeps_hip_degrees_per_count and the hip is the chosen horizontal angle', () => {
	const per = (fov, aspect) => {
		const h = verticalFov(fov, aspect);
		// At the hip the view is the hip: the focal ratio is 1 whatever the angle.
		return -mouseTurn(1, 0, hip({ fov }), 0, focalRatio(h, h)).yaw / D;
	};
	const reference = per(90, 16 / 9);
	for (const fov of [FIELDS.fov.min, 80, 90, 103, FIELDS.fov.max])
		for (const aspect of [4 / 3, 16 / 9, 21 / 9, 0.6]) close(per(fov, aspect), reference);
	close(reference, COUNT / D);
	// The camera's vertical angle gives back the chosen horizontal one at every shape of window.
	for (const fov of [70, 90, 110]) for (const aspect of [4 / 3, 16 / 9, 32 / 9]) close(horizontalFov(verticalFov(fov, aspect), aspect), fov, 1e-9);
	// The default, 90 degrees across a 16:9 view, is 58.7 degrees tall (the old fixed 1.08 rad was 61.9, about 93.7 across).
	close(verticalFov(90, 16 / 9), 2 * Math.atan(9 / 16));
	assert.ok(Math.abs(verticalFov(90, 16 / 9) / D - 58.72) < 0.01);
	assert.ok(Math.abs(horizontalFov(1.08, 16 / 9) - 93.65) < 0.01);
	// Behind the sights the focal ratio is 1/zoom whatever the hip, so a sight magnifies the same at every field of view.
	for (const fov of [70, 90, 110]) {
		const h = verticalFov(fov, 16 / 9);
		close(focalRatio(zoomedFov(h, 3.5), h), 1 / 3.5);
	}
});

test('hold or toggle: held follows the input, toggled flips on each press and ignores the release', () => {
	const held = new Latch();
	assert.equal(held.press(true, 'hold'), true);
	assert.equal(held.press(true, 'hold'), true);
	assert.equal(held.press(false, 'hold'), false);
	const toggled = new Latch();
	assert.equal(toggled.press(true, 'toggle'), true);
	// The same press reported again is not a second press, and its release changes nothing.
	assert.equal(toggled.press(true, 'toggle'), true);
	assert.equal(toggled.press(false, 'toggle'), true);
	assert.equal(toggled.press(true, 'toggle'), false);
	assert.equal(toggled.press(false, 'toggle'), false);
	toggled.press(true, 'toggle');
	toggled.clear();
	assert.equal(toggled.on, false);
	assert.equal(toggled.press(true, 'toggle'), true);
	// The store's defaults: aim and sprint held, crouch toggled.
	assert.deepEqual([FIELDS.aim.value, FIELDS.crouch.value, FIELDS.sprint.value], ['hold', 'toggle', 'hold']);
});

test('pointer lock asks for raw counts and asks again without them when refused', async () => {
	const element = (answer) => {
		const calls = [];
		return {
			calls,
			requestPointerLock(options) {
				calls.push(options === undefined ? null : { ...options });
				return answer(options, calls.length);
			}
		};
	};
	const refused = (name) => Object.assign(new Error(name), { name });
	// Current Chromium: a promise that resolves.
	let el = element(() => Promise.resolve());
	assert.equal(await lockPointer(el, true), 'raw');
	assert.deepEqual(el.calls, [{ unadjustedMovement: true }]);
	// Unadjusted movement not supported: asked again, without it, and never rejected.
	el = element((o) => (o?.unadjustedMovement ? Promise.reject(refused('NotSupportedError')) : Promise.resolve()));
	assert.equal(await lockPointer(el, true), 'adjusted');
	assert.deepEqual(el.calls, [{ unadjustedMovement: true }, null]);
	// Thrown synchronously, as some builds do.
	el = element((o) => { if (o?.unadjustedMovement) throw refused('NotSupportedError'); });
	assert.equal(await lockPointer(el, true), 'adjusted');
	assert.deepEqual(el.calls, [{ unadjustedMovement: true }, null]);
	// Any other refusal is not retried and is swallowed.
	el = element(() => Promise.reject(refused('NotAllowedError')));
	assert.equal(await lockPointer(el, true), 'refused');
	assert.equal(el.calls.length, 1);
	// Older browsers return nothing.
	el = element(() => undefined);
	assert.equal(await lockPointer(el, true), 'raw');
	// Without a firearm the world asks as it always has, with no options.
	el = element(() => Promise.resolve());
	assert.equal(await lockPointer(el, false), 'adjusted');
	assert.deepEqual(el.calls, [null]);
	// No pointer lock at all.
	assert.equal(await lockPointer({}, true), 'refused');
});

test('lean_moves_the_eye_within_its_reach: a lean carries the eye sideways no further than 0.45 m, short of a wall, and rolls the view only as far as view motion allows', async () => {
	const { LEAN_REACH, LEAN_TIME, ROLL, leanClear, leanEye, leanFit, leanRoll, leanToward, leanWanted } = await import('../src/mobpit/arms/lean.ts');
	assert.equal(LEAN_REACH, 0.45);
	assert.equal(ROLL, 12);
	const pose = (lean, facing = 0, stance = 'standing', height = 1.74) => ({ stance, height, facing, lean });
	// Facing east, a full right lean carries the eye south (scene z is north) and a little down; never ahead or behind.
	for (const facing of [0, 0.9, -2.4]) {
		for (const lean of [-1, -0.5, 0.2, 1]) {
			for (const [stance, height] of [['standing', 1.74], ['crouched', 1.3]]) {
				const e = leanEye(pose(lean, facing, stance, height));
				close(Math.hypot(e.x, e.y, e.z), Math.abs(lean) * LEAN_REACH, 1e-9);
				const ahead = e.x * Math.cos(facing) + e.z * Math.sin(facing), right = e.x * Math.sin(facing) - e.z * Math.cos(facing);
				assert.ok(Math.abs(ahead) < 1e-9 && right * lean > 0 && e.y <= 0, JSON.stringify({ facing, lean, e }));
			}
		}
	}
	// Past a full lean is a full lean; prone, none.
	close(Math.hypot(...Object.values(leanEye(pose(3)))), LEAN_REACH, 1e-9);
	assert.deepEqual(leanEye(pose(1, 0, 'prone', 0.8)), { x: 0, y: 0, z: 0 });
	// What is asked: Q left, E right, both nothing; nothing while sprinting, in the air, prone or sliding.
	const body = { sprinting: false, air: false, prone: false, sliding: false };
	assert.deepEqual([[true, false], [false, true], [true, true]].map(([left, right]) => leanWanted({ left, right }, body)), [-1, 1, 0]);
	for (const k of ['sprinting', 'air', 'prone', 'sliding']) assert.equal(leanWanted({ left: false, right: true }, { ...body, [k]: true }), 0, k);
	// Eased to a full lean in LEAN_TIME at any frame rate, never past it, and back.
	for (const fps of [30, 60, 144, 241]) {
		let l = 0, t = 0;
		while (l < 1) (l = leanToward(l, 1, 1 / fps)), (t += 1 / fps);
		assert.equal(l, 1);
		assert.ok(Math.abs(t - LEAN_TIME) <= 1 / fps + 1e-9, `${fps}: ${t}`);
	}
	// Never faster than the room follows: a full lean (127) in six of its ticks (arms.rs LEAN_RATE 22 a tick, 30 a second).
	assert.ok(127 / LEAN_TIME <= 22 * 30);
	// A wall 0.3 m to the right of the eye: the lean is cut short so the eye and a head's breadth past it stay clear of it,
	// and the room, sweeping the same line, takes it. A wall on the left leaves a right lean whole.
	const eye = { x: 0, y: 1.5, z: 0 };
	const wallSouth = (at) => (from, dir, length) => (dir.z < -1e-6 && (from.z - at) / -dir.z <= length ? (from.z - at) / -dir.z : Infinity);
	const cut = leanFit(pose(1), eye, wallSouth(-0.6));
	assert.ok(cut > 0 && cut < 1, String(cut));
	const e = leanEye(pose(cut));
	assert.ok(leanClear(eye, e, wallSouth(-0.6)) && -e.z + 0.12 < 0.6, JSON.stringify(e));
	assert.equal(leanFit(pose(1), eye, wallSouth(-0.15)), 0, 'a wall at the shoulder: no lean');
	assert.equal(leanFit(pose(-1), eye, wallSouth(-0.6)), -1, 'leaning away from it');
	assert.equal(leanFit(pose(0.5), eye, () => Infinity), 0.5);
	assert.equal(leanClear(eye, leanEye(pose(1)), wallSouth(-0.4)), false, 'into the wall: the room refuses it');
	// The roll is view motion: 12° at full, half at reduced, none at off. The eye's offset above takes no setting at all.
	assert.deepEqual(['full', 'reduced', 'off'].map((m) => leanRoll(1, m)), [12, 6, 0]);
	assert.equal(leanRoll(-2, 'full'), -12);
});
