/** Babylon's real authority handoff through an excavated, connected waterway. */
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { chromium } from 'playwright';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const source = 'pit.-1.-2';
const target = 'pit.0.-2';
const edge = PIT_WORLD.half - PIT_WORLD.passage;

// The isolated CI server is the default. An existing development instance
// can exercise exactly the same scenario without restarting its services.
async function harness() {
	const url = process.env.MOBPIT_FALLBACK_TEST_URL;
	if (!url) return startBrowserPit();
	const browser = await chromium.launch({
		channel: 'chromium',
		executablePath: process.env.MOBPIT_CHROMIUM,
		headless: true,
		args: ['--use-gl=angle', '--use-angle=swiftshader', '--enable-unsafe-swiftshader']
	});
	return { url, browser, stop: () => browser.close() };
}

async function surveyWater(page, rooms) {
	return page.evaluate(({ rooms, level }) => {
		const { scene } = window.mobpit;
		const active = scene.getActiveMeshes();
		return rooms.map((room) => {
			const mesh = scene.getMeshByName(`${room}-water`);
			const positions = mesh?.getVerticesData('position');
			return {
				room,
				triangles: (mesh?.getTotalIndices() ?? 0) / 3,
				ready: mesh?.material?.isReady(mesh) ?? false,
				active: mesh !== null && active.data.slice(0, active.length).includes(mesh),
				level: positions?.every((v, i) => i % 3 !== 1 || Math.abs(v - level) < 1e-6) ?? false
			};
		});
	}, { rooms, level: PIT_WORLD.waterLevel });
}

async function capture(page, name) {
	const directory = process.env.MOBPIT_FALLBACK_SCREENSHOTS;
	if (!directory) return;
	mkdirSync(directory, { recursive: true });
	await page.screenshot({ path: join(directory, `${name}.png`) });
}

async function wadePast(page, x, timeout) {
	await page.keyboard.down('KeyW');
	let step;
	try {
		step = await page.waitForFunction(({ target, x }) => {
			const g = window.mobpit;
			const p = g.pit.me()?.fields;
			if (g.pit.room() === target && p?.x > x) {
				const { contactCount } = g.scene.getMaterialByName('pit-water').serialize().ints;
				return { x: p.x, y: p.y, z: p.z, air: p.air, contactCount };
			}
		}, { target, x }, { timeout });
	} finally {
		await page.keyboard.up('KeyW');
	}
	const pose = await step.jsonValue();
	assert.ok(pose.z < PIT_WORLD.waterLevel && pose.air === 0, `wading on the bed: ${JSON.stringify(pose)}`);
	assert.ok(pose.contactCount > 0 && pose.contactCount <= 12, `player wake: ${JSON.stringify(pose)}`);
}

async function crossFloodedDoorway(page) {
	// Prediction keeps walking during admission. Stop a metre beyond the
	// overlap so a delayed Welcome cannot walk the player up the dry bank.
	const deadline = performance.now() + 25_000;
	await wadePast(page, -edge + 1, 25_000);
	// Require a playable receiving authority and a pose still clear of
	// the overlap after replay, within the original crossing deadline.
	await page.waitForFunction(({ target, edge }) => {
		const g = window.mobpit;
		return g.pit.room() === target && g.client.predictor?.active &&
			g.pit.me()?.fields.x > -edge && g.pit.arrival.snapshot()?.status === 'playable';
	}, { target, edge }, { timeout: Math.max(1, deadline - performance.now()) });
}

test('Babylon draws the shared waterline and preserves a flooded W-key authority transition', { timeout: 90_000 }, async () => {
	const h = await harness();
	try {
		const { page, errors } = await openPit(h, 'babylon', `FallbackWader${Date.now().toString().slice(-5)}`, source, { toward: 'east' });
		await page.setViewportSize({ width: 800, height: 450 });
		await page.emulateMedia({ reducedMotion: 'no-preference' });
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable', null, { timeout: 30_000 });
		assert.equal(await page.evaluate(() => window.mobpit.scene.getEngine().webGLVersion), 2);
		// Use the player-facing link and hold W all the way across. No
		// test-side steering, warps or changes to the replicated pose.
		await page.waitForFunction(([a, b]) => [a, b].every((zone) => {
			const mesh = window.mobpit.scene.getMeshByName(`${zone}-water`);
			return mesh?.getTotalIndices() > 0 && mesh.material?.isReady(mesh);
		}), [source, target]);
		const before = await surveyWater(page, [source, target]);
		assert.ok(before.every((room) => room.ready && room.level && room.triangles > 0));
		// The ring comes from the linked Babylon package, water from the
		// app. Two engine copies would give them different Mesh prototypes.
		assert.ok(await page.evaluate(zone => {
			const scene = window.mobpit.scene;
			const water = scene.getMeshByName(zone + '-water');
			return scene.getMeshByName('ring') instanceof water.constructor;
		}, source), 'the app and linked renderer share one Babylon engine');
		assert.ok(await page.evaluate(([a,b]) => !window.mobpit.scene.getMeshByName(`${a}-door-v1`) && !window.mobpit.scene.getMeshByName(`${b}-door-v-1`), [source,target]), 'a flooded gate carries no floating cyan marker');
		await capture(page, 'fallback-source');
		await page.evaluate(edge => {
			const g = window.mobpit;
			window.fallbackPassage = [];
			window.trackFallbackPassage = true;
			const sample = () => {
				const p = g.pit.me()?.fields;
				const room = g.pit.room();
				const last = window.fallbackPassage.at(-1);
				// Prediction can reach the end of the overlap before the
				// handoff. Keep the first frame in the receiving room even if
				// its next step already put it just beyond the two-metre strip.
				if (p && room && (Math.abs(p.x) > edge || (last && last.room !== room))) {
					// Copy the shader inputs. Babylon reuses the same array every frame.
					const { ints, vectors4Arrays } = g.scene.getMaterialByName('pit-water').serialize();
					const ripples = Array.from({ length: ints.contactCount }, (_, i) => {
						const [x, y, age, strength] = vectors4Arrays.contacts.slice(i * 4, i * 4 + 4);
						return { x, y, age, strength };
					});
					window.fallbackPassage.push({ room, x: p.x, y: p.y, z: p.z, air: p.air, ripples });
				}
				if (window.trackFallbackPassage) requestAnimationFrame(sample);
			};
			requestAnimationFrame(sample);
		}, edge);
		await crossFloodedDoorway(page);
		const passage = await page.evaluate(() => {
			window.trackFallbackPassage = false;
			return window.fallbackPassage;
		});
		const last = passage.findLast((p) => p.room === source);
		const first = passage.find((p) => p.room === target);
		assert.ok(last && first, `both sides of the doorway must be observed: ${JSON.stringify({ frames: passage.length, last, first })}`);
		assert.ok(Math.abs(last.x - first.x - PIT_WORLD.roomSize) < 1.0, 'continuous horizontal pose');
		assert.ok(Math.abs(last.z - first.z) < 0.16, `continuous submerged bed pose: ${JSON.stringify({last,first})}`);
		assert.ok(passage.every((p) => p.z < PIT_WORLD.waterLevel && p.air === 0), 'player remains grounded and submerged');
		// This route crosses the shader's 32-room phase wrap at x = 0.
		// At least one packet born on the left bank must age in place on the right.
		assert.ok(passage.every((p) => p.ripples.length <= 12), 'wake stays within the shader budget');
		assert.ok(last.ripples.some((a) => a.strength > 0 && first.ripples.some((b) =>
			a.x === b.x && a.y === b.y && a.strength === b.strength && b.age > a.age
		)), 'WebGL wake continues through the wet handoff');
		const after = await surveyWater(page, [source, target]);
		assert.ok(after.every((room) => room.ready && room.level && room.triangles > 0));
		assert.ok(after.find((room) => room.room === target)?.active, 'receiving water is in the actual Babylon render pass');
		assert.deepEqual(await page.evaluate(() => window.mobpit.origin()), [0, -2]);
		await capture(page, 'fallback-destination');
		// A strike on the far bank must be visible from above and project
		// onto the water, even though the player stands on the lower bed.
		await page.keyboard.down('Space');
		try {
			const strike = await page.waitForFunction(() => {
				const g = window.mobpit;
				const me = g.pit.me();
				if (!me?.fields.swing) return;
				const arc = g.scene.getMeshByName(`${me.key}-arc`);
				if (!arc?.isEnabled()) return;
				const { x, y, z, air } = me.fields;
				return { x, y, z, air, base: arc.position.y + arc.getVerticesData('position')[1],
					bothSides: !arc.material.backFaceCulling, count: arc.getIndices().length };
			}, null, { timeout: 6000 });
			const sample = await strike.jsonValue();
			assert.ok(sample.z < PIT_WORLD.waterLevel && sample.air === 0, `strike on submerged bed: ${JSON.stringify(sample)}`);
			assert.ok(sample.bothSides && sample.count > 100);
			assert.ok(Math.abs(sample.base - PIT_WORLD.waterLevel - 0.075) < 1e-4, `strike at waterline: ${JSON.stringify(sample)}`);
			await capture(page, 'fallback-water-strike');
		} finally {
			await page.keyboard.up('Space');
		}
		await page.emulateMedia({ reducedMotion: 'reduce' });
		await page.waitForFunction(() => window.mobpit.scene.getMaterialByName('pit-water').serialize().ints.contactCount === 0);
		assert.ok((await surveyWater(page, [target]))[0].active, 'reduced motion keeps the water surface');
		assert.deepEqual(errors, []);
		console.log('Babylon flooded doorway', {
			before, after, frames: passage.length, ripples: [last.ripples.length, first.ripples.length]
		});
	} finally {
		await h.stop();
	}
});

// Exercise both installation shapes, and separately deliver the unmodified
// Rust Wasm-pack artifact over HTTP to the optional WebGL scene.
test('Babylon requests native habitat geometry only for the optional habitat view', { timeout: 90_000 }, async (t) => {
	const h = await harness();
	const glue = '**/mobpit-renderer/mobpit_renderer.js';
	const page = await h.browser.newPage({ viewport: { width: 800, height: 450 } });
	const errors = [];
	page.on('pageerror', (error) => errors.push(error.message));
	let requests = 0;
	await page.route(glue, (route) => { requests += 1; return route.fulfill({ status: 404 }); });
	const url = `${h.url}/mobpit/?zone=${source}&name=FallbackHabitat${Date.now().toString().slice(-5)}`;
	try {
		await page.goto(url);
		await page.waitForFunction(() => window.mobpit?.pit?.arrival.snapshot()?.status === 'playable');
		assert.equal(requests, 0, 'the ordinary grid page never requests renderer artifacts');
		// The ordinary grid uses the same bed survey, independently of the
		// optional renderer. Inspect the shared gate on both sides of the cut.
		const map = page.locator('.pit-rooms canvas');
		await page.waitForFunction(() => {
			const [done, total] = document.querySelector('.pit-rooms canvas').dataset.surveyed?.split('/').map(Number) ?? [];
			return done > 0 && done === total;
		});
		await map.click();
		await page.getByRole('button', { name: 'Zoom in' }).click();
		const box = await map.boundingBox();
		const player = await page.evaluate(() => window.mobpit.pit.me().fields);
		for (const side of [-1, 1]) {
			const x = box.x + box.width * (0.5 + (PIT_WORLD.half + side - player.x) / (2 * PIT_WORLD.roomSize));
			const y = box.y + box.height * (0.5 + player.y / (2 * PIT_WORLD.roomSize));
			await page.mouse.move(x, y);
			await page.waitForFunction(room => document.querySelector('.chart-heading small').textContent === room,
				side < 0 ? 'Room -1, -2 · base chart' : 'Room 0, -2 · base chart');
			assert.match(await page.locator('.chart-key b').textContent(), /^Here · [1-7][0-9] cm$/);
		}
		// A pin should stay on the cut after the cursor leaves the map. Inspect
		// both the route and the banks without an optional habitat artifact.
		await page.mouse.click(
			box.x + box.width * (0.5 + (PIT_WORLD.half - player.x) / (2 * PIT_WORLD.roomSize)),
			box.y + box.height * (0.5 + player.y / (2 * PIT_WORLD.roomSize))
		);
		await page.mouse.move(0, 0);
		const profile = page.locator('.chart-profile');
		await profile.locator('.chart-summary').waitFor();
		assert.match(await profile.innerText(), /Flooded passage/);
		assert.match(await profile.innerText(), /56–71 cm deep/);
		assert.equal(await profile.locator('svg').count(), 2);
		assert.equal(await page.locator('.chart-heading small').textContent(), '-1, -2 ↔ 0, -2 · base chart');
		const panel = await page.locator('.pit-rooms.chart-open').boundingBox();
		assert.ok(panel.x >= 0 && panel.x + panel.width <= 800 && panel.y >= 0 && panel.y + panel.height <= 450);
		// Force just the on-screen notice while retaining the live world and
		// terrain. An active event used to cover the room pair at this width.
		await page.waitForFunction(() => window.mobpit.pit.world() !== undefined);
		await page.evaluate(() => {
			const pit = window.mobpit.pit;
			const read = pit.world;
			const eventUntilMs = Date.now() + 29_000;
			pit.world = () => ({ ...read(), event: 'invasion', eventUntilMs });
		});
		const event = page.locator('.pit-event');
		await page.waitForFunction(() => document.querySelector('.pit-event').innerText.includes('INVASION'));
		const notice = await event.boundingBox();
		assert.ok(notice.width > 0 && notice.x + notice.width <= panel.x && notice.height < 40);
		await capture(page, 'fallback-passage');
		await page.setViewportSize({ width: 800, height: 400 });
		const [chart, sections, cityRow] = await Promise.all(
			[map, profile, page.locator('.chart-destination')].map(item => item.boundingBox())
		);
		assert.ok(chart.x + chart.width <= sections.x && chart.y < sections.y + sections.height &&
			sections.y < chart.y + chart.height, 'passage diagrams sit beside the map in landscape');
		assert.ok(cityRow.width > chart.width, 'the city controls span both columns');
		await page.setViewportSize({ width: 800, height: 450 });
		await page.getByRole('button', { name: 'Clear pin' }).click();
		await page.waitForFunction(() => document.querySelector('.chart-key b').textContent.startsWith('You'));
		await page.keyboard.press('Escape');
		assert.equal(await map.getAttribute('aria-expanded'), 'false');
		assert.equal(requests, 0, 'the survey only needs the generated pures');
		assert.equal(await page.evaluate(() => window.mobpit.habitatStats().enabled), false);
		const missingArtifact = page.waitForResponse((response) => response.url().endsWith('/mobpit_renderer.js') && response.status() === 404);
		await page.goto(`${url}&world=habitats`);
		await missingArtifact;
		await page.waitForFunction(() => window.mobpit?.pit?.arrival.snapshot()?.status === 'playable');
		assert.ok(requests > 0, 'the requested habitat view checked for its optional artifact');
		await page.waitForFunction(() => {
			const [done, visible] = (document.querySelector('.pit-rooms canvas')?.dataset.surveyed ?? '0/1').split('/').map(Number);
			return done > 0 && done === visible;
		}, null, { timeout: 30_000 });
		// Its survey is independent of the optional native renderer artifact.
		assert.ok(await page.locator('.pit-rooms canvas').getAttribute('aria-label'));
		await capture(page, 'fallback-survey');
		assert.equal(await page.evaluate(() => window.mobpit.habitatStats().enabled), false);
		assert.deepEqual(errors, []);
		await page.close();

		const pkg = process.env.MOBPIT_FALLBACK_PKG ?? fileURLToPath(new URL('../public/mobpit-renderer/', import.meta.url));
		const definitions = join(pkg, 'mobpit_renderer.d.ts');
		if (!existsSync(definitions) || !readFileSync(definitions, 'utf8').includes('fallbackRoom')) {
			t.diagnostic('Optional current renderer artifact unavailable; verified playable WebGL-only installation.');
			return;
		}
		assert.match(readFileSync(definitions, 'utf8'), /FallbackOcean/, 'Optional renderer artifact is stale: rebuild it with the native ocean export.');
		const habitat = await h.browser.newPage({ viewport: { width: 800, height: 450 } });
		await habitat.emulateMedia({ reducedMotion: 'no-preference' });
		habitat.on('pageerror', (error) => errors.push(error.message));
		habitat.on('console', (msg) => {
			if (msg.type() === 'error' && /Unable to compile effect|SHADER ERROR/i.test(msg.text())) errors.push(msg.text());
		});
		await habitat.addInitScript(() => {
			window.adapterRequests = 0;
			if (navigator.gpu) navigator.gpu.requestAdapter = async () => { window.adapterRequests += 1; return null; };
		});
		await habitat.route(glue, (route) => route.fulfill({ path: join(pkg, 'mobpit_renderer.js'), contentType: 'application/javascript' }));
		await habitat.route('**/mobpit-renderer/mobpit_renderer_bg.wasm', (route) => route.fulfill({ path: join(pkg, 'mobpit_renderer_bg.wasm'), contentType: 'application/wasm' }));
		await habitat.goto(`${url}Native&world=habitats&weather=clear&toward=east`);
		await habitat.waitForFunction((zone) => {
			const g = window.mobpit;
			if (g?.pit.arrival.snapshot()?.status !== 'playable' || !g.habitatStats().enabled) return false;
			return ['stone', 'plants', 'flames'].every((part) => {
				const mesh = g.scene.getMeshByName(`${zone}-habitat-${part}`);
				return mesh?.getTotalIndices() > 0 && mesh.material?.isReady(mesh);
			});
		}, source, { timeout: 40_000 });
		const stats = await habitat.evaluate(() => ({ ...window.mobpit.habitatStats(), adapters: window.adapterRequests, webgl: window.mobpit.scene.getEngine().webGLVersion }));
		assert.ok(stats.rooms > 0 && stats.rooms <= 5 && stats.triangles > 0);
		assert.equal(stats.adapters, 0, 'the native geometry export did not request a WebGPU device');
		assert.equal(stats.webgl, 2);
		assert.ok(await habitat.evaluate((zone) => window.mobpit.scene.getMeshByName(`${zone}-terrain`)?.getVerticesData('color')?.length > 0, source));
		await habitat.waitForFunction(() => {
			const [done, visible] = (document.querySelector('.pit-rooms canvas')?.dataset.surveyed ?? '0/1').split('/').map(Number);
			return done > 0 && done === visible;
		}, null, { timeout: 30_000 });
		await habitat.waitForFunction(() => {
			const { camera, pit } = window.mobpit;
			const { x, y, z } = pit.me().fields;
			return Math.abs(camera.target.y - z - 0.75) < 0.02 &&
				Math.cos(camera.alpha - Math.atan2(y, x - 20)) > 0.999;
		});
		// A habitat that comes after the page is playable has the water compiled once more.
		await habitat.waitForFunction(zone => {
			const scene = window.mobpit.scene;
			const sky = scene.getMeshByName('Habitat sky');
			const water = scene.getMeshByName(zone + '-water');
			return sky?.material?.isReady(sky) && water?.material?.isReady(water) &&
				water.subMeshes[0]?.effect?.defines.includes('WATER_SKY');
		}, source);
		await habitat.keyboard.press('KeyY');
		await habitat.waitForFunction(() => document.querySelector('.habitat-time')?.textContent === '22:00');
		await habitat.keyboard.press('KeyT');
		assert.equal(new URL(habitat.url()).searchParams.get('weather'), 'rain');
		assert.equal(new URL(habitat.url()).searchParams.get('zone'), source);
		await habitat.keyboard.press('KeyY');
		await habitat.keyboard.press('KeyY');
		await habitat.waitForFunction(() => document.querySelector('.habitat-time')?.textContent === '12:00');
		await capture(habitat, 'fallback-habitat');
		await habitat.waitForFunction((zone) => {
			const g = window.mobpit;
			const mesh = g.scene.getMeshByName(`${zone}-water`);
			return g.habitatStats().waveFrames > 0 && mesh?.subMeshes[0]?.effect?.defines.includes('SPECTRAL_WATER');
		}, source);
		const textures = await habitat.evaluateHandle(() => window.mobpit.scene.textures.filter(t => t.name === 'Fourier water'));
		assert.deepEqual(await textures.evaluate(frames => frames.map(t => t.getSize())), [
			{ width: 34, height: 136 }, { width: 34, height: 136 }
		]);
		const waves = await habitat.evaluate(() => window.mobpit.habitatStats().waveFrames);
		await habitat.waitForFunction(before => window.mobpit.habitatStats().waveFrames > before, waves);

		// Cross the cut with the native water active, retaining both texture
		// objects and the same animation clock through the authority handoff.
		await crossFloodedDoorway(habitat);
		const arrived = await habitat.evaluate(() => window.mobpit.pit.me().fields);
		await habitat.waitForFunction(() => document.querySelector('.habitat-heading small')?.textContent === '0, -2 · WebGL 2');
		assert.ok(arrived.z < PIT_WORLD.waterLevel && arrived.air === 0, 'native habitat arrival stays on the submerged bed');
		const destination = (await surveyWater(habitat, [target]))[0];
		assert.ok(destination.ready && destination.level && destination.active && destination.triangles > 0);
		assert.ok(await textures.evaluate(frames => {
			const current = window.mobpit.scene.textures.filter(t => t.name === 'Fourier water');
			return current.length === 2 && frames.every(t => current.includes(t));
		}), 'the same two Fourier textures survive the wet handoff');
		await textures.dispose();
		assert.ok(await habitat.evaluate(zone => window.mobpit.scene.getMeshByName(`${zone}-water`).subMeshes[0].effect.defines.includes('SPECTRAL_WATER'), target));
		const arrivalWaves = await habitat.evaluate(() => window.mobpit.habitatStats().waveFrames);
		assert.ok(arrivalWaves > waves, 'wave animation continues across the handoff');
		await habitat.waitForFunction(before => window.mobpit.habitatStats().waveFrames > before, arrivalWaves);
		// Wake contacts fade after 3.2 seconds at rest. Check another step
		// with the receiving authority active before switching off motion.
		await wadePast(habitat, arrived.x + 1, 6000);

		await habitat.emulateMedia({ reducedMotion: 'reduce' });
		await habitat.waitForFunction(() => window.mobpit.scene.getMaterialByName('pit-water').serialize().ints.contactCount === 0);
		const frozen = await habitat.evaluate(() => ({
			waves: window.mobpit.habitatStats().waveFrames,
			frame: window.mobpit.scene.getFrameId(), now: performance.now()
		}));
		// Observe actual rendering for longer than a native wave update interval.
		await habitat.waitForFunction(({ frame, now }) => window.mobpit.scene.getFrameId() >= frame + 3 && performance.now() >= now + 300, frozen);
		assert.equal(await habitat.evaluate(() => window.mobpit.habitatStats().waveFrames), frozen.waves, 'reduced motion freezes the native wave clock');
		assert.equal(await habitat.evaluate(() => window.mobpit.scene.getMaterialByName('pit-water').serialize().ints.contactCount), 0);
		const still = (await surveyWater(habitat, [target]))[0];
		assert.ok(still.ready && still.active, 'reduced motion keeps the background water surface');
		assert.equal(await habitat.evaluate(() => window.adapterRequests), 0);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
