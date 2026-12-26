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
		let readbackError = null;
		let lit = 0;
		try {
			const bytes = await tab.page.evaluate(async () => Array.from(await window.threeScene.renderer.readback()));
			for (let i = 8; i < bytes.length; i += 16) if (bytes[i] | bytes[i + 1] | bytes[i + 2]) lit++;
			console.log('three-scene readback lit samples', lit);
		} catch (error) {
			readbackError = String(error);
			console.log('three-scene readback failed', readbackError);
		}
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
		assert.equal(readbackError, null, `offscreen readback: ${readbackError}`);
		assert.ok(lit > 0, 'representative scene readback is not blank');
		assert.deepEqual(tab.errors, []);
		await tab.page.close();
	} finally {
		await h.stop();
	}
});
