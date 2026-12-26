import assert from 'node:assert/strict';
import test from 'node:test';

import { Gunplay } from '../src/mobpit/arms/gunplay.ts';
import { GUN_IDS, gun, swapTime } from '../src/mobpit/arms/loadouts.ts';
import { FLOURISH, PULLED, SHADE, WALL, ease, flourishPose, keyLight, shadeTarget, skyShare, wallTarget } from '../src/mobpit/arms/hands.ts';
import { OPTIC, lensFov, lensMagnification, lensPlace, lensShown, lensTexture, opticWanted, surroundFov } from '../src/mobpit/arms/optic.ts';
import { focalRatio, verticalFov, zoomedFov } from '../src/mobpit/arms/look.ts';

// ARMS-REQ-021 · ARMS-AC-021.1: the weapon in the hands. The timing and the blends live in
// gunplay.ts and hands.ts, which load without Babylon; viewmodel.ts only draws them.

const idle = { fire: false, ads: false, reload: false, melee: false, sprint: false, speed: 0, airborne: false, low: false, blocked: false };
const rest = (pose) => pose.dp.every((v) => v === 0) && pose.dr.every((v) => v === 0);

/** A weapon drawn and raised at `rate` frames a second. */
function drawn(id, rate = 60) {
	const play = new Gunplay();
	play.equip(id);
	while (!play.ready) play.step(1 / rate, idle);
	return play;
}

/** The room's draw gate (arms.rs `drawn_after`): the swap less a fifth, and never less than 110 ms. */
const gate = (from, to) => {
	const swap = Math.round(swapTime(from, to) * 1000);
	return (swap - Math.max(Math.floor(swap / 5), 110)) / 1000;
};

/** Change from `from` to `to` and pull on alternate frames: when the first round leaves (the frame that sends it), and the path of the raise. */
function swap(from, to, rate) {
	const play = from === 'fists' ? new Gunplay() : drawn(from, rate);
	play.equip(to);
	const path = [];
	for (let i = 1; i < rate * 3; i++) {
		const { shots } = play.step(1 / rate, { ...idle, fire: i % 2 === 1 });
		path.push({ t: i / rate, weapon: play.weapon, raise: play.raise });
		if (shots.length) return { first: i / rate, path };
	}
	throw new Error(`${from} to ${to}: nothing fired`);
}

test('ARMS-AC-021.1 a swap takes the put-away time plus the draw time, and no round leaves before the room would admit it', () => {
	for (const rate of [30, 60, 144]) {
		for (const from of ['fists', ...GUN_IDS]) {
			for (const to of GUN_IDS.filter((id) => id !== from)) {
				const { first, path } = swap(from, to, rate);
				const total = swapTime(from, to), away = from === 'fists' ? 0 : gun(from).putAway;
				assert.equal(total, away + gun(to).draw);
				// Ready no sooner than put-away plus draw, and within two frames of it (a pull every other frame).
				assert.ok(first >= total - 1e-9 && first <= total + 2 / rate + 1e-9, `${from} to ${to} at ${rate}: first round at ${first}, swap ${total}`);
				assert.ok(first >= gate(from, to), 'never before the room admits it');
				// The old weapon goes down first, all the way, then the new one rises.
				const lowering = path.filter((p) => p.t < away - 1e-9);
				assert.ok(lowering.every((p) => p.weapon === from), `${from} stays in hand while it goes down`);
				for (let i = 1; i < lowering.length; i++) assert.ok(lowering[i].raise <= lowering[i - 1].raise);
				const rising = path.filter((p) => p.weapon === to);
				assert.ok(rising.length && rising[0].t >= away - 1e-9, `${to} rises only after the put-away`);
				for (let i = 1; i < rising.length; i++) assert.ok(rising[i].raise >= rising[i - 1].raise);
			}
		}
	}
});

test('a change asked for while the last is still under way is timed from the newest, as the room times it', () => {
	const play = drawn('assault');
	play.equip('rifle');
	for (let i = 0; i < 12; i++) play.step(1 / 60, idle);
	// The room now knows the rifle in hand: the change to the shotgun puts the rifle away, then draws the shotgun.
	play.equip('shotgun');
	assert.equal(play.target, 'shotgun');
	let t = 0;
	while (!play.ready) t += (play.step(1 / 60, idle), 1 / 60);
	assert.ok(t >= swapTime('rifle', 'shotgun') - 1e-9, `ready after ${t}`);
	assert.equal(play.weapon, 'shotgun');
	// Changing back to what is in hand before it is down is a change all the same.
	const back = drawn('pistol');
	back.equip('laser');
	back.step(0.05, idle);
	back.equip('pistol');
	t = 0.05;
	while (!back.ready) t += (back.step(1 / 60, idle), 1 / 60);
	assert.ok(t >= 0.05 + swapTime('laser', 'pistol') - 1e-9);
});

test('ARMS-AC-021.1 inspect plays and yields to the trigger within one frame', () => {
	const play = drawn('assault');
	play.step(1 / 60, { ...idle, inspect: true });
	assert.equal(play.flourish?.kind, 'inspect');
	for (let i = 0; i < 40; i++) play.step(1 / 60, idle);
	assert.ok(!rest(flourishPose(play.flourish, 'assault')), 'the weapon is turned over');
	// The trigger: the same frame fires and leaves the weapon at rest.
	const { shots } = play.step(1 / 60, { ...idle, fire: true });
	assert.equal(shots.length, 1, 'the round leaves in the frame the trigger came');
	assert.equal(play.flourish, undefined);
	assert.ok(rest(flourishPose(play.flourish, 'assault')));
	// The sights, a reload and a strike each cut it in their own frame too.
	for (const [cut, extra] of [['sights', { ads: true }], ['reload', { reload: true }], ['strike', { melee: true }]]) {
		const p = drawn('pistol');
		p.step(1 / 60, { ...idle, fire: true });
		for (let i = 0; i < 20; i++) p.step(1 / 60, idle);
		p.step(1 / 60, { ...idle, inspect: true });
		for (let i = 0; i < 30; i++) p.step(1 / 60, idle);
		assert.ok(p.flourish, cut);
		p.step(1 / 60, { ...idle, ...extra });
		assert.equal(p.flourish, undefined, cut);
		if (cut === 'sights') assert.ok(p.ads > 0, 'the sights start up at once');
		if (cut === 'reload') assert.ok(p.reload, 'the reload starts at once');
		if (cut === 'strike') assert.ok(p.bash, 'the strike starts at once');
	}
	// Left alone it plays to its end and rests.
	const whole = drawn('shotgun');
	whole.step(1 / 60, { ...idle, inspect: true });
	let t = 0;
	while (whole.flourish) t += (whole.step(1 / 60, idle), 1 / 60);
	assert.ok(Math.abs(t - FLOURISH.inspect) < 2 / 60, `played ${t}`);
	// Nothing to inspect while a weapon is still coming up.
	const rising = new Gunplay();
	rising.equip('rifle');
	rising.step(1 / 60, { ...idle, inspect: true });
	assert.equal(rising.flourish, undefined);
});

test('the first draw of a match shows a readying motion, which the trigger also cuts', () => {
	const play = new Gunplay();
	play.readyNext();
	play.equip('assault');
	while (!play.ready) play.step(1 / 60, idle);
	play.step(1 / 60, idle);
	assert.equal(play.flourish?.kind, 'ready');
	assert.ok(!rest(flourishPose({ ...play.flourish, time: 0.1 }, 'assault')));
	const { shots } = play.step(1 / 60, { ...idle, fire: true });
	assert.equal(shots.length, 1);
	assert.equal(play.flourish, undefined);
	// Once only: the next draw is a plain draw.
	play.equip('pistol');
	while (!play.ready) play.step(1 / 60, idle);
	play.step(1 / 60, idle);
	assert.equal(play.flourish, undefined);
	// Asked for with the weapon already up, it plays at once.
	const up = drawn('rifle');
	up.readyNext();
	up.step(1 / 60, idle);
	assert.equal(up.flourish?.kind, 'ready');
	let t = 0;
	while (up.flourish) t += (up.step(1 / 60, idle), 1 / 60);
	assert.ok(Math.abs(t - FLOURISH.ready) < 2 / 60);
});

test('the weapon takes the brighter of sun and moon, shaded under a roof and eased, not switched', () => {
	const sun = { intensity: 3, r: 1, g: 0.95, b: 0.9 }, moon = { intensity: 0.05, r: 0.6, g: 0.7, b: 1 };
	assert.deepEqual(keyLight(sun, moon, 1), { from: 'sun', intensity: 3 });
	assert.ok(keyLight(sun, moon, shadeTarget(false)).intensity < 0.2 * 3, 'a roof takes most of the key');
	assert.equal(keyLight({ ...sun, intensity: 0 }, moon, 1).from, 'moon', 'at night the moon');
	assert.equal(skyShare(1), 1);
	assert.ok(skyShare(SHADE.roof) < 0.6 && skyShare(SHADE.roof) > SHADE.ambient, 'the sky light less so');
	// Under a roof the shade comes down over a fraction of a second, the same at 30 and 120 frames a second.
	const under = (rate, seconds) => {
		let v = 1;
		for (let i = 0; i < Math.round(seconds * rate); i++) v = ease(v, shadeTarget(false), 1 / rate, SHADE.rate);
		return v;
	};
	assert.ok(under(60, 1 / 60) > 0.9, 'not in one frame');
	assert.ok(Math.abs(under(30, 0.5) - under(120, 0.5)) < 1e-9);
	assert.ok(under(60, 2) < SHADE.roof + 0.01);
});

test('ARMS-AC-021.1 close to a wall the weapon is pulled back, fully at 0.3 m, smoothly, and never behind sights into open space', () => {
	assert.equal(wallTarget(0.3, Infinity, 0), 1, 'at 30 cm: pulled back');
	assert.equal(wallTarget(0.2, Infinity, 0), 1);
	assert.equal(wallTarget(WALL.reach, Infinity, 0), 0, 'at 60 cm: none');
	assert.equal(wallTarget(Infinity, Infinity, 1), 0, 'open space');
	const mid = wallTarget(0.45, Infinity, 0);
	assert.ok(mid > 0.3 && mid < 0.7, `between: ${mid}`);
	for (let d = 0.3; d < 0.6; d += 0.01) assert.ok(wallTarget(d, Infinity, 0) >= wallTarget(d + 0.01, Infinity, 0));
	// At the hip the barrel is out to the side: a wall there pulls it back. Behind the sights only the line ahead counts.
	assert.equal(wallTarget(Infinity, 0.3, 0), 1);
	assert.equal(wallTarget(Infinity, 0.3, 1), 0, 'aimed into open space beside a wall');
	assert.equal(wallTarget(0.3, 0.3, 1), 1, 'aimed into the wall');
	// Eased, never snapped, and the same at 30 and 120 frames a second.
	const at = (rate, seconds) => {
		let v = 0;
		for (let i = 0; i < Math.round(seconds * rate); i++) v = ease(v, 1, 1 / rate, WALL.rate);
		return v;
	};
	assert.ok(at(60, 1 / 60) < 0.2, 'not in one frame');
	assert.ok(Math.abs(at(30, 0.4) - at(120, 0.4)) < 1e-9);
	assert.ok(at(60, 0.8) > 0.99);
	assert.ok(PULLED.dp[2] < -0.05 && PULLED.dr[1] > 10, 'drawn in, muzzle high');
});

// The rendered optic (ARMS-REQ-021, optic.ts): the lens's field from the zoom, where it is drawn, and what it is drawn at.

test('ARMS-AC-021.1 a target through the lens is the weapon\'s zoom times its size from the hip, wherever the lens is drawn', () => {
	const D = Math.PI / 180;
	for (const aspect of [16 / 9, 16 / 10, 4 / 3]) for (const across of [70, 90, 110]) {
		const hip = verticalFov(across, aspect);
		for (const g of GUN_IDS.map(gun).filter((g) => g.optic)) for (const radius of [0.3, 0.485, 0.62]) {
			const fov = lensFov(hip, g.zoom, radius);
			assert.ok(Math.abs(lensMagnification(fov, radius, hip) / g.zoom - 1) < 1e-12);
			// In pixels on a canvas 1080 tall: a 1.8 m figure 100 m away, from the hip and through a lens `radius` half-heights wide.
			const H = 1080, tall = 1.8 / 100;
			const atHip = (tall * (H / 2)) / Math.tan(hip / 2), through = (tall * radius * (H / 2)) / Math.tan(fov / 2);
			assert.ok(Math.abs(through / atHip - g.zoom) < 1e-9, `${g.name} at ${across}° across, ${aspect.toFixed(2)}: ${through / atHip}`);
		}
	}
	// The rifle's lens fully up at 90° across and 16:10 (what the headless check draws): a narrow picture, 8.4° tall.
	const hip = verticalFov(90, 1.6), fov = lensFov(hip, gun('rifle').zoom, OPTIC.share);
	assert.ok(Math.abs(fov / D - 8.35) < 0.1, `${fov / D}°`);
});

test('ARMS-AC-021.1 the view round the scope is less magnified than the lens, and the turn per count stays the sights\' own', () => {
	const hip = verticalFov(90, 16 / 9);
	for (const g of GUN_IDS.map(gun).filter((g) => g.optic)) {
		const o = g.optic;
		assert.ok(o.surround > 1 && o.surround < g.zoom / 2, `${g.name}: round the scope ${o.surround}×, the lens ${g.zoom}×`);
		assert.equal(surroundFov(hip, 0, o), hip, 'at the hip, the hip\'s field');
		assert.ok(Math.abs(Math.tan(hip / 2) / Math.tan(surroundFov(hip, 1, o) / 2) - o.surround) < 1e-12);
		for (let i = 0; i < 10; i++) assert.ok(surroundFov(hip, (i + 1) / 10, o) < surroundFov(hip, i / 10, o), "narrows as the sights come up");
		// The mouse reads FieldArms.look, the focal ratio of the sights' own field: 1/zoom fully up, whatever the camera draws at.
		assert.ok(Math.abs(focalRatio(zoomedFov(hip, g.zoom), hip) - 1 / g.zoom) < 1e-12);
	}
});

test('ARMS-AC-021.1 the lens shows nothing until the sights are well up, and is drawn only where asked', () => {
	assert.equal(lensShown(0), 0);
	assert.equal(lensShown(OPTIC.from), 0, 'nothing rendered at or below the start');
	assert.equal(lensShown(OPTIC.full), 1);
	assert.equal(lensShown(1), 1);
	for (let a = 0; a < 1; a += 0.05) assert.ok(lensShown(a + 0.05) >= lensShown(a));
	const optic = gun('rifle').optic;
	assert.equal(opticWanted(true, optic, true), true);
	assert.equal(opticWanted(false, optic, true), false, 'the option off: none');
	assert.equal(opticWanted(true, undefined, true), false, 'a weapon without one');
	assert.equal(opticWanted(true, optic, false), false, 'over the shoulder');
	assert.equal(GUN_IDS.filter((id) => gun(id).optic).join(), 'rifle', 'only the bolt rifle carries one in this wave');
});

test('ARMS-AC-021.1 the lens\'s picture is as fine as the screen where it shows: its diameter, rounded up, within bounds', () => {
	for (const height of [600, 720, 800, 1080, 1440, 1600, 2160, 4320]) {
		const side = lensTexture(height);
		assert.equal(side % OPTIC.texture.step, 0);
		assert.ok(side >= OPTIC.texture.min && side <= OPTIC.texture.max);
		const want = height * OPTIC.share;
		if (want <= OPTIC.texture.max) assert.ok(side >= want && side - want < OPTIC.texture.step || side === OPTIC.texture.min, `${height}: ${side} for ${want}`);
	}
	assert.equal(lensTexture(800), 448);
	assert.equal(lensTexture(1080), 576);
	assert.equal(lensTexture(4320), OPTIC.texture.max);
});

test('ARMS-AC-021.1 the lens is placed by the aim, its radius by its rim, in pixels from the middle', () => {
	// A canvas 1600 by 1000: the aim a little right and up of the middle, the lens's rim 0.2 of the width to the right.
	const p = lensPlace({ x: 0.01, y: 0.02 }, { x: 0.01, y: 0.02 }, { x: 0.01 + 0.4 / 1.6, y: 0.02 }, 1.6, 1000);
	assert.ok(Math.abs(p.radius - 0.4) < 1e-12, 'in half-heights');
	assert.ok(Math.abs(p.px.radius - 200) < 1e-9);
	assert.ok(Math.abs(p.px.x - 8) < 1e-9 && Math.abs(p.px.y + 10) < 1e-9, 'right and down positive: ' + JSON.stringify(p.px));
	// The rim measured up rather than across gives the same radius.
	const q = lensPlace({ x: 0, y: 0 }, { x: 0, y: 0 }, { x: 0, y: 0.4 }, 1.6, 1000);
	assert.ok(Math.abs(q.radius - p.radius) < 1e-12);
});
