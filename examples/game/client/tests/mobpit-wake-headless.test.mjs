/**
 * Headless Mob Pit proximity wake (Node): rooms on their own `celld dev`.
 *
 * "Wake rooms in reach": walking toward a doorway, the room behind it
 * wakes (its watcher becomes *near*) before the player reaches the doorway
 * and stays live; back in the middle of the room it is released after the
 * hysteresis and goes dormant, then to sleep. Standing in a corner keeps
 * at most the two doorway rooms of that corner awake — the corner
 * (diagonal) room is never woken. With the toggle off nothing wakes.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { KIND, PIT_WORLD } from '../src/generated/mobpit/index.ts';
import { createMobPitClient, MobPitApi, pitHandoffFrame, wakePoint, withoutHomeCopies } from '../src/mobpit/client.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { eventually, memoryStorage, sleep, until } from './helpers/demo-server.mjs';
import { startPit, walkTo } from './helpers/mobpit.mjs';

test('a ticket rebases the predicted drive exactly once and releases the watched block', () => {
	const pose = { x: 1.5, y: 27.25, drive: 121, roadPreview: 2 };
	assert.deepEqual(pitHandoffFrame(pose, 'pit.20.-60', 'pit.20.-59'),
		{ x: 1.5, y: -12.75, drive: 121, roadPreview: 0 });
	assert.equal(pose.roadPreview, 2);
});

test('a delayed observer cannot put the driver back at the entrance while the ticket is in flight', () => {
	const player = (zoneId, id, drive, travel, y, predicted = false) => ({
		key: `${zoneId}:${id}`, zoneId, id, kind: KIND.player, fields: { drive, travel, y }, predicted
	});
	const zone = 'pit.20.-58';
	const entry = player(zone, 1004, 121, 5, 19.47);
	const driving = player(zone, 1004, 0x80000079, 5, 6.33, true);
	const passenger = player(zone, 1005, 121, 5 | (2 << 6), 6.33);
	const nextBlock = player('pit.20.-59', 1004, 121, 5, 7);
	const differentCar = player(zone, 1006, 122, 5, 15);
	const others = [passenger, nextBlock, differentCar];
	for (const pair of [[entry, driving], [driving, entry]]) {
		assert.deepEqual(withoutHomeCopies([...pair, ...others]), [driving, ...others]);
	}
	assert.deepEqual(withoutHomeCopies([entry, ...others]), [entry, ...others]);
});

test('a ride wakes ahead of its velocity only as far as the first boundary', () => {
	for (const [drive, x, y, vx, vy, expected] of [
		[0, 0, 0, 5, -3, [0, 0]],             // on foot
		[121, 2, 6, 0, 0, [2, 6]],            // parked
		[121, 0, 0, 0, 15, [0, 15]],          // northbound
		[121, 2, -9, 0, -4, [2, -13]],        // reversing
		[121, 16, 7, 8, 12, [20, 13]],        // sliding across the east edge
		[121, 5, -21, 2, -8, [5, -21]],       // already handing off
		[121, 5, 19, 2, -8, [7, 11]]          // arriving
	]) {
		const { x: a, y: b } = wakePoint({ drive, x, y, vx, vy });
		assert.deepEqual([a, b], expected);
	}
});

/** Keep sending idle frames for `ms` (the room keeps simulating us). */
async function idle(pit, ms, seen) {
	const end = Date.now() + ms;
	while (Date.now() < end) {
		seen.max = Math.max(seen.max, pit.near().size);
		pit.client.sendInput({ mx: 0, my: 0, buttons: 0 });
		await sleep(1000 / 30);
	}
}

test('proximity wake: doorway rooms in reach wake, release with hysteresis, corners never, toggle off wakes nothing', { timeout: 600_000 }, async () => {
	const server = await startPit('mobpit');
	const clients = [];
	try {
		const pitApi = new MobPitApi(server.httpUrl, server.roomsUrl);
		const status = async (zone) => (await pitApi.rooms()).rooms.find((r) => r.zone === zone)?.status;
		const pit = createMobPitClient({
			api: new DevApi({ base: server.httpUrl, name: () => 'Waker', storage: memoryStorage() }),
			roomsBase: server.roomsUrl
		});
		clients.push(pit);
		assert.equal(pit.wakeRooms(), true, 'on by default');
		await pit.client.connect('pit.0.0');
		const hello = await pit.ready;
		const obstacles = pit.pures.pitRoom({ seed: hello.seed, x: 0, y: 0 }).obstacles;
		const seen = { max: 0 };
		await until(() => [...pit.neighbours().values()].filter((s) => s === 'asleep').length === 8, 15_000, 'neighbours asleep');

		// The middle of the room: nothing in reach.
		await walkTo(pit, obstacles, [-3, 3], seen);
		await idle(pit, 1000, seen);
		assert.equal(pit.near().size, 0, 'nothing from the middle');

		// Toward the east doorway, short of it (7 m away, still in pit.0.0).
		await walkTo(pit, obstacles, [13, 2.5], seen);
		assert.equal(pit.room(), 'pit.0.0', 'not through the doorway');
		await until(() => pit.near().has('pit.1.0') && pit.near().size === 1, 5_000, 'pit.1.0 in reach');
		await eventually(async () => (await pitApi.roomInfo('pit.1.0')).ticking === true, 15_000, 'pit.1.0 woke');
		await eventually(async () => (await status('pit.1.0')) === 'active', 15_000, 'pit.1.0 active (zone_status)');
		const woken = await pitApi.roomInfo('pit.1.0');
		assert.equal(woken.players, 0, 'kept awake by the near watcher, no player');
		assert.equal(woken.near, 1);
		await until(() => pit.neighbours().get('pit.1.0') === 'watching', 10_000, 'watching pit.1.0');
		// Stays live past the hibernation delay (1.5 s here).
		await idle(pit, 3000, seen);
		assert.equal((await pitApi.roomInfo('pit.1.0')).ticking, true, 'kept awake');
		console.error(`pit.1.0 woke at 7 m from its doorway (reach ${PIT_WORLD.wakeReach} m, release ${PIT_WORLD.wakeRelease} m)`);

		// Back to the middle: released (beyond the hysteresis), dormant, asleep.
		await walkTo(pit, obstacles, [-3, 3], seen);
		await until(() => pit.near().size === 0, 5_000, 'released');
		await eventually(async () => (await status('pit.1.0')) === 'dormant' || (await status('pit.1.0')) === 'hibernated', 15_000, 'pit.1.0 dormant');
		await eventually(async () => (await status('pit.1.0')) === 'hibernated', 15_000, 'pit.1.0 asleep again');

		// A corner: east, then north doorway — both in reach (hysteresis), the
		// corner room pit.1.1 never.
		await walkTo(pit, obstacles, [15, 3], seen);
		await walkTo(pit, obstacles, [5, 6], seen);
		await walkTo(pit, obstacles, [5, 11], seen);
		await until(() => pit.near().has('pit.1.0') && pit.near().has('pit.0.1'), 5_000, 'two doorways in reach');
		await walkTo(pit, obstacles, [17, 17], seen);
		await idle(pit, 2500, seen);
		assert.deepEqual([...pit.near()].sort(), ['pit.0.1', 'pit.1.0'], 'the two doorway rooms of the corner');
		await eventually(async () => (await pitApi.roomInfo('pit.0.1')).ticking === true, 15_000, 'pit.0.1 woke');
		await eventually(async () => (await pitApi.roomInfo('pit.1.0')).ticking === true, 15_000, 'pit.1.0 woke');
		const corner = await pitApi.roomInfo('pit.1.1');
		assert.equal(corner.awake, false, 'the corner room is never woken');
		assert.equal(corner.wakes, 0);
		assert.ok(seen.max <= 2, `at most two rooms near at once (saw ${seen.max})`);

		// Toggle off: both released, they go to sleep; walking up to a doorway
		// wakes nothing.
		pit.setWakeRooms(false);
		assert.equal(pit.near().size, 0);
		await eventually(async () => (await status('pit.1.0')) === 'hibernated' && (await status('pit.0.1')) === 'hibernated', 20_000, 'both asleep with the toggle off');
		const before = (await pitApi.roomInfo('pit.1.0')).wakes;
		// The north-east platform reaches x=15.43 and y=7.42. Stay east
		// of it until clear. The direct diagonal hits the platform lip
		// and previously depended on dying and respawning on the far side.
		await walkTo(pit, obstacles, [17, 3], seen);
		await walkTo(pit, obstacles, [15, 3], seen);
		await walkTo(pit, obstacles, [13, 2.5], seen);
		await idle(pit, 3000, seen);
		assert.equal(pit.near().size, 0, 'off: nothing near');
		const after = await pitApi.roomInfo('pit.1.0');
		assert.equal(after.awake, false, 'off: the doorway room stays asleep');
		assert.equal(after.wakes, before);
		assert.equal((await pitApi.roomInfo('pit.1.1')).wakes, 0, 'the corner room never woke');
		console.error(`proximity wake: at most ${seen.max} rooms near at once`);
	} finally {
		for (const c of clients) c.close();
		await server.stop();
	}
});
