/** Two real room clients witness ignition, a late baseline and a douse
 * before transport recovery, doorway handoff and room hibernation.
 * Weather is authority time, so try geographically separated stands. */
import assert from 'node:assert/strict';
import test from 'node:test';
import {
	BUTTON, PIT_RULES, PIT_WORLD, firePatchFields, isFirePatch, isPit, pitFields, playerFields,
} from '../src/generated/mobpit/index.ts';
import { createMobPitClient } from '../src/mobpit/client.ts';
import { mobFloor } from '../src/mobpit/ranged-capsule.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { eventually, memoryStorage, sleep, until } from './helpers/demo-server.mjs';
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
const roomEntities = (pit, zone) => pit.client.render().filter(e => e.zoneId === zone && !e.stale);
const landscape = (pit, zone) => {
	const row = roomEntities(pit, zone).find(isPit);
	return row && pitFields(row);
};
const heat = (pit, zone, i) => {
	const state = landscape(pit, zone);
	return state && (Math.max(0, alphabet.indexOf(state.woodland[i] ?? '0')) & 7);
};

// Read the publication clock and membership before evaluating a row.
// Heat, glow and smoke can all outlast gas. Only gas makes a douse target.
const stampSize = 13;
const emptyMask = '000';
const digits = word => [...word].reduce((value, char, n) => value + alphabet.indexOf(char) * 64 ** n, 0);
const stamp = data => ({ tick: digits(data.slice(1, 7)), revision: digits(data.slice(7, stampSize)) });
function patchIn(rows, cellIndex) {
	const room = rows.find(isPit);
	const line = room && pitFields(room).fireline;
	if (!line?.startsWith('A')) return;
	const membership = alphabet.indexOf(line[stampSize + Math.floor(cellIndex / 6)]);
	if (membership < 0 || !(membership & (1 << (cellIndex % 6)))) return;
	const key = alphabet[cellIndex % 64] + alphabet[Math.floor(cellIndex / 64)];
	const data = rows.filter(isFirePatch).map(e => firePatchFields(e).data)
		.find(row => row.startsWith('A') && row.slice(stampSize, stampSize + 2) === key);
	if (!data || data.length < stampSize + 14) return;
	const [roomStamp, rowStamp] = [stamp(line), stamp(data)];
	if (rowStamp.tick > roomStamp.tick || rowStamp.revision > roomStamp.revision) return;
	const [generation, reached, quenched, hot] = data.slice(stampSize + 2, stampSize + 14).match(/.{3}/g);
	return { ...rowStamp, data, cellIndex, generation, reached, quenched, hot };
}
const patch = (pit, zone, i) => patchIn(roomEntities(pit, zone), i);
function releaseSites(p) {
	const sites = [];
	if (!p) return sites;
	const [x, y] = centre(p.cellIndex);
	const hot = digits(p.hot), quenched = digits(p.quenched);
	let offset = stampSize + 14;
	for (let j = 0; j < 16; j++) {
		offset++; // one char grade per root, followed by the optional gas packet
		if (!(hot & (1 << j))) continue;
		if (!(quenched & (1 << j)) && alphabet.indexOf(p.data[offset]) >= 12) {
			sites.push([x - 1.5 + j % 4, y - 1.5 + Math.floor(j / 4)]);
		}
		offset += 5;
	}
	assert.equal(offset, p.data.length);
	return sites;
}
const flaming = p => p && p.generation !== emptyMask && p.reached !== emptyMask
	&& releaseSites(p).length > 0;
const cold = (p, generation) => p && p.generation === generation && p.reached !== emptyMask && p.hot === emptyMask;
const stopped = (p, generation) => cold(p, generation) && p.quenched === p.reached;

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

test('rich wildfire joins late, douses coherently, and survives reconnect and room sleep', { timeout: 120_000 }, async () => {
	const server = await startPit('mobpit');
	const clients = [];
	const open = async (zone, name, onReplica) => {
		const api = new DevApi({ base: server.httpUrl, name: () => name, storage: memoryStorage() });
		const pit = createMobPitClient({ api, roomsBase: server.roomsUrl, wake: false });
		clients.push(pit.client);
		if (onReplica) pit.client.on('delta', received => {
			if (received === zone) onReplica(pit.client.authority.replica.entities());
		});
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
			// Approach the tree on foot. Leave walking tolerance inside
			// the interaction range and keep the entire patch under the disk.
			const root = tree.map(a => Math.floor(a) + 0.5);
			const safe = [[-3, 0], [3, 0], [0, -3], [0, 3], [-2, -2], [2, -2], [-2, 2], [2, 2]]
				.map(([dx, dy]) => [c[0] + dx, c[1] + dy])
				.filter(([x, y]) => {
					const d = Math.hypot(x - root[0], y - root[1]);
					return 2.25 <= d && d <= 4.25;
				})
				.filter(p => mobFloor(pit.pures, room, ...p) >= 0 && !layout.obstacles.some(o => Math.hypot(p[0] - o.x, p[1] - o.y) < o.r + 0.6))
				.sort((a, b) => Math.hypot(a[0] - at.x, a[1] - at.y) - Math.hypot(b[0] - at.x, b[1] - at.y))[0];
			if (!safe) { pit.client.close(); continue; }
			await walk(pit, safe);
			await until(() => landscape(pit, zone) !== undefined, 5000, 'initial ecology');
			const strike = landscape(pit, zone).strike;
			if (heat(pit, zone, i) > 0) { pit.client.close(); continue; }
			await fire(pit, room, tree);
			const limit = Date.now() + 3500;
			let first, live;
			while (Date.now() < limit) {
				const next = patch(pit, zone, i);
				if (heat(pit, zone, i) > 0 && flaming(next)) {
					first ??= next;
					if (next.generation === first.generation && next.tick >= first.tick + 2) {
						live = next;
						break;
					}
				}
				await sleep(40);
			}
			if (live && landscape(pit, zone).strike === strike) {
				selected = { pit, zone, room, tree, i, door, live };
				break;
			}
			console.error(`No ignition in ${zone} under current conditions; trying next stand`);
			pit.client.close();
		}
		assert.ok(selected, 'at least one surveyed forest stand accepts ignition in the live weather');
		const { pit, zone, room, tree, i, door, live } = selected;
		let firstGuestPatch;
		const guest = await open(zone, 'Witness', rows => { firstGuestPatch ??= patchIn(rows, i); });
		guest.client.sendInput({ mx: 0, my: 0, buttons: BUTTON.explore });
		await until(() => firstGuestPatch !== undefined, 5000, 'late guest receives the initial rich fire patch');
		assert.ok(flaming(firstGuestPatch));
		assert.equal(firstGuestPatch.generation, live.generation);
		assert.ok(firstGuestPatch.tick >= live.tick && firstGuestPatch.revision >= live.revision,
			'the late baseline starts at the live authority state');
		await until(() => heat(guest, zone, i) > 0 && flaming(patch(guest, zone, i)), 5000,
			'guest renders both the legacy flame and the active FirePatch');
		assert.ok(heat(pit, zone, i) > 0 && flaming(patch(pit, zone, i)));
		const actor = playerFields(pit.me());
		assert.ok(releaseSites(patch(pit, zone, i)).some(([x, y]) => Math.hypot(actor.x - x, actor.y - y) <= 4.7),
			'a flame on the authority is inside the player’s actual reach');
		const activity = [];
		pit.on('activity', e => activity.push(e.message));
		pit.client.sendInput({ mx: 0, my: 0, buttons: BUTTON.interact | BUTTON.explore });
		await sleep(40);
		pit.client.sendInput({ mx: 0, my: 0, buttons: BUTTON.explore });
		await until(() => activity.some(v => v.includes('Fire doused')), 5000, 'authority confirms the extinguishing action');
		const bothStopped = () => {
			const [a, b] = [patch(pit, zone, i), patch(guest, zone, i)];
			return heat(pit, zone, i) === 0 && heat(guest, zone, i) === 0
				&& stopped(a, live.generation) && stopped(b, live.generation) && a.data === b.data;
		};
		await until(bothStopped, 5000, 'both replicas see the same quenched FirePatch and zero legacy heat');
		const doused = patch(pit, zone, i);
		assert.ok(doused.revision > firstGuestPatch.revision, 'dousing advances the authority revision');

		const connection = guest.client.authority.connection;
		const session = connection.welcome.sessionId;
		let resumed;
		const off = connection.on('welcome', (welcome, info) => { if (info.resumed) resumed = welcome; });
		connection.dropTransport();
		await until(() => resumed !== undefined && guest.client.predictor?.active, 10_000, 'witness reconnects with its token');
		off();
		assert.equal(resumed.sessionId, session);
		await until(bothStopped, 5000, 'resumed witness sees the same quenched generation');

		// Freshly wet ground refuses the same shot, even from a player who
		// saw the ignition and stayed within normal interaction distance.
		await sleep(450);
		await fire(pit, room, tree);
		await sleep(500);
		assert.ok(bothStopped(), 'wet ground rejects the shot in both streams');

		const [dx, dy] = door;
		console.error(`Both clients saw ignition and dousing in ${zone}; witness crossing`);
		await cross(guest, room, door);
		assert.equal(guest.room(), `pit.${room.x + dx}.${room.y + dy}`);
		assert.equal(pit.room(), zone);
		assert.equal(heat(pit, zone, i), 0, 'source authority remains extinguished after handoff');
		assert.ok(cold(patch(pit, zone, i), live.generation));

		pit.client.close();
		guest.client.close();
		let last;
		await eventually(async () => {
			const info = await fetch(`${server.celld.url}/zones/${zone}/info`);
			if (!info.ok) return false;
			last = await info.json();
			return last.awake === false;
		}, 15_000, 'fire room hibernates').catch(error => {
			const { status, tick, players, near, observers, pendingWork, factsInFlight } = last ?? {};
			console.error(`${zone} after dousing and departure`, { status, tick, players, near, observers, pendingWork, factsInFlight });
			throw error;
		});
		const returned = await open(zone, 'ReturningWitness');
		assert.equal(returned.hello().restored, true);
		// Dousing water can drain while the witness crosses or the room
		// sleeps. The restored scar must still be cold in the same generation.
		await until(() => heat(returned, zone, i) === 0 && patch(returned, zone, i) !== undefined,
			5000, 'restored room retains the cold FirePatch');
		const restored = patch(returned, zone, i);
		assert.equal(restored.generation, doused.generation);
		assert.equal(restored.hot, emptyMask);
		assert.equal(restored.reached, doused.reached);
		assert.ok(restored.tick >= doused.tick && restored.revision >= doused.revision,
			'the restored checkpoint advances from the stopped authority stamp');
	} finally {
		for (const client of clients) client.close();
		await server.stop();
	}
});
