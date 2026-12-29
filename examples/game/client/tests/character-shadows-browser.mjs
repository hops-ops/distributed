/** Capture three_scene with shadows off and on, and compare ground pixels. */
import assert from 'node:assert/strict';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { startSceneBrowser } from './helpers/three-scene-browser.mjs';

const screenshotDir = process.env.MOBPIT_WEBGPU_SCREENSHOTS ?? '/tmp/character-shadows';

async function capture(page, shadows) {
	await page.goto(`${page.url().split('/three-scene')[0]}/three-scene/?count=1&shadows=${shadows}`);
	await page.waitForFunction(() => window.threeScene?.renderer?.info, null, { timeout: 30_000 });
	await page.waitForTimeout(800);
	await page.evaluate(() => window.threeScene.setCamera(-0.55, 1.05, 5.4));
	await page.waitForTimeout(400);
	return page.screenshot();
}

test('three_scene ground is darker under the fox when shadows are on', { timeout: 120_000 }, async () => {
	const h = await startSceneBrowser();
	try {
		const page = await h.browser.newPage({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1 });
		await page.goto(`${h.url}/three-scene/?count=1&shadows=0`);
		await page.waitForFunction(() => window.threeScene?.renderer?.info, null, { timeout: 30_000 });
		const off = await capture(page, 0);
		const on = await capture(page, 1);
		mkdirSync(screenshotDir, { recursive: true });
		writeFileSync(join(screenshotDir, 'three-scene-shadows-off.png'), off);
		writeFileSync(join(screenshotDir, 'three-scene-shadows-on.png'), on);
		const delta = await page.evaluate(
			async ([a, b]) => {
				const load = async (b64) => {
					const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${b64}`)).blob());
					const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
					const ctx = canvas.getContext('2d');
					ctx.drawImage(bitmap, 0, 0);
					bitmap.close();
					return ctx.getImageData(0, 0, canvas.width, canvas.height);
				};
				const offImg = await load(a);
				const onImg = await load(b);
				let darker = 0;
				let compared = 0;
				// Sample the lower-middle band where the fox meets the floor.
				for (let y = 380; y < 560; y += 2) {
					for (let x = 480; x < 820; x += 2) {
						const i = (y * offImg.width + x) * 4;
						const offL = offImg.data[i] + offImg.data[i + 1] + offImg.data[i + 2];
						const onL = onImg.data[i] + onImg.data[i + 1] + onImg.data[i + 2];
						compared++;
						if (onL + 12 < offL) darker++;
					}
				}
				return { darker, compared };
			},
			[off.toString('base64'), on.toString('base64')]
		);
		console.log('shadow delta', delta);
		assert.ok(delta.darker > 40, `expected a darker contact shadow, got ${JSON.stringify(delta)}`);
		await page.close();
	} finally {
		await h.stop();
	}
});
