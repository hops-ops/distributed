/** Real authority and two renderers, with only one player opting into habitats. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { AIRFIELD_ZONE, PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { delayRoomAdmission, openPit, picture, startBrowserPit } from './helpers/webgpu-browser.mjs';

async function prepareField(page) {
	await page.addStyleTag({ content: 'body > :not(.stage), .labels { visibility: hidden !important; }' });
	await page.evaluate(() => {
		window.fieldPixels = async image => {
			const bitmap = await createImageBitmap(new Blob([Uint8Array.from(atob(image), c => c.charCodeAt(0))], { type: 'image/png' }));
			const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
			const context = canvas.getContext('2d');
			context.drawImage(bitmap, 0, 0);
			bitmap.close();
			return context.getImageData(0, 0, canvas.width, canvas.height).data;
		};
	});
}

async function checkMeadowSlam(page) {
	// The six possible spawns have different ground cover. Stage the same
	// windup and player on a grassy patch for every capture. The authority
	// keeps ticking and the next navigation discards the renderer fixture.
	await prepareField(page);
	await page.evaluate(roomSize => {
		const renderer = window.mobpit.renderer;
		const sync = renderer.sync.bind(renderer);
		let player;
		let state = 0;
		let drawn = 0;
		renderer.setCamera(2.6, 0.63, 9.6);
		renderer.sync = (json, dt) => {
			if (!player) {
				const me = JSON.parse(json).find(row => row.mine);
				if (!me) return sync(json, dt);
				player = { ...me, x: 4.5, y: 4.5, z: 0 };
			}
			renderer.setFollow(player.rx * roomSize + player.x, player.z + 1.2, player.ry * roomSize + player.y, 10_000);
			renderer.shake(0, 0, 0);
			drawn++;
			return sync(JSON.stringify([player, {
				k: 'meadow-slam', kind: 'mob', rx: player.rx, ry: player.ry,
				x: player.x + 2.6, y: player.y + 1.1, z: player.z + 0.13,
				face: 1, tier: 2, mine: false, dead: false, hp: 100, state, tele: 201, teleRadius: 2.38
			}]), dt);
		};
		window.stageMeadowSlam = async (quality, winding) => {
			state = winding ? 2 : 0;
			renderer.setGrass(quality, 1.55, 0, false, 0);
			// The captures are compared pixel by pixel. The camera takes some
			// seconds to settle over the ground of the staged spot. Not every
			// animation frame draws one.
			for (let from, moved = 1; moved > 0.02;) {
				for (const before = drawn; drawn < before + 2;) await new Promise(requestAnimationFrame);
				const to = renderer.project(player.rx * roomSize + player.x, player.z, player.ry * roomSize + player.y);
				if (from) moved = Math.hypot(to[0] - from[0], to[1] - from[1]);
				from = to;
			}
			return renderer.grassStats()[4];
		};
	}, PIT_WORLD.roomSize);

	const { width, height } = page.viewportSize();
	// Sample the near arc on the ground, below the mob's glowing body.
	const clip = { x: Math.round(width * 0.24), y: Math.round(height * 0.45), width: Math.round(width * 0.29), height: Math.round(height * 0.19) };
	const captures = [];
	for (const [quality, winding] of [[3, false], [0, false], [0, true], [3, true]]) {
		const triangles = await page.evaluate(([quality, winding]) => window.stageMeadowSlam(quality, winding), [quality, winding]);
		assert.equal(triangles > 0, quality > 0);
		captures.push((await picture(page, { clip })).toString('base64'));
	}
	const { covered, visible } = await page.evaluate(async images => {
		const [tallIdle, bareIdle, bareWarning, tallWarning] = await Promise.all(images.map(window.fieldPixels));
		const warningRed = (pixels, i) => pixels[i] >= 140 && pixels[i] - pixels[i + 1] >= 65 && pixels[i] - pixels[i + 2] >= 60;
		let covered = 0;
		let visible = 0;
		for (let i = 0; i < bareWarning.length; i += 4) {
			if (!warningRed(bareWarning, i) || warningRed(bareIdle, i) || warningRed(tallIdle, i)) continue;
			// Use the bare-ground warning to locate the ring, then count only
			// the pixels whose idle backgrounds differ when the grass is on.
			const grassDifference = Math.abs(tallIdle[i] - bareIdle[i])
				+ Math.abs(tallIdle[i + 1] - bareIdle[i + 1])
				+ Math.abs(tallIdle[i + 2] - bareIdle[i + 2]);
			if (grassDifference < 45) continue;
			covered++;
			if (warningRed(tallWarning, i)) visible++;
		}
		return { covered, visible };
	}, captures);
	assert.ok(covered > 100, `meadow grass must cover the bare ring's position (${covered} pixels)`);
	assert.ok(visible >= covered * 0.65, `slam ring visible through tall grass with footprints disabled (${visible}/${covered} pixels)`);
}

test('every atlas start opens its own playable WebGPU room for a returning guest', { timeout: 510_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage();
		const errors = [];
		page.on('pageerror', error => errors.push(error.message));
		await page.goto(h.url);
		await page.evaluate(() => localStorage.setItem('game-demos.name', 'Explorer'));
		// A guest returns once they saved a character. Without one, the creator is in the way.
		await page.goto(`${h.url}/mobpit/`);
		await page.locator('dialog.vr [data-op=save]').click({ timeout: 60_000 });
		await page.waitForFunction(() => window.mobpit?.pit?.arrival.snapshot()?.status === 'playable', null, { timeout: 60_000 });
		await page.goto(h.url);
		const cards = page.locator('main a');
		const zones = await cards.evaluateAll(links => links.map(link => new URL(link.href).searchParams.get('zone')));
		assert.equal(zones.length, 39);
		assert.ok(zones.includes(AIRFIELD_ZONE));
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
			// The first visit to a city translates its shaders, which takes half a minute on a busy machine.
			await page.waitForFunction(([expected, airfield]) => {
				const game = window.mobpit;
				return game?.pit?.room() === expected && game.pit.arrival.snapshot()?.status === 'playable'
					&& (airfield ? document.querySelector('.ks[data-slot="0"]') : expected === 'pit.20.-60' ? game.renderer?.landscapeStats()[0] > 0 : game.renderer?.habitatRooms?.() > 0)
					&& game.renderer.triangles() > 0;
			}, [zone, zone === AIRFIELD_ZONE], { timeout: 60_000 });
			assert.equal(new URL(page.url()).pathname, '/mobpit/');
			if (zone === 'pit.2.-7') {
				const [radius, tris, clipped] = await page.evaluate(() => {
					const g = window.mobpit;
					const field = g.renderer.grassStats();
					return [g.cameraState()[2], field[4], field[6]];
				});
				assert.ok(radius < 4 && tris > 0 && clipped === 0, 'close meadow start has full coverage');
				await checkMeadowSlam(page);
			}
			if (zone === 'pit.22.-16') {
				// The foreground pass follows room streaming and uses the same
				// native planting. At most four nearby rooms meet at a corner.
				// Take both counts from the frame that has replacements. A
				// streaming cover rebuild can clear them on the next frame.
				const foreground = await page.waitForFunction(() => {
					const stats = window.mobpit.renderer.foregroundStats();
					if (stats[0] > 0) return Array.from(stats);
				});
				const [plants, triangles] = await foreground.jsonValue();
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

test('summer grass retains dry high ground and a green hollow beyond blade range', { timeout: 90_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'GrassSurvey', 'pit.2.-7', {
			world: 'habitats', grass: 'lush', weather: 'clear', season: 'summer', hour: '15', grassWind: '0', grassTouch: '0'
		});
		await page.waitForFunction(() => window.mobpit.renderer.grassStats()[4] > 0
			&& window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		await prepareField(page);
		const { width, height } = page.viewportSize();
		// Follow each fixed plot instead of any of the six spawn points.
		await page.evaluate(roomSize => {
			const view = window.mobpit.renderer;
			const follow = view.setFollow.bind(view);
			const sync = view.sync.bind(view);
			let drawn = 0;
			view.sync = (...args) => { drawn++; return sync(...args); };
			window.lookAtPlot = async ([x, up, y, radius, density]) => {
				view.setGrass(density, 1, 0, false, 0);
				view.setFollow = () => follow(2 * roomSize + x, up, -7 * roomSize + y, 2000);
				view.setFollow();
				view.setCamera(0.5, 0.15, radius);
				// The page skips callbacks while the GPU is busy, now and then many in a row.
				const until = drawn + 4;
				while (drawn < until) await new Promise(requestAnimationFrame);
				return view.grassStats()[4];
			};
		}, PIT_WORLD.roomSize);
		// Sample the same ground area with blades and then beyond their cutoff.
		for (const [plot, x, up, y] of [['rise', -14.5, 1.36, 9.6], ['hollow', 8.85, 0.1, -14.4]]) {
			for (const radius of [7, 45]) {
				const size = Math.round(2.4 * height / radius);
				const clip = { x: Math.floor((width - size) / 2), y: Math.floor((height - size) / 2), width: size, height: size };
				const capture = async density => {
					const count = await page.evaluate(args => window.lookAtPlot(args), [x, up, y, radius, density]);
					assert.equal(count > 0, density > 0 && radius === 7, `${plot} at ${radius}m drew ${count} grass triangles`);
					return (await picture(page, { clip })).toString('base64');
				};
				// The ground can look dry all by itself. Up close, score only
				// pixels that change when removing the blades from this plot.
				const grass = await capture(3);
				const soil = radius === 7 ? await capture(0) : null;
				const { straw, green, area } = await page.evaluate(async ([image, bare]) => {
					const pixels = await window.fieldPixels(image);
					const ground = bare && await window.fieldPixels(bare);
					let area = 0;
					let straw = 0;
					let green = 0;
					for (let i = 0; i < pixels.length; i += 4) {
						if (ground && Math.abs(pixels[i] - ground[i]) + Math.abs(pixels[i + 1] - ground[i + 1])
							+ Math.abs(pixels[i + 2] - ground[i + 2]) < 36) continue;
						area++;
						if (pixels[i + 1] - pixels[i + 2] < 8) continue;
						const warmth = pixels[i] - pixels[i + 1];
						if (warmth >= 6) straw++;
						if (warmth <= -8) green++;
					}
					return { straw, green, area };
				}, [grass, soil]);
				// Allow room for flowers, passing mobs, shadows and GPU differences.
				const [expected, opposite] = plot === 'rise' ? [straw, green] : [green, straw];
				assert.ok(area > size * size * 0.15 && expected > area * 0.30 && expected > opposite * 1.5,
					`${plot} at ${radius}m had ${straw} straw and ${green} green pixels of ${area}`);
			}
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
		const guest = await openPit(h, 'GridGuest', zone, { world: 'grid' });
		const traveller = await openPit(h, 'FieldGuest', zone, { world: 'habitats' });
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
		// Live sleet can already exceed the rain threshold before the next
		// frame applies the override. Check the selected phase as well.
		await weather.filter({ hasText: 'clear · Local' }).waitFor();
		await page.keyboard.press('KeyT');
		await weather.filter({ hasText: 'rain · Local' }).waitFor();
		await page.waitForFunction(() => window.mobpit.renderer.landscapeStats()[1] > 0.4);
		await page.keyboard.press('KeyT');
		await page.keyboard.press('KeyT');
		await weather.filter({ hasText: 'snow · Local' }).waitFor();
		await page.waitForFunction(() => window.mobpit.renderer.landscapeStats()[2] > 0.7);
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
		// Hold the first admission for two full running strides, including
		// the case where a foot just landed before the doorway.
		const { page, errors } = await openPit(h, 'Wader', route[0], {
			world: 'habitats', toward: 'north', weather: 'clear'
		}, tab => delayRoomAdmission(tab, route[1], 850));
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
					// The ford is deep from here on. A step can be read for a tenth of a
					// second only, so slow frames miss some: watch more than one or two.
					if (y > size / 2 - 10) {
						const frame = g.renderer.soundFrame();
						window.passage.push({ at: performance.now(), room, y, z: p.z, mode: p.travel & 7, air: p.air, waiting: !g.client.predictor.active, step: frame[40], depth: frame[42], map: reading.textContent });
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
		// The page records one more frame, so a leap that ends the wait is seen.
		const { frames, arrivals } = await page.evaluate(() => new Promise(done => {
			window.crossed = true;
			requestAnimationFrame(() => done({ frames: window.passage, arrivals: window.arrivals }));
		}));
		assert.ok(frames.at(-1).y > 2 * PIT_WORLD.roomSize - 17, 'the landing is recorded');
		// The bed rises out of the water 6 m past the finish. A player who
		// still waits for the second room there walks on to it.
		const passage = frames.filter(row => row.y < 2 * PIT_WORLD.roomSize - 14);
		assert.deepEqual(arrivals.map(a => [a.to, a.outcome]), [[route[1], 'complete'], [route[2], 'complete']]);
		assert.ok(arrivals[0].welcomeMs >= 840, `first flooded gate took ${arrivals[0].welcomeMs} ms`);
		assert.ok(arrivals[0].replayedInputs > 0, 'replayed commands sampled while crossing');
		const waiting = passage.filter(row => row.room === 1 && row.waiting);
		const waded = waiting.length < 2 ? 0 : waiting.at(-1).y - waiting[0].y;
		assert.ok(waded > 1, `advanced ${waded.toFixed(1)} m on the submerged bed before admission`);
		const footfalls = new Set(waiting.map(row => row.step).filter(id => id > 0)).size;
		assert.ok(footfalls >= Math.max(1, Math.floor(waded / 2.5)), `continued producing wet footfalls: ${footfalls} in ${waded.toFixed(1)} m`);
		const contacts = new Set(passage.map(row => row.step).filter(id => id > 0));
		const metres = passage.at(-1).y - passage[0].y;
		assert.ok(contacts.size >= metres / 2.5 && contacts.size <= metres + 1,
			`expected a running stride across both gates, got ${contacts.size} splashes in ${metres.toFixed(1)} m`);
		assert.ok([...contacts].every(id => id < 16384), 'a ford does not trigger arm strokes or landings');
		assert.deepEqual([...new Set(passage.map(row => row.room))], [0, 1, 2]);
		for (const i of [0, 1]) {
			const last = passage.findLast(row => row.room === i);
			const first = passage.find(row => row.room === i + 1);
			assert.ok(Math.abs(last.z - first.z) < 0.16, 'authority change preserves bed elevation');
		}
		// However long a room or a frame takes, the player only runs on or waits.
		for (let i = 1; i < frames.length; i++) {
			const moved = frames[i].y - frames[i - 1].y;
			const seconds = (frames[i].at - frames[i - 1].at) / 1000;
			assert.ok(moved > -0.3 && moved < 1 + 10 * seconds,
				`moved ${moved.toFixed(2)} m in ${seconds.toFixed(2)} s at ${frames[i].y.toFixed(1)} m`);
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
