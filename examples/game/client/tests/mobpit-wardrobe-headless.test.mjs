import assert from 'node:assert/strict';
import test from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';

import { BUTTON } from '#mobpit';
import { createMobPitClient, MobPitApi } from '../src/mobpit/client.ts';
import { wardrobeFrame } from '../src/mobpit/outfit.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage, until } from './helpers/demo-server.mjs';
import { hunt, startPit } from './helpers/mobpit.mjs';

// Pin v1 wire examples independently of the renderer. High nose, trim,
// shield and sword bits must all round-trip through the input codec.
// Ponytail occupies the last bit. Preserve it across peer and disk roundtrips.
const look = 0xf4adc701;
const everyday = 26, ranger = 8171;
const lift = 16, flying = 32;

test('settled kills unlock equipment, covered boxers grant flight, and saves survive a cold restart', { timeout: 180_000 }, async () => {
	const server = await startPit();
	const storage = memoryStorage();
	const clients = [];
	try {
		async function join(name) {
			const api = new DevApi({ base: server.httpUrl, storage, name: () => name });
			const pit = createMobPitClient({ api, roomsBase: server.roomsUrl, wake: false });
			clients.push(pit.client);
			const events = [];
			pit.on('wardrobe', e => events.push(e));
			await pit.client.connect('pit.0.0');
			await until(() => events.length && pit.profile() && pit.me()?.predicted, 12_000, 'character read');
			const command = async (buttons = 0) => {
				pit.client.sendInput({ mx: 0, my: 0, buttons: buttons | BUTTON.explore });
				await sleep(34);
			};
			const change = async (gear, expected = 'saved') => {
				const frame = wardrobeFrame({ look, gear }, true);
				const before = events.length;
				const deadline = Date.now() + 8_000;
				for (;;) {
					pit.client.sendInput(frame);
					for (let i = 0; i < 10; i++) {
						await command();
						const answer = events.slice(before).find(e => !['busy', 'current', 'earned'].includes(e.status));
						if (answer) {
							assert.equal(answer.status, expected);
							if (expected === 'saved') assert.deepEqual([answer.look, answer.gear], [look, gear]);
							return answer;
						}
					}
					assert.ok(Date.now() < deadline, 'fitting did not settle');
				}
			};
			return { pit, events, command, change, principal: api.last.principal };
		}
		const a = await join('Kael');
		assert.equal(a.events[0].rank, 0);
		assert.equal((await a.change(ranger, 'locked')).revision, 0);
		assert.equal((await a.change(everyday)).revision, 1);
		assert.equal((await a.change(everyday)).revision, 1, 'an acknowledgement retry is idempotent');

		await hunt(a.pit, () => a.pit.profile().kills >= 5, 80_000);
		await until(() => a.pit.unsaved.size === 0, 10_000, 'all kills committed');
		const profile = a.pit.profile();
		assert.deepEqual(a.events.filter(e => e.status === 'earned').map(e => e.rank), [1, 2, 3, 4, 5]);
		assert.equal((await a.change(ranger)).revision, 2);
		const board = await new MobPitApi(server.httpUrl, server.roomsUrl).rebuild();
		assert.equal(board.events, profile.kills, 'fittings must not count as kills');
		assert.equal(board.matchesCells, true);
		a.pit.client.close();
		await server.restartCelld();
		await server.restart();
		const b = await join('Renamed');
		assert.equal(b.principal, a.principal);
		assert.deepEqual([b.pit.profile().xp, b.pit.profile().kills], [profile.xp, profile.kills]);
		const restored = b.events[0];
		assert.deepEqual([restored.look, restored.gear, restored.revision, restored.rank], [look, ranger, 2, 5]);

		const me = () => b.pit.me().fields;
		await until(() => me().gear === ranger && (me().travel & lift), 10_000, 'confirmed equipment applied');
		for (let n = 0; n < 34; n++) await b.command(BUTTON.jump);
		assert.ok((me().travel & flying) && me().z > 3, 'enchanted base works under the outer layers');
		assert.equal((await b.change(ranger - 1)).revision, 3, 'changing just the boxers removes lift');
		for (let n = 0; n < 40; n++) await b.command(BUTTON.jump);
		assert.equal(me().travel & (lift | flying), 0);
		assert.ok(me().z < 2 && !me().air, 'normal jump settles back on the floor');
	} finally {
		for (const c of clients) c.close();
		await server.stop();
	}
});
