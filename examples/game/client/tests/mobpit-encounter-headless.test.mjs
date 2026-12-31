import assert from 'node:assert/strict';
import test from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';

import { ARENA, BUTTON, RUN_PHASES, isLoot, isMob, isPit, lootFields, pitFields, playerFields } from '#mobpit';
import { createMobPitClient } from '../src/mobpit/client.ts';
import { readyFrame } from '../src/mobpit/encounter.ts';
import { wardrobeFrame } from '../src/mobpit/outfit.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage, until } from './helpers/demo-server.mjs';
import { hunt, startPit, walkTo } from './helpers/mobpit.mjs';

// The wardrobe's wire words (the renderer's catalog lays the slots out; the
// headless client has no renderer). `everyday` is what a new character
// wears; the sword and the shield are each one bit of gear.
const look = 0xf4adc701;
const everyday = 26;

test('an arena run on celld: ready, three waves, a drop owned once and worn, kept across a cold restart', { timeout: 240_000 }, async () => {
	const server = await startPit();
	const storage = memoryStorage();
	const clients = [];
	const zone = ARENA.nearest;
	try {
		async function join(name) {
			const api = new DevApi({ base: server.httpUrl, storage, name: () => name });
			const pit = createMobPitClient({ api, roomsBase: server.roomsUrl, wake: false });
			clients.push(pit.client);
			const seen = { wardrobe: [], run: [], loot: [] };
			for (const kind of Object.keys(seen)) pit.on(kind, (e) => seen[kind].push(e));
			await pit.client.connect(zone);
			await until(() => seen.wardrobe.length && pit.profile() && pit.me()?.predicted, 12_000, 'character read');
			const here = () => pit.client.render().filter((e) => e.zoneId === zone && !e.stale);
			const view = () => {
				const row = here().find(isPit);
				return row && pitFields(row);
			};
			return {
				pit, seen, here, view,
				phase: () => RUN_PHASES[view()?.run ?? 0],
				idle: async () => {
					pit.client.sendInput({ mx: 0, my: 0, buttons: BUTTON.explore });
					await sleep(34);
				}
			};
		}

		const a = await join('Kael');
		// An arena is quiet: its mob slots are empty until someone asks.
		await until(() => a.phase() === 'idle', 8_000, 'the arena at rest');
		for (let i = 0; i < 20; i++) await a.idle();
		assert.equal(a.here().filter(isMob).length, 0);
		assert.deepEqual(a.here().filter(isLoot), []);
		assert.equal(a.seen.wardrobe[0].owned, 0, 'nothing owned yet');

		// Ready from where it stands; no need to walk onto the rune.
		a.pit.client.sendInput(readyFrame(false));
		await until(() => a.phase() === 'telegraph', 5_000, 'the first wave announced');
		const portals = (mask) => mask.toString(2).replaceAll('0', '').length;
		const sizes = [];
		for (let wave = 1; wave <= ARENA.waves; wave++) {
			assert.equal(a.view().wave, wave);
			sizes.push(portals(a.view().spawns));
			assert.equal(a.here().filter(isMob).length, 0, 'announced, not there yet');
			await until(() => a.phase() === 'active', 5_000, `wave ${wave} in the room`);
			await until(() => a.here().filter(isMob).length === sizes.at(-1), 5_000, 'its mobs replicated');
			await hunt(a.pit, () => a.phase() !== 'active', 60_000);
			if (wave < ARENA.waves) {
				assert.equal(a.phase(), 'breather');
				assert.ok(a.view().wait > 0, 'a countdown runs');
				a.pit.client.sendInput(readyFrame(false));
				await until(() => a.phase() === 'telegraph', 5_000, 'the next wave announced early');
			}
		}
		assert.deepEqual(sizes, [3, 4, 5]);
		assert.equal(a.phase(), 'victory');
		await until(() => a.seen.run.length === 1, 5_000, 'the summary');
		const card = a.seen.run[0];
		assert.deepEqual([card.outcome, card.waves, card.depth, card.kills], [1, ARENA.waves, 0, 12]);
		assert.ok(card.damage >= 12 * 30, `damage dealt ${card.damage}`);

		// One drop a wave. Whatever the fighter has not walked over lies there.
		const picked = () => a.seen.loot.filter((e) => e.status === 'picked');
		assert.equal(picked().length + a.here().filter(isLoot).length, ARENA.waves);
		const room = a.pit.pures.pitRoom({ seed: a.pit.hello().seed, x: Number(zone.split('.')[1]), y: Number(zone.split('.')[2]) });
		// Walking to one may cross another, so take whichever still lies there.
		for (let left = ARENA.waves; left > 0 && a.here().some(isLoot); left--) {
			await until(() => a.here().filter(isLoot).every((e) => lootFields(e).landed), 5_000, 'the drops landed');
			const row = a.here().find(isLoot);
			if (row === undefined) break;
			const drop = lootFields(row);
			await walkTo(a.pit, room.obstacles, [drop.x, drop.y]);
			await until(() => !a.here().some((e) => e.key === row.key), 5_000, 'picked up');
		}
		assert.equal(picked().length, ARENA.waves);
		await until(() => a.seen.loot.filter((e) => e.status === 'owned' || e.status === 'kept').length === ARENA.waves, 15_000, 'the Crawler answered every pickup');
		assert.equal(a.seen.loot.filter((e) => e.status === 'failed').length, 0);
		const owned = () => a.seen.wardrobe.at(-1).owned;
		const got = [...new Set(picked().map((e) => e.item))];
		const mask = got.reduce((bits, item) => bits | (1 << item), 0);
		// Kills unlock by rank as well: every looted item is in the mask.
		assert.equal(owned() & mask, mask);
		assert.ok(a.seen.wardrobe.some((e) => e.status === 'looted'));

		// Quick Equip is the ordinary save. The seed, the room and the run
		// number decide the drops, so this first run always leaves a sword or a
		// shield, but it may be picked up after the others. Either is one more
		// bit of gear over what is worn.
		const item = got.find((i) => i === 0 || i === 1);
		assert.ok(item !== undefined, `a sword or a shield among the loot, got ${got}`);
		const slot = ARENA.items[item].slot;
		const gear = everyday | (slot === 'sword' ? 1 << 11 : 1 << 12);
		const before = a.seen.wardrobe.length;
		const deadline = Date.now() + 8_000;
		let saved;
		while (saved === undefined) {
			assert.ok(Date.now() < deadline, 'the equip did not settle');
			a.pit.client.sendInput(wardrobeFrame({ look, gear }, false));
			for (let i = 0; i < 10 && saved === undefined; i++) {
				await a.idle();
				saved = a.seen.wardrobe.slice(before).find((e) => e.status === 'saved' || e.status === 'locked' || e.status === 'failed');
			}
		}
		assert.equal(saved.status, 'saved');
		assert.equal(saved.gear, gear);
		await until(() => playerFields(a.pit.me()).gear === gear, 5_000, 'worn in the room');

		// The room and the cells start cold: the loot is still owned and worn,
		// and the arena remembers it was cleared once.
		a.pit.client.close();
		await server.restartCelld();
		await server.restart();
		const b = await join('Kael');
		const restored = b.seen.wardrobe[0];
		assert.equal(restored.gear, gear);
		assert.equal(restored.owned & mask, mask);
		await until(() => b.phase() !== 'none', 8_000, 'the arena again');
		assert.equal(b.here().filter(isMob).length, 0);
		b.pit.client.sendInput(readyFrame(false));
		await until(() => b.phase() === 'telegraph', 5_000, 'another run');
		assert.equal(portals(b.view().spawns), 3 + b.view().depth, 'as deep as the arena remembers');
	} finally {
		for (const c of clients) c.close();
		await server.stop();
	}
});
