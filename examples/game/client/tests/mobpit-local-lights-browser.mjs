import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { chromium } from 'playwright';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { webGpuArgs } from './helpers/webgpu-launch.mjs';

// A single renderer keeps the exact same camera, streamed rooms, draw order
// and exposure for all three paths. No game server or wall clock is involved.
test('Coppercross windows, wet streets and fog agree with exhaustive lighting', { timeout: 180_000 }, async () => {
	const browser = await chromium.launch({
		channel: 'chromium',
		executablePath: process.env.MOBPIT_CHROMIUM,
		headless: true,
		args: webGpuArgs(process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1')
	});
	try {
		const page = await browser.newPage();
		await page.route('http://localhost/**', route => {
			const key = new URL(route.request().url()).pathname.slice(1);
			if (!key) return route.fulfill({
				contentType: 'text/html', body: '<canvas style="width:384px;height:216px"></canvas>'
			});
			if (!['mobpit_renderer.js', 'mobpit_renderer_bg.wasm'].includes(key)) return route.abort();
			return route.fulfill({
				path: fileURLToPath(new URL('../public/mobpit-renderer/' + key, import.meta.url)),
				contentType: key.endsWith('.wasm') ? 'application/wasm' : 'text/javascript'
			});
		});
		await page.goto('http://localhost/');
		const result = await page.evaluate(async ({ defaultSeed, roomSize }) => {
			const glue = await import('/mobpit_renderer.js');
			await glue.default();
			const canvas = document.querySelector('canvas');
			const r = await glue.PitRenderer.mount(canvas, true);
			const { device } = canvas.getContext('webgpu').getConfiguration();
			const errors = [];
			device.addEventListener('uncapturederror', event => errors.push(event.error.message));
			try {
				const rx = 20, ry = -60, x = rx * roomSize, y = ry * roomSize;
				r.setReducedMotion(true);
				r.setDaylight(22.1, 0.36, 0, false);
				r.setWeather(1); // Rain
				r.setFocus(defaultSeed, rx, ry);
				r.setFollow(x, 2, y, 4000);
				r.setCamera(-Math.PI / 2, 1.42, 6.5);
				// Keep streaming and pipeline warmup cheap on software WebGPU.
				// The captures below switch to the full light set.
				r.setLightBudget(8);
				for (let i = 0; i < 32; i++) {
					r.render(1000 / 60);
					await device.queue.onSubmittedWorkDone();
				}
				const draw = async (mode = 0, budget = 0) => {
					r.setLightBudget(budget);
					r.setLightMode(mode);
					r.render(0);
					const pixels = await r.readback();
					return { pixels: pixels.slice(8), stats: [...r.localLightStats()] };
				};
				const first = await draw();
				const changes = frame => frame.pixels.reduce((n, v, i) =>
					n + Number(i % 4 !== 3 && Math.abs(v - first.pixels[i]) > 2), 0);
				const repeat = changes(await draw());
				const direct = changes(await draw(1));
				const fallback = await draw(2);
				const capped = await draw(0, 1);
				r.effects(JSON.stringify([{
					id: 'blast', points: [[x, y + 2, 0.14]], color: 0xffc363,
					radius: 1.56, born: 0, opacity: 1, look: { kind: 'blast', age: 0.04, clearance: 0.14 }
				}]));
				// Keep the particle and its age fixed. Changing reduced motion
				// must immediately suppress the light, including an active burst.
				const muted = await draw();
				r.setReducedMotion(false);
				const burst = await draw();
				r.setReducedMotion(true);
				const mutedAgain = await draw();
				r.setReducedMotion(false);
				r.effects('[]');
				const cleared = await draw();
				return {
					errors, repeat, direct, forced: changes(fallback), reduced: changes(capped),
					stats: first.stats, fallback: fallback.stats, capped: capped.stats,
					burst: burst.stats[1], muted: muted.stats[1], mutedAgain: mutedAgain.stats[1], cleared: cleared.stats[1]
				};
			} finally {
				r.free();
			}
		}, PIT_WORLD);
		assert.deepEqual(result.errors, []);
		const { stats, fallback, capped } = result;
		assert.ok(stats[1] > 40 && stats[2] === 0, 'test should cover more than the old array allowed');
		assert.ok(stats[3] > 0 && stats[6] > 0 && stats[4] < stats[1] && stats[7] < stats[1], 'pruned surface and air lists');
		assert.ok(stats[5] === 0 && stats[8] === 0, 'a typical market view should fit both lists');
		assert.ok(fallback[5] > 0 && fallback[8] > 0 && fallback[11] === 2, 'forced overflow in both passes');
		assert.ok(result.repeat < 32, 'the reference view should have settled');
		assert.ok(result.direct <= result.repeat + 8 && result.forced <= result.repeat + 8, JSON.stringify(result));
		assert.ok(result.reduced > result.repeat + 100, 'lights should visibly contribute to the frame');
		assert.equal(capped[1], 1);
		assert.equal(capped[2] + 1, stats[1]);
		assert.ok(capped[9] < stats[9] && capped[10] === stats[10], 'only the active prefix is uploaded');
		assert.equal(result.muted, stats[1]);
		assert.equal(result.burst, stats[1] + 1);
		assert.equal(result.mutedAgain, stats[1]);
		assert.equal(result.cleared, stats[1]);
	} finally {
		await browser.close();
	}
});
