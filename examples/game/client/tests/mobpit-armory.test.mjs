import assert from 'node:assert/strict';
import test from 'node:test';

import table from '../src/mobpit/arms/ballistics.json' with { type: 'json' };
import { LOADOUTS, SLOT_IDS, damageAt, isGun, loadoutAt } from '../src/mobpit/arms/loadouts.ts';

import { words } from '../src/mobpit/flight/state.ts';
import { armed, grenadeWord, inventory, ORDER, weaponState } from '../src/mobpit/arms/command.ts';
import { encodeInput, decodeInput, BUTTON } from '../src/generated/mobpit/input.ts';
import { readFileSync } from 'node:fs';

const rows = table.filter((r) => r[0] < 100);

test('weapon pose and magazine share one little-endian update, including at nonzero offsets', () => {
	const packet = Uint8Array.of(99, 0x43, 0x21, 0x0c, 0x40, 30, 90, 0, 0xa6, 88);
	assert.deepEqual(weaponState(packet.subarray(1, 9)), { arms: 0x400c2143, ammo: 0xa6005a1e });
	assert.deepEqual(weaponState(new Uint8Array()), {});
	const pilot = new Uint8Array(12).fill(1);
	assert.deepEqual(weaponState(pilot), {});
	assert.deepEqual(words({ motor: 0, instruments: packet.subarray(1, 9) }), [0, 0, 0, 0]);
	assert.deepEqual(weaponState(packet.subarray(1, 5)), {});
});

test('the room and the view model fire the same weapons', () => {
	// server/sim/src/mobpit/arms/loadouts.rs includes this table. The client predicts with LOADOUTS.
	const guns = Object.values(LOADOUTS).filter((l) => l.kind === 'gun');
	assert.deepEqual(rows.map((r) => r[0]).sort(), guns.map((g) => g.slot).sort());
	for (const [
		slot,
		interval,
		pellets,
		near,
		far,
		from,
		to,
		range,
		head,
		limb,
		seat,
		bounces,
		heat,
		draw,
		putAway,
		speed,
		penetration
	] of rows) {
		const g = LOADOUTS[loadoutAt(slot)];
		assert.ok(isGun(loadoutAt(slot)), g.name);
		assert.equal(Math.round(g.interval * 1000), interval, g.name + ' cadence');
		assert.equal(g.pellets, pellets, g.name + ' pellets');
		assert.deepEqual([...g.damage, ...g.falloff, g.range], [near, far, from, to, range], g.name + ' damage');
		assert.deepEqual([Math.round(g.head * 100), Math.round(g.limb * 100)], [head, limb], g.name + ' zones');
		assert.equal(g.bounces ?? 0, bounces, g.name + ' reflections');
		assert.equal(Math.round((g.heat?.shot ?? 0) * 1000), heat, g.name + ' heat');
		// The room accepts a reload once the rounds are seated, four fifths of the way there at the earliest.
		const seated = g.heat ? 0 : Math.round(g.reload * g.loaded * 1000);
		assert.equal(seated, seat, g.name + ' reload');
		// The room's draw gate times a swap from the same two columns, put-away then draw (ARMS-REQ-021).
		assert.equal(Math.round(g.draw * 1000), draw, g.name + ' draw');
		assert.equal(Math.round(g.putAway * 1000), putAway, g.name + ' put-away');
		assert.ok(Math.abs(damageAt(g, 0, 'head') - (near * head) / 100) < 1e-9);
		assert.ok(Math.abs(damageAt(g, range, 'limb') - (far * limb) / 100) < 1e-9);
	}
	assert.equal(SLOT_IDS[8], 'laser');
});

test('the client strikes the same capsules as the room', async () => {
	// server/sim/src/mobpit/arms/regions.rs includes regions.json and answers regions-cases.json in its own tests.
	const { default: table } = await import('../src/mobpit/arms/regions.json', { with: { type: 'json' } });
	const { default: cases } = await import('./regions-cases.json', { with: { type: 'json' } });
	const { CAPSULES, REFERENCE, STANCES, meetShape, regions, strikeScene } = await import('../src/mobpit/arms/regions.ts');
	assert.deepEqual(
		[table.length, ...table.map((s) => s.length), ...table.flat().map((r) => r.length)],
		[3, 8, 8, 8, ...Array(24).fill(7)]
	);
	assert.equal(CAPSULES.length, 8);
	// Each stance is as tall as traversal::body_height says for foot and sneak, and prone lies under the crawl's 0.8 m.
	assert.deepEqual(
		STANCES.map((s) => regions(s, REFERENCE[s], 0).top.toFixed(4)),
		['1.7400', '1.3000', '0.3100']
	);
	assert.ok(cases.length >= 30 && cases.some((c) => c[9] < 0) && new Set(cases.map((c) => c[9])).size >= 6);
	for (const [i, [stance, height, facing, ox, oy, oz, dx, dy, dz, capsule, mm]] of cases.entries()) {
		const n = Math.hypot(dx, dy, dz);
		const hit = meetShape(
			regions(STANCES[stance], height / 100, facing / 1000),
			[0, 0, 0],
			[ox / 1000, oy / 1000, oz / 1000],
			[dx / n, dy / n, dz / n],
			50
		);
		assert.equal(hit ? hit.capsule : -1, capsule, 'case ' + i);
		if (hit) assert.ok(Math.abs(hit.t * 1000 - mm) <= 1, `case ${i}: ${hit.t * 1000} against ${mm}`);
	}
	// In the scene (y up, z north) a body turned to the shot: the head at 1.55 m, between the knees nothing.
	const feet = { x: 10, y: 3, z: -4 },
		from = (y) => ({ x: 0, y: feet.y + y, z: feet.z });
	assert.equal(strikeScene(from(1.55), { x: 2, y: 0, z: 0 }, feet, { stance: 'standing' }, 1.74, 20)?.part, 'head');
	assert.equal(strikeScene(from(1.55), { x: 2, y: 0, z: 0 }, feet, { stance: 'crouched' }, 1.3, 20), undefined);
	assert.equal(strikeScene(from(0.3), { x: 1, y: 0, z: 0 }, feet, { stance: 'standing' }, 1.74, 20), undefined);
	const shin = strikeScene(
		{ ...from(0.3), z: feet.z + 0.12 },
		{ x: 1, y: 0, z: 0 },
		feet,
		{ stance: 'standing' },
		1.74,
		20
	);
	// Facing the shooter (west), north of the centre line is the body's right.
	assert.equal(shin?.part, 'rightLeg');
	assert.ok(Math.abs(shin.t - (10 - 0.06)) < 0.01, String(shin.t));
});

test('the client leans a body as the room does, and strikes it alike', async () => {
	// server/sim/src/mobpit/arms/regions.rs answers regions-lean-cases.json too: leaned shapes and where a lean carries the eye.
	const { default: cases } = await import('./regions-lean-cases.json', { with: { type: 'json' } });
	const { LEAN_REACH, STANCES, leanOffset, meetShape, regions, strikeScene } =
		await import('../src/mobpit/arms/regions.ts');
	assert.ok(
		cases.length >= 40 &&
			cases.some((c) => c[10] < 0) &&
			new Set(cases.map((c) => c[10])).size >= 6 &&
			cases.some((c) => c[3] < 0) &&
			cases.some((c) => c[0] === 2)
	);
	for (const [i, [stance, height, facing, lean, ox, oy, oz, dx, dy, dz, capsule, mm, ...off]] of cases.entries()) {
		const n = Math.hypot(dx, dy, dz),
			pose = { stance: STANCES[stance], height: height / 100, facing: facing / 1000, lean: lean / 1000 };
		const hit = meetShape(
			regions(pose.stance, pose.height, pose.facing, pose.lean),
			[0, 0, 0],
			[ox / 1000, oy / 1000, oz / 1000],
			[dx / n, dy / n, dz / n],
			50
		);
		assert.equal(hit ? hit.capsule : -1, capsule, 'case ' + i);
		if (hit) assert.ok(Math.abs(hit.t * 1000 - mm) <= 1, `case ${i}: ${hit.t * 1000} against ${mm}`);
		const o = leanOffset(pose);
		assert.ok(
			o.every((v, k) => Math.abs(v * 1000 - off[k]) <= 1),
			`case ${i}: offset ${o}`
		);
		assert.ok(Math.hypot(...o) <= LEAN_REACH + 1e-9);
	}
	// In the scene, a body leaning full right with its back to the shooter (facing east, the shot going east):
	// its head where it leans is struck, where it stood upright is not.
	const feet = { x: 10, y: 3, z: -4 },
		pose = { stance: 'standing', facing: 0, lean: 1 };
	// The scene is x east, y up, z north; the room's offset is x east, y north, z up. Right of east is south.
	const o = leanOffset({ ...pose, height: 1.74 });
	assert.ok(o[1] < -0.4 && o[2] < 0);
	const head = strikeScene({ x: 0, y: feet.y + 1.59 + o[2], z: feet.z + o[1] }, { x: 1, y: 0, z: 0 }, feet, pose, 1.74, 20);
	assert.equal(head?.part, 'head', JSON.stringify(o));
	assert.equal(strikeScene({ x: 0, y: feet.y + 1.59, z: feet.z }, { x: 1, y: 0, z: 0 }, feet, pose, 1.74, 20), undefined);
});

test('the client finds the same nearest point of a body as the room, for assist', async () => {
	// server/sim/src/mobpit/arms/regions.rs `Shape::nearest` answers regions-near-cases.json too; the room draws a thumbstick's round onto that point.
	const { default: cases } = await import('./regions-near-cases.json', { with: { type: 'json' } });
	const { STANCES, nearShape, nearScene, regions, meetShape, angleBetween } = await import('../src/mobpit/arms/regions.ts');
	assert.ok(cases.length >= 30 && cases.some((c) => c[10] === 0) && cases.filter((c) => c[10] > 0).length >= 12);
	for (const [i, [stance, height, facing, ox, oy, oz, dx, dy, dz, capsule, micro]] of cases.entries()) {
		const n = Math.hypot(dx, dy, dz),
			shape = regions(STANCES[stance], height / 100, facing / 1000);
		const from = [ox / 1000, oy / 1000, oz / 1000],
			dir = [dx / n, dy / n, dz / n];
		const near = nearShape(shape, [0, 0, 0], from, dir);
		assert.equal(near.strike.capsule, capsule, 'case ' + i);
		assert.ok(Math.abs(near.angle * 1e6 - micro) <= 1, `case ${i}: ${near.angle * 1e6} against ${micro}`);
		assert.equal(!!meetShape(shape, [0, 0, 0], from, dir, 50), micro === 0, 'case ' + i);
		const v = [near.point[0] - from[0], near.point[1] - from[1], near.point[2] - from[2]];
		assert.ok(Math.abs(angleBetween(v, dir) - near.angle) < 1e-9);
	}
	// In the scene: a level round 0.3° over a standing crown, turned to the shot, is near the head at about 0.3°.
	const feet = { x: 10, y: 3, z: -4 },
		top = regions('standing', 1.74, Math.PI).top;
	const up = Math.atan2(top - 1.6, 10) + (0.3 * Math.PI) / 180;
	const n = nearScene(
		{ x: 0, y: feet.y + 1.6, z: feet.z },
		{ x: Math.cos(up), y: Math.sin(up), z: 0 },
		feet,
		{ stance: 'standing' },
		1.74
	);
	assert.equal(n.part, 'head');
	assert.ok(
		Math.abs((n.angle * 180) / Math.PI - 0.3) < 0.02 && Math.abs(n.point.y - (feet.y + top)) < 0.01,
		JSON.stringify(n)
	);
});

test('client_and_room_paths_agree_within_five_centimetres', async () => {
	// server/sim/src/ballistics.rs writes these paths from the room's own step (`the_shared_flight_cases_are_the_rooms_own_paths`).
	const { path, dropAt, STEP, GRAVITY } = await import('../src/mobpit/arms/flight.ts');
	const cases = JSON.parse(readFileSync(new URL('./flight-cases.json', import.meta.url), 'utf8'));
	assert.ok(cases.length >= 6);
	let worst = 0;
	for (const c of cases) {
		const g = Object.values(LOADOUTS).find((l) => l.slot === c.slot);
		assert.deepEqual([g.speed, g.range], [c.speed, c.range], g.name + ' flies as the room says');
		const mine = path(c.from, c.dir, g.speed, g.range);
		assert.equal(mine.length, c.points.length, g.name + ' steps');
		mine.forEach(
			(p, i) => (worst = Math.max(worst, Math.hypot(p[0] - c.points[i][0], p[1] - c.points[i][1], p[2] - c.points[i][2])))
		);
	}
	assert.ok(worst < 0.05, `the worst point lies ${worst} m from the room's`);
	// The same step in the scene's frame (y up) traces the same path, turned.
	const c = cases[0],
		g = Object.values(LOADOUTS).find((l) => l.slot === c.slot);
	const turned = path([c.from[0], c.from[2], c.from[1]], [c.dir[0], c.dir[2], c.dir[1]], g.speed, g.range, 1);
	turned.forEach((p, i) =>
		assert.ok(Math.hypot(p[0] - c.points[i][0], p[1] - c.points[i][2], p[2] - c.points[i][1]) < 0.05)
	);
	assert.equal(STEP, 1 / 30);
	assert.equal(GRAVITY, 9.81);
	// The rifle falls more than three quarters of a metre over 300 m: holdover (ballistics.rs `holdover_at_300_m`).
	assert.ok(dropAt(LOADOUTS.rifle.speed, 300) > 0.75);
	console.log('worst point apart (m):', worst);
});

import {
	FRAG,
	STICKY,
	SMOKE as SMOKE_KIND,
	Grenades,
	POUCH,
	bounce as grenadeBounce,
	exposure as grenadeExposure,
	grenade,
	harm as grenadeHarm,
	BURST as G_BURST,
	THROW as G_THROW,
	BOUNCE as G_BOUNCE,
	PIN as G_PIN,
	REST as G_REST
} from '../src/mobpit/arms/thrown.ts';

import { regions as bodyRegions } from '../src/mobpit/arms/regions.ts';
import { Flight as GrenadeFlight } from '../src/mobpit/arms/flight.ts';

test('the room and this client read one grenade table and answer its cases alike', () => {
	const frag = grenade(FRAG),
		sticky = grenade(STICKY);
	assert.deepEqual([frag.fuse, frag.litOnSticking, frag.sticks, frag.centre, frag.radius], [3.5, false, false, 140, 6]);
	assert.deepEqual([sticky.fuse, sticky.litOnSticking, sticky.sticks], [2, true, true]);
	assert.deepEqual(POUCH, { stock: 2, live: 4, slack: 0.15, marker: 8, smoke: 1 });
	// The smoke canister (ARMS-REQ-015): thrown as a grenade is, its fuse lit when it stops, and no blast.
	const canister = grenade(SMOKE_KIND);
	assert.deepEqual(
		[canister.fuse, canister.litOnSticking, canister.sticks, canister.centre, canister.radius, grenadeHarm(canister, 0)],
		[0.5, true, false, 0, 0, 0]
	);
	const cases = JSON.parse(readFileSync(new URL('./grenade-cases.json', import.meta.url), 'utf8'));
	for (const [d, points] of cases.harm) assert.equal(grenadeHarm(frag, d), points, `harm at ${d} m`);
	for (const [v, n, out] of cases.bounce) {
		const got = grenadeBounce(frag, v, n);
		if (out === null) assert.equal(got, undefined, `rests: ${v}`);
		else got.forEach((x, i) => assert.ok(Math.abs(x - out[i]) < 1e-4, `bounce ${v} ${n}: ${got}`));
	}
	const shape = bodyRegions('standing', 1.74, 0);
	const wall = (a, b) => {
		if ((a[0] - 1) * (b[0] - 1) >= 0) return true;
		const k = (1 - a[0]) / (b[0] - a[0]);
		return a[2] + (b[2] - a[2]) * k > 0.9;
	};
	const ZONE = { head: 1, torso: 0, leftArm: 3, rightArm: 4, leftLeg: 5, rightLeg: 6 };
	for (const [at, walled, out] of cases.exposure) {
		const got = grenadeExposure(at, [0, 0, 0], shape, frag.radius, (a, b) => !walled || wall(a, b));
		if (out === null) assert.equal(got, undefined, `hidden: ${at}`);
		else {
			assert.ok(Math.abs(got.distance - out[0]) < 2e-4, `distance ${at}: ${got.distance} against ${out[0]}`);
			assert.equal(ZONE[got.part], out[1], `part ${at}`);
		}
	}
});

test('two clients that heard the same reports draw one flight and one burst', () => {
	const at = [1, 2, 55.9],
		v = [6, 0, 4];
	const reports = [
		{ what: G_PIN, step: 0, x: 1, y: 2, z: 55.9, vx: 0, vy: 0, vz: 0, on: 0 },
		{ what: G_THROW, step: 0, x: at[0], y: at[1], z: at[2], vx: v[0], vy: v[1], vz: v[2], on: 0 },
		{ what: G_BOUNCE, step: 31, x: 9, y: 2, z: 54.44, vx: 2, vy: 0, vz: 1.5, on: 0 },
		{ what: G_REST, step: 40, x: 10.2, y: 2, z: 54.44, vx: 0, vy: 0, vz: 0, on: 0 },
		{ what: G_BURST, step: 105, x: 10.2, y: 2, z: 54.44, vx: 0, vy: 0, vz: 0, on: 0, hits: [] }
	].map((r) => ({ by: 1001, grenade: 3, kind: 0, hits: [], ...r }));
	const one = new Grenades(),
		two = new Grenades();
	// The second hears every report 0.15 s later than the first.
	for (const [i, r] of reports.entries()) {
		one.heard(r, 10 + r.step / 30 + i * 0.001);
		two.heard(r, 30.15 + r.step / 30 + i * 0.001);
	}
	const a = one.live.get('1001:3'),
		b = two.live.get('1001:3');
	for (let s = 0; s <= 45; s += 0.5) assert.deepEqual(one.sample(a, s), two.sample(b, s), `step ${s}`);
	// Between the throw and the bounce, the room's own step: 20 steps on, where Flight puts it.
	const f = new GrenadeFlight(at, v, 1);
	for (let i = 0; i < 20; i++) f.step();
	assert.deepEqual(one.sample(a, 20), f.at);
	assert.deepEqual(one.sample(a, 31), [9, 2, 54.44], 'at the bounce, where the room said');
	assert.deepEqual(one.sample(a, 60), [10.2, 2, 54.44], 'at rest');
	// Each draws the burst once, where and when the room said.
	assert.equal(one.due(10 + 104 / 30).length, 0);
	const [burst] = one.due(10 + 105 / 30 + 0.2);
	assert.deepEqual([burst.burst.step, burst.burst.at], [105, [10.2, 2, 54.44]]);
	assert.equal(one.due(99).length, 0, 'once');
	assert.equal(one.live.size, 0);
	assert.equal(two.due(30.15 + 105 / 30 + 0.2)[0].burst.step, 105);
});

test("the room and this client read one movement table, with the spec's numbers where it fixes them (ARMS-REQ-022)", async () => {
	// server/sim/src/mobpit/arms/moves.rs includes moves.json; moves.ts reads the same file.
	const { MOVES, slideStick } = await import('../src/mobpit/arms/moves.ts');
	assert.equal(MOVES.slideTicks, 21, 'about 0.7 s');
	assert.equal(MOVES.mountReach, 0.5);
	assert.deepEqual([MOVES.lungeFind, MOVES.lungeCarry], [3, 2]);
	assert.equal(MOVES.landing, 0.25);
	assert.ok(MOVES.slideFrom > 3.9 && MOVES.slideFrom < 4.6, 'faster than a run, slower than a sprint');
	assert.ok(slideStick(0) <= 1 && slideStick(MOVES.slideTicks) < slideStick(0));
});

import {
	ATTACHMENTS,
	MOST_PARTS,
	PLACES,
	describe as describePart,
	fit,
	fitted,
	partsFor,
	takesParts,
	tradeOf,
	withCode
} from '../src/mobpit/arms/attachments.ts';

test('the_room_and_client_agree_on_every_attachment', () => {
	// server/sim/src/mobpit/arms/loadouts.rs `the_room_and_client_agree_on_every_attachment` answers the same cases from the same rows.
	const cases = JSON.parse(readFileSync(new URL('./attachment-cases.json', import.meta.url), 'utf8'));
	assert.equal(ATTACHMENTS.length, table.length - rows.length);
	for (const r of table.filter((r) => r[0] >= 100)) {
		assert.equal(r.length, rows[0].length, 'an attachment row is as wide as a firearm row');
		assert.ok(
			PLACES[Math.floor((r[0] - 100) / 10)] && r[0] % 10 >= 1 && r[0] % 10 <= 3,
			'id names a place and a code ' + r[0]
		);
	}
	for (const [slot, parts, magazine, seat, draw, putAway, speed, penetration, near, far, ...points] of cases.fits) {
		const id = loadoutAt(slot),
			g = fit(id, parts);
		assert.ok(fitted(id, parts), `${id} takes ${parts}`);
		assert.deepEqual(
			[g.magazine, Math.round(g.reload * g.loaded * 1000), Math.round(g.draw * 1000), Math.round(g.putAway * 1000)],
			[magazine, seat, draw, putAway],
			`${id} ${parts}`
		);
		for (const [got, want] of [
			[g.speed, speed],
			[g.penetration, penetration],
			[g.falloff[0], near],
			[g.falloff[1], far]
		])
			assert.ok(Math.abs(got - want) < 1e-3, `${id} ${parts}: ${got} against ${want}`);
		assert.deepEqual(
			[10, 30, 60, 120].map((d) => Math.min(100, Math.max(1, Math.round(damageAt(g, d))))),
			points,
			`${id} ${parts} damage at distance`
		);
	}
	for (const [slot, parts] of cases.refused)
		assert.equal(fitted(loadoutAt(slot), parts), undefined, `${loadoutAt(slot)} refuses ${parts}`);
	// Every fit of every firearm is in the cases, and at most three parts.
	for (const id of ['pistol', 'rifle', 'assault', 'shotgun']) {
		const most = PLACES.reduce((n, p) => n + (partsFor(id, p).length ? 1 : 0), 0);
		assert.ok(cases.fits.filter((c) => c[0] === LOADOUTS[id].slot).length >= 2 ** Math.min(most, MOST_PARTS), id);
	}
	assert.equal(takesParts('laser'), false, 'the lance takes nothing');
	// A fourth part is never a fit, whatever the four are.
	const four = PLACES.reduce((b, p) => withCode(b, p, 1), 0);
	for (const id of ['pistol', 'rifle', 'assault', 'shotgun', 'laser']) assert.equal(fitted(id, four), undefined, id);
});

test('every attachment gives something and costs something, in figures from the table', () => {
	for (const a of ATTACHMENTS) {
		const on = ['pistol', 'rifle', 'assault', 'shotgun', 'laser'].filter((id) => partsFor(id, a.place).includes(a));
		assert.ok(on.length, a.name + ' fits something');
		for (const id of on) {
			const { gives, costs } = tradeOf(a, id);
			assert.ok(gives.length && costs.length, `${a.name} on ${id}: gives ${gives}, costs ${costs}`);
			// The chooser's words are made from the table: one line for every change, and every number in them is the fitted weapon's.
			const said = describePart(a, id);
			assert.equal(said.gives.length, gives.length);
			assert.equal(said.costs.length, costs.length);
			assert.ok(
				[...said.gives, ...said.costs].every((line) => /\d|^no muzzle flash$/.test(line)),
				JSON.stringify(said)
			);
		}
	}
	const sup = ATTACHMENTS.find((a) => a.key === 'suppressor');
	const words = describePart(sup, 'assault');
	assert.ok(
		words.gives.some((l) => l.includes('no muzzle flash')) && words.gives.some((l) => /report −\d/.test(l)),
		JSON.stringify(words.gives)
	);
	assert.ok(
		words.costs.some((l) => l.includes('18.2–40.6 m')),
		JSON.stringify(words.costs)
	);
});

import {
	DEFAULT as DEFAULT_KIT,
	KEY as KIT_KEY,
	load as loadKit,
	save as saveKit,
	valid as validKit,
	wireOf as kitWire
} from '../src/mobpit/arms/loadout.ts';

test('the device keeps a versioned loadout, within the table, and never a part it cannot fit', () => {
	const store = new Map();
	const storage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) };
	assert.deepEqual(loadKit(storage), DEFAULT_KIT, 'nothing kept: the stock pouch and the carbine');
	saveKit(
		{ primary: 'rifle', sidearm: 'laser', grenade: 1, smoke: 0, parts: { rifle: 0b0110, assault: 0b0101_0101 } },
		storage
	);
	const kept = JSON.parse(store.get(KIT_KEY));
	assert.equal(kept.v, 1);
	// A fourth part on the carbine is dropped as it is stored; the rifle's two stand.
	assert.deepEqual(loadKit(storage), {
		primary: 'rifle',
		sidearm: 'laser',
		grenade: 1,
		smoke: 0,
		parts: { rifle: 0b0110 }
	});
	// Forged or old records fall back field by field: an unknown weapon, the lance twice, a smoke count past two.
	assert.deepEqual(validKit({ primary: 'sword', sidearm: 'laser', grenade: 7, smoke: 9, parts: { laser: 0b01000000 } }), {
		primary: 'assault',
		sidearm: 'laser',
		grenade: 0,
		smoke: 1,
		parts: {}
	});
	assert.equal(validKit({ primary: 'laser', sidearm: 'laser' }).sidearm, 'pistol');
	store.set(KIT_KEY, JSON.stringify({ v: 2, kit: { primary: 'rifle' } }));
	assert.equal(loadKit(storage).primary, 'assault', 'another version is not read');
});

test('every valid fitting and stance survives the generated variable-length input codec', () => {
	const plain = { buttons: BUTTON.explore | BUTTON.interact | BUTTON.dash, mx: 127, my: -63, yaw: 1, pitch: -0.35 };
	for (const id of ORDER)
		for (let parts = 0; parts < 256; parts++) {
			if (!fitted(id, parts)) continue;
			for (const stance of [0, 1, 2, 3]) {
				const bytes = encodeInput(
					armed(plain, {
						id,
						parts,
						seed: 11,
						ads: true,
						delay: 113,
						gear: grenadeWord(1, false, true),
						sprint: stance === 3,
						stance,
						lean: -1,
						reload: true,
						strike: false,
						jump: true
					})
				);
				assert.ok(bytes.length <= 16);
				const input = decodeInput(bytes);
				assert.equal(
					input.buttons,
					BUTTON.explore | BUTTON.aim | BUTTON.jump | ((16 | LOADOUTS[id].slot) * BUTTON.seedOne)
				);
				assert.equal(input.delayMs, (parts << 8) | 113);
				assert.equal(input.shot, 0x8000 | (stance << 10) | (11 << 4) | 8);
			}
		}
	const sequence = [1022, 1023, 1024, 1025].map((id) =>
		armed(plain, {
			id: 'assault',
			parts: 0,
			seed: 5,
			ads: false,
			delay: 0,
			gear: 0,
			sprint: false,
			stance: 1,
			sliding: true,
			lean: -1,
			reload: false,
			strike: false,
			jump: false,
			shot: { id, pellets: [{ x: 0, y: 0 }] }
		})
	);
	assert.deepEqual(
		sequence.map((a) => a.shot & 1023),
		[1022, 1023, 1, 2]
	);
	assert.ok(sequence.every((a) => a.shot >> 12 === 7 && a.buttons & BUTTON.fire));
	assert.deepEqual(inventory(0xb6ff5a1e), { mag: 30, reserve: 90, grenades: 2, smoke: 1, heat: 1, finish: 11 });
});
