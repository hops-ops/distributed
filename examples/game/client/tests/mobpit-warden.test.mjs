import assert from 'node:assert/strict';
import test from 'node:test';

import {
	CALL_GAP, CAMP, FIRST_BURST, FLANK, LOG_KEY, LOST, MISS, TICK, TIERS, Warden, WardenLog, bodyPoints, chance, flyRound, judge, missBy, visible
} from '../src/mobpit/arms/warden.ts';
import { damageAt, gun } from '../src/mobpit/arms/loadouts.ts';
import { partClass } from '../src/mobpit/arms/regions.ts';
import { Drill } from '../src/mobpit/arms/drill.ts';
import { LIVE } from '../src/mobpit/arms/match.ts';

// ---- a yard of boxes: room coordinates, x east, y north, z up, the floor at 0 ----
// Perimeter walls 4 m tall, a long wall in the middle, four blocks, two short walls, and a waist-high
// crate (1.2 m) that hides a crouched body hugging it and not a standing one.
const BOXES = [
	[-30.5, -20.5, 0, -30, 20.5, 4], [30, -20.5, 0, 30.5, 20.5, 4], [-30.5, -20.5, 0, 30.5, -20, 4], [-30.5, 20, 0, 30.5, 20.5, 4],
	[-1, -6, 0, 1, 6, 3], [6, -1.5, 0, 7, 1.5, 1.2],
	[-14, -12, 0, -10, -8, 3], [-14, 8, 0, -10, 12, 3], [10, -12, 0, 14, -8, 3], [10, 8, 0, 14, 12, 3],
	[-22, -3, 0, -20, 3, 3], [20, -3, 0, 22, 3, 3]
];
/** The first solid along a unit ray (boxes and the floor) short of `length`, or `length`. */
function reach(o, d, length) {
	let best = length;
	for (const [x0, y0, z0, x1, y1, z1] of BOXES) {
		let lo = 0, hi = best;
		for (const [oo, dd, a, b] of [[o.x, d.x, x0, x1], [o.y, d.y, y0, y1], [o.z, d.z, z0, z1]]) {
			if (Math.abs(dd) < 1e-12) {
				if (oo < a || oo > b) lo = Infinity;
				continue;
			}
			let t0 = (a - oo) / dd, t1 = (b - oo) / dd;
			if (t0 > t1) [t0, t1] = [t1, t0];
			lo = Math.max(lo, t0);
			hi = Math.min(hi, t1);
		}
		if (lo <= hi && lo < best) best = lo;
	}
	if (d.z < 0 && -o.z / d.z < best) best = -o.z / d.z;
	return best;
}
/** As sight.ts `clear`: nothing solid short of the far point, less 5 cm. Counts its questions. */
let asked = 0;
function sight(a, b) {
	asked++;
	const d = { x: b.x - a.x, y: b.y - a.y, z: b.z - a.z }, l = Math.hypot(d.x, d.y, d.z);
	return l < 0.05 || reach(a, { x: d.x / l, y: d.y / l, z: d.z / l }, l) >= l - 0.05;
}
/** Cover points every 5 m, clear of the boxes. */
const NODES = [];
for (let x = -25; x <= 25; x += 5) for (let y = -15; y <= 15; y += 5) {
	if (!BOXES.some(([x0, y0, , x1, y1]) => x > x0 - 0.8 && x < x1 + 0.8 && y > y0 - 0.8 && y < y1 + 0.8)) NODES.push([x, y]);
}
const carbine = gun('assault');
const D = Math.PI / 180;
const body = (o = {}) => ({ x: -5, y: 14, z: 0, stance: 'standing', height: 1.74, facing: -Math.PI / 2, health: 100, reloading: false, firing: false, speed: 0, ...o });

test('Warden damage follows the same path and penetration budget across server ticks', () => {
	const player = body({ x: -15, y: 0, z: 2, facing: 0 });
	const contact = (x, kind, z) => ({ x, y: 0, z, kind, round: 0, material: 2 });
	for (const [slot, parts, z, boards, damage] of [
		[4, 0, 3.2, 1, 23], // 27 × 250 / 300
		[4, 0, 3.2, 2, 18],
		[3, 0, 3.2, 1, 85],
		[3, 0, 3.6, 1, 89], // cap the head hit at 100 before penetration
		[3, 4, 3.2, 1, 84] // suppressed rifle has 405 penetration
	]) {
		for (const split of [false, true]) {
			const hits = [];
			const fx = { contacts(zone, contacts) { hits.push(...contacts); } };
			const drill = new Drill({ fx, seed: 41, tier: 0, entity: 123, ready() {}, tally() {} }, player);
			drill.phase = LIVE;
			Object.assign(drill.brain, { x: 10, y: 0, face: Math.PI });
			const shot = { by: 123, slot, parts, x: -15, y: 0, z, shot: 1, source: '' };
			const cover = Array.from({ length: boards }, (_, i) =>
				[contact(-8 + 6 * i, 1, z), contact(-6 + 6 * i, 7, z)]).flat();
			const end = contact(18, 1, z);
			drill.shot({ ...shot, step: 0, hits: split ? cover : [...cover, end] });
			if (split) drill.shot({ ...shot, step: 1, hits: [end] });
			assert.deepEqual(hits.map(hit => hit.damage), [damage], JSON.stringify({ slot, parts, z, boards, split }));
			assert.equal(drill.hits[0], 1);
		}
	}
});

test('a later contact cannot hit a Warden who moved behind the travelled segment', () => {
	const player = body({ x: -15, y: 0, z: 2, facing: 0 });
	const drill = new Drill({ fx: { contacts: () => assert.fail('travelled twice') }, seed: 41, tier: 0,
		entity: 123, ready() {}, tally() {} }, player);
	drill.phase = LIVE;
	const fire = (step, hits) => drill.shot({ by: 123, slot: 4, parts: 0, x: -15, y: 0, z: 3.2,
		shot: 1, source: '', step, hits: hits.map(([x, kind]) => ({ x, kind, y: 0, z: 3.2, round: 0 })) });
	Object.assign(drill.brain, { x: -6, y: 1, face: Math.PI });
	fire(0, [[-3, 1], [-1, 7]]);
	drill.brain.y = 0;
	fire(1, [[18, 1]]);
	assert.equal(drill.hits[0], 0);
});

test('the drill sounds each alternating heel at contact across render rates', () => {
	const player = body({ x: -15, y: 0, z: 2, facing: 0, reloading: true });
	let baseline;
	for (const hz of [60, 20, 144]) {
		const impacts = [];
		const fx = {
			placed(name, at, kind) {
				if (name === 'step') impacts.push({ kind, z: at[2] });
			},
			trace: () => Infinity,
			gunfire() {}
		};
		const drill = new Drill({ fx, seed: 41, tier: 0, entity: 123, ready() {}, tally() {} }, player);
		for (let n = 0; n < 8 * hz; n++) {
			const before = impacts.length;
			drill.step(1 / hz, player);
			if (impacts.length === before) continue;
			assert.ok(n >= 2.5 * hz, 'the ready countdown is stationary');
			assert.equal(impacts.length, before + 1);
			const { warden: [cycle], z } = drill.actor();
			const hit = impacts.at(-1);
			const left = before % 2 === 0;
			assert.equal(hit.kind, left ? 5 : 6);
			assert.equal(hit.z, z + 0.075);
			const sinceContact = cycle - (left ? 0.5 : 0);
			assert.ok(sinceContact >= 0 && sinceContact <= 0.12, 'footfall falls within a frame of ground contact');
		}
		assert.ok(impacts.length >= 10);
		baseline ??= impacts;
		assert.deepEqual(impacts, baseline);
	}
});
/** Round the yard at 3 m/s, in and out of his sight. */
function walker(t) {
	const P = 2 * (48 + 32), s = (t * 3) % P;
	const [x, y] = s < 48 ? [-24 + s, -16] : s < 80 ? [24, -16 + s - 48] : s < 128 ? [24 - (s - 80), 16] : [-24, 16 - (s - 128)];
	return body({ x, y, speed: 3 });
}

/**
 * One round against him, as the yard runs it: placed, 3.5 s of count, then fought. The player is the
 * `model`'s, held for each thirtieth of a second (so any frame rate sees the same player), with its health
 * kept here as the yard keeps it: his rounds judged on its capsules short of the first solid, damage from
 * `wound`, mending at 22 a second after 4.5 s unhurt. `harmless` keeps it at full health. `each` sees every
 * frame. Returns what happened: rounds, calls, the frames, and who won.
 */
function fight({ seed = 1, tier = 0, fps = 60, seconds = 90, model = () => body(), harmless = false, each, start }) {
	const w = new Warden({ nodes: NODES, floor: 0, sight, seed, tier });
	let p = model(0, w);
	w.place(p);
	start?.(w);
	for (let k = 0; k < Math.round(3.5 * fps); k++) w.step(1 / fps, p, false);
	const rounds = [], calls = [], frames = [], live = w.time;
	let health = 100, hurt = -9, window = -1;
	for (let k = 0; k < Math.round(seconds * fps); k++) {
		const now = k / fps, at = Math.floor(now * 30 + 1e-9);
		if (at !== window) {
			// The player and this side's own clock move by thirtieths.
			if (window >= 0 && at / 30 - hurt > 4.5) health = Math.min(100, health + 22 / 30);
			window = at;
			p = harmless ? model(at / 30, w) : { ...model(at / 30, w), health };
		}
		const out = w.step(1 / fps, p, true);
		for (const c of out.calls) calls.push({ ...c, sightings: w.sightings });
		for (const r of out.rounds) {
			// Flown as the yard flies his rounds (ARMS-REQ-016): stepped under gravity, swept against the boxes and the capsules.
			const f = flyRound(r, (o, d, l) => { const t = reach(o, d, l); return t < l ? { t } : undefined; }, p), met = f.strike;
			const damage = met ? w.wound(r, met.part, f.flown, f.share) : 0;
			rounds.push({ ...r, part: met?.part, t: met ? f.flown : undefined, wall: f.wall, damage, miss: missBy(r, p, f.path), player: p });
			if (damage && !harmless) {
				health = Math.max(0, health - damage);
				hurt = at / 30;
			}
		}
		frames.push({ at: w.time, x: w.x, y: w.y, doing: w.doing, shouldered: w.shouldered, sighting: w.sighting, clear: w.clear, seen: w.seen, speed: w.speed, face: w.face, reload: w.reload, camped: w.camped, path: [...w.path], node: w.node, knownX: w.knownX, knownY: w.knownY });
		each?.(w, p, now);
		// The time he took: by his own clock, from the start of the live round to the fatal round.
		if (health <= 0) return { won: 1, time: rounds.at(-1).at - live, rounds, calls, frames, w };
	}
	return { won: 2, time: seconds, rounds, calls, frames, w };
}
const SEEDS = Array.from({ length: 24 }, (_, i) => i + 1);

test('the_tell_lasts_300_ms: he shoulders for at least 300 ms before the first round of each new sighting, after his reaction time', () => {
	let sightings = 0;
	for (const tier of [0, 1, 2]) {
		const t = TIERS[tier];
		assert.ok(t.tell >= 0.3, `tier ${t.rank} tell ${t.tell}`);
		for (const seed of SEEDS.slice(0, 12)) {
			const r = fight({ seed, tier, model: walker, harmless: true, seconds: 60 });
			const firsts = new Map();
			for (const round of r.rounds) if (!firsts.has(round.sighting)) firsts.set(round.sighting, round);
			for (const round of r.rounds) {
				// No round of any burst before the weapon has been up for the tell, nor before the reaction time.
				assert.ok(round.at - round.shouldered >= t.tell - 1e-9, `seed ${seed} tier ${t.rank}: a round ${round.at - round.shouldered} s after shouldering`);
				assert.ok(round.at - round.seen >= t.react - 1e-9, `seed ${seed} tier ${t.rank}: a round ${round.at - round.seen} s after sight began`);
			}
			// A sighting begins only after his reaction time of unbroken sight.
			const react = Math.round(t.react / TICK);
			r.frames.forEach((f, i) => {
				if (!f.sighting || i === 0 || r.frames[i - 1].sighting) return;
				assert.ok(i >= react - 1 && r.frames.slice(i - react + 1, i + 1).every((x) => x.clear), `seed ${seed} tier ${t.rank}: noticed before his reaction time`);
			});
			for (const first of firsts.values()) {
				sightings++;
				// And the weapon was drawn up, without a break, through every frame from then to the round.
				const up = r.frames.filter((f) => f.at >= first.shouldered - 1e-9 && f.at <= first.at + 1e-9);
				assert.ok(up.length >= Math.round(0.3 / TICK) && up.every((f) => f.shouldered), `seed ${seed} tier ${t.rank}: the tell broke`);
				assert.ok(first.first, 'the first burst of a sighting is marked as such');

			}
		}
	}
	assert.ok(sightings >= 60, `only ${sightings} sightings to judge`);
	console.log(`${sightings} sightings; tells ${TIERS.map((t) => t.tell * 1000 + ' ms').join(', ')}; reactions ${TIERS.map((t) => t.react * 1000 + ' ms').join(', ')}`);
});

test('a new sighting is one after he has seen nothing of you for 1.5 s; a shorter break keeps the sighting', () => {
	const T = TIERS[2];
	// In his sight, out of it behind the long wall for `gap` seconds, and back.
	const run = (gap) => {
		const out = fight({
			seed: 3, tier: 2, harmless: true, seconds: 8,
			start: (w) => { w.x = -10; w.y = -2.5; w.node = w.nearest(-10, -2.5); },
			model: (t) => body({ x: t > 3 && t < 3 + gap ? 3 : -3, y: t > 3 && t < 3 + gap ? 0 : -16 }),
			// He stays where he was put, so only the sight changes.
			each: (w) => { w.path.length = 0; w.x = -10; w.y = -2.5; }
		});
		return out;
	};
	const short = run(1.2), long = run(1.8);
	assert.equal(new Set(short.rounds.map((r) => r.sighting)).size, 1, 'a 1.2 s break started a new sighting');
	assert.equal(new Set(long.rounds.map((r) => r.sighting)).size, 2, 'a 1.8 s break did not start a new sighting');
	assert.equal(LOST, 1.5);
	// After the long break: a fresh tell and a capped first burst again.
	const back = long.rounds.filter((r) => r.sighting === 2);
	assert.ok(back[0].first && back[0].at - back[0].shouldered >= T.tell - 1e-9);
});

test('the_first_burst_cannot_fell_full_health: whatever it strikes, every round a head shot, at every tier', () => {
	let firsts = 0, later = 0;
	for (const tier of [0, 1, 2]) for (const seed of SEEDS) {
		const r = fight({ seed, tier, model: walker, harmless: true, seconds: 45 });
		const by = new Map();
		for (const round of r.rounds) {
			if (!round.first) continue;
			by.set(round.sighting, (by.get(round.sighting) ?? []).concat(round));
		}
		for (const burst of by.values()) {
			firsts++;
			// A fresh cap for the worst case: replay the burst's rounds as head shots at point-blank range.
			const cap = { left: FIRST_BURST };
			const worst = burst.reduce((sum, round) => sum + new Warden({ nodes: NODES, floor: 0, sight, seed, tier }).wound({ ...round, cap }, 'head', 0), 0);
			assert.ok(worst < 100, `seed ${seed} tier ${TIERS[tier].rank}: a first burst of ${burst.length} could deal ${worst}`);
			// And what it really dealt on the walker's capsules.
			assert.ok(burst.reduce((s, x) => s + x.damage, 0) <= FIRST_BURST + 1e-9);
		}
		// The cap is the first burst's alone: a later burst of head shots would fell a full-health player at tier III.
		const after = r.rounds.filter((x) => !x.first);
		if (tier === 2 && after.length >= 3) {
			later++;
			const w = new Warden({ nodes: NODES, floor: 0, sight, seed, tier });
			assert.ok(after.slice(0, 3).reduce((s, x) => s + w.wound(x, 'head', 0), 0) >= 100);
		}
	}
	assert.ok(firsts >= 100 && later >= 10, `${firsts} first bursts, ${later} later`);
	// With real judging over many seeds, no sighting's first burst takes a full-health player down.
	for (const tier of [0, 1, 2]) for (const seed of SEEDS) {
		const r = fight({ seed, tier, model: () => body({ x: -5, y: 14 }), seconds: 30 });
		const first = r.rounds.filter((x) => x.sighting === 1 && x.first);
		assert.ok(first.reduce((s, x) => s + x.damage, 0) < 100);
	}
	const most = damageAt(carbine, 0, 'head') * TIERS[2].harm * TIERS[2].burst[1];
	console.log(`${firsts} first bursts capped at ${FIRST_BURST}; uncapped, tier III's longest burst of head shots would deal ${most.toFixed(0)}`);
});

test('his misses pass within a metre, and cover stops them: a round ends at the first solid', () => {
	let misses = 0, stopped = 0;
	for (const tier of [0, 1, 2]) for (const seed of SEEDS.slice(0, 12)) {
		for (const r of fight({ seed, tier, model: walker, harmless: true, seconds: 40 }).rounds) {
			// He fires only at what he sees: the point he meant was in sight from the muzzle.
			assert.ok(sight(r.from, r.meant), 'a round at a point he could not see');
			assert.ok(Math.hypot(r.aimed.x - r.meant.x, r.aimed.y - r.meant.y, r.aimed.z - r.meant.z) <= MISS + 1e-9);
			if (r.part) continue;
			const to = Math.hypot(r.player.x - r.from.x, r.player.y - r.from.y);
			if (r.wall < to - 0.5) {
				stopped++;
				continue;
			}
			misses++;
			assert.ok(r.miss <= 1, `seed ${seed}: a miss ${r.miss.toFixed(2)} m wide`);
		}
	}
	// Behind the waist-high crate, standing: his low misses meet the crate, end there and strike nothing.
	let crate = 0;
	for (const seed of SEEDS) {
		const r = fight({
			seed, tier: 0, harmless: true, seconds: 5, start: (w) => { w.x = 16; w.y = 0; w.node = w.nearest(16, 0); },
			model: () => body({ x: 5.6, y: 0, facing: 0 }), each: (w) => { w.path.length = 0; w.x = 16; w.y = 0; }
		});
		for (const x of r.rounds) if (x.wall < 16 - 7 + 0.5 && x.wall > 16 - 7 - 0.5) {
			crate++;
			assert.equal(x.part, undefined, 'a round through the crate struck');
		}
	}
	assert.ok(misses >= 200 && stopped >= 1 && crate >= 5, `${misses} passing misses, ${stopped} stopped by cover, ${crate} into the crate`);
	console.log(`${misses} misses within a metre (widest ${MISS} m from the point meant); ${stopped + crate} stopped by cover`);
});

test('he never sees or fires through cover: a body behind the crate crouched is hidden, standing it is not', () => {
	const eye = { x: 16, y: 0, z: 1.5 };
	const crouched = body({ x: 6 - 0.35, y: 0, stance: 'crouched', height: 1.3, facing: 0 });
	const standing = body({ x: 6 - 0.35, y: 0, facing: 0 });
	assert.equal(visible(eye, crouched, sight), undefined, 'crouched behind the crate, seen');
	assert.ok(visible(eye, standing, sight), 'standing behind the crate, unseen');
	// Not from the centre of the body: through its capsules. A prone body in the open is seen, low.
	assert.ok(visible(eye, body({ x: 3, y: 12, stance: 'prone', height: 0.8 }), sight));
	// Outside the walls all match: never a sighting, a call or a round, though he hunts.
	for (const tier of [0, 1, 2]) {
		const r = fight({ seed: 5, tier, model: () => body({ x: 35, y: 0 }), seconds: 40 });
		assert.equal(r.rounds.length + r.calls.length + r.w.sightings, 0, 'he saw through the wall');
	}
	// Crouched behind the crate he holds his fire; stood up, he fires.
	const hold = (stance) => fight({
		seed: 2, tier: 2, harmless: true, seconds: 5, start: (w) => { w.x = 16; w.y = 0; w.node = w.nearest(16, 0); },
		model: () => (stance === 'crouched' ? crouched : standing), each: (w) => { w.path.length = 0; w.x = 16; w.y = 0; }
	});
	assert.equal(hold('crouched').rounds.length, 0);
	assert.ok(hold('standing').rounds.length > 0);
	// And the only test he makes is the sight function he is given: smoke that blocks it blocks him.
	const before = asked;
	const blind = new Warden({ nodes: NODES, floor: 0, sight: (a, b) => (sight(a, b), false), seed: 1, tier: 2 });
	blind.place(body());
	for (let i = 0; i < 600; i++) assert.equal(blind.step(TICK, body({ x: -5, y: -14 }), true).rounds.length, 0);
	assert.ok(asked > before && blind.sightings === 0);
});

test('he calls when he sights you and when he reloads, never the same call within four seconds', () => {
	let sighted = 0, reloads = 0;
	for (const tier of [0, 1, 2]) for (const seed of SEEDS.slice(0, 8)) {
		const r = fight({ seed, tier, model: walker, harmless: true, seconds: 60 });
		const last = {};
		for (const c of r.calls) {
			assert.ok(last[c.call] === undefined || c.at - last[c.call] >= CALL_GAP - 1e-9, `${c.call} again after ${c.at - last[c.call]} s`);
			last[c.call] = c.at;
		}
		// Every sighting call opens a sighting; a sighting within four seconds of the last goes uncalled.
		const calls = r.calls.filter((c) => c.call === 'sighted');
		sighted += calls.length;
		for (const c of calls) {
			const f = r.frames.find((x) => Math.abs(x.at - c.at) < 1e-9);
			assert.ok(f.sighting);
		}
		assert.ok(calls.length >= 1 && calls.length <= r.w.sightings);
		// Every reload is called: the frame it began.
		const began = r.frames.filter((f, i) => i > 0 && f.reload > 0 && !(r.frames[i - 1].reload > 0));
		for (const f of began) {
			const c = r.calls.find((x) => x.call === 'reload' && Math.abs(x.at - f.at) < 1e-9);
			const recent = r.calls.some((x) => x.call === 'reload' && f.at - x.at < CALL_GAP && f.at >= x.at);
			assert.ok(c || recent, 'a reload went uncalled');
		}
		reloads += began.length;
	}
	assert.ok(sighted >= 24 && reloads >= 12, `${sighted} sighting calls, ${reloads} reloads`);
});

test('he_flanks_after_six_seconds: in one position six seconds, he flanks by a route out of your sight', () => {
	let flanks = 0;
	for (const tier of [0, 1, 2]) for (const seed of SEEDS.slice(0, 8)) {
		// Camped where he cannot see: behind the block at the north-west, shuffling within a metre.
		const spot = (t) => body({ x: -18 + (Math.floor(t * 2) % 2), y: 14 });
		const r = fight({ seed, tier, model: spot, harmless: true, seconds: 14 });
		const i = r.frames.findIndex((f) => f.doing === 'flank');
		assert.ok(i >= 0, `seed ${seed} tier ${TIERS[tier].rank}: no flank`);
		const f = r.frames[i], live = r.frames[0].at - TICK;
		// Six seconds after the player settled (the round's start), not before.
		assert.ok(f.at - live >= FLANK - 1e-9 && f.at - live < FLANK + 2 * TICK, `flanked at ${(f.at - live).toFixed(3)} s`);
		const p = spot(f.at - live), eye = bodyPoints(p)[1];
		const unseen = ([x, y]) => !sight(eye, { x, y, z: 1.3 }) && !sight(eye, { x, y, z: 1.7 });
		// Every node of the route but its end, and the middle of every leg, out of the player's sight.
		const route = f.path.map((n) => NODES[n]);
		assert.ok(route.length >= 1);
		route.slice(0, -1).forEach((n) => assert.ok(unseen(n), `seed ${seed}: ${n} on the route is in sight`));
		for (let k = 1; k < route.length; k++) assert.ok(unseen([(route[k][0] + route[k - 1][0]) / 2, (route[k][1] + route[k - 1][1]) / 2]), `seed ${seed}: a leg in sight`);
		// The end is a firing point on the player, round from where he stood.
		const end = route.at(-1);
		assert.ok(visible({ x: end[0], y: end[1], z: 1.5 }, p, sight), 'the flank ends with no line on the player');
		const a = Math.atan2(f.y - p.y, f.x - p.x), b = Math.atan2(end[1] - p.y, end[0] - p.x);
		assert.ok(Math.abs(Math.atan2(Math.sin(a - b), Math.cos(a - b))) >= 45 * D - 1e-9);
		// He gets there, and sees the player from it.
		assert.ok(r.frames.slice(i).some((x) => x.clear), `seed ${seed}: the flank never found the player`);
		flanks++;
	}
	// Moving more than 2.5 m every five seconds and firing from the new
	// position gives him enough information to discard the old flank.
	for (const seed of SEEDS.slice(0, 8)) {
		const r = fight({ seed, tier: 2, harmless: true, seconds: 40, model: (t) => body({ x: -18 + (Math.floor(t / 5) % 2) * (CAMP + 0.6), y: 14, firing: t % 5 < 0.04 }) });
		assert.ok(!r.frames.some((f) => f.doing === 'flank'), `seed ${seed}: flanked a player who kept moving`);
	}
	assert.equal(flanks, 24);
});

test('he holds an angle: with no line on you he waits where he has one on where you were, facing it, for his tier\'s hold', () => {
	const held = [];
	for (const tier of [0, 1, 2]) for (const seed of SEEDS.slice(0, 8)) {
		// He fights from the west; at 2.5 s the player steps behind the long wall and stays there.
		const r = fight({
			seed, tier, harmless: true, seconds: 9, start: (w) => { w.x = -15; w.y = 0; w.node = w.nearest(-15, 0); },
			model: (t) => body({ x: t < 2.5 ? -4 : 2, y: t < 2.5 ? 8 : 2 })
		});
		const start = r.frames[0].at - TICK, hide = r.frames.findIndex((f) => f.at - start > 2.5);
		const first = r.frames.findIndex((f, i) => i > hide && f.doing === 'hold');
		// At his next thought (at most 3.2 s after the last while you were in sight); standing where he was until then.
		assert.ok(first > 0 && r.frames[first].at - r.frames[hide].at < 3.25, `seed ${seed} tier ${TIERS[tier].rank}: no hold`);
		assert.ok(r.frames.slice(hide, first).every((f) => f.speed === 0));
		let end = first;
		while (end < r.frames.length && r.frames[end].doing === 'hold') end++;
		for (const f of r.frames.slice(first, end)) {
			assert.ok(f.speed === 0 && !f.clear);
			const want = Math.atan2(f.knownY - f.y, f.knownX - f.x);
			assert.ok(Math.abs(Math.atan2(Math.sin(f.face - want), Math.cos(f.face - want))) < 1e-9, 'not facing where you were');
			assert.ok(sight({ x: f.x, y: f.y, z: 1.5 }, { x: f.knownX, y: f.knownY, z: 1.28 }), 'holding with no line');
			assert.deepEqual([f.knownX, f.knownY], [-4, 8]);
		}
		// He holds for the tier's hold, or until he starts searching after 5.5 seconds of silence.
		assert.ok(end < r.frames.length, 'held to the end');
		const lasted = r.frames[end].at - r.frames[first].at, until = Math.min(TIERS[tier].hold, r.frames[hide].at + 5.5 - r.frames[first].at);
		assert.ok(lasted >= until - 2 * TICK && lasted < until + 0.1, `held ${lasted.toFixed(2)} s, not ${until.toFixed(2)}`);
		assert.ok(r.frames.slice(end).some((f) => f.speed > 0), 'he never moved on');
		held.push(lasted);
	}
	assert.equal(held.length, 24);
	console.log('holds (s), tier I, II, III: ' + [0, 8, 16].map((i) => held.slice(i, i + 8).map((h) => h.toFixed(2)).join(' ')).join(' | '));
});

test('a quiet move, change of stance or injury out of sight gives the Warden no new information', () => {
	// Start on identical marks. No sight past the first second. Comparing
	// two whole traces also catches hidden input to route or flank scoring.
	const trace = (hidden) => {
		let clear = true;
		const w = new Warden({ nodes: NODES, floor: 0, sight: (a, b) => clear && sight(a, b), traversable: sight, seed: 12, tier: 1 });
		const p = body();
		w.place(p);
		w.node = w.nearest(-20, 15);
		[w.x, w.y] = NODES[w.node];
		for (let i = 0; i < 60; i++) w.step(TICK, p, true);
		assert.ok(w.clear);
		clear = false;
		const frames = [];
		for (let k = 0; k < 900; k++) {
			const out = w.step(TICK, hidden(k), true);
			assert.deepEqual([w.knownX, w.knownY], [p.x, p.y]);
			assert.equal(out.rounds.length, 0);
			assert.notEqual(w.doing, 'press');
			if (k % 6 === 0) frames.push([w.x, w.y, w.face, w.doing, ...w.path]);
		}
		assert.ok(frames.some(([x, y]) => x !== frames[0][0] || y !== frames[0][1]), 'he must search');
		return frames;
	};
	const moved = trace((k) => body({ x: 3 + k / 100, y: -6, health: 5, stance: 'crouched', lean: 1 }));
	assert.deepEqual(moved, trace(() => body()));
});

test('a sound gives away one position within earshot and smoke never closes the walking graph', () => {
	const nodes = [[0, 0], [7, 0], [14, 0], [21, 0]];
	const w = new Warden({ nodes, floor: 0, sight: () => false, traversable: () => true, seed: 7, tier: 1 });
	w.place(body({ x: 21, y: 0 }));
	assert.deepEqual(w.route(0, 3).at(-1), 3);
	const hear = (x, signal) => {
		w.step(TICK, body({ x, y: 0, ...signal }), true);
		assert.equal(w.clear, false);
		return w.knownX;
	};
	assert.equal(hear(42, { firing: true }), 21);
	assert.equal(hear(18, { reloading: true }), 18);
	assert.equal(w.doing, 'press');
	assert.equal(hear(16, { reloading: true }), 18);
	assert.equal(hear(15, {}), 18);
	assert.equal(hear(12, { firing: true }), 12);

	// No graph path through a real wall means no direct fallback either.
	const blocked = new Warden({ nodes: [[0, 0], [8, 0]], floor: 0, sight: () => false, seed: 8, tier: 1 });
	const p = body({ x: 12, y: 0, reloading: true });
	blocked.place(p);
	assert.deepEqual(blocked.route(0, 1), []);
	for (let i = 0; i < 480; i++) blocked.step(TICK, p, true);
	assert.deepEqual([blocked.x, blocked.y], [0, 0]);
});

test('mid-leg decisions stay clear of solid cover and a cornered Warden makes space', () => {
	for (const seed of SEEDS) {
		fight({ seed, tier: 0, seconds: 30, model: (t) => body({ x: -5 + (Math.floor(t) % 2 ? 1.5 : 0), y: 14, speed: 1.5 }), each(w) {
			for (const [x0, y0, , x1, y1] of BOXES)
				assert.ok(w.x < x0 || w.x > x1 || w.y < y0 || w.y > y1, `seed ${seed} at ${w.x},${w.y}`);
		}});
	}
	const nodes = [[0, 0], [8, 0], [-6, 0]];
	const w = new Warden({ nodes, floor: 0, sight: () => true, seed: 91, tier: 2 });
	const p = body({ x: 15, y: 0 });
	w.place(p);
	w.x = w.y = w.node = 0;
	for (let i = 0; i < 48; i++) w.step(TICK, p, true);
	assert.equal(w.x, 0, 'holds at a good distance');
	p.x = 2;
	for (let i = 0; i < 90; i++) {
		w.step(TICK, p, true);
		assert.ok(w.x <= 0);
	}
	assert.ok(w.x < -2 && Math.abs(w.face) < 0.01);
});

test('he_presses_on_a_reload, and when he sees you hurt: he closes on you; otherwise he holds his ground', () => {
	/** Moving 3 m every 4 s (never camped), reloading or hurt from `at` seconds. */
	const run = (seed, tier, cause) => {
		let at;
		const r = fight({
			seed, tier, harmless: true, seconds: 18,
			start(w) {
				// Both players start in view across the north lane. Every
				// seed can witness the injury before deciding to press.
				w.x = -20;
				w.y = 15;
				w.node = w.nearest(w.x, w.y);
			},
			model: (t, w) => {
				// The cause starts once he has settled in to fight from ten metres or more.
				if (at === undefined && t > 1 && w.clear && w.doing === 'fight' && !w.path.length && Math.hypot(w.x - -5, w.y - 14) > 10) at = t;
				const on = at !== undefined && t >= at && t < at + carbine.reload;
				return body({ x: -5 + (Math.floor(t / 4) % 2) * 3, y: 14, reloading: cause === 'reload' && on, health: cause === 'hurt' && on ? 30 : 100 });
			}
		});
		return { r, at };
	};
	let pressed = 0;
	for (const tier of [0, 1, 2]) for (const seed of SEEDS.slice(0, 8)) for (const cause of ['reload', 'hurt']) {
		const { r, at } = run(seed, tier, cause);
		if (at === undefined) continue;
		const start = r.frames[0].at - TICK;
		const from = r.frames.find((f) => f.at - start >= at - 1e-9);
		const press = r.frames.find((f) => f.at - start >= at - 1e-9 && f.doing === 'press');
		assert.ok(press && press.at - from.at < 0.1, `seed ${seed} tier ${TIERS[tier].rank} ${cause}: no press`);
		// Closer by 2 m within 2.5 s: he walks while he has you in sight and runs where he does not.
		const later = r.frames.find((f) => f.at - press.at >= 2.5) ?? r.frames.at(-1);
		const d = (f) => Math.hypot(f.x - -5, f.y - 14);
		assert.ok(d(later) < d(from) - 2 || later.doing !== 'press', `seed ${seed}: pressed from ${d(from).toFixed(1)} to ${d(later).toFixed(1)}`);
		assert.ok(r.frames.filter((f) => f.doing === 'press' && f.seen > 0.25).every((f) => f.speed <= 2.1), 'ran at you in sight');
		assert.ok(r.frames.some((f) => f.doing === 'press' && f.speed > 4) || r.frames.every((f) => f.doing !== 'press' || f.seen > 0.2), 'never ran out of sight');
		// The same round with no cause: no press.
		const { r: calm } = run(seed, tier, 'none');
		assert.ok(!calm.frames.some((f) => f.doing === 'press'), 'pressed with no cause');
		pressed++;
	}
	assert.equal(pressed, 48);
	console.log(`${pressed} presses judged, each against the same round with no cause`);
	// The hurt threshold is the tier's aggression: 50 health presses tiers II and III, not I.
	assert.ok(TIERS[0].press < 50 && TIERS[1].press >= 50 && TIERS[2].press >= 50);
});

test('tiers_shorten_the_time_to_defeat: the same scripted player falls sooner to each higher tier (fixed seeds)', () => {
	// The scripted player: stands in the open north of the long wall, side-steps a metre and a half each second, never fires.
	const model = (t) => body({ x: -5 + (Math.floor(t) % 2 ? 1.5 : 0), y: 14, speed: 1.5 });
	const times = TIERS.map((_, tier) => SEEDS.map((seed) => fight({ seed, tier, model, seconds: 90 }).time));
	const mean = times.map((t) => t.reduce((a, b) => a + b, 0) / t.length);
	console.log('time to defeat by tier (mean of 24 seeds, s): ' + mean.map((m) => m.toFixed(2)).join(' > ') + '; seed 7: ' + times.map((t) => t[6].toFixed(2)).join(' > '));
	assert.ok(mean[0] > mean[1] && mean[1] > mean[2], 'mean ' + mean);
	assert.ok(times[0][6] > times[1][6] && times[1][6] > times[2][6], 'seed 7 ' + times.map((t) => t[6]));
});

/**
 * A first-time player, as assumed here: stands at one spot in the open and side-steps (so he flanks them), sees
 * him only through the same sight test, fires 0.8 s after he comes into view, in bursts of five with 0.35 s
 * between, with an aim error of 4° (a sum of three uniforms, as his), judged on his capsules with the carbine's
 * full damage; reloads when empty or under ten rounds out of sight. Matches are first to three rounds.
 */
function noviceMatch(seed, tier) {
	const w = new Warden({ nodes: NODES, floor: 0, sight, seed, tier }), r = chance(seed ^ 0x5eed), ERR = 4 * D, REACT = 0.8;
	const score = [0, 0];
	while (score[0] < 3 && score[1] < 3) {
		const n = { hp: 100, hurt: -9, mag: 30, reload: 0, seen: 0, shot: 0, burst: 0, rest: 0, fired: false };
		const me = (t) => body({ x: -5 + 1.5 * Math.sin(1.4 * t), speed: Math.abs(2.1 * Math.cos(1.4 * t)), health: n.hp, reloading: n.reload > 0, firing: n.fired });
		w.place(me(0));
		for (let k = 0; k < 210; k++) w.step(TICK, me(0), false);
		let winner = 2;
		for (let t = 0; t < 90 && winner === 2; t += TICK) {
			const p = me(t);
			n.fired = false;
			for (const x of w.step(TICK, p, true).rounds) {
				const met = judge(x, reach(x.from, x.dir, carbine.range), p);
				if (met) [n.hp, n.hurt] = [n.hp - w.wound(x, met.part, met.t), t];
			}
			if (n.hp <= 0) winner = 1;
			if (t - n.hurt > 4.5) n.hp = Math.min(100, n.hp + 22 * TICK);
			const him = body({ x: w.x, y: w.y, height: 1.76, facing: w.face }), eye = { x: p.x, y: p.y, z: 1.6 };
			const at = winner === 2 && w.hp > 0 ? visible(eye, him, sight) : undefined;
			n.seen = at ? n.seen + TICK : 0;
			if (n.reload > 0 && (n.reload -= TICK) <= 0) n.mag = 30;
			n.rest -= TICK;
			n.shot -= TICK;
			// Waiting to acquire the target cannot bank five rounds for
			// an instantaneous burst. Keep fractional time inside a burst.
			if (n.burst === 0) n.shot = Math.max(0, n.shot);
			if (at && n.seen >= REACT && n.burst <= 0 && n.rest <= 0 && n.mag > 0 && n.reload <= 0) n.burst = 5;
			if (!at) n.burst = 0;
			while (at && n.burst > 0 && n.shot <= 0 && n.mag > 0) {
				n.shot += carbine.interval;
				n.burst--;
				n.mag--;
				n.fired = true;
				const g = () => (r() + r() + r() - 1.5) * 1.15 * ERR;
				const yaw = Math.atan2(at.y - eye.y, at.x - eye.x) + g(), pitch = Math.atan2(at.z - eye.z, Math.hypot(at.x - eye.x, at.y - eye.y)) + g();
				const dir = { x: Math.cos(pitch) * Math.cos(yaw), y: Math.cos(pitch) * Math.sin(yaw), z: Math.sin(pitch) };
				const met = judge({ from: eye, dir }, reach(eye, dir, carbine.range), him);
				if (met && w.hurt(damageAt(carbine, met.t, partClass(met.part)), met.part)) winner = 0;
				if (n.burst <= 0) n.rest = 0.35;
			}
			if (n.mag <= 0 && n.reload <= 0) n.reload = carbine.reloadEmpty;
			else if (!at && n.mag < 10 && n.reload <= 0) n.reload = carbine.reload;
		}
		if (winner === 2) winner = n.hp === w.hp ? 2 : n.hp > w.hp ? 0 : 1;
		if (winner < 2) score[winner]++;
	}
	return score[0] === 3;
}

test('a novice wins most matches at the first tier, and fewer at each tier above', () => {
	const seeds = Array.from({ length: 60 }, (_, i) => i + 1);
	const won = TIERS.map((_, tier) => seeds.filter((seed) => noviceMatch(seed, tier)).length);
	console.log('novice matches won of 60, by tier: ' + won.join(', '));
	assert.ok(won[0] > 30, `the novice won ${won[0]} of 60 at tier I`);
	assert.ok(won[0] > won[1] && won[1] > won[2]);
});

test('the same seed and the same player replay him exactly at 30 and at 120 frames a second', () => {
	for (const tier of [0, 2]) for (const seed of [4, 11]) for (const harmless of [false, true]) {
		const runs = [30, 120].map((fps) => fight({ seed, tier, fps, model: walker, seconds: 40, harmless }));
		const [a, b] = runs.map((r) => ({
			rounds: r.rounds.map((x) => [x.at, x.dir.x, x.dir.y, x.dir.z, x.part ?? '', x.damage]),
			calls: r.calls.map((c) => [c.call, c.at]),
			// Every thirtieth: where he is, what he does, how he holds the weapon.
			states: [...new Map(r.frames.filter((f) => f.at > 3.5 + 1e-9 && Math.abs(f.at * 30 - Math.round(f.at * 30)) < 1e-6)
				.map((f) => [Math.round(f.at * 30), [Math.round(f.at * 30), f.x, f.y, f.face, f.doing, f.shouldered, f.sighting]])).values()]
		}));
		assert.ok(a.rounds.length >= 5 && a.states.length >= 200, `${a.rounds.length} rounds, ${a.states.length} states`);
		assert.deepEqual(b.rounds, a.rounds);
		assert.deepEqual(b.calls, a.calls);
		// A round that ends on a fall ends mid-frame at 30 a second: the last thirtieth may be seen at 120 only.
		assert.ok(Math.abs(a.states.length - b.states.length) <= 1);
		const n = Math.min(a.states.length, b.states.length);
		assert.deepEqual(b.states.slice(0, n), a.states.slice(0, n));
		assert.equal(runs[0].won, runs[1].won);
		assert.equal(runs[0].time, runs[1].time);
	}
	// Another seed fights another way.
	const one = fight({ seed: 4, model: walker, seconds: 30 }).rounds.map((x) => x.dir.x), two = fight({ seed: 5, model: walker, seconds: 30 }).rounds.map((x) => x.dir.x);
	assert.notDeepEqual(one, two);
});

test('results_are_recorded_by_tier: on the device, versioned, malformed reads as empty, never throws, exported and cleared', () => {
	const map = new Map();
	const store = { getItem: (k) => map.get(k) ?? null, setItem: (k, v) => map.set(k, v), removeItem: (k) => map.delete(k) };
	const log = new WardenLog(store);
	assert.deepEqual(log.read(), []);
	const at = 1_800_000_000_000;
	const results = [
		{ tier: 0, won: true, rounds: [3, 1], seconds: 140.5, shots: [210, 64], hits: [70, 20], at },
		{ tier: 0, won: false, rounds: [2, 3], seconds: 200, shots: [300, 90], hits: [60, 40], at: at + 1 },
		{ tier: 2, won: false, rounds: [0, 3], seconds: 50, shots: [40, 60], hits: [8, 30], at: at + 2 }
	];
	for (const r of results) assert.ok(log.record(r));
	assert.equal(store.getItem(LOG_KEY) !== null, true);
	assert.equal(LOG_KEY, 'mobpit.arms.warden.v1');
	assert.deepEqual(log.read(), results);
	const by = log.byTier();
	assert.deepEqual(by.map((t) => [t.rank, t.played, t.won, t.lost]), [['I', 2, 1, 1], ['II', 0, 0, 0], ['III', 1, 0, 1]]);
	assert.equal(by[0].seconds, 170.25);
	assert.equal(by[0].yours, 130 / 510);
	assert.equal(by[0].his, 60 / 154);
	// A new page reads the same record; the export carries it whole.
	const shown = JSON.parse(new WardenLog(store).export());
	assert.equal(shown.key, LOG_KEY);
	assert.deepEqual(shown.results, results);
	assert.equal(shown.byTier[2].played, 1);
	// Nothing personal is kept: only these fields.
	assert.deepEqual(Object.keys(JSON.parse(map.get(LOG_KEY)).results[0]).sort(), ['at', 'hits', 'rounds', 'seconds', 'shots', 'tier', 'won']);
	// Malformed: empty, or the bad entries left out, never a throw.
	for (const raw of ['{', '[]', 'null', '{"v":2,"results":[]}', '{"v":1,"results":{}}']) {
		map.set(LOG_KEY, raw);
		assert.deepEqual(log.read(), [], raw);
	}
	map.set(LOG_KEY, JSON.stringify({ v: 1, results: [results[0], { tier: 7, won: true }, { ...results[1], rounds: [1] }, 'x', null] }));
	assert.deepEqual(log.read(), [results[0]]);
	assert.equal(log.record({ tier: 1, won: 'yes' }), false);
	// Storage that throws, or none at all.
	const broken = new WardenLog({ getItem() { throw new Error('blocked'); }, setItem() { throw new Error('full'); }, removeItem() { throw new Error('blocked'); } });
	assert.deepEqual(broken.read(), []);
	assert.equal(broken.record(results[0]), false);
	assert.doesNotThrow(() => broken.clear());
	assert.deepEqual(new WardenLog().read(), []);
	// Bounded, the oldest first out; and cleared.
	map.delete(LOG_KEY);
	for (let i = 0; i < 505; i++) log.record({ ...results[0], at: at + i });
	assert.equal(log.read().length, 500);
	assert.equal(log.read()[0].at, at + 5);
	log.clear();
	assert.deepEqual(log.read(), []);
	assert.equal(map.has(LOG_KEY), false);
});

test('he_loses_and_regains_his_target_with_smoke: a cloud between blinds him from the moment sight.ts says so until it ends', async () => {
	// The page's own wiring: his sight is sight.ts `clear`, over the world's sweep (here the boxes), with a cloud of smoke
	// standing in it (smoke.ts `Clouds`, a room at the origin). He fires along nothing else.
	const { clear, useWorld } = await import('../src/mobpit/arms/sight.ts');
	const { Clouds, START, LIFE_MS } = await import('../src/mobpit/arms/smoke.ts');
	const clock = { now: 0 };
	useWorld((o, d, l) => { const t = reach(o, d, l); return t < l ? t : undefined; });
	const clouds = new Clouds((_c, p) => [p.x, p.y, p.z], { now: () => clock.now });
	try {
		for (const tier of [0, 2]) {
			clouds.clear();
			// He stands at (16, 0), the player 10 m west in the open by the crate; the canister bursts half-way, at 2 s.
			const w = new Warden({ nodes: NODES, floor: 0, sight: (a, b) => clear(a, b), seed: 3, tier });
			const p = body({ x: 5.65, y: 0, facing: 0 });
			w.place(p);
			w.x = 16; w.y = 0; w.node = w.nearest(16, 0);
			for (let k = 0; k < Math.round(3.5 / TICK); k++) w.step(TICK, p, false);
			const frames = [];
			const burst = 2, life = LIFE_MS / 1000;
			for (let k = 0; k < Math.round(22 / TICK); k++) {
				const t = k * TICK;
				clock.now = t;
				if (Math.abs(t - burst) < TICK / 2) clouds.heard({ by: 9, cloud: 1, what: START, x: 11, y: 0, z: 0, age: 0 }, [0, 0], t);
				clouds.step(t);
				const out = w.step(TICK, { ...p, health: 100 }, true);
				w.path.length = 0;
				w.x = 16; w.y = 0;
				const eye = { x: 16, y: 0, z: 1.6 };
				frames.push({ t, clear: w.clear, sighting: w.sighting, rounds: out.rounds.length, through: clear(eye, { x: p.x, y: p.y, z: 1.2 }), shouldered: w.shouldered });
			}
			const before = frames.filter((f) => f.t < burst), during = frames.filter((f) => f.t > burst + 0.4 && f.t < burst + life), after = frames.filter((f) => f.t > burst + life + 1.6);
			assert.ok(before.some((f) => f.rounds > 0), `tier ${tier}: he fights before the smoke`);
			// Blinded: from the frame sight.ts closes until the cloud ends, he sees nothing and fires nothing.
			const lost = frames.find((f) => f.t >= burst && !f.clear);
			assert.ok(lost && lost.t < burst + 0.4, `tier ${tier}: he lost the line ${lost?.t - burst} s after the burst`);
			const shut = frames.find((f) => f.t >= burst && !f.through);
			assert.ok(Math.abs(lost.t - shut.t) <= 3 * TICK, `tier ${tier}: lost at ${lost.t}, the line to the chest shut at ${shut.t}`);
			assert.ok(during.every((f) => !f.clear && f.rounds === 0 && !f.through), `tier ${tier}: he saw or fired through smoke`);
			// The sighting lapses 1.5 s after the line was lost: no blind fire into the cloud.
			assert.ok(during.filter((f) => f.t > lost.t + 1.6).every((f) => !f.sighting), `tier ${tier}: a sighting outlived the cloud's 1.5 s`);
			// Regained the tick the cloud ends: a new sighting, shouldered for the tell before its first round.
			const back = frames.find((f) => f.t >= burst + life - TICK && f.clear);
			assert.ok(back && Math.abs(back.t - (burst + life)) <= 2 * TICK, `tier ${tier}: he regained it at ${back?.t} (cloud ended at ${burst + life})`);
			const first = frames.find((f) => f.t > back.t && f.rounds > 0);
			assert.ok(first && first.t - back.t >= TIERS[tier].react + TIERS[tier].tell - 2 * TICK, `tier ${tier}: fired ${first && first.t - back.t} s after regaining`);
			assert.ok(after.some((f) => f.rounds > 0), `tier ${tier}: he fights again after it`);
			console.log(`tier ${TIERS[tier].rank}: lost ${(lost.t - burst).toFixed(3)} s after the burst, regained at ${(back.t - burst).toFixed(3)} s, first round ${(first.t - back.t).toFixed(3)} s later`);
		}
	} finally {
		clouds.clear();
		useWorld(undefined);
	}
});
