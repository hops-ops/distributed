/** Laser ignition and firefighting through normal commands, with two real
 * room clients and an actual doorway handoff. Weather is authority time,
 * so use several geographically separated dry-ground tree fixtures. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { BUTTON, PIT_RULES, PIT_WORLD, isPit, pitFields, playerFields } from '../src/generated/mobpit/index.ts';
import { createMobPitClient } from '../src/mobpit/client.ts';
import { mobFloor } from '../src/mobpit/ranged-capsule.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage, sleep, until } from './helpers/demo-server.mjs';
import { startPit } from './helpers/mobpit.mjs';

// Default-seed authority surveys, all trees on elevated, accessible ground
// near the first spawn. Widely separated rooms encounter different fronts.
const stands = [
	[-12, 14, [7.009, 6.594], [-1, 0]],
	[-88, -94, [4.266, 5.922], [0, -1]],
	[89, 87, [8.675, 6.550], [-1, 0]],
	[83, -4, [5.987, 5.014], [-1, 0]],
	[-2, -77, [7.323, 4.678], [1, 0]],
	[-87, 92, [5.055, 7.833], [-1, 0]],
];

const alphabet = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_';
const cell = ([x, y]) => 10 * Math.floor((y + 20) / 4) + Math.floor((x + 20) / 4);
const centre = i => [(i % 10) * 4 - 18, Math.floor(i / 10) * 4 - 18];
const landscape = (pit, zone) => {
	const row = pit.client.render().find(e => isPit(e) && e.zoneId === zone && !e.stale);
	return row && pitFields(row);
};
const heat = (pit, zone, i) => {
	const state = landscape(pit, zone);
	if (!state) return undefined;
	return Math.max(0, alphabet.indexOf(state.woodland[i] ?? '0')) & 7;
};

async function walk(pit, point, timeoutMs = 5000) {
	const deadline = Date.now() + timeoutMs;
	for (;;) {
		const me = pit.me();
		assert.ok(me && Date.now() < deadline, `walk to ${point} timed out`);
		const p = playerFields(me);
		assert.ok(!p.dead, 'firefighter survived');
		const dx = point[0] - p.x, dy = point[1] - p.y;
		const d = Math.hypot(dx, dy);
		if (d < 0.35) break;
		pit.client.sendInput({ mx: Math.round(127 * dx / d), my: Math.round(127 * dy / d), buttons: BUTTON.explore });
		await sleep(34);
	}
	for (let n = 0; n < 4; n++) {
		pit.client.sendInput({ mx: 0, my: 0, buttons: BUTTON.explore });
		await sleep(34);
	}
}

// A witness can walk quietly through the doorway while the firefighter,
// whose shots alerted nearby mobs, remains in the original authority.
async function cross(pit, room, [dx, dy]) {
	const destination = `pit.${room.x + dx}.${room.y + dy}`;
	// Each fixture has a surveyed straight passage along this lane.
	const target = [room.x * PIT_WORLD.roomSize + (dx ? dx * 24 : 1.7), room.y * PIT_WORLD.roomSize + (dy ? dy * 24 : 1.7)];
	const deadline = Date.now() + 15_000;
	while (Date.now() < deadline) {
		if (pit.room() === destination && pit.client.predictor?.active && pit.me()?.zoneId === destination) return;
		const at = pit.position();
		if (at) {
			const vx = target[0] - at.x, vy = target[1] - at.y;
			const len = Math.max(0.1, Math.hypot(vx, vy));
			pit.client.sendInput({ mx: Math.round(vx / len * 127), my: Math.round(vy / len * 127), buttons: BUTTON.explore });
		}
		await sleep(34);
	}
	throw new Error(`quiet doorway crossing to ${destination} timed out at ${JSON.stringify(pit.position())}`);
}

async function fire(pit, room, tree) {
	const p = playerFields(pit.me());
	const targetHeight = mobFloor(pit.pures, room, ...tree) + 1.5;
	const dx = tree[0] - p.x, dy = tree[1] - p.y;
	const yaw = Math.atan2(dy, dx);
	const pitch = Math.atan2(targetHeight - p.z - PIT_RULES.eyeHeight, Math.hypot(dx, dy));
	const shot = pit.aimShot(yaw, pitch, true, true);
	assert.ok(shot, 'aimed laser is available');
	const seq = pit.client.sendInput({ mx: 0, my: 0, ...shot.input });
	assert.ok(seq !== undefined, 'laser input was sent');
	await until(() => pit.shots.get(shot.record.id)?.verdict !== undefined, 5000, 'authoritative laser verdict');
}

test('a laser ignites a tree, another player sees its fire extinguished, and the witness crosses the doorway', { timeout: 120_000 }, async () => {
	const server = await startPit('mobpit');
	const clients = [];
	const open = async (zone, name) => {
		const api = new DevApi({ base: server.httpUrl, name: () => name, storage: memoryStorage() });
		const pit = createMobPitClient({ api, roomsBase: server.roomsUrl, wake: false });
		clients.push(pit.client);
		await pit.client.connect(zone);
		await pit.ready;
		await until(() => pit.client.predictor?.active, 10_000, 'bound');
		await pit.pures.ready;
		return pit;
	};
	let selected;
	try {
		for (const [x, y, tree, door] of stands) {
			const zone = `pit.${x}.${y}`;
			const pit = await open(zone, `Firefighter${clients.length}`);
			assert.equal(pit.hello().seed, PIT_WORLD.defaultSeed);
			const room = { x, y, seed: pit.hello().seed };
			const layout = pit.pures.pitRoom(room);
			const i = cell(tree);
			const at = playerFields(pit.me());
			const c = centre(i);
			// Stand in a cardinal adjacent fuel cell, within dousing reach but
			// outside the fire's damaging cell. The collision floor decides
			// which dry approach to use.
			const safe = [[c[0] - 4, c[1]], [c[0] + 4, c[1]], [c[0], c[1] - 4], [c[0], c[1] + 4]]
				.filter(p => mobFloor(pit.pures, room, ...p) >= 0 && !layout.obstacles.some(o => Math.hypot(p[0] - o.x, p[1] - o.y) < o.r + 0.6))
				.sort((a, b) => Math.hypot(a[0] - at.x, a[1] - at.y) - Math.hypot(b[0] - at.x, b[1] - at.y))[0];
			if (!safe) { pit.client.close(); continue; }
			await walk(pit, safe);
			await until(() => landscape(pit, zone) !== undefined, 5000, 'initial ecology');
			const strike = landscape(pit, zone).strike;
			if (heat(pit, zone, i) > 0) { pit.client.close(); continue; }
			await fire(pit, room, tree);
			const limit = Date.now() + 2500;
			while (Date.now() < limit && !(heat(pit, zone, i) > 0)) await sleep(40);
			if (heat(pit, zone, i) > 0 && landscape(pit, zone).strike === strike) {
				selected = { pit, zone, room, tree, i, door };
				break;
			}
			console.error(`No ignition in ${zone} under current conditions; trying next stand`);
			pit.client.close();
		}
		assert.ok(selected, 'at least one surveyed forest stand accepts ignition in the live weather');
		const { pit, zone, room, tree, i, door } = selected;
		const guest = await open(zone, 'Witness');
		guest.client.sendInput({ mx: 0, my: 0, buttons: BUTTON.explore });
		await until(() => heat(guest, zone, i) > 0, 5000, 'guest sees authoritative flames');
		assert.ok(heat(pit, zone, i) > 0);
		const activity = [];
		pit.on('activity', e => activity.push(e.message));
		pit.client.sendInput({ mx: 0, my: 0, buttons: BUTTON.interact | BUTTON.explore });
		await sleep(40);
		pit.client.sendInput({ mx: 0, my: 0, buttons: BUTTON.explore });
		await until(() => activity.some(v => v.includes('Fire doused')), 5000, 'authority confirms the extinguishing action');
		await until(() => heat(pit, zone, i) === 0 && heat(guest, zone, i) === 0, 5000, 'both replicas see the extinguished tree');

		// Freshly wet ground refuses the same shot, even from a player who
		// saw the ignition and stayed within normal interaction distance.
		await sleep(450);
		await fire(pit, room, tree);
		await sleep(500);
		assert.equal(heat(guest, zone, i), 0, 'wet tree does not immediately reignite');

		const [dx, dy] = door;
		console.error(`Both clients saw ignition and dousing in ${zone}; witness crossing`);
		await cross(guest, room, door);
		assert.equal(guest.room(), `pit.${room.x + dx}.${room.y + dy}`);
		assert.equal(pit.room(), zone);
		assert.equal(heat(pit, zone, i), 0, 'source authority remains extinguished after handoff');
		console.error(`Wildfire and dousing witnessed in ${zone}, handoff to ${guest.room()}`);
	} finally {
		for (const client of clients) client.close();
		await server.stop();
	}
});
