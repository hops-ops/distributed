import assert from 'node:assert/strict';
import test from 'node:test';

import { BUTTON } from '#mobpit';
import { createMobPitClient } from '../src/mobpit/client.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage, until } from './helpers/demo-server.mjs';
import { hunt, startPit, walkThroughDoor } from './helpers/mobpit.mjs';

test('a hawk kill settles for its owner and shared progress survives a cold restart', { timeout: 120_000 }, async () => {
	const server = await startPit();
	const storage = memoryStorage();
	let pit;
	async function join() {
		const api = new DevApi({ base: server.httpUrl, storage, name: () => 'Keeper' });
		pit = createMobPitClient({ api, roomsBase: server.roomsUrl, wake: false });
		await pit.client.connect('pit.0.0');
		await until(() => pit.me()?.predicted && pit.profile(), 12_000, 'player admission');
	}
	try {
		await join();
		// The first grunt in the starting room is in range. No swing or shot.
		const order = shot => pit.client.sendInput({
			buttons: BUTTON.bedTwo | BUTTON.noComp | BUTTON.dive | BUTTON.explore,
			shot, mx: 0, my: 0, yaw: 0, pitch: 0, delayMs: 0
		});
		order(1);
		await until(() => pit.me()?.fields.pet === 1, 5_000, 'hawk summoned');
		order(3);
		await until(() => (pit.me()?.fields.pet_status >> 8 & 15) > 0, 5_000, 'stoop launched');
		await until(() => pit.profile()?.kills, 12_000, 'first kill settled');
		assert.deepEqual([pit.profile().xp, pit.profile().kills], [10, 1]);
		assert.deepEqual([...pit.training().xp], [10, 0, 0, 0, 0]);
		assert.equal(pit.training().earned, true);
		await hunt(pit, () => pit.profile().level >= 2, 60_000);
		await until(() => pit.unsaved.size === 0, 10_000, 'all kills settled');
		await until(() => !(pit.me()?.fields.pet_status >> 8 & 15), 15_000, 'shared cooldown ended');
		order(0x209);
		await until(() => pit.me()?.fields.pet === 33, 6_000, 'Fang equipped on Ember');
		const { xp, level, kills } = pit.profile();
		const bonds = [...pit.training().xp];
		assert.deepEqual(bonds, [Math.min(200, xp), 0, 0, 0, 0]);
		pit.client.close();
		await server.restartCelld();
		await server.restart();
		await join();
		await until(() => pit.me()?.fields.level === level, 5_000, 'restored owner level');
		assert.deepEqual([pit.profile().xp, pit.profile().kills], [xp, kills]);
		assert.equal(pit.me().fields.pet, 33);
		assert.deepEqual([...pit.training().xp], bonds);
		assert.equal(pit.training().earned, false, 'restoring a saved team is not another award');
	} finally {
		pit?.client.close();
		await server.stop();
	}
});

test('ground attacks grant XP and the active companion keeps its cooldown through a doorway', { timeout: 90_000 }, async () => {
	const server = await startPit();
	const api = new DevApi({ base: server.httpUrl, storage: memoryStorage(), name: () => 'Rook' });
	const pit = createMobPitClient({ api, roomsBase: server.roomsUrl, wake: false });
	const order = shot => pit.client.sendInput({
		buttons: BUTTON.bedTwo | BUTTON.noComp | BUTTON.dive | BUTTON.explore,
		shot, mx: 0, my: 0, yaw: 0, pitch: 0, delayMs: 0
	});
	try {
		await pit.client.connect('pit.0.0');
		await until(() => pit.me()?.predicted && pit.profile(), 12_000, 'player admission');
		order(5);
		await until(() => pit.me()?.fields.pet === 4 && pit.me()?.fields.pet_offset, 5_000, 'cat at heel');
		order(0x10c);
		await until(() => pit.me()?.fields.pet === 12, 5_000, 'silver cat');
		order(3);
		await until(() => (pit.me()?.fields.pet_status >> 8 & 15) > 0, 5_000, 'pounce launched');
		await until(() => pit.profile()?.kills, 12_000, 'pounce and follow-up landed');
		assert.deepEqual([pit.profile().xp, pit.profile().kills], [10, 1]);
		assert.deepEqual([...pit.training().xp], [0, 0, 0, 10, 0]);
		order(6);
		await until(() => pit.me()?.fields.pet === 5, 5_000, 'goat at heel');
		order(0x115);
		await until(() => pit.me()?.fields.pet === 21, 5_000, 'slate goat');
		const cooldown = () => (pit.me()?.fields.pet_status >> 8) & 15;
		const before = cooldown();
		assert.ok(before > 0);
		assert.equal((await walkThroughDoor(pit, [1, 0])).room, 'pit.1.0');
		await until(() => pit.me()?.fields.pet === 21 && pit.me()?.fields.pet_offset, 5_000, 'slate goat arrived');
		assert.ok(cooldown() > 0 && cooldown() < before);
		order(5);
		await until(() => pit.me()?.fields.pet === 12, 5_000, 'cat retained its own coat at the next room');
		assert.deepEqual([...pit.training().xp], [0, 0, 0, 10, 0]);
		await until(() => !cooldown(), 15_000, 'ready to equip');
		order(0x214);
		await until(() => pit.me()?.fields.pet === 76, 5_000, 'silver cat wears Star');
		order(6);
		await until(() => pit.me()?.fields.pet === 21, 5_000, 'the goat kept its own coat and gear');
		order(5);
		await until(() => pit.me()?.fields.pet === 76, 5_000, 'the cat kept its Star');
	} finally {
		pit.client.close();
		await server.stop();
	}
});
