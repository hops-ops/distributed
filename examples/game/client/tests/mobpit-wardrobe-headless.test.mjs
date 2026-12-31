import assert from 'node:assert/strict';
import test from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';

import { BUTTON } from '#mobpit';
import { createMobPitClient, MobPitApi } from '../src/mobpit/client.ts';
import { exploreIdle } from '../src/mobpit/idle-input.ts';
import { fittingFrames, wardrobeFrame } from '../src/mobpit/outfit.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage, until } from './helpers/demo-server.mjs';
import { hunt, startPit, walkTo } from './helpers/mobpit.mjs';

// Pin v1 wire examples independently of the renderer. High nose, trim,
// shield and sword bits must all round-trip through the input codec.
// Ponytail occupies the last bit. Preserve it across peer and disk roundtrips.
const look = 0xf4adc701;
const everyday = 26, ranger = 8171;
// War hammer and kite shield occupy only the new upper bits. Both must
// be locked at rank zero. Outer dye 7 reaches the unsigned high bit.
const expanded = 0xfeffa7a3;
const physique = 0xad8c27df;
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
			const change = async (gear, expected = 'saved', shape) => {
				const frames = shape === undefined
					? [wardrobeFrame({ look, gear }, true)]
					: fittingFrames({ look, gear, physique: shape }, true);
				// A request that was sent twice is also answered twice, the second
				// time perhaps when the next one is already under way.
				const answers = e => e.status === expected && (expected !== 'saved' ||
					(e.look === look && e.gear === gear && (shape === undefined || e.physique === shape)));
				const before = events.length;
				const deadline = Date.now() + 8_000;
				for (;;) {
					for (const frame of frames) {
						pit.client.sendInput(frame);
						await sleep(34);
					}
					for (let i = 0; i < 10; i++) {
						await command();
						const answer = events.slice(before).find(answers);
						if (answer) return answer;
					}
					assert.ok(Date.now() < deadline, `not ${expected}: ${JSON.stringify(events.slice(before))}`);
				}
			};
			return { pit, events, command, change, principal: api.last.principal };
		}
		const a = await join('Kael');
		assert.equal(a.events[0].rank, 0);
		assert.equal((await a.change(ranger, 'locked')).revision, 0);
		assert.equal((await a.change(2 << 24, 'locked')).revision, 0);
		assert.equal((await a.change(1 << 26, 'locked')).revision, 0);
		assert.equal((await a.change(everyday)).revision, 1);
		assert.equal((await a.change(everyday)).revision, 1, 'an acknowledgement retry is idempotent');

		await hunt(a.pit, () => a.pit.profile().kills >= 5, 80_000);
		await until(() => a.pit.unsaved.size === 0, 10_000, 'all kills committed');
		assert.deepEqual(a.events.filter(e => e.status === 'earned').map(e => e.rank), [1, 2, 3, 4, 5]);
		assert.equal((await a.change(ranger)).revision, 2);
		const tailored = await a.change(expanded, 'saved', physique);
		assert.deepEqual([tailored.revision, tailored.physique], [3, physique]);
		assert.equal((await a.change(expanded, 'saved', physique)).revision, 3);
		// The room has answered these, so it has taken every blow of the hunt too: one can still
		// kill after the fifth. A save is told a message before the profile that counts it.
		await until(() => a.pit.unsaved.size === 0, 10_000, 'the last blows committed');
		await a.command();
		const profile = a.pit.profile();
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
		assert.deepEqual([restored.look, restored.gear, restored.revision, restored.rank, restored.physique], [look, expanded, 3, 5, physique]);

		const me = () => b.pit.me().fields;
		await until(() => me().gear === expanded && me().physique === physique && (me().travel & lift), 10_000, 'confirmed equipment applied');
		// Where the hunt ended a stone can be overhead. A room keeps its spawn points clear.
		const { seed } = await b.pit.ready;
		await walkTo(b.pit, b.pit.pures.pitRoom({ seed, x: 0, y: 0 }).obstacles, [4.5, 4.5]);
		for (let n = 0; n < 34; n++) await b.command(BUTTON.jump);
		assert.ok((me().travel & flying) && me().z > 3, 'enchanted base works under the outer layers');
		assert.equal((await b.change(expanded - 1)).revision, 4, 'changing just the boxers removes lift');
		for (let n = 0; n < 40; n++) await b.command(BUTTON.jump);
		assert.equal(me().travel & (lift | flying), 0);
		assert.ok(me().z < 2 && !me().air, 'normal jump settles back on the floor');
		assert.equal(me().physique, physique, 'a legacy clothes edit preserves the physique');
		const neutral = await b.change(expanded - 1, 'saved', 0);
		assert.deepEqual([neutral.physique, neutral.revision], [0, 5], 'body-only edit');
	} finally {
		for (const c of clients) c.close();
		await server.stop();
	}
});

test('a dodge marks the worn pieces for peers and for the same account after a restart', { timeout: 90_000 }, async () => {
	const server = await startPit();
	const clients = [];
	const storage = memoryStorage();
	try {
		async function enter(name, store) {
			const api = new DevApi({ base: server.httpUrl, storage: store, name: () => name });
			const pit = createMobPitClient({ api, roomsBase: server.roomsUrl, wake: false });
			clients.push(pit.client);
			let equipped;
			pit.on('wardrobe', e => { equipped = e; });
			await pit.client.connect('pit.0.0');
			// As the page does while it loads. A mob strikes who stands here for two
			// seconds, and that marks the clothes too.
			pit.client.sendInput(exploreIdle);
			await until(() => equipped && pit.profile() && pit.me()?.predicted, 12_000, 'loaded character');
			return pit;
		}
		const owner = await enter('Kael', storage);
		const peer = await enter('Lyra', memoryStorage());
		const observed = () => peer.client.render().find(e => e.kind === 1 && e.fields.name === 'Kael')?.fields;
		await until(() => observed()?.gear === everyday, 8_000, 'peer wearing everyday outfit');
		assert.equal(observed().wear, 0);
		for (let n = 0; n < 6; n++) {
			owner.client.sendInput({ mx: 127, my: 0, buttons: BUTTON.dash | BUTTON.explore });
			await sleep(34);
		}
		const muddy = 0x444; // shirt, jeans, sneakers
		await until(() => (observed()?.wear & muddy) === muddy, 6_000, 'ground contact on peer');
		assert.equal((observed().condition >>> 16) & 15, 11);
		assert.equal(peer.me().fields.wear, 0);
		// Only the leg slot changes. Neither the shirt nor the shoes should reset.
		const shorts = 22;
		owner.client.sendInput(wardrobeFrame({ look, gear: shorts }, true));
		await until(() => observed()?.gear === shorts, 8_000, 'change to clean shorts');
		assert.equal(observed().wear & muddy, 0x404);
		owner.client.close();
		peer.client.close();
		await server.restartCelld();
		await server.restart();
		const back = await enter('Kael', storage);
		await until(() => back.me()?.fields.gear === shorts && (back.me()?.fields.wear & muddy) === 0x404,
			10_000, 'mud on the reloaded shirt and shoes');
		back.client.sendInput(wardrobeFrame({ look, gear: everyday }, true));
		await until(() => back.me()?.fields.gear === everyday, 8_000, 'return to jeans');
		assert.equal(back.me().fields.wear & muddy, muddy, 'jeans retained their own condition');
		assert.equal(back.profile().kills, 0);
	} finally {
		for (const client of clients) client.close();
		await server.stop();
	}
});
