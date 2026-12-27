import assert from 'node:assert/strict';
import test from 'node:test';

import { defaults } from '../src/mobpit/arms/arms-settings.ts';
import { FOLLOW, FOLLOW_JUMP, FOLLOW_REACH, NUDGE, RAMP, RATE, Ramp, Rumble, deadZone, follow, followShare, nudge, respond, seenFor, slowdown, spend, stickTurn } from '../src/mobpit/arms/pad-aim.ts';
import { Clouds, LIFE_MS, START } from '../src/mobpit/arms/smoke.ts';
import { SLACK, block, clear, useWorld } from '../src/mobpit/arms/sight.ts';

const D = Math.PI / 180;
const close = (a, b, eps = 1e-12) => assert.ok(Math.abs(a - b) <= eps * Math.max(1, Math.abs(b)), `${a} != ${b}`);
const options = (o = {}) => ({ ...defaults(), ...o });
/** The armed stick before this task: gamepad.ts's 0.16 radial dead zone, then controls.ts's curve and flat rates. */
function before(rx, ry, look = 1) {
	const mag = Math.hypot(rx, ry), scale = mag > 0.16 ? Math.min(1, (mag - 0.16) / 0.84) / mag : 0;
	const curve = (v) => v * (0.45 + 0.55 * Math.abs(v));
	return { yaw: curve(rx * scale) * 3.4 * look, pitch: curve(ry * scale) * 2.3 * look };
}
const DEFLECTIONS = [0, 0.1, 0.16, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 0.95, 1];

test('turn_rate_by_deflection: the defaults turn as the stick did before, and each option changes the rate as it says', () => {
	const o = options();
	// With every default, at every deflection, across, up and on a diagonal, hip and behind the sights: the old rate exactly.
	for (const v of DEFLECTIONS) for (const [x, y] of [[v, 0], [0, v], [-v, v * 0.6], [v * 0.7, -v * 0.7]]) for (const look of [1, 0.6]) {
		const now = stickTurn(x, y, o, 0, look < 1 ? 1 : 0, look), was = before(x, y, look);
		close(now.yaw, was.yaw);
		close(now.pitch, was.pitch);
	}
	// The table of rates (degrees a second across) by deflection for each curve, at the defaults otherwise.
	const table = {};
	for (const curve of ['linear', 'standard', 'dynamic']) table[curve] = DEFLECTIONS.map((v) => +(stickTurn(v, 0, options({ curve })).yaw / D).toFixed(1));
	console.log('degrees a second across, by deflection ' + DEFLECTIONS.join(' ') + '\n' + JSON.stringify(table));
	assert.deepEqual(table.standard.slice(0, 3), [0, 0, 0], 'inside the dead zone nothing turns');
	assert.equal(table.standard.at(-1), +(RATE.yaw / D).toFixed(1), 'full deflection is the full rate');
	// Curves: linear follows the stick; dynamic is finer than standard near the centre and meets it at full.
	for (const v of [0.25, 0.5, 0.75]) {
		close(respond(v, 'linear'), v);
		close(respond(v, 'dynamic'), v * v);
		assert.ok(respond(v, 'dynamic') < respond(v, 'standard') && respond(v, 'standard') < respond(v, 'linear'));
		close(respond(-v, 'dynamic'), -v * v);
	}
	for (const curve of ['linear', 'standard', 'dynamic']) close(respond(1, curve), 1);
	// Dead zone: nothing inside it, full at the rim, rescaled between; 0 leaves the stick raw.
	for (const zone of [0, 0.08, 0.16, 0.3, 0.4]) {
		assert.deepEqual(deadZone(zone * 0.99, 0, zone), [0, 0]);
		close(deadZone(1, 0, zone)[0], 1);
		close(deadZone(0.7, 0, zone)[0], zone ? (0.7 - zone) / (1 - zone) : 0.7);
		close(Math.hypot(...deadZone(0.5, 0.5, zone)), (Math.SQRT1_2 - zone) / (1 - zone), 1e-9);
	}
	assert.equal(stickTurn(0.25, 0, options({ deadZone: 0.3 })).yaw, 0);
	assert.ok(stickTurn(0.25, 0, options({ deadZone: 0.1 })).yaw > stickTurn(0.25, 0, o).yaw);
	// Horizontal and vertical rates scale their own axis alone.
	for (const v of [0.4, 1]) {
		close(stickTurn(v, v, options({ stickX: 2 })).yaw, 2 * stickTurn(v, v, o).yaw);
		close(stickTurn(v, v, options({ stickX: 2 })).pitch, stickTurn(v, v, o).pitch);
		close(stickTurn(v, v, options({ stickY: 0.5 })).pitch, 0.5 * stickTurn(v, v, o).pitch);
		close(stickTurn(v, v, options({ stickY: 0.5 })).yaw, stickTurn(v, v, o).yaw);
	}
	// The sights multiplier comes in with the sights, on both axes; invert flips the vertical alone.
	close(stickTurn(0.6, 0.6, options({ stickSights: 0.5 }), 0, 1).yaw, 0.5 * stickTurn(0.6, 0.6, o, 0, 1).yaw);
	close(stickTurn(0.6, 0.6, options({ stickSights: 0.5 }), 0, 0.5).pitch, 0.75 * stickTurn(0.6, 0.6, o, 0, 0.5).pitch);
	close(stickTurn(0.6, 0.6, options({ stickSights: 0.5 }), 0, 0).yaw, stickTurn(0.6, 0.6, o).yaw);
	close(stickTurn(0.6, 0.6, options({ stickInvertY: true })).pitch, -stickTurn(0.6, 0.6, o).pitch);
	close(stickTurn(0.6, 0.6, options({ stickInvertY: true })).yaw, stickTurn(0.6, 0.6, o).yaw);
	// The ramp: nothing below full deflection or before its delay; then extra speed across rises over `rise` to 1 + turnRamp.
	const ramp = new Ramp(), dt = 1 / 60, steps = [];
	for (let t = 0; t < 1; t += dt) steps.push(stickTurn(1, 0, o, ramp.step(1, dt)).yaw);
	const base = stickTurn(1, 0, o).yaw;
	assert.ok(steps.slice(0, Math.floor(RAMP.delay / dt) - 1).every((r) => r === base), 'none before the delay');
	close(steps.at(-1), base * (1 + o.turnRamp));
	for (let i = 1; i < steps.length; i++) assert.ok(steps[i] >= steps[i - 1] && steps[i] <= base * (1 + o.turnRamp) + 1e-12);
	assert.equal(ramp.step(0.9, dt), 0, 'easing off full deflection drops the ramp');
	for (let i = 0; i < 120; i++) assert.equal(ramp.step(0.94, dt), 0, 'just short of full deflection never ramps');
	close(stickTurn(1, 0, options({ turnRamp: 0 }), 1).yaw, base);
	close(stickTurn(1, 0, options({ turnRamp: 1 }), 1).yaw, 2 * base);
	close(stickTurn(1, 0, options({ turnRamp: 1 }), 1, 1).yaw, base, 1e-12);
	close(stickTurn(0, 1, options({ turnRamp: 1 }), 1).pitch, stickTurn(0, 1, o).pitch);
	// Slowdown: on a body the rate falls by its depth, and off a body it returns to 1.
	close(slowdown(0, 10), 0.55);
	assert.equal(slowdown(5 * D, 10), 1);
	assert.ok(slowdown(0.5 * D, 10) > 0.55 && slowdown(0.5 * D, 10) < 1);
});

test('following_is_bounded_and_zero_without_input: at most sixty per cent of a body\'s motion, and none for a centred stick, a hidden body, a mouse or with assist off', () => {
	const on = { assist: true, stick: true, deflection: 0.5, visible: true, miss: 0 };
	assert.equal(FOLLOW, 0.6);
	close(followShare(on), 0.6);
	assert.equal(followShare({ ...on, deflection: 0 }), 0, 'a centred stick');
	assert.equal(followShare({ ...on, visible: false }), 0, 'behind cover');
	assert.equal(followShare({ ...on, stick: false }), 0, 'a mouse');
	assert.equal(followShare({ ...on, assist: false }), 0, 'assist off');
	assert.equal(followShare({ ...on, miss: FOLLOW_REACH }), 0, 'at the edge of its reach');
	assert.ok(followShare({ ...on, miss: FOLLOW_REACH / 2 }) < 0.6);
	// Whatever comes in, the turn is never more than 0.6 of the body's motion, along it, and nothing for a jump.
	let seed = 3;
	const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
	for (let i = 0; i < 5000; i++) {
		const share = followShare({ assist: true, stick: true, deflection: rnd(), visible: true, miss: rnd() * 6 * D }) * (rnd() < 0.1 ? 3 : 1);
		const motion = { yaw: (rnd() - 0.5) * 0.05, pitch: (rnd() - 0.5) * 0.02 };
		const f = follow(share, motion);
		assert.ok(Math.hypot(f.yaw, f.pitch) <= FOLLOW * Math.hypot(motion.yaw, motion.pitch) + 1e-15);
		assert.ok(f.yaw * motion.yaw >= 0 && f.pitch * motion.pitch >= 0, 'with the body, never against it');
	}
	assert.deepEqual(follow(0.6, { yaw: FOLLOW_JUMP * 1.01, pitch: 0 }), { yaw: 0, pitch: 0 });
	assert.deepEqual(follow(0, { yaw: 0.01, pitch: 0 }), { yaw: 0, pitch: 0 });
	// Against a body crossing at 10° a second, a stick that turns 6° a second keeps the reticle on it for longer with following.
	const held = (assist) => {
		let view = 0, body = 0, on = 0;
		for (let t = 0; t < 3; t += 1 / 60) {
			const before = body;
			body += 10 * D / 60;
			const miss = Math.max(0, Math.abs(body - view) - 0.8 * D);
			const k = followShare({ assist, stick: true, deflection: 0.5, visible: true, miss });
			view += 6 * D / 60 * (assist ? slowdown(miss, 12) : 1) + follow(k, { yaw: body - before, pitch: 0 }).yaw;
			if (miss === 0) on += 1 / 60;
		}
		return on;
	};
	assert.ok(held(true) > 2 * held(false), `with ${held(true).toFixed(2)} s, without ${held(false).toFixed(2)} s`);
});

test('nudge_is_bounded_and_off_by_default: toward a seen body inside five degrees by three at most, within the time to sights', () => {
	assert.equal(defaults().nudge, false, 'off until switched on');
	assert.equal(defaults().assist, true, 'assist is on in matches between players, bounded');
	const on = { on: true, stick: true, visible: true };
	const size = (t) => Math.hypot(t.yaw, t.pitch) / D;
	close(size(nudge(on, { yaw: 2 * D, pitch: 0 })), 2, 1e-9);
	close(size(nudge(on, { yaw: 4 * D, pitch: -1 * D })), 3, 1e-9);
	close(size(nudge(on, { yaw: 0, pitch: 4.99 * D })), 3, 1e-9);
	assert.equal(size(nudge(on, { yaw: 5.01 * D, pitch: 0 })), 0, 'nothing beyond five degrees');
	assert.equal(size(nudge({ ...on, on: false }, { yaw: 2 * D, pitch: 0 })), 0, 'switched off');
	assert.equal(size(nudge({ ...on, stick: false }, { yaw: 2 * D, pitch: 0 })), 0, 'a mouse');
	assert.equal(size(nudge({ ...on, visible: false }, { yaw: 2 * D, pitch: 0 })), 0, 'behind cover');
	// Toward it: the same direction as the body.
	const t = nudge(on, { yaw: 4 * D, pitch: -3 * D });
	close(t.yaw / t.pitch, 4 / -3, 1e-9);
	for (let i = 0; i < 2000; i++) {
		const off = { yaw: (Math.random() - 0.5) * 12 * D, pitch: (Math.random() - 0.5) * 12 * D };
		assert.ok(size(nudge(on, off)) <= NUDGE.most / D + 1e-9);
	}
	// Spent as the sights rise: frame by frame at any rate it sums to the whole, and all of it by the time they are up.
	for (const fps of [30, 60, 144, 23]) {
		const adsTime = 0.17;
		let ads = 0, given = 0;
		for (let s = 0; ads < 1; s++) {
			const next = Math.min(1, ads + 1 / fps / adsTime);
			given += spend(ads, next);
			ads = next;
		}
		close(given, 1, 1e-12);
	}
	assert.equal(spend(0.6, 0.4), 0, 'nothing while the sights come down');
});

test('rumble plays on firing, being struck and a kill, and stops at once when switched off', async () => {
	let on = true;
	const calls = [];
	const pad = { connected: true, vibrationActuator: { playEffect: (type, p) => (calls.push([type, p]), Promise.resolve('complete')), reset: () => (calls.push(['reset']), Promise.resolve('complete')) } };
	const rumble = new Rumble(() => on);
	for (const kind of ['fire', 'hit', 'kill']) rumble.play(pad, kind);
	assert.deepEqual(calls.map((c) => c[0]), ['dual-rumble', 'dual-rumble', 'dual-rumble']);
	assert.ok(calls[2][1].strongMagnitude > calls[0][1].strongMagnitude && calls.every((c) => c[1].duration > 0 && c[1].duration <= 300));
	on = false;
	rumble.stop(pad);
	for (const kind of ['fire', 'hit', 'kill']) rumble.play(pad, kind);
	assert.deepEqual(calls.slice(3).map((c) => c[0]), ['reset'], 'off: stopped, then nothing');
	assert.deepEqual(rumble.count, { fire: 1, hit: 1, kill: 1, stop: 1 });
	// No actuator, a disconnected pad, an actuator that throws or rejects: play goes on.
	on = true;
	for (const p of [undefined, { connected: true }, { connected: true, vibrationActuator: null }, { connected: false, vibrationActuator: pad.vibrationActuator },
		{ connected: true, vibrationActuator: { playEffect: () => { throw new Error('refused'); } } },
		{ connected: true, vibrationActuator: { playEffect: () => Promise.reject(new Error('refused')) } }]) rumble.play(p, 'fire');
	await new Promise((done) => setTimeout(done, 0));
});

test('one line-of-sight test: the world\'s sweep, then standing blockers and a caller\'s own', () => {
	const from = { x: 0, y: 1.6, z: 0 }, to = { x: 10, y: 1.6, z: 0 };
	useWorld(undefined);
	assert.ok(clear(from, to), 'no world: open');
	let wall = 4, swept = 0;
	useWorld((o, d, length) => {
		swept++;
		assert.ok(Math.abs(Math.hypot(d.x, d.y, d.z) - 1) < 1e-12);
		assert.ok(length === 10 || length === 4);
		return wall < length ? wall : undefined;
	});
	assert.ok(!clear(from, to), 'a wall at 4 m');
	wall = 10 - SLACK / 2;
	assert.ok(clear(from, to), 'the surface the far point sits on does not hide it');
	wall = Infinity;
	assert.ok(clear(from, to));
	const smoke = (a, b) => Math.min(a.x, b.x) < 5 && Math.max(a.x, b.x) > 5;
	const lift = block(smoke);
	assert.ok(!clear(from, to), 'a standing blocker');
	assert.ok(clear(from, { x: 4, y: 1.6, z: 0 }));
	lift();
	assert.ok(clear(from, to), 'removed');
	assert.ok(!clear(from, to, [() => true]), "a caller's own");
	assert.equal(swept, 7, 'one sweep a question');
	useWorld(undefined);
});

test('assist_is_zero_through_smoke: no slowdown, following or nudge toward a body behind a cloud, and all of it back when the cloud ends', () => {
	// The page's own pieces: pad-aim.ts `seenFor` (what field-arms.ts asks each frame) over sight.ts `clear`, with a cloud
	// standing in it as smoke.ts `Clouds` places it. Scene space: x east, y up, z north; a room at the origin.
	useWorld(undefined);
	const clock = { now: 50 };
	const clouds = new Clouds((_c, p) => [p.x, p.z, p.y], { now: () => clock.now });
	try {
		const eye = { x: 0, y: 1.6, z: 0 }, forward = { x: 0, y: 0, z: 1 };
		const person = { key: 'p', x: 0.1, y: 0, z: 20, height: 1.74, radius: 0.35, pose: { stance: 'standing', facing: Math.PI } };
		const creature = { key: 'c', x: -0.4, y: 0, z: 14, height: 1.2, radius: 0.5 };
		const assistOf = (targets) => {
			const seen = seenFor(eye, forward, 160, targets);
			return {
				seen: seen?.key ?? '',
				slow: seen ? slowdown(seen.miss, seen.distance) : 1,
				share: followShare({ assist: true, stick: true, deflection: 0.5, visible: !!seen, miss: seen?.miss ?? Infinity }),
				nudge: nudge({ on: true, stick: true, visible: !!seen }, { yaw: 2 * D, pitch: 0 })
			};
		};
		const open = assistOf([person, creature]);
		assert.ok(open.seen && open.slow < 1 && open.share > 0 && Math.hypot(open.nudge.yaw, open.nudge.pitch) > 0, 'in the open, assist acts');
		// A canister bursts 8 m out on the line, 1 m above which the cloud is centred.
		clouds.heard({ by: 2, cloud: 1, what: START, x: 0, y: 8, z: 0, age: 0 }, [0, 0], clock.now);
		const samples = [];
		for (let t = 0; t <= LIFE_MS / 1000 + 0.5; t += 1 / 30) {
			clock.now = 50 + t;
			clouds.step(clock.now);
			// Whether any of either body shows: a column of points from its feet to the top of its head, across its width.
			const shows = [person, creature].some((b) => [-1, 0, 1].some((side) => [0.05, 0.3, 0.6, 0.9, 1.2, 1.5, 1].some((k) => clear(eye, { x: b.x + side * b.radius, y: Math.min(k, b.height / 1.74) * b.height, z: b.z }))));
			samples.push({ t, ...assistOf([person, creature]), through: shows });
		}
		const behind = samples.filter((s) => !s.through);
		// Hidden whole from early in its growth to its last frame: the cloud's life less its first moments.
		assert.ok(behind.length > 380, `${behind.length} frames behind smoke`);
		for (const s of behind) {
			assert.equal(s.seen, '', `seen through smoke at ${s.t.toFixed(3)} s`);
			assert.equal(s.slow, 1, 'no slowdown');
			assert.equal(s.share, 0, 'no following');
			assert.deepEqual(follow(s.share, { yaw: 0.01, pitch: 0.002 }), { yaw: 0, pitch: 0 });
			assert.deepEqual(s.nudge, { yaw: 0, pitch: 0 }, 'no nudge');
		}
		// It lapses as the cloud grows across the line, and returns the frame it ends.
		const lost = samples.find((s) => !s.seen), back = samples.find((s) => s.t > 1 && s.seen);
		assert.ok(lost.t < 0.5 && Math.abs(back.t - LIFE_MS / 1000) <= 1 / 30 + 1e-9, `lost at ${lost.t}, back at ${back.t}`);
		assert.ok(back.slow < 1 && back.share > 0);
		console.log(`assist lapsed ${lost.t.toFixed(3)} s after the burst, ${behind.length} frames wholly hidden and all of them zero, back at ${back.t.toFixed(3)} s`);
	} finally {
		clouds.clear();
	}
});
