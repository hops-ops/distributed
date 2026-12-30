/** Second consumer: representative WebGPU scene, device recording, dispose/recreate. */
import assert from 'node:assert/strict';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { openScene, startSceneBrowser } from './helpers/three-scene-browser.mjs';

const screenshotDir = process.env.MOBPIT_WEBGPU_SCREENSHOTS;

async function deviceReport(page) {
	return page.evaluate(async () => {
		const adapter = await navigator.gpu?.requestAdapter();
		const info = adapter?.info ?? (adapter?.requestAdapterInfo ? await adapter.requestAdapterInfo() : null);
		return {
			renderer: window.threeScene.renderer.info(),
			adapter: info
				? { vendor: info.vendor, architecture: info.architecture, device: info.device, description: info.description }
				: null,
			userAgent: navigator.userAgent
		};
	});
}

async function drag(page) {
	await page.mouse.move(640, 360);
	await page.mouse.down();
	await page.mouse.move(740, 400, { steps: 10 });
	await page.mouse.up();
	await page.waitForTimeout(200);
	return page.evaluate(() => window.threeScene.cameraState());
}

test('second consumer draws connected floors and remounts with one orbit per gesture', { timeout: 120_000 }, async () => {
	const h = await startSceneBrowser();
	try {
		const tab = await openScene(h);
		assert.deepEqual(tab.errors, []);
		const device = await deviceReport(tab.page);
		console.log('three-scene device', JSON.stringify(device));
		assert.match(device.renderer, /WebGPU|BrowserWebGpu|Gl|Vulkan|Metal|Dx12/i);
		await tab.page.evaluate(() => window.threeScene.setCamera(-Math.PI / 2, 1.4, 18));
		await tab.page.waitForTimeout(300);
		const capture = await tab.page.screenshot();
		if (screenshotDir) {
			mkdirSync(screenshotDir, { recursive: true });
			writeFileSync(join(screenshotDir, 'three-scene-shallow.png'), capture);
		}
		// Only the count needs to cross Playwright's serialization boundary.
		const lit = await tab.page.evaluate(async () => {
			const bytes = await window.threeScene.renderer.readback();
			let count = 0;
			for (let i = 8; i < bytes.length; i += 16) if (bytes[i] | bytes[i + 1] | bytes[i + 2]) count++;
			return count;
		});
		console.log('three-scene readback lit samples', lit);
		const before = await tab.page.evaluate(() => window.threeScene.cameraState());
		const after = await drag(tab.page);
		const first = Math.hypot(after[0] - before[0], after[1] - before[1]);
		assert.ok(first > 0.05, `first orbit ${first}`);
		await tab.page.evaluate(() => window.threeScene.remount());
		await tab.page.waitForTimeout(300);
		await tab.page.evaluate(() => window.threeScene.setCamera(-Math.PI / 2, 1.4, 18));
		const remountBefore = await tab.page.evaluate(() => window.threeScene.cameraState());
		const remountAfter = await drag(tab.page);
		const second = Math.hypot(remountAfter[0] - remountBefore[0], remountAfter[1] - remountBefore[1]);
		console.log('three-scene orbit deltas', { first, second });
		assert.ok(Math.abs(second - first) < 0.08, `remount orbit ${second} vs first ${first}`);
		assert.ok(lit > 0, 'representative scene readback is not blank');
		assert.deepEqual(tab.errors, []);
		await tab.page.close();
	} finally {
		await h.stop();
	}
});

test('one moving marker through native history and an upscaled photograph', { timeout: 300_000 }, async () => {
	const h = await startSceneBrowser();
	try {
		for (const [settings, stages] of [
			[{ temporal: 'native' }, 0],
			[{ quality: 'high', temporal: 'upscale' }, 15]
		]) {
			const { page, errors } = await openScene(h, settings, { width: 640, height: 360 });
			try {
				for (const [width, height] of [[640, 360], [547, 303]]) {
					await page.setViewportSize({ width, height });
					await page.waitForFunction(([w, h]) => {
						const stats = window.threeScene.renderer.frameStats();
						return stats[2] === w && stats[3] === h && stats[5] >= 3;
					}, [width, height], { timeout: 90_000 });
					const frame = await page.evaluate(async () => {
						const app = window.threeScene.renderer;
						const stats = [...app.frameStats()];
						const pixels = await app.readback();
						const size = new DataView(pixels.buffer, pixels.byteOffset);
						let dark = 255, bright = 0, floor = 0;
						for (let i = 8; i < pixels.length; i += 16) {
							// Both floor tiles are green. Counting non-black pixels
							// alone would miss a back-facing floor against a lit sky.
							if (pixels[i + 1] > pixels[i] + 10 && pixels[i + 1] > pixels[i + 2] + 4) floor++;
							dark = Math.min(dark, pixels[i]);
							bright = Math.max(bright, pixels[i]);
						}
						return { stats, width: size.getUint32(0, true), height: size.getUint32(4, true), range: bright - dark, floor: floor * 16 / (pixels.length - 8) };
					});
					const input = [width, height].map(v => settings.temporal === 'upscale' ? Math.ceil(v * 0.75) : v);
					assert.deepEqual(frame.stats.slice(0, 5), [...input, width, height, stages]);
					assert.equal(frame.stats[6], 1, 'only the sphere contributes object velocity');
					assert.deepEqual([frame.width, frame.height], [width, height]);
					assert.ok(frame.range > 20, 'retained frame contains shaded surfaces');
					assert.ok(frame.floor > 0.02, 'visible floor coverage ' + frame.floor);
					if (screenshotDir && width === 640) {
						mkdirSync(screenshotDir, { recursive: true });
						await page.screenshot({ path: join(screenshotDir, 'three-scene-' + settings.temporal + '.png') });
					}
				}
				assert.deepEqual(errors, []);
			} finally {
				await page.close();
			}
		}
	} finally {
		await h.stop();
	}
});
