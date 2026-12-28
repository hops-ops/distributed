/**
 * Headless Mob Pit: a doorway into a sleeping room right after a fight
 * with the bow (Node, rooms on their own `celld dev`).
 *
 * The player hunts with arrows in first person (every frame carries the
 * aim, some loose an arrow), walks into the next room, waits until the room
 * it left is asleep, and walks back into it. A mob that chased it through
 * the doorway keeps its home room awake (a crossing in flight), so it is
 * hunted down first. Prediction must stay exact
 * through the doorways: no correction of the own player, and the drawn
 * position never moves more than one tick's walk between frames.
 * The fight can bring walls down. A stone that comes to rest in front of
 * the player stops it in the room before the client knows, so corrections
 * among the rubble further inside do not count.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { BUTTON, isMob, mobFields, PIT_RULES, PIT_WORLD, playerFields } from '../src/generated/mobpit/index.ts';
import { createMobPitClient, MobPitApi, roomZone } from '../src/mobpit/client.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage, sleep, until } from './helpers/demo-server.mjs';
import { largestStep, mobCentreHeight, startPit, walkThroughDoor } from './helpers/mobpit.mjs';

/** One tick's walk (5 m/s at 30 Hz) plus a dash frame's worth of slack. */
const STEP = 0.5;

/** How far from the middle of a room a doorway begins (m). */
const DOORWAY = PIT_WORLD.roomSize / 2 - 4;

/** The home room a visitor names (`MobView.from`), or undefined for a room's own mob. */
function homeRoom(zone, from) {
	const step = { 1: [1, 0], 2: [-1, 0], 3: [0, 1], 4: [0, -1] }[from >>> 16];
	if (step === undefined) return undefined;
	const [x, y] = zone.split('.').slice(1).map(Number);
	return roomZone(x + step[0], y + step[1]);
}

/** Hunt with the bow for `ms`: chase the nearest mob (of those `pick` keeps), aim at it in first person, loose arrows. */
async function bowFight(pit, ms, pick = () => true) {
	const deadline = Date.now() + ms;
	let shots = 0;
	while (Date.now() < deadline) {
		await sleep(1000 / 30);
		const me = pit.me();
		if (me === undefined) continue;
		const at = playerFields(me);
		const mob = pit.client
			.render()
			.filter((e) => isMob(e) && !e.stale && e.zoneId === pit.room())
			.map(mobFields)
			.filter((m) => m.hp > 0 && pick(m))
			.sort((a, b) => Math.hypot(a.x - at.x, a.y - at.y) - Math.hypot(b.x - at.x, b.y - at.y))[0];
		if (mob === undefined || at.dead) {
			pit.client.sendInput({ mx: 0, my: 0, buttons: 0 });
			continue;
		}
		const d = Math.hypot(mob.x - at.x, mob.y - at.y);
		const yaw = Math.atan2(mob.y - at.y, mob.x - at.x);
		const pitch = Math.atan2(mobCentreHeight(pit, mob) - (at.z + PIT_RULES.eyeHeight), d);
		// Keep some distance and shoot; first person faces the aim.
		// (Away from the walls: the fight stays in this room.)
		const inside = Math.abs(at.x) < 14 && Math.abs(at.y) < 14;
		const away = d < 6 ? -1 : d > 10 ? 1 : 0;
		const centre = Math.atan2(-at.y, -at.x);
		const move = inside
			? { mx: Math.round(Math.cos(yaw) * 127 * away), my: Math.round(Math.sin(yaw) * 127 * away) }
			: { mx: Math.round(Math.cos(centre) * 127), my: Math.round(Math.sin(centre) * 127) };
		const shot = pit.aimShot(yaw, pitch, true, true);
		if (shot !== undefined && shots * 300 < ms - (deadline - Date.now())) {
			shots += 1;
			pit.client.sendInput({ ...move, ...shot.input, buttons: shot.input.buttons });
		} else {
			pit.client.sendInput({ ...move, buttons: BUTTON.aim, yaw, pitch: 0, shot: 0, delayMs: 0 });
		}
	}
	return shots;
}

/** Mobs of `home` that followed into the current room. */
function followersOf(pit, home) {
	const room = pit.room();
	return pit.client
		.render()
		.filter((e) => isMob(e) && !e.stale && e.zoneId === room)
		.map(mobFields)
		.filter((m) => m.hp > 0 && homeRoom(room, m.from) === home);
}

/**
 * Wait until `home` is asleep, shooting down every mob of `home` that
 * followed into this room: its crossing keeps `home` awake. A follower can
 * come through the doorway a second or more after the player, so this
 * keeps looking for the whole wait rather than once on arrival.
 */
async function asleepAfterHunting(pit, pitApi, home, ms) {
	const deadline = Date.now() + ms;
	let hunted = false;
	for (;;) {
		if (followersOf(pit, home).length > 0) {
			if (!hunted) console.error(`mob(s) followed from ${home}; hunting them`);
			hunted = true;
			await bowFight(pit, 1_000, (m) => homeRoom(pit.room(), m.from) === home);
		} else if ((await pitApi.roomInfo(home)).awake === false) {
			return;
		} else {
			await sleep(250);
		}
		if (Date.now() > deadline) {
			throw new Error(`timed out waiting for ${home} asleep: ${JSON.stringify(await pitApi.roomInfo(home))}`);
		}
	}
}

test('a doorway into a sleeping room after a bow fight: no correction, no jump', { timeout: 600_000 }, async () => {
	const server = await startPit('mobpit');
	const clients = [];
	try {
		const api = new DevApi({ base: server.httpUrl, name: () => 'Ana', storage: memoryStorage() });
		const pitApi = new MobPitApi(server.httpUrl, server.roomsUrl);
		// Proximity wake off: standing at the doorway would keep the room
		// behind it awake, and this is about a doorway into a sleeping room.
		const pit = createMobPitClient({ api, roomsBase: server.roomsUrl, wake: false });
		clients.push(pit);
		const corrections = [];
		pit.client.on('correction', (c) => {
			const me = pit.me();
			const dead = me !== undefined && playerFields(me).dead;
			// Where the room put it. What is drawn still eases over from before.
			const x = pit.client.predicted()?.x ?? 0;
			const out = Math.max(Math.abs(x), Math.abs(x + (c.errors.x ?? 0)));
			corrections.push({ room: pit.room(), out, m: Math.hypot(c.errors.x ?? 0, c.errors.y ?? 0), errors: c.errors, dead });
		});
		await pit.client.connect('pit.0.0');
		await pit.ready;
		await until(() => pit.client.predictor?.active, 5_000, 'bound');

		for (let round = 1; round <= 3; round += 1) {
			const shots = await bowFight(pit, 6_000);
			const before = corrections.length;
			const east = await walkThroughDoor(pit, [1, 0]);
			assert.equal(east.room, 'pit.1.0');
			// The room left goes to sleep (the watcher does not keep it awake).
			await asleepAfterHunting(pit, pitApi, 'pit.0.0', 90_000);
			const west = await walkThroughDoor(pit, [-1, 0]);
			assert.equal(west.room, 'pit.0.0');
			await sleep(500);
			// A hit or a death (a mob may follow through the doorway) is the
			// room's call, not a prediction error: a dead player's inputs are
			// ignored while the page still walks it.
			const hurt = (c) => (c.errors.hp ?? 0) !== 0 || c.dead;
			const fresh = corrections.slice(before).filter((c) => c.m > 0.05 && c.out > DOORWAY && !hurt(c));
			const hits = corrections.slice(before).filter(hurt).length;
			if (hits > 0) console.error(`round ${round}: ${hits} hit or death corrections (not counted)`);
			console.error(
				`round ${round}: ${shots} arrows; east step ${largestStep(east.trace).toFixed(3)} m, west step ${largestStep(west.trace).toFixed(3)} m; corrections ${JSON.stringify(fresh.map((c) => ({ room: c.room, m: +c.m.toFixed(3) })))}`
			);
			assert.ok(largestStep(east.trace) <= STEP, `east: ${largestStep(east.trace)} m`);
			assert.ok(largestStep(west.trace) <= STEP, `west: ${largestStep(west.trace)} m`);
			assert.deepEqual(fresh, [], 'no correction of the own player across the doorways');
		}
	} finally {
		for (const c of clients) c.close();
		await server.stop();
	}
});
