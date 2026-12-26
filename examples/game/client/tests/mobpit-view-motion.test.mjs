import assert from 'node:assert/strict';
import test from 'node:test';

import { IMPULSE, LIMITS, ViewMotion, envelope, isStill, kickStrength } from '../src/mobpit/arms/view-motion.ts';

/** A body standing still on the ground. */
const rest = (dt) => ({ dt, travel: 0, speed: 0, strafe: 0, sprint: false, air: false, vertical: 0 });
const KEYS = ['x', 'y', 'z', 'pitch', 'yaw', 'roll', 'widen'];
const flat = (o) => ({ ...Object.fromEntries(KEYS.map((k) => [k, o[k]])), wy: o.weapon.y, wp: o.weapon.pitch });

/**
 * Run a scripted second and a half at `fps`. `script(t, m)` fires events at
 * times and returns the body for the frame. Returns samples taken every 1/30 s.
 */
function play(fps, mode, script, seconds = 1.5) {
	const m = new ViewMotion();
	m.mode = mode;
	const dt = 1 / fps, every = fps / 30, out = [];
	let travel = 0;
	for (let i = 1; i <= Math.round(seconds * fps); i++) {
		const t = i * dt;
		const body = { ...rest(dt), ...script(t - dt, m, dt) };
		travel += body.speed * dt;
		const o = m.step({ ...body, travel });
		if (i % every === 0) out.push({ t: +(t.toFixed(6)), ...flat(o) });
	}
	return { m, out };
}

/** Each effect, alone: an event at a time, or a body doing something for a while. */
const EFFECTS = {
	kick: (t, m, dt) => (t < 1e-9 ? (m.kick(1), {}) : {}),
	burst: (t, m, dt) => (t < 0.5 && Math.abs(t / 0.092 - Math.round(t / 0.092)) < dt / 0.092 / 2 ? (m.kick(1), {}) : {}),
	land: (t, m, dt) => (t < 1e-9 ? (m.land(20), {}) : {}),
	knock: (t, m, dt) => (t < 1e-9 ? (m.knock(Math.PI / 3), {}) : {}),
	stride: (t) => (t < 0.8 ? { speed: 4.2 } : {}),
	strafe: (t) => (t < 0.8 ? { speed: 6, strafe: 1 } : {}),
	sprint: (t) => (t < 0.8 ? { speed: 7, sprint: true } : {}),
	jump: (t) => (t < 0.45 ? { air: true, vertical: 5 - 9.8 * t * 2 } : {})
};

test('off_is_identity: with motion off every effect gives exact zeros on every frame', () => {
	for (const [name, script] of Object.entries(EFFECTS)) {
		const m = new ViewMotion();
		m.mode = 'off';
		let travel = 0;
		for (let i = 0; i < 120; i++) {
			const body = { ...rest(1 / 60), ...script(i / 60, m, 1 / 60) };
			travel += body.speed / 60;
			const o = m.step({ ...body, travel });
			assert.ok(isStill(o), `${name} frame ${i}: ${JSON.stringify(flat(o))}`);
			for (const k of KEYS) assert.ok(Object.is(o[k], 0), `${name} ${k} is ${o[k]}`);
		}
		assert.ok(m.quiet, name + ' left state behind');
	}
	// Turning it off mid-effect clears at once.
	const m = new ViewMotion();
	m.kick(1);
	m.land(15);
	assert.ok(!isStill(m.step({ ...rest(0.02), speed: 5, sprint: true, strafe: 1, travel: 0.1 })));
	m.mode = 'off';
	assert.ok(isStill(m.step({ ...rest(0.02), speed: 5, sprint: true, strafe: 1, travel: 0.2 })));
	assert.ok(m.quiet);
});

test('each_effect_is_bounded_and_settles: present at full, inside its bound, back to exactly zero', () => {
	const D = 1e-12;
	const peak = (out, k) => Math.max(...out.map((s) => Math.abs(s[k])));
	const lastMoving = (out) => {
		let at = -1;
		out.forEach((s, i) => { if (KEYS.some((k) => s[k] !== 0) || s.wy !== 0) at = i; });
		return at < 0 ? 0 : out[at].t;
	};

	// Kick: up and back, under its bound, gone exactly 150 ms after the shot.
	const kick = play(120, 'full', EFFECTS.kick);
	assert.ok(peak(kick.out, 'pitch') > 0.8 && peak(kick.out, 'pitch') <= LIMITS.kick.pitch + D, 'kick pitch ' + peak(kick.out, 'pitch'));
	assert.ok(peak(kick.out, 'z') > 0.01 && peak(kick.out, 'z') <= LIMITS.kick.back + D);
	assert.ok(kick.out.every((s) => s.pitch >= 0 && s.z <= 0), 'kick goes up and back only');
	const k120 = new ViewMotion();
	k120.kick(1);
	let gone;
	for (let i = 1; i <= 60; i++) if (k120.step(rest(1 / 120)).pitch === 0 && gone === undefined) gone = i / 120;
	assert.ok(gone <= 0.15 + 1e-9, 'kick back by ' + gone);
	assert.ok(k120.quiet);
	// A full-auto burst stacks but never passes the most a kick may reach, and settles after the last shot.
	const burst = play(120, 'full', EFFECTS.burst);
	assert.ok(peak(burst.out, 'pitch') <= LIMITS.kick.most + D, 'burst ' + peak(burst.out, 'pitch'));
	assert.ok(lastMoving(burst.out) <= 0.47 + 0.15 + 1 / 30, 'burst settles at ' + lastMoving(burst.out));
	assert.equal(kickStrength(4.6), 1);
	assert.ok(kickStrength(0.5) < kickStrength(1.3) && kickStrength(1.3) < kickStrength(3.6));

	// Landing: down only, scaled by the fall, under its bound.
	const depth = (v) => {
		const m = new ViewMotion();
		m.land(v);
		let most = 0;
		for (let i = 0; i < 60; i++) most = Math.max(most, -m.step(rest(1 / 120)).y);
		return most;
	};
	assert.equal(depth(1), 0, 'a step down does not dip');
	assert.ok(depth(4) > 0 && depth(4) < depth(8) && depth(8) < depth(12), 'dip grows with the fall');
	assert.ok(Math.abs(depth(8) / depth(4) - (8 - 1.5) / (4 - 1.5)) < 0.01, 'in proportion to the fall above a step');
	assert.ok(depth(30) <= LIMITS.dip.depth + D && depth(30) > LIMITS.dip.depth * 0.99);
	const land = play(120, 'full', EFFECTS.land);
	assert.ok(land.out.every((s) => s.y <= 0), 'landing only dips');
	assert.ok(peak(land.out, 'wy') > 0.005, 'the weapon carries on down on landing');

	// Stride: a bob while moving on the ground, gone once stopped.
	const stride = play(120, 'full', EFFECTS.stride);
	assert.ok(peak(stride.out, 'y') > 0.008 && peak(stride.out, 'y') <= LIMITS.bob.up + D, 'bob up ' + peak(stride.out, 'y'));
	assert.ok(peak(stride.out, 'x') > 0.003 && peak(stride.out, 'x') <= LIMITS.bob.side + D, 'bob side ' + peak(stride.out, 'x'));

	// Strafe: rolls into the strafe, at most 1.5 degrees.
	const strafe = play(120, 'full', EFFECTS.strafe);
	assert.ok(peak(strafe.out, 'roll') > 1.4 && peak(strafe.out, 'roll') <= LIMITS.roll.most + D && LIMITS.roll.most <= 1.5, 'roll ' + peak(strafe.out, 'roll'));
	assert.ok(strafe.out.every((s) => s.roll >= 0), 'a strafe right rolls right');
	const left = play(120, 'full', (t) => (t < 0.8 ? { speed: 6, strafe: -1 } : {}));
	assert.ok(left.out.every((s) => s.roll <= 0), 'a strafe left rolls left');

	// Sprint: widens the field of view by at most 5 degrees.
	const sprint = play(120, 'full', EFFECTS.sprint);
	assert.ok(peak(sprint.out, 'widen') > 3.5 && peak(sprint.out, 'widen') <= 5, 'widen ' + peak(sprint.out, 'widen'));
	assert.ok(sprint.out.every((s) => s.widen >= 0));

	// Struck: from ahead the view goes up, from the right it turns left, from behind it goes down.
	const struck = (bearing) => {
		const m = new ViewMotion();
		m.knock(bearing);
		let p = 0, y = 0;
		for (let i = 0; i < 60; i++) {
			const o = m.step(rest(1 / 120));
			if (Math.abs(o.pitch) > Math.abs(p)) p = o.pitch;
			if (Math.abs(o.yaw) > Math.abs(y)) y = o.yaw;
		}
		return { p, y, quiet: m.quiet };
	};
	assert.ok(struck(0).p > 1.9 && Math.abs(struck(0).y) < 1e-9);
	assert.ok(struck(Math.PI / 2).y < -1.9 && Math.abs(struck(Math.PI / 2).p) < 1e-9);
	assert.ok(struck(-Math.PI / 2).y > 1.9);
	assert.ok(struck(Math.PI).p < -1.9);
	for (const b of [0, 1, 2, 3, -2]) assert.ok(Math.hypot(struck(b).p, struck(b).y) <= LIMITS.knock.most + D && struck(b).quiet);
	// A burst of hits stacks no further than one knock's bound.
	const many = new ViewMotion();
	let worst = 0;
	for (let i = 0; i < 40; i++) {
		if (i % 4 === 0) many.knock(0.3);
		const o = many.step(rest(1 / 60));
		worst = Math.max(worst, Math.hypot(o.pitch, o.yaw));
	}
	assert.ok(worst <= LIMITS.knock.most + D && worst > LIMITS.knock.most * 0.95, 'stacked knocks ' + worst);

	// Jump: the weapon lags the rise and the fall, bounded, and settles after landing.
	const jump = play(120, 'full', EFFECTS.jump);
	assert.ok(peak(jump.out, 'wy') > 0.006 && peak(jump.out, 'wy') <= LIMITS.lag.most + LIMITS.lag.land + D, 'lag ' + peak(jump.out, 'wy'));
	assert.ok(jump.out.some((s) => s.wy < -0.005) && jump.out.some((s) => s.wy > 0.005), 'down on the rise, up on the fall');
	assert.ok(jump.out.every((s) => KEYS.every((k) => s[k] === 0)), 'the lag never moves the camera');

	// A later effect's impulse is bounded too.
	const m = new ViewMotion();
	m.impulse(40, -40, 9);
	let most = 0, frames = 0;
	while (!m.quiet && frames++ < 1000) { const o = m.step(rest(1 / 60)); most = Math.max(most, Math.abs(o.pitch), Math.abs(o.yaw)); }
	assert.ok(most <= IMPULSE.most + D && most > IMPULSE.most * 0.9 && frames <= IMPULSE.longest * 60 + 1, `impulse ${most} over ${frames} frames`);

	// Every one settles to exactly zero, and stays there.
	for (const [name, script] of Object.entries(EFFECTS)) {
		const { m, out } = play(120, 'full', script, 3);
		assert.ok(out.length && KEYS.some((k) => out.some((s) => s[k] !== 0)) || name === 'jump', name + ' never showed');
		assert.ok(m.quiet, name + ' still settling at 3 s');
		const end = out.slice(-30);
		assert.ok(end.every((s) => KEYS.every((k) => Object.is(s[k], 0)) && s.wy === 0 && s.wp === 0), name + ' drifted: ' + JSON.stringify(end.at(-1)));
	}
});

test('every effect reads the same at 30 and 120 frames a second', () => {
	for (const [name, script] of Object.entries(EFFECTS)) {
		if (name === 'burst') continue; // shots land on frames, so a burst's times differ by a frame
		const slow = play(30, 'full', script).out, fast = play(120, 'full', script).out;
		assert.equal(slow.length, fast.length);
		const tol = name === 'jump' ? 2e-3 : 1e-6;
		for (let i = 0; i < slow.length; i++)
			for (const k of [...KEYS, 'wy']) assert.ok(Math.abs(slow[i][k] - fast[i][k]) <= tol, `${name} ${k} at ${slow[i].t}: ${slow[i][k]} vs ${fast[i][k]}`);
	}
	// Envelopes are functions of time alone.
	assert.equal(envelope(0), 0);
	assert.equal(envelope(1), 0);
	assert.ok(Math.abs(envelope(1 / 3) - 1) < 1e-12);
});

test('reduced_halves_and_drops_bob_and_roll: half of every amplitude, and no bob or roll', () => {
	for (const [name, script] of Object.entries(EFFECTS)) {
		const full = play(120, 'full', script).out, half = play(120, 'reduced', script).out;
		for (let i = 0; i < full.length; i++) {
			const f = full[i], r = half[i];
			assert.equal(r.roll, 0, name + ' rolled');
			if (name === 'stride' || name === 'strafe' || name === 'sprint') {
				assert.equal(r.x, 0, name + ' bobbed across');
				assert.equal(r.y, 0, name + ' bobbed up');
			}
			for (const k of ['z', 'pitch', 'yaw', 'widen', 'wy', 'wp']) assert.ok(Math.abs(r[k] - f[k] / 2) < 1e-12, `${name} ${k} at ${f.t}: ${r[k]} is not half ${f[k]}`);
			if (name === 'land' || name === 'kick') assert.ok(Math.abs(r.y - f.y / 2) < 1e-12, name + ' dip not halved');
		}
	}
	// The setting applies on the next step.
	const m = new ViewMotion();
	m.kick(1);
	const a = m.step(rest(0.05)).pitch;
	m.mode = 'reduced';
	m.kick(1);
	const n = new ViewMotion();
	n.kick(1);
	n.step(rest(0.05));
	n.kick(1);
	assert.ok(Math.abs(m.step(rest(0.01)).pitch - n.step(rest(0.01)).pitch / 2) < 1e-12 && a > 0);
});

test('every bound holds and everything settles on long and irregular frames', () => {
	const D = 1e-12, frames = [0.016, 0.05, 0.12, 0.25, 0.016, 0.033, 0.25, 0.008, 0.12, 0.05];
	for (const mode of ['full', 'reduced']) {
		const m = new ViewMotion();
		m.mode = mode;
		const a = mode === 'full' ? 1 : 0.5, k = LIMITS.kick;
		let t = 0, travel = 0, i = 0, seen = { kick: 0, knock: 0, dip: 0, roll: 0, widen: 0, lag: 0 };
		while (t < 4.5) {
			const dt = frames[i++ % frames.length];
			// Shots every frame, hits from every side, hard landings and later impulses, all at once and repeatedly.
			if (t < 2) m.kick(1);
			if (t < 2 && i % 2 === 0) m.knock(i * 0.7);
			if (t < 2 && i % 5 === 0) m.land(30);
			if (t < 2 && i % 7 === 0) m.impulse(5, -5, 2);
			const body = t < 2 ? { speed: 7, strafe: i % 3 ? 1 : -1, sprint: true, air: i % 4 === 0, vertical: i % 4 === 0 ? -20 : 0 } : {};
			travel += (body.speed ?? 0) * dt;
			const o = m.step({ ...rest(dt), ...body, travel });
			const p = m.parts;
			assert.ok(p.kick >= 0 && p.kick <= k.most * a + D, mode + ' kick ' + p.kick);
			assert.ok(p.back >= 0 && p.back <= k.back * (k.most / k.pitch) * a + D, mode + ' back ' + p.back);
			assert.ok(p.dip >= 0 && p.dip <= LIMITS.dip.depth * a + D, mode + ' dip ' + p.dip);
			assert.ok(p.bobUp <= LIMITS.bob.up * a + D && Math.abs(p.bobSide) <= LIMITS.bob.side * a + D, mode + ' bob');
			assert.ok(Math.abs(p.roll) <= LIMITS.roll.most * a + D, mode + ' roll ' + p.roll);
			assert.ok(p.widen >= 0 && p.widen <= LIMITS.widen.most * a + D && p.widen <= 5, mode + ' widen ' + p.widen);
			assert.ok(Math.hypot(p.knockPitch, p.knockYaw) <= LIMITS.knock.most * a + D, mode + ' knock ' + Math.hypot(p.knockPitch, p.knockYaw));
			assert.ok(Math.abs(p.impulsePitch) <= IMPULSE.most * a + D && Math.abs(p.impulseYaw) <= IMPULSE.most * a + D, mode + ' impulse');
			assert.ok(Math.abs(p.lag) <= (LIMITS.lag.most + LIMITS.lag.land) * a + D, mode + ' lag ' + p.lag);
			// The composed offset is the sum of its parts and nothing more.
			assert.ok(Math.abs(o.pitch - (p.kick + p.knockPitch + p.impulsePitch)) < 1e-9 && Math.abs(o.yaw - (p.knockYaw + p.impulseYaw)) < 1e-9);
			assert.ok(Math.abs(o.y - (-p.bobUp - p.dip)) < 1e-12 && Math.abs(o.z + p.back) < 1e-12);
			for (const key of Object.keys(seen)) seen[key] = Math.max(seen[key], Math.abs(key === 'knock' ? Math.hypot(p.knockPitch, p.knockYaw) : p[key]));
			t += dt;
		}
		assert.ok(seen.kick > 0.5 * a && seen.knock > 1 * a && seen.dip > 0.03 * a && seen.widen > 0 && seen.lag > 0, mode + ' effects never showed: ' + JSON.stringify(seen));
		assert.ok(m.quiet, mode + ' not settled after 2 s of long frames');
		const o = m.step(rest(0.25));
		assert.ok(isStill(o) && KEYS.every((key) => Object.is(o[key], 0)), mode + ' drifted');
		assert.ok(Object.values(m.parts).every((v) => v === 0), mode + ' parts not zero');
	}
});
