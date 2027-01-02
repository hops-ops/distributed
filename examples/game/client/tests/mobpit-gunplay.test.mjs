import assert from 'node:assert/strict';
import test from 'node:test';

import { Gunplay, pattern, SWAY } from '../src/mobpit/arms/gunplay.ts';
import { GUN_IDS, gun } from '../src/mobpit/arms/loadouts.ts';
import { armed, DEG } from '../src/mobpit/arms/command.ts';
import { decodeInput, encodeInput } from '../src/generated/mobpit/input.ts';

const idle = {
	fire: false,
	ads: false,
	reload: false,
	melee: false,
	sprint: false,
	speed: 0,
	airborne: false,
	low: false,
	blocked: false
};

/** A weapon drawn and raised at `rate` frames a second. */
function drawn(id, rate) {
	const play = new Gunplay();
	play.equip(id);
	while (!play.ready) play.step(1 / rate, idle);
	return play;
}

/** Hold the trigger for `seconds` at `rate` frames a second and count what leaves. */
function hold(play, rate, seconds, extra = {}) {
	let shots = 0;
	for (let i = 0; i < Math.round(seconds * rate); i++)
		shots += play.step(1 / rate, { ...idle, fire: true, ...extra }).shots.length;
	return shots;
}

test('a held trigger fires the same rounds in two seconds at 30 and 120 frames a second', () => {
	for (const id of GUN_IDS) {
		const [slow, fast] = [30, 120].map((rate) => hold(drawn(id, rate), rate, 2));
		assert.equal(slow, fast, id);
		const g = gun(id);
		if (g.automatic && !g.heat) {
			// Every interval from the press, until the magazine runs dry.
			assert.equal(slow, Math.min(g.magazine, Math.floor(2 / g.interval + 1e-9) + 1), id + ' cadence');
		} else if (!g.automatic) assert.equal(slow, 1, id + ' fires once a pull');
	}
});

test('an uninterrupted burst keeps increasing shot ids across the old 16-bit wrap', () => {
	const play = drawn('assault', 60);
	play.shotId = 65534;
	const ids = [];
	for (let i = 0; i < 12; i++) ids.push(...play.step(1 / 60, { ...idle, fire: true }).shots.map((s) => s.id));
	assert.deepEqual(ids, [65535, 65536, 65537]);
});

test('pulls as fast as a frame allows never outrun a weapon at either rate', () => {
	for (const id of GUN_IDS) {
		const counts = [30, 120].map((rate) => {
			const play = drawn(id, rate);
			let shots = 0;
			// Press on one frame, release on the next, for two seconds.
			for (let i = 0; i < 2 * rate; i++) shots += play.step(1 / rate, { ...idle, fire: i % 2 === 0 }).shots.length;
			return shots;
		});
		const g = gun(id);
		for (const n of counts) assert.ok(n <= Math.floor(2 / g.interval) + 1, id + ' ' + n);
	}
});

/** Fire `n` rounds, then start a reload and step until `until` says stop. */
function reloadUntil(id, n, until, rate = 60) {
	const play = drawn(id, rate);
	for (let fired = 0; fired < n; ) {
		fired += play.step(1 / rate, { ...idle, fire: true }).shots.length;
		fired += play.step(1 / rate, idle).shots.length;
	}
	for (let i = 0; i < rate && play.time - play.lastShot < 0.5; i++) play.step(1 / rate, idle);
	const before = { ...play.ammo[id] };
	play.step(1 / rate, { ...idle, reload: true });
	assert.ok(play.reload, id + ' reloads');
	while (play.reload && !until(play)) play.step(1 / rate, idle);
	return { play, before };
}

test('a reload cut short after the rounds are seated keeps them', () => {
	const { play, before } = reloadUntil('assault', 7, (p) => p.reload.loaded);
	assert.deepEqual(before, { mag: 23, reserve: 90 });
	assert.deepEqual(play.ammo.assault, { mag: 30, reserve: 83 }, 'seated');
	// The trigger cuts the rest of the motion and fires from the full magazine.
	const { shots } = play.step(1 / 60, { ...idle, fire: true });
	assert.equal(play.reload, undefined);
	assert.equal(shots.length, 1);
	assert.deepEqual(play.ammo.assault, { mag: 29, reserve: 83 });
});

test('a reload cut short before the rounds are seated changes nothing', () => {
	const { play, before } = reloadUntil('assault', 5, (p) => p.reload.time / p.reload.length > 0.2);
	assert.equal(play.reload.loaded, false);
	// Changing weapons drops the magazine change where it stands.
	play.equip('pistol');
	play.equip('assault');
	assert.deepEqual(play.ammo.assault, before);
});

test('a pump reload cut short keeps every shell already in the tube', () => {
	const { play, before } = reloadUntil('shotgun', 4, (p) => p.reload.stage === 'shell' && p.ammo.shotgun.mag === 4);
	assert.deepEqual(before, { mag: 2, reserve: 24 });
	assert.deepEqual(play.ammo.shotgun, { mag: 4, reserve: 22 });
	// Wait for the shell's motion to settle, then pull: the shells stay and one leaves.
	while (play.reload && !play.reload.loaded) play.step(1 / 60, idle);
	const { shots } = play.step(1 / 60, { ...idle, fire: true });
	assert.equal(play.reload, undefined);
	assert.equal(shots.length, 1);
	assert.equal(play.ammo.shotgun.mag, 3);
	assert.equal(play.ammo.shotgun.reserve, 22);
});

/** The rifle on its scope at `rate` frames a second, then `seconds` more with `extra` intent. Returns the line's offsets, one per frame. */
function scoped(extra, seconds, { rate = 60, id = 'rifle', play = drawn(id, rate), breath } = {}) {
	for (let i = 0; i < rate; i++) play.step(1 / rate, { ...idle, ads: true, ...extra });
	const path = [];
	for (let i = 0; i < Math.round(seconds * rate); i++) {
		const t = i / rate;
		play.step(1 / rate, { ...idle, ads: true, ...extra, breath: breath?.(t) ?? false });
		path.push({ t, x: play.sway.x, y: play.sway.y, amplitude: play.sway.amplitude, holding: play.breath.holding });
	}
	return { play, path };
}
/** How far the line wanders: the root mean square offset in degrees. */
const wander = (path) => Math.sqrt(path.reduce((s, p) => s + p.x * p.x + p.y * p.y, 0) / path.length);

test('the scoped rifle sways most moving, then standing, crouched and least prone', () => {
	const stances = { moving: { speed: 0.5 }, standing: {}, crouched: { low: true }, prone: { low: true, prone: true } };
	const sway = Object.fromEntries(Object.entries(stances).map(([name, extra]) => [name, wander(scoped(extra, 8).path)]));
	assert.ok(
		sway.moving > sway.standing && sway.standing > sway.crouched && sway.crouched > sway.prone && sway.prone > 0,
		JSON.stringify(sway)
	);
	// Plainly so: each at least a quarter more than the next.
	assert.ok(
		sway.moving > 1.25 * sway.standing && sway.standing > 1.25 * sway.crouched && sway.crouched > 1.25 * sway.prone,
		JSON.stringify(sway)
	);
	// The same line at the same moment, at 30 and 120 frames a second.
	const [slow, fast] = [30, 120].map((rate) => {
		const play = new Gunplay();
		play.equip('rifle');
		for (let i = 0; i < 5 * rate; i++) play.step(1 / rate, { ...idle, ads: true });
		return play.sway;
	});
	assert.ok(
		Math.abs(slow.x - fast.x) < 0.005 && Math.abs(slow.y - fast.y) < 0.005,
		`${slow.x},${slow.y} against ${fast.x},${fast.y}`
	);
	assert.ok(Math.hypot(slow.x, slow.y) > 0.05, 'it is a wandering line');
	// Only on the scope: the hip and an open sight do not sway.
	assert.equal(wander(scoped({ ads: false }, 2).path), 0);
	assert.equal(wander(scoped({}, 2, { id: 'assault' }).path), 0);
});

test('a held breath steadies the scope for four seconds at most, then leaves it worse than at rest', () => {
	const rest = wander(scoped({}, 6).path);
	// Held from the first frame and never let go.
	const { play, path } = scoped({}, 12, { breath: () => true });
	const ended = path.find((p) => !p.holding);
	assert.ok(
		ended.t <= 4 + 1e-9 && ended.t >= 4 - 1 / 60 - 1e-9,
		'no more than four seconds: the breath gave out at ' + ended.t
	);
	const steady = wander(path.filter((p) => p.t > 1 && p.t < 3.9));
	assert.ok(steady < 0.3 * rest, `held ${steady} against rest ${rest}`);
	// Gasping: worse than rest while the lungs refill, and holding again does nothing until they have.
	const winded = wander(path.filter((p) => p.t > 4.5 && p.t < 7));
	assert.ok(winded > 1.3 * rest, `recovering ${winded} against rest ${rest}`);
	assert.ok(
		path.every((p) => p.t < SWAY.hold || p.t > SWAY.hold + SWAY.refill - 0.05 || !p.holding),
		'no second breath while gasping'
	);
	// Let go, the lungs fill again and the scope returns to rest.
	const after = scoped({}, 12, { play }).path;
	assert.ok(Math.abs(wander(after.filter((p) => p.t > 6)) - rest) < 0.15 * rest, 'back to rest');
	// A short breath costs a little: a second press finds only what is left of the four seconds.
	const short = scoped({}, 8, { breath: (t) => t < 2 || (t > 2.2 && t < 7) }).path;
	const second = short.filter((p) => p.t > 2.2 && p.holding);
	assert.ok(second.length / 60 < 4 - 2 + 0.3 + 0.05, 'the second breath lasted ' + second.length / 60);
});

// ---- Armed movement (ARMS-REQ-022) ----

/** The view's climb over one held burst of `rounds` rounds, degrees up. */
function climb(id, rounds, extra = {}) {
	const rate = 120,
		play = drawn(id, rate);
	let up = 0,
		fired = 0;
	for (let i = 0; i < 4 * rate && fired < rounds; i++) {
		fired += play.step(1 / rate, { ...idle, fire: true, ...extra }).shots.length;
		up += play.viewKick(1 / rate).up;
	}
	// The kick still pending from the last round, taken as it would be over the next frames.
	for (let i = 0; i < 6; i++) up += play.viewKick(1 / rate).up;
	return { up, fired };
}

test('mounted_climb_is_half: mounted, the recoil climb over the same burst is half the unmounted climb', () => {
	for (const id of GUN_IDS.filter((id) => gun(id).automatic)) {
		const n = Math.min(12, gun(id).heat ? 6 : gun(id).magazine);
		const free = climb(id, n),
			mounted = climb(id, n, { mounted: true });
		assert.equal(mounted.fired, free.fired, id);
		assert.ok(free.up > 0, id);
		assert.ok(Math.abs(mounted.up / free.up - 0.5) < 0.02, `${id}: ${mounted.up} against ${free.up}`);
	}
	// Mounted, the scope's sway is most of the way gone.
	const sway = (extra) => {
		const play = drawn(
			GUN_IDS.find((id) => gun(id).scope),
			60
		);
		let most = 0;
		for (let i = 0; i < 300; i++) {
			play.step(1 / 60, { ...idle, ads: true, ...extra });
			if (i > 120) most = Math.max(most, play.sway.amplitude);
		}
		return most;
	};
	const free = sway({}),
		mounted = sway({ mounted: true });
	assert.ok(free > 0 && mounted <= free * 0.2, `${mounted} against ${free}`);
});

test('landing_costs_accuracy_for_a_quarter_second', () => {
	for (const id of GUN_IDS) {
		const play = drawn(id, 60),
			still = play.cone(idle),
			air = gun(id).spread.air;
		play.step(1 / 60, { ...idle, landed: true });
		const at = (s) => {
			while (play.time - play.lastShot < 0 || s > 0) {
				const dt = Math.min(1 / 60, s);
				play.step(dt, idle);
				s -= dt;
				if (s <= 1e-9) break;
			}
			return play.cone(idle);
		};
		const first = play.cone(idle);
		assert.ok(first > still + air * 0.9, `${id}: at the landing ${first} against ${still}`);
		const mid = at(0.1);
		assert.ok(mid > still && mid < first, `${id}: a tenth of a second on ${mid}`);
		const after = at(0.16);
		assert.ok(Math.abs(after - still) < 1e-9, `${id}: a quarter second on ${after} against ${still}`);
	}
	// A slide is as wide as the air.
	const play = drawn('assault', 60);
	assert.equal(play.cone({ ...idle, sliding: true }), play.cone({ ...idle, airborne: true }));
});

test('crouch taps and holds reach both stances in either mode, and a hold to prone never passes through a crouch', async () => {
	const { StanceKeys } = await import('../src/mobpit/arms/stances.ts');
	const { MOVES } = await import('../src/mobpit/arms/moves.ts');
	// Play a key script at 60 frames a second: [press, release] times in seconds. Returns every stance seen.
	const play = (mode, presses, until = 3) => {
		const keys = new StanceKeys();
		let stance,
			i = 0;
		const seen = [undefined];
		for (let t = 1; t <= until * 60; t++) {
			const now = 10 + t / 60;
			for (const [down, up] of presses) {
				if (Math.round(down * 60) === t) stance = keys.press(now, mode, stance);
				if (Math.round(up * 60) === t) stance = keys.release(now, mode, stance);
			}
			stance = keys.frame(now, mode, stance);
			if (seen.at(-1) !== stance) seen.push(stance);
			i++;
		}
		return seen;
	};
	const tap = (at) => [at, at + 0.1];
	// Toggle: a tap crouches and a tap stands; a hold goes prone, straight from standing; a tap from prone crouches.
	assert.deepEqual(play('toggle', [tap(0.1), tap(0.6)]), [undefined, 'sneak', undefined]);
	assert.deepEqual(play('toggle', [[0.1, 0.8]]), [undefined, 'crawl'], 'no crouch on the way down');
	assert.deepEqual(play('toggle', [[0.1, 0.8], tap(1.2)]), [undefined, 'crawl', 'sneak']);
	assert.deepEqual(
		play('toggle', [
			[0.1, 0.8],
			[1.2, 2]
		]),
		[undefined, 'crawl', undefined],
		'held from prone stands'
	);
	// The hold is decided at its time, not before.
	const held = new StanceKeys();
	let s = held.press(0, 'toggle', undefined);
	s = held.frame(MOVES.proneHold - 0.02, 'toggle', s);
	assert.equal(s, undefined);
	s = held.frame(MOVES.proneHold, 'toggle', s);
	assert.equal(s, 'crawl');
	// Hold: crouched while held, standing when let go; a quick second press goes prone and stays.
	assert.deepEqual(play('hold', [[0.1, 0.9]]), [undefined, 'sneak', undefined]);
	// (Let go between the two presses, it stands for that moment, as the key says.)
	assert.deepEqual(play('hold', [tap(0.1), tap(0.35)]), [undefined, 'sneak', undefined, 'crawl'], 'a double tap');
	assert.deepEqual(play('hold', [tap(0.1), tap(0.35), [1.5, 2]]), [
		undefined,
		'sneak',
		undefined,
		'crawl',
		'sneak',
		undefined
	]);
	// Faster than the rest: the last ask waits and is taken, nothing in between flickers.
	assert.deepEqual(play('toggle', [tap(0.1), tap(0.22)]), [undefined, 'sneak', undefined]);
});

test('render cadence cannot move a shot between 30 Hz commands, including scope sway and shotgun centres', () => {
	const burst = (id, parts, rate) => {
		const play = new Gunplay();
		play.parts[id] = parts;
		play.equip(id);
		let yaw = 0.32, pitch = -0.12;
		const bytes = [];
		let frames = 0;
		for (let tick = 0; tick < 200; tick++) {
			// The last one is for the launcher, which takes three seconds to load.
			const fire = (tick >= 45 && tick < 68) || (tick >= 76 && tick < 84) || tick === 92 || tick === 126 || tick === 160;
			const { shots } = play.step(1 / 30, { ...idle, ads: true, fire });
			for (const shot of shots) {
				const command = armed({ mx: 0, my: 0, buttons: 0, yaw, pitch }, {
					id, parts, ads: true, seed: 7, shot, stance: 0, lean: 0, delay: 0, gear: 0
				});
				bytes.push(encodeInput(command));
			}
			// Multiple commands can leave without a frame, and several frames can show one tick.
			frames += rate;
			while (frames >= 30) {
				const k = play.viewKick(1 / rate);
				yaw -= DEG * k.side;
				pitch += DEG * k.up;
				frames -= 30;
			}
		}
		return bytes;
	};
	for (const [id, parts] of [...GUN_IDS.map((id) => [id, 0]), ['assault', 0b0001_1001]]) {
		const fast = burst(id, parts, 144);
		assert.ok(fast.length > 1, id);
		for (const rate of [5, 10, 15, 30, 60]) {
			assert.deepEqual(burst(id, parts, rate), fast, `${id} at ${rate} fps`);
		}
	}
});

test('pellets follow the transmitted shell centre and sequence, including after a landing and serial wrap', () => {
	for (const [ads, change, radius, drifts] of [
		[false, { low: true }, 3.8, false],
		[true, { low: true }, 2.9, false],
		[false, { speed: 1 }, 3.8, true],
		[true, { landed: true }, 2.9, true],
		[true, { sliding: true }, 3.8, true],
		[false, { speed: 1, pattern: true }, 3.8, false]
	]) {
		const play = drawn('shotgun', 30);
		for (let i = 0; i < 12; i++) play.step(1 / 30, { ...idle, ads });
		play.shotId = 1023;
		const intent = { ...idle, ads, ...change, fire: true };
		const { shots: [shot] } = play.step(1 / 30, intent);
		const aimed = play.ads > 0.5 && !intent.sliding;
		const input = armed({ buttons: 0, mx: 0, my: 0, yaw: 0, pitch: 0 }, {
			id: 'shotgun', ads: aimed, parts: 0, seed: 0, stance: 0, lean: 0, delay: 0, gear: 0, shot
		});
		const command = decodeInput(encodeInput(input));
		assert.equal(shot.id, 1024);
		assert.equal(command.shot & 1023, 1);
		const drift = Math.hypot(shot.centre.x, shot.centre.y);
		assert.equal(drift > 0, drifts);
		assert.ok(drift + radius <= shot.cone + 1e-8);
		if (!drifts) assert.equal(shot.cone, radius);
		const expected = pattern(command.shot & 1023, 8, radius);
		assert.equal(shot.pellets.length, 8);
		for (const [i, pellet] of shot.pellets.entries()) {
			// Within one quantisation step on the wire.
			assert.ok(Math.abs(command.yaw - expected[i].x * DEG + pellet.x * DEG) < 0.0001);
			assert.ok(Math.abs(command.pitch + expected[i].y * DEG - pellet.y * DEG) < 0.00005);
		}
	}
});

test('manual correction spends the visible climb once and a fresh spawn inherits no camera movement', () => {
	const play = drawn('assault', 30);
	play.step(1 / 30, { ...idle, fire: true });
	const climb = play.viewKick(0.1);
	assert.ok(climb.up > 0);
	play.steer(-climb.up, -climb.side);
	let rise = 0;
	for (let i = 0; i < 120; i++) {
		play.step(1 / 30, idle);
		rise += play.viewKick(1 / 30).up;
		assert.ok(rise >= -1e-8);
	}
	assert.ok(rise < 1e-5);
	play.step(1 / 30, { ...idle, fire: true });
	play.viewKick(1 / 60);
	play.resetAim();
	assert.deepEqual(play.viewKick(1 / 60), { up: 0, side: 0 });
});

test('the recoil wall removes shot dispersion even across different simulation step sizes', () => {
	// Where each round leaves, degrees up and right of where the burst began: the view the frames have turned so far
	// (`viewKick`, the player not correcting) plus the round's own offset. ARMS-REQ-025, gunplay.ts `Intent.pattern`.
	const burst = (rate, pattern) => {
		const play = drawn('assault', rate);
		play.step(1 / rate, { ...idle, ads: false });
		const lines = [];
		let up = 0,
			side = 0;
		// A hitch every seventh frame at the lower rate: two rounds may leave in one frame.
		for (let i = 0; lines.length < 8 && i < 400; i++) {
			const dt = rate === 24 && i % 7 === 3 ? 0.2 : 1 / rate;
			const out = play.step(dt, { ...idle, fire: true, pattern });
			for (const s of out.shots) lines.push([up + s.pellets[0].y, side + s.pellets[0].x]);
			const k = play.viewKick(dt);
			up += k.up;
			side += k.side;
		}
		return lines.slice(0, 8);
	};
	const [slow, fast] = [24, 144].map((rate) => burst(rate, true));
	assert.equal(slow.length, 8);
	const apart = slow.map((p, i) => Math.hypot(p[0] - fast[i][0], p[1] - fast[i][1]));
	assert.ok(Math.max(...apart) < 1e-6, `the same lines: ${apart.map((v) => v.toFixed(4)).join(' ')}`);
	assert.ok(slow[7][0] - slow[0][0] > 1, 'and the burst climbs, as the weapon kicks');
	// Without the wall, the cone and the random kick part two bursts.
	const [a, b] = [24, 144].map((rate) => burst(rate, false));
	assert.ok(Math.max(...a.map((p, i) => Math.hypot(p[0] - b[i][0], p[1] - b[i][1]))) > 0.05);
});
