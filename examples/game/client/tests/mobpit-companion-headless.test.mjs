import assert from 'node:assert/strict';
import test from 'node:test';

import { BUTTON } from '#mobpit';
import { createMobPitClient } from '../src/mobpit/client.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage, until } from './helpers/demo-server.mjs';
import { hunt, startPit } from './helpers/mobpit.mjs';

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
		await until(() => pit.me()?.fields.pet_cd > 0, 5_000, 'stoop launched');
		await until(() => pit.profile()?.kills, 12_000, 'first kill settled');
		assert.deepEqual([pit.profile().xp, pit.profile().kills], [10, 1]);
		await hunt(pit, () => pit.profile().level >= 2, 60_000);
		await until(() => pit.unsaved.size === 0, 10_000, 'all kills settled');
		const { xp, level, kills } = pit.profile();
		pit.client.close();
		await server.restartCelld();
		await server.restart();
		await join();
		await until(() => pit.me()?.fields.level === level, 5_000, 'restored owner level');
		assert.deepEqual([pit.profile().xp, pit.profile().kills], [xp, kills]);
		assert.equal(pit.me().fields.pet, 1);
	} finally {
		pit?.client.close();
		await server.stop();
	}
});
