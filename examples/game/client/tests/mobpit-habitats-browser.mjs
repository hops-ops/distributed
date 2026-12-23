/** Real authority and two renderers, with only one player opting into habitats. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { delayRoomAdmission, openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

test('every atlas start opens its own playable WebGPU room for a returning guest', { timeout: 285_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage();
		const errors = [];
		page.on('pageerror', error => errors.push(error.message));
		await page.goto(h.url);
		await page.evaluate(() => localStorage.setItem('game-demos.name', 'Explorer'));
		const cards = page.locator('main a');
		const zones = await cards.evaluateAll(links => links.map(link => new URL(link.href).searchParams.get('zone')));
		assert.equal(zones.length, 18);
		assert.equal(new Set(zones).size, zones.length);
		for (const landmark of ['storm', 'smithy', 'fall', 'garden', 'tree', 'vent', 'deep', 'home']) {
			assert.equal(await cards.evaluateAll((links, site) =>
				links.some(a => new URL(a.href).searchParams.get('find') === site), landmark), true, landmark);
		}
		assert.ok(await page.locator('main img').evaluateAll(images => images.every(image => image.naturalWidth > 0)));

		// Use actual clicks and Back so a remembered room or a previous
		// renderer's controls cannot silently override the next destination.
		for (const [index, zone] of zones.entries()) {
			assert.match(zone, /^pit\.-?\d+\.-?\d+$/);
			await cards.nth(index).click();
			await page.waitForFunction(expected => {
				const game = window.mobpit;
				return game?.pit?.room() === expected && game.pit.arrival.snapshot()?.status === 'playable'
					&& game.renderer?.habitatRooms?.() > 0 && game.renderer.triangles() > 0;
			}, zone, { timeout: 20_000 });
			assert.equal(new URL(page.url()).pathname, '/mobpit/webgpu/');
			if (zone === 'pit.22.-16') {
				// The foreground pass follows room streaming and uses the same
				// native planting. At most four nearby rooms meet at a corner.
				await page.waitForFunction(() => window.mobpit.renderer.foregroundStats()[0] > 0);
				const [plants, triangles] = await page.evaluate(() => Array.from(window.mobpit.renderer.foregroundStats()));
				assert.ok(plants <= 4 * 20 && triangles > 0 && triangles <= 4 * 4800);
			}
			await page.goBack();
			await cards.first().waitFor();
		}
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('habitat batches follow the live player across a room boundary and a renderer remount', { timeout: 90_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const zone = 'pit.23.-6';
		const guest = await openPit(h, 'webgpu', 'GridGuest', zone);
		const traveller = await openPit(h, 'webgpu', 'FieldGuest', zone, { world: 'habitats' });
		const { page } = traveller;
		await page.waitForFunction(() => window.mobpit.client.render().some((e) => e.fields.name === 'GridGuest' && !e.stale));
		assert.equal(await guest.page.evaluate(() => window.mobpit.renderer.habitatRooms()), 0);
		assert.deepEqual(await guest.page.evaluate(() => Array.from(window.mobpit.renderer.foregroundStats())), [0, 0]);
		const check = async () => {
			await page.waitForFunction(() => window.mobpit.renderer.habitatRooms() > 0 && window.mobpit.renderer.triangles() > 0);
			// At most four 40 m tiles per axis intersect the 44 m retention radius.
			assert.ok(await page.evaluate(() => window.mobpit.renderer.habitatRooms() <= 16));
			const [count] = await page.evaluate(() => Array.from(window.mobpit.renderer.landscapeStats()));
			assert.ok(count > 0 && count < 25, `unexpected detailed room count ${count}`);
			assert.deepEqual(traveller.errors, []);
		};
		await check();
		const weather = page.locator('.habitat-weather');
		assert.ok(await weather.isVisible());
		assert.match(await weather.textContent(), /Live/);
		// Time, weather, ocean and planting all change locally on this page.
		const panel = page.locator('#habitat-controls');
		await page.keyboard.press('KeyB');
		assert.ok(await panel.isVisible());
		assert.equal(await panel.locator('[name=plants] option').count(), 43);
		await panel.getByRole('tab', { name: 'Land' }).click();
		await panel.locator('[name=plants]').selectOption('cottage');
		await panel.getByRole('tab', { name: 'Sky & sea' }).click();
		await panel.locator('[name=sea]').selectOption('squall');
		await panel.locator('[name=season]').selectOption('autumn');
		await page.keyboard.press('KeyB');
		assert.equal(await panel.isVisible(), false);
		await page.keyboard.press('KeyY');
		await page.waitForFunction(() => Math.abs(window.mobpit.renderer.solarHour() - 22) < 0.01);
		assert.equal(new URL(page.url()).searchParams.get('plants'), 'cottage');
		const hull = await page.evaluate(() => Array.from(window.mobpit.renderer.hullPose(23, -6, 2, 4, 0)));
		assert.equal(hull.length, 4);
		assert.ok(hull.every(Number.isFinite));
		await page.keyboard.press('KeyH');
		assert.equal(await weather.isVisible(), false);
		await page.keyboard.press('KeyH');
		await weather.click();
		await page.keyboard.press('KeyT');
		await page.waitForFunction(() => window.mobpit.renderer.landscapeStats()[1] > 0.4);
		assert.match(await weather.textContent(), /rain/);
		await page.keyboard.press('KeyT');
		await page.keyboard.press('KeyT');
		await page.waitForFunction(() => window.mobpit.renderer.landscapeStats()[2] > 0.7);
		assert.match(await weather.textContent(), /snow/);
		assert.deepEqual(await guest.page.evaluate(() => Array.from(window.mobpit.renderer.landscapeStats())), [0, 0, 0]);
		await page.keyboard.press('KeyO');
		assert.ok(await page.locator('.webgpu-hud').isVisible());
		await page.keyboard.press('KeyO');
		assert.ok(await weather.isVisible());
		// This marine pair has an open east-west crossing, including the centre lane.
		const y = () => page.evaluate(() => window.mobpit.pit.me().fields.y);
		const deadline = Date.now() + 10_000;
		while (Math.abs(await y()) > 0.55 && Date.now() < deadline) {
			await page.keyboard.press((await y()) > 0 ? 'KeyS' : 'KeyW', { delay: 100 });
		}
		await page.keyboard.down('KeyD');
		try {
			await page.waitForFunction(() => window.mobpit.pit.room() === 'pit.24.-6' && window.mobpit.client.predictor?.active);
		} finally {
			await page.keyboard.up('KeyD');
		}
		await check();
		await page.evaluate(() => window.mobpit.remountRenderer());
		await check();
		await page.waitForFunction(() => window.mobpit.renderer.landscapeStats()[2] > 0.7);
		assert.ok(await page.evaluate(() => Math.abs(window.mobpit.renderer.solarHour() - 22) < 0.01));
		const before = await page.evaluate(() => window.mobpit.pit.rangedStats.shots);
		await page.keyboard.press('KeyR');
		await page.waitForFunction((n) => window.mobpit.pit.rangedStats.shots > n, before);
		assert.deepEqual(traveller.errors, []);
	} finally {
		await h.stop();
	}
});

test('a wader stays on the bed through two flooded doorways and the whole room between them', { timeout: 65_000 }, async () => {
	const h = await startBrowserPit();
	// The forest ford stays shallow over the full seasonal cycle. The old
	// Squall Reach route now crosses a deep shelf where the gait stops.
	const route = ['pit.4.20', 'pit.4.21', 'pit.4.22'];
	try {
		// Install interception before the SDK opens its observer sockets.
		// Delay the first flooded gate only. The next one admits normally.
		const { page, errors } = await openPit(h, 'webgpu', 'Wader', route[0], {
			world: 'habitats', toward: 'north', weather: 'clear'
		}, tab => delayRoomAdmission(tab, route[1], 500));
		await page.waitForFunction(() => window.mobpit.renderer.forwardY() > 0.9);
		await page.keyboard.press('KeyM');
		await page.waitForFunction(() => document.querySelector('.chart-heading small').textContent.includes('4, 20 · live'));
		// The first heading aims at the doorway from the real spawn. Straighten
		// the camera north at that opening and keep holding W to the next one.
		// Capture each frame, including handoffs that fall between browser polls.
		await page.evaluate(({ route, size }) => {
			const g = window.mobpit;
			window.passage = [];
			window.arrivals = [];
			g.client.on('handoffMetrics', m => window.arrivals.push(m));
			const reading = document.querySelector('.chart-key b');
			let aligned = false;
			const sample = () => {
				const p = g.pit.me()?.fields;
				const room = route.indexOf(g.pit.room());
				if (p && room >= 0) {
					const y = room * size + p.y;
					if (!aligned && y >= size / 2 - 0.2) {
						g.setCamera(-Math.PI / 2, 1.13, 10.8);
						aligned = true;
					}
					if (y > size / 2 - 2) {
						const frame = g.renderer.soundFrame();
						window.passage.push({ room, y, z: p.z, mode: p.travel & 7, air: p.air, waiting: !g.client.predictor.active, step: frame[40], depth: frame[42], map: reading.textContent });
					}
				}
				if (!window.crossed) requestAnimationFrame(sample);
			};
			requestAnimationFrame(sample);
		}, { route, size: PIT_WORLD.roomSize });
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction((target) => {
				const g = window.mobpit;
				return g.pit.room() === target && g.client.predictor?.active && g.pit.me()?.fields.y > -17;
			}, route.at(-1), { timeout: 38_000 });
		} finally {
			await page.keyboard.up('KeyW');
		}
		const { passage, arrivals } = await page.evaluate(() => {
			window.crossed = true;
			return { passage: window.passage, arrivals: window.arrivals };
		});
		assert.deepEqual(arrivals.map(a => [a.to, a.outcome]), [[route[1], 'complete'], [route[2], 'complete']]);
		assert.ok(arrivals[0].welcomeMs >= 490, `first flooded gate took ${arrivals[0].welcomeMs} ms`);
		assert.ok(arrivals[0].replayedInputs > 0, 'replayed commands sampled while crossing');
		const waiting = passage.filter(row => row.room === 1 && row.waiting);
		assert.ok(waiting.length >= 2 && waiting.at(-1).y - waiting[0].y > 1, 'advanced on the submerged bed before admission');
		assert.ok(new Set(waiting.map(row => row.step).filter(id => id > 0)).size >= 2, 'continued producing wet footfalls');
		assert.deepEqual([...new Set(passage.map(row => row.room))], [0, 1, 2]);
		for (const i of [0, 1]) {
			const last = passage.findLast(row => row.room === i);
			const first = passage.find(row => row.room === i + 1);
			assert.ok(Math.abs(last.y - first.y) < 1, 'continuous world position at the gate');
			assert.ok(Math.abs(last.z - first.z) < 0.16, 'authority change preserves bed elevation');
		}
		const dry = passage.find(row => row.z >= PIT_WORLD.waterLevel || row.air !== 0 || row.mode !== 0);
		assert.equal(dry, undefined, 'no dry sill or airborne frame along the flooded passage');
		const dryMap = passage.find(row => !/^You · [1-9][0-9]? cm$/.test(row.map));
		assert.equal(dryMap, undefined, 'the survey follows the submerged player across the same gates');
		await page.getByRole('button', { name: 'Passage', exact: true }).click();
		const profile = page.locator('.chart-profile');
		await profile.locator('.chart-summary').waitFor();
		assert.match(await profile.innerText(), /Flooded passage/);
		assert.match(await profile.innerText(), /Along · S–N/);
		assert.equal(await page.locator('.chart-heading small').textContent(), '4, 21 ↔ 4, 22 · live');
		await page.keyboard.press('KeyM');
		assert.equal(await page.locator('.pit-rooms canvas').getAttribute('aria-expanded'), 'false');
		const steps = passage.filter(row => row.step > 0);
		assert.ok(steps.every(row => row.depth > 0 && row.depth <= PIT_WORLD.swimDepthMm / 1000));
		assert.deepEqual([...new Set(steps.map(row => row.room))], [0, 1, 2], 'wet footsteps in every room');
		for (let i = 1; i < steps.length; i++) assert.ok(steps[i].step >= steps[i - 1].step, 'the gait survives authority changes');
		await page.waitForTimeout(450);
		assert.equal(await page.evaluate(() => window.mobpit.renderer.soundFrame()[40]), 0, 'stationary feet make no repeating splashes');
		await page.keyboard.down('Space');
		try {
			await page.waitForFunction(() => window.mobpit.pit.me().fields.swing >= 4);
			await page.waitForFunction(() => window.mobpit.pit.me().fields.swing === 0);
		} finally {
			await page.keyboard.up('Space');
		}
		assert.equal(await page.evaluate(() => window.mobpit.pit.room()), route.at(-1));
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
