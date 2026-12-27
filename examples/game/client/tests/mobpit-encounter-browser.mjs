/** Opt-in, real Chromium WebGPU: an arena run as the page shows it. */
import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';

import { ARENA, BUTTON, RUN_PHASES, isLoot, isMob, isPit, isPlayer, lootFields, mobFields, pitFields, playerFields } from '#mobpit';
import { createMobPitClient } from '../src/mobpit/client.ts';
import { itemName, wearing } from '../src/mobpit/outfit.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage, sleep, until } from './helpers/demo-server.mjs';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const screenshotDir = process.env.MOBPIT_WEBGPU_SCREENSHOTS;
async function screenshot(page, name) {
	if (!screenshotDir) return;
	mkdirSync(screenshotDir, { recursive: true });
	await page.screenshot({ path: join(screenshotDir, `${name}.png`) });
}

/** Poll an async condition. */
async function eventually(check, ms, what) {
	const deadline = Date.now() + ms;
	for (;;) {
		const value = await check();
		if (value) return value;
		assert.ok(Date.now() < deadline, `timed out waiting for ${what}`);
		await sleep(50);
	}
}

/**
 * The peer that does the fighting, so the page under test only has to watch
 * and collect. It walks at the nearest mob and swings, like the headless
 * hunter, but never comes near what lies on the floor and never rests on
 * the rune: every drop and every "ready" of the run is the page's player's. A drop is in the air for half a second
 * before anyone can take it, which is time enough to step away from one
 * that pops out beside the peer.
 */
function fighter(pit, zone) {
	const keepOut = ARENA.pickupRadius + 1.4;
	let stopped = false;
	const loop = (async () => {
		while (!stopped) {
			const here = pit.client.render().filter((e) => e.zoneId === zone && !e.stale);
			const own = here.find((e) => isPlayer(e) && e.id === pit.hello()?.entity);
			const me = own && playerFields(own);
			let input = { mx: 0, my: 0, buttons: 0 };
			if (me && !me.dead) {
				const nearest = (rows) => rows.map((r) => ({ r, d: Math.hypot(r.x - me.x, r.y - me.y) })).sort((a, b) => a.d - b.d)[0];
				const drop = nearest(here.filter(isLoot).map(lootFields));
				const mob = nearest(here.filter(isMob).map(mobFields));
				const swing = mob && mob.d < 1.9 ? BUTTON.attack : 0;
				// Nor does it rest on the rune, which would ready the next wave.
				const rune = { r: { x: ARENA.runeX, y: ARENA.runeY }, d: Math.hypot(ARENA.runeX - me.x, ARENA.runeY - me.y) };
				const avoid = drop && drop.d < keepOut ? drop : !mob && rune.d < ARENA.runeRadius + 0.6 ? rune : undefined;
				if (avoid) {
					const len = Math.max(avoid.d, 1e-3);
					const [ax, ay] = avoid.d < 0.05 ? [1, 0] : [(me.x - avoid.r.x) / len, (me.y - avoid.r.y) / len];
					input = { mx: Math.round(ax * 127), my: Math.round(ay * 127), buttons: swing };
				} else if (mob) {
					const k = (swing ? 40 : 127) / Math.max(mob.d, 1e-3);
					input = { mx: Math.round((mob.r.x - me.x) * k), my: Math.round((mob.r.y - me.y) * k), buttons: swing };
				}
			}
			pit.client.sendInput(input);
			await sleep(1000 / 30);
		}
	})();
	return {
		async stop() {
			stopped = true;
			await loop;
		}
	};
}

const KEYS = ['KeyW', 'KeyD', 'KeyS', 'KeyA'];

/**
 * Walk the page's own player towards room-local `(tx, ty)` with the
 * keyboard until `arrived()`. Movement is relative to the camera, so each
 * key's direction on the floor is learned from what the last press did.
 */
async function walkWithKeys(page, [tx, ty], arrived, timeoutMs = 30_000) {
	const at = () => page.evaluate(() => {
		const me = window.mobpit.pit.me()?.fields;
		return me && !me.dead ? [me.x, me.y] : null;
	});
	const press = async (key, ms) => {
		const from = await at();
		await page.keyboard.down(key);
		await sleep(ms);
		await page.keyboard.up(key);
		await sleep(60);
		const to = await at();
		return from && to ? [to[0] - from[0], to[1] - from[1]] : [0, 0];
	};
	const heading = new Map();
	const learn = (key, [dx, dy]) => {
		const len = Math.hypot(dx, dy);
		if (len > 0.15) heading.set(key, [dx / len, dy / len]);
	};
	const deadline = Date.now() + timeoutMs;
	while (!(await arrived())) {
		assert.ok(Date.now() < deadline, `the walk to ${tx.toFixed(1)}, ${ty.toFixed(1)} did not arrive`);
		const here = await at();
		if (!here) {
			// Down: wait for the respawn.
			await sleep(200);
			continue;
		}
		const unknown = KEYS.find((key) => !heading.has(key));
		if (unknown) {
			learn(unknown, await press(unknown, 180));
			continue;
		}
		const [dx, dy] = [tx - here[0], ty - here[1]];
		const left = Math.max(Math.hypot(dx, dy), 1e-3);
		const [key] = [...heading].map(([k, [hx, hy]]) => [k, (hx * dx + hy * dy) / left]).sort((a, b) => b[1] - a[1])[0];
		learn(key, await press(key, Math.min(260, Math.max(70, left * 110))));
	}
}

test('WebGPU arena: banner, Enter, loot on the floor, Quick Equip seen by a peer, the run card', { timeout: 300_000 }, async () => {
	const h = await startBrowserPit();
	const zone = ARENA.nearest;
	let hunter;
	let fighting;
	try {
		// The living world: its waves are monsters as well as raiders.
		const { page, errors } = await openPit(h, 'webgpu', 'Kael', zone, { world: 'habitats', weather: 'clear', hour: '14' });
		// The page skips what is off screen and the camera sits close behind
		// the player, so part of a wave is usually behind it. This test counts
		// the bodies of a wave, not what is in view: K draws them all.
		await page.keyboard.press('k');
		const banner = page.locator('.pit-run');
		const toast = page.locator('.pit-loot');
		const card = page.locator('.pit-card');
		const phase = (name) => page.waitForFunction((p) => document.querySelector('.pit-run')?.dataset.phase === p, name, { timeout: 90_000 });
		// What the room told the page about its pickups, in order.
		await page.evaluate(() => {
			window.arenaLoot = [];
			window.mobpit.pit.on('loot', (e) => window.arenaLoot.push({ item: e.item, status: e.status }));
		});
		const settled = () => page.evaluate(() => window.arenaLoot.filter((e) => e.status === 'owned' || e.status === 'kept'));

		const api = new DevApi({ base: h.server.httpUrl, storage: memoryStorage(), name: () => 'Hunter' });
		hunter = createMobPitClient({ api, roomsBase: h.server.roomsUrl, wake: false });
		const taken = [];
		hunter.on('loot', (e) => taken.push(e));
		await hunter.client.connect(zone);
		await until(() => hunter.profile() && hunter.me()?.predicted, 12_000, 'the peer in the arena');
		const seen = () => hunter.client.render().filter((e) => e.zoneId === zone && !e.stale);
		const drops = () => seen().filter(isLoot).map(lootFields);
		const kael = () => {
			const row = seen().find((e) => isPlayer(e) && playerFields(e).name === 'Kael');
			return row && playerFields(row);
		};

		/** Fetch what the cleared wave dropped. Returns the page's pickups so far. */
		async function collect() {
			const told = () => page.evaluate(() => window.arenaLoot.length);
			const [had, heard] = [(await settled()).length, await told()];
			const picked = async () => (await told()) > heard;
			// On the floor for the peer to see, or already under the player's feet.
			await eventually(async () => drops().some((d) => d.landed) || (await picked()), 8_000, 'the wave\'s drop');
			const drop = drops()[0];
			// Well inside a breather and the wave after it.
			if (drop) await walkWithKeys(page, [drop.x, drop.y], picked, 12_000);
			await eventually(async () => (await settled()).length > had, 15_000, 'the Crawler\'s answer to the pickup');
			return settled();
		}

		await phase('idle');
		assert.equal(await banner.locator('b').textContent(), 'Arena');
		assert.match(await banner.locator('span').textContent(), /press Enter to begin/);
		assert.equal(await card.isVisible(), false);
		assert.equal(await toast.isVisible(), false);
		assert.equal(seen().filter(isMob).length, 0, 'an arena at rest is empty');
		await screenshot(page, 'arena-1-idle');

		fighting = fighter(hunter, zone);
		await page.keyboard.press('Enter');
		for (let wave = 1; wave <= ARENA.waves; wave++) {
			// Announced, then in the room. Only the first announcement is
			// certain to be watched: later ones may pass while the player is
			// still on the way back from a drop.
			await page.waitForFunction((title) => {
				const run = document.querySelector('.pit-run');
				return ['telegraph', 'active'].includes(run?.dataset.phase) && run.querySelector('b').textContent === title;
			}, `Wave ${wave} of ${ARENA.waves}`, { timeout: 30_000 });
			if (wave === 1) {
				assert.equal(await banner.getAttribute('data-phase'), 'telegraph');
				assert.equal(await banner.locator('span').textContent(), 'Incoming');
				await screenshot(page, 'arena-2-telegraph');
			}
			await phase('active');
			assert.match(await banner.locator('span').textContent(), /^\d+ left$/);
			if (wave === 1) {
				// The first wave is a pack of monsters, each a skinned body
				// of its own.
				await page.waitForFunction(() => window.mobpit.renderer.creatureCount() > 2, null, { timeout: 15_000 });
				await screenshot(page, 'arena-3-wave');
			}
			if (wave === 2) {
				// Raiders run with the monsters: more bodies with a face
				// and a kit than the two players in the room.
				await page.waitForFunction(
					() => window.mobpit.renderer.avatarStats()[0] > 2 && window.mobpit.renderer.creatureCount() > 0,
					null,
					{ timeout: 15_000 }
				);
			}
			await phase(wave < ARENA.waves ? 'breather' : 'victory');

			if (wave < ARENA.waves) {
				assert.equal(await banner.locator('b').textContent(), `Wave ${wave} cleared`);
				assert.match(await banner.locator('span').textContent(), /^Next wave in \d+ s · Enter to start now$/);
			} else {
				// Everyone who stood in the run gets the card, the watcher too.
				await card.waitFor();
				assert.equal(await card.locator('h2').textContent(), 'Arena cleared');
				assert.equal(await card.getAttribute('data-outcome'), 'victory');
				const rows = await card.locator('dt, dd').allTextContents();
				assert.deepEqual(rows.filter((_, i) => i % 2 === 0), ['Waves', 'Kills', 'Damage', 'Loot', 'Depth']);
				assert.equal(rows[1], `${ARENA.waves} of ${ARENA.waves}`);
				assert.ok(Number(rows[7]) >= ARENA.waves - 1, `loot collected: ${rows[7]}`);
				assert.match(await card.locator('button').first().textContent(), /^Go deeper/);
				// Clear of the page's own panels, and the floor stays in view.
				const [box, map] = await Promise.all([card.boundingBox(), page.locator('.pit-rooms').boundingBox()]);
				assert.ok(box.x + box.width <= map.x || box.y + box.height <= map.y || box.y >= map.y + map.height, 'the card is not under the map');
				await screenshot(page, 'arena-5-victory-card');
			}

			if (wave === 1) {
				// The drop lies there for both, labelled by name, until one walks over it.
				await until(() => drops().some((d) => d.landed), 8_000, 'the first drop');
				await page.waitForFunction(() => document.querySelectorAll('.label.loot').length > 0);
				await screenshot(page, 'arena-4-loot');
			}
			const mine = await collect();
			assert.equal(mine.length, wave, 'one pickup a wave, each answered once');

			if (wave === 1) {
				// The toast names it, and once the Crawler answered it offers Equip.
				const { item, status } = mine[0];
				assert.equal(status, 'owned');
				await toast.waitFor();
				assert.equal(await toast.getAttribute('data-status'), 'owned');
				assert.equal(await toast.locator('b').textContent(), itemName(item));
				assert.equal(await toast.locator('span').textContent(), 'Yours now');
				assert.equal(await toast.locator('button').isVisible(), true);
				await screenshot(page, 'arena-6-toast');

				// One key wears it: the ordinary save, so the peer sees the change.
				const catalog = JSON.parse(await page.evaluate(() => window.mobpit.renderer.wardrobeCatalog()));
				const want = wearing(catalog.slots, kael().gear, item);
				assert.notEqual(want, kael().gear);
				await page.keyboard.press('KeyJ');
				try {
					await until(() => kael().gear === want, 12_000, 'the peer sees the item worn');
				} catch (error) {
					const state = await page.evaluate(() => ({
						toast: document.querySelector('.pit-loot')?.textContent,
						hidden: document.querySelector('.pit-loot')?.hidden,
						notice: document.querySelector('.vr-notice')?.textContent,
						focus: document.activeElement?.tagName,
						loot: window.arenaLoot,
						me: window.mobpit.pit.me()?.fields
					}));
					error.message += `\n${JSON.stringify(state)}\npeer: ${JSON.stringify(kael())}, wanted gear ${want}`;
					throw error;
				}
				await page.waitForFunction((gear) => window.mobpit.pit.me()?.fields.gear === gear, want);
				assert.equal(await toast.isVisible(), false);
				await screenshot(page, 'arena-7-equipped');
			}
			// Ready early, unless the breather ran out on the way to the drop.
			if (wave < ARENA.waves && (await banner.getAttribute('data-phase')) === 'breather') await page.keyboard.press('Enter');
		}
		assert.deepEqual(taken, [], 'the peer left every drop alone');

		// Enter again goes one level deeper, and the card has been read.
		await page.keyboard.press('Enter');
		await phase('telegraph');
		assert.equal(await banner.locator('b').textContent(), `Wave 1 of ${ARENA.waves} · depth 2`);
		assert.equal(await card.isVisible(), false);
		await screenshot(page, 'arena-8-deeper');
		assert.deepEqual(errors, []);
	} finally {
		await fighting?.stop();
		hunter?.client.close();
		await h.stop();
	}
});
