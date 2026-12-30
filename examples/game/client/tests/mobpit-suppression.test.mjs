import assert from 'node:assert/strict';
import test from 'node:test';

import { SUPPRESSION, Suppression, darkening, passBy, weight } from '../src/mobpit/arms/suppression.ts';
import { Gunplay } from '../src/mobpit/arms/gunplay.ts';
import { burstHold, feedback } from '../src/mobpit/arms/feedback.ts';
import { BLAST, IMPACT, MATERIALS } from '../src/mobpit/arms/materials.ts';
import { BURST, FRAG, SMOKE, STICKY } from '../src/mobpit/arms/thrown.ts';

const FRAME = 1 / 60;

test('a long render cannot skip straight through ignition or keep the burst alive indefinitely', () => {
	assert.equal(burstHold(16, 12, 0), 0);
	assert.equal(burstHold(530, 0, 0), 0);
	const held = burstHold(430, 430, 0);
	assert.equal(430 - held, 80);
	assert.equal(held + burstHold(300, 380, held), 520);
	assert.equal(burstHold(400, 500, 520), 0);
	assert.equal(burstHold(3000, 3000, 0), 0);
});

/** Step `s` for `seconds` at `rate` frames a second, returning the level after each frame. */
function run(s, seconds, rate = 60) {
	const out = [];
	for (let i = 0; i < Math.round(seconds * rate); i++) out.push(s.step(1 / rate));
	return out;
}

test('a near miss raises suppression within a frame and it is gone by 1500 ms', () => {
	for (const rate of [30, 60, 144]) {
		const s = new Suppression();
		run(s, 0.5, rate);
		assert.equal(s.level, 0);
		// A round passes a metre off the ears: on this very frame, before the next step.
		assert.ok(s.round({ pass: 1 }) > 0);
		const now = s.level;
		assert.ok(now >= SUPPRESSION.rise - 1e-9, `rate ${rate}: ${now}`);
		const after = run(s, 1.6, rate);
		assert.ok(after[0] > 0, 'it stood through the next frame');
		// Gone within 1.5 s of the round: every frame from then on reads exactly zero, and it only ever fell.
		const gone = after.findIndex((v) => v === 0);
		assert.ok(gone >= 0 && (gone + 1) / rate <= SUPPRESSION.fade + 1e-9, `rate ${rate}: gone at ${(gone + 1) / rate} s`);
		assert.ok(after.slice(gone).every((v) => v === 0));
		for (let i = 1; i < after.length; i++) assert.ok(after[i] <= after[i - 1] + 1e-12);
	}
	// Struck cover two metres off likewise.
	const s = new Suppression();
	assert.ok(s.round({ strike: 2 }) > 0);
});

test('a round beyond three metres raises none, and nearer ones fall off from 1.5 m (pass) and 2 m (strike)', () => {
	const s = new Suppression();
	for (const d of [3, 3.01, 4, 10, 1e6, Infinity]) {
		assert.equal(s.round({ pass: d }), 0, 'pass ' + d);
		assert.equal(s.round({ strike: d }), 0, 'strike ' + d);
		assert.equal(s.round({ pass: d, strike: d }), 0);
	}
	assert.equal(s.round({}), 0);
	assert.equal(s.level, 0);
	assert.equal(weight(1.5, SUPPRESSION.pass), 1);
	assert.equal(weight(0, SUPPRESSION.pass), 1);
	assert.equal(weight(2.25, SUPPRESSION.pass), 0.5);
	assert.equal(weight(2, SUPPRESSION.strike), 1);
	assert.equal(weight(2.5, SUPPRESSION.strike), 0.5);
	assert.equal(weight(2.999, SUPPRESSION.pass) > 0, true);
	assert.equal(weight(NaN, SUPPRESSION.pass), 0);
});

test('the pass is measured once from the flight and the ears, and nothing alongside is none', () => {
	const from = { x: 0, y: 1.5, z: 0 }, aim = { x: 0, y: 0, z: 1 }, end = { x: 0, y: 1.5, z: 50 };
	const near = passBy(from, aim, end, { x: 1.2, y: 1.5, z: 20 });
	assert.ok(Math.abs(near.miss - 1.2) < 1e-12 && Math.abs(near.along - 20) < 1e-12);
	// Behind the muzzle or past where the round stopped: not alongside, so no pass (a strike is measured apart).
	assert.equal(passBy(from, aim, end, { x: 0.5, y: 1.5, z: -1 }), undefined);
	assert.equal(passBy(from, aim, { x: 0, y: 1.5, z: 10 }, { x: 0.5, y: 1.5, z: 12 }), undefined);
	const s = new Suppression();
	assert.equal(s.round({ pass: passBy(from, aim, end, { x: 3.2, y: 1.5, z: 20 }).miss }), 0);
	assert.ok(s.round({ pass: near.miss }) > 0);
});

test('tracers resume at each exit and only open spans produce a passing sound', t => {
	const life = new AbortController();
	t.after(() => life.abort());
	const sounds = [], trails = [];
	const fx = feedback({
		pit: { room: () => 'pit.0.0', hello: () => ({ entity: 9 }), on() {}, pures: { loaded: () => false } },
		signal: life.signal,
		sound: { running: true, cue(name) { if (name === 'whiz') sounds.push(name); } },
		effect(points) { if (points.length > 1) trails.push(points.map(p => p[0])); },
		reduceFlashes: () => true
	});
	const impact = (x, kind, round = 0) => ({ x, y: 0, z: 1.5, kind, round, material: 2 });
	const fire = (step, hits, by = 3) => fx.gunfire({
		by, shot: 2, slot: 4, parts: 0, source: '', step, x: -10, y: 0, z: 1.5, dx: 1, dy: 0, dz: 0, hits
	}, 'pit.0.0');
	fire(0, [impact(-4, 1), impact(4, 7)]);
	fire(1, [impact(10, 1)]);
	assert.deepEqual(trails.at(-1), [4, 10]);
	assert.deepEqual(sounds, [], 'the listener lies between the entry and exit');
	fire(0, [impact(-8, 1), impact(-6, 7), impact(-8, 1, 1), impact(-5, 7, 1)], 4);
	fire(1, [impact(8, 1, 1)], 4);
	assert.deepEqual(trails.at(-1), [-5, 8]);
	fire(3, [impact(8, 1)], 4);
	assert.deepEqual(trails.at(-1), [-6, 8]);
	assert.deepEqual(sounds, ['whiz']);
	fire(0, [impact(8, 3), impact(-8, 1)], 5);
	assert.equal(sounds.length, 2, 'crossing the listener twice still produces one crack');
});

test('materials set independent spark and debris lifetimes and reduced flashes keep only debris', t => {
	const life = new AbortController();
	t.after(() => life.abort());
	const events = new Map(), particles = [];
	let reduced = false, gap = 0.025;
	const fx = feedback({
		pit: {
			room: () => 'pit.0.0', hello: () => ({ entity: 9 }),
			on(event, handler) { events.set(event, handler); },
			pures: { loaded: () => true, laserPath: ({ x, y, z, dz }) => [{ x, y, z: dz > 0 ? 2.1 : z - gap, nz: -dz }] }
		},
		signal: life.signal,
		sound: { running: false }, blast() {}, knock() {},
		reduceFlashes: () => reduced,
		effect(_points, _color, _radius, ms, _key, _normal, look) {
			if (look.kind === 'fragments' || look.kind === 'blast') particles.push({ ms, ...look });
		}
	});
	const burst = () => {
		events.get('thrown')({ by: 3, grenade: 4, kind: FRAG, what: BURST, step: 0, x: 12, y: 0, z: 0, hits: [] }, 'pit.0.0');
		fx.update([0, 0, 1.5], 0, FRAME, false, new Map());
	};
	for (const flashOff of [false, true]) {
		reduced = flashOff;
		for (const [material, name] of [...MATERIALS, 'blast'].entries()) {
			particles.length = 0;
			const grenade = name === 'blast';
			if (grenade) burst();
			else fx.contacts('pit.0.0', [{ kind: 1, material, x: 12, y: 0, z: 0, nx: 0, ny: 0, nz: 1 }], false);
			const { sparks, chips } = grenade ? BLAST : IMPACT[name];
			const hot = flashOff ? 0 : sparks.count;
			assert.equal(particles.some(p => p.kind === 'blast'), grenade && !flashOff);
			const fragments = particles.find(p => p.kind === 'fragments');
			if (!hot && !chips.count) {
				assert.equal(fragments, undefined, 'no empty batches');
				continue;
			}
			assert.equal(fragments.sparks, hot);
			assert.ok(hot + chips.count <= 24, 'one pooled mesh per contact');
			assert.deepEqual(fragments.speed, sparks.power);
			assert.deepEqual(fragments.sparkLife, sparks.life);
			assert.deepEqual(fragments.chips, chips);
			assert.equal(fragments.ms, Math.max(hot ? sparks.life[1] : 0, chips.count ? chips.life[1] : 0) * 1000);
		}
	}
	reduced = false;
	for (const height of [0.025, 5]) {
		gap = height;
		particles.length = 0;
		burst();
		assert.equal(particles.find(p => p.kind === 'blast').clearance, gap < 2 ? gap : undefined);
		assert.deepEqual(particles.map(p => [p.kind, p.ceiling]), [['blast', 2.1], ['fragments', 2.1]]);
	}
});

test('sustained fire saturates at the bound instead of growing', () => {
	const s = new Suppression();
	const levels = [];
	// Ten rounds a second at half a metre for three seconds.
	for (let i = 0; i < 180; i++) {
		if (i % 6 === 0) s.round({ pass: 0.5, strike: 1 });
		levels.push(s.step(FRAME));
	}
	assert.ok(Math.max(...levels) <= SUPPRESSION.most);
	assert.equal(s.level, SUPPRESSION.most);
	assert.ok(s.count === 30);
	// Saturated or not, it is gone 1.5 s after the last round.
	run(s, SUPPRESSION.fade + FRAME);
	assert.equal(s.level, 0);
});

test('the traveller\'s own rounds never suppress them', () => {
	const s = new Suppression();
	for (let i = 0; i < 20; i++) {
		assert.equal(s.round({ pass: 0, strike: 0, own: true }), 0);
		s.step(FRAME);
	}
	assert.equal(s.level, 0);
	assert.equal(s.count, 0);
});

test('a later round raises it from where it stands and restarts the fade', () => {
	const s = new Suppression();
	s.round({ pass: 1 });
	run(s, 1);
	const mid = s.level;
	assert.ok(mid > 0 && mid < SUPPRESSION.rise);
	s.round({ pass: 1 });
	assert.ok(Math.abs(s.level - Math.min(1, mid + SUPPRESSION.rise)) < 1e-12);
	run(s, 1.4);
	assert.ok(s.level > 0, 'the second round restarted the clock');
	run(s, 0.11);
	assert.equal(s.level, 0);
});

test('the edges darken by view motion: none at off, half at reduced', () => {
	assert.equal(darkening(1, 'off'), 0);
	assert.equal(darkening(0.7, 'off'), 0);
	assert.equal(darkening(1, 'full'), SUPPRESSION.darken);
	assert.equal(darkening(1, 'reduced'), SUPPRESSION.darken / 2);
	assert.equal(darkening(0, 'full'), 0);
});

test('suppression sways a scope more and leaves the hip and open sights exactly still', () => {
	const idle = { fire: false, ads: true, reload: false, melee: false, sprint: false, speed: 0, airborne: false, low: false, blocked: false };
	const wander = (id, suppressed) => {
		const play = new Gunplay();
		play.equip(id);
		let sum = 0, n = 0, most = 0;
		for (let i = 0; i < 60 * 8; i++) {
			play.step(FRAME, { ...idle, suppressed });
			if (i > 60 * 3) {
				sum += play.sway.x ** 2 + play.sway.y ** 2;
				n++;
				most = Math.max(most, Math.abs(play.sway.x), Math.abs(play.sway.y));
			}
		}
		return { rms: Math.sqrt(sum / n), most };
	};
	const calm = wander('rifle', 0), under = wander('rifle', 1);
	const ratio = under.rms / calm.rms;
	assert.ok(Math.abs(ratio - (1 + SUPPRESSION.sway)) < 0.02, `scope sway under fire ${ratio.toFixed(3)}× its own`);
	// No sway at all on the hip or an open sight, suppressed or not: the aim is exactly the look.
	for (const id of ['pistol', 'assault', 'shotgun']) assert.equal(wander(id, 1).most, 0, id);
	const hip = new Gunplay();
	hip.equip('rifle');
	for (let i = 0; i < 240; i++) hip.step(FRAME, { ...idle, ads: false, suppressed: 1 });
	assert.ok(hip.sway.x === 0 && hip.sway.y === 0, "the rifle at the hip swayed");
});

test('the interpolated burst places one local spray or plume, smoke never throws up dirt', t => {
	const life = new AbortController();
	t.after(() => life.abort());
	const events = new Map(), impacts = [], effects = [];
	let reduced = false;
	const fx = feedback({
		pit: {
			room: () => 'pit.3.0', hello: () => ({ entity: 8 }),
			on(event, handler) { events.set(event, handler); },
			pures: { loaded: () => false }
		},
		signal: life.signal, sound: { running: false }, knock() {}, reduceFlashes: () => reduced,
		blast(zone, at, strength) { impacts.push([zone, at, strength]); return at[2] < -1 ? -0.6 : undefined; },
		effect(points, _color, _radius, ms, _key, _normal, look) { effects.push({ points, ms, ...look }); }
	});
	const fire = (kind, z) => {
		effects.length = 0;
		events.get('thrown')({ by: 4, grenade: kind, kind, what: BURST, step: 0, x: -15, y: 2, z, hits: [] }, 'pit.4.0');
		for (let i = 0; i < 2; i++) fx.update([0, 0, 1.5], 0, FRAME, false, new Map());
	};
	fire(FRAG, -2);
	assert.equal(effects.some(f => f.kind === 'blast'), false);
	assert.deepEqual(effects.find(f => f.kind === 'water').points, [[145, 2, -0.6]]);
	assert.deepEqual(effects.find(f => f.kind === 'fragments').chips, IMPACT.water.chips);
	fire(STICKY, 0);
	assert.ok(effects.find(f => f.kind === 'blast').ms > 1000);
	fire(SMOKE, 0);
	assert.equal(effects.some(f => f.kind === 'blast' || f.kind === 'fragments'), false);
	reduced = true;
	fire(FRAG, -2);
	assert.deepEqual(effects.find(f => f.kind === 'water').points, [[145, 2, -0.6]]);
	assert.deepEqual(effects.find(f => f.kind === 'fragments').chips, IMPACT.water.chips);
	assert.equal(effects.find(f => f.kind === 'fragments').sparks, 0);
	fire(STICKY, 0);
	assert.equal(effects.some(f => f.kind === 'blast'), false);
	assert.deepEqual(impacts, [
		['pit.4.0', [-15, 2, -2], 1], ['pit.4.0', [-15, 2, 0], 1],
		['pit.4.0', [-15, 2, -2], 0], ['pit.4.0', [-15, 2, 0], 0]
	]);
});
