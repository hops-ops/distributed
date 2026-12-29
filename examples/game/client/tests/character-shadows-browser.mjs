/** Frozen-pose ground and contact-shadow check for the shared character scene. */
import assert from 'node:assert/strict';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { startSceneBrowser } from './helpers/three-scene-browser.mjs';

const screenshotDir = process.env.MOBPIT_WEBGPU_SCREENSHOTS ?? '/tmp/character-shadows';
const CAMERA = [-0.55, 1.05, 5.4];
const POSE = ['Walk', 0.4];

function pixel(image, x, y) {
	const i = (y * image.width + x) * 4;
	return [image.data[i], image.data[i + 1], image.data[i + 2]];
}

function luma(rgb) {
	return rgb[0] + rgb[1] + rgb[2];
}

function dist(a, b) {
	return Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]);
}

function isFox(rgb) {
	return rgb[0] > 80 && rgb[0] > rgb[1] + 20 && rgb[1] > rgb[2] && rgb[2] < 40;
}

function measure(off, on) {
	const sky = pixel(off, Math.min(900, off.width - 20), 20);
	let ground = 0;
	let foxMinX = off.width;
	let foxMaxX = 0;
	let foxMaxY = 0;
	let foxCount = 0;
	for (let y = 80; y < off.height - 8; y++) {
		for (let x = 8; x < off.width - 8; x++) {
			const rgb = pixel(off, x, y);
			if (isFox(rgb)) {
				foxCount++;
				foxMinX = Math.min(foxMinX, x);
				foxMaxX = Math.max(foxMaxX, x);
				foxMaxY = Math.max(foxMaxY, y);
			} else if (dist(rgb, sky) > 36) {
				ground++;
			}
		}
	}
	const under = [];
	const far = [];
	const underTop = Math.min(off.height - 4, foxMaxY + 2);
	const underBottom = Math.min(off.height - 4, foxMaxY + 28);
	const underLeft = Math.max(8, foxMinX + Math.floor((foxMaxX - foxMinX) * 0.2));
	const underRight = Math.min(off.width - 8, foxMaxX - Math.floor((foxMaxX - foxMinX) * 0.2));
	for (let y = underTop; y < underBottom; y++) {
		for (let x = underLeft; x < underRight; x++) {
			const rgb = pixel(off, x, y);
			if (!isFox(rgb) && dist(rgb, sky) > 36) under.push([x, y]);
		}
	}
	// The left wall throws a shadow across the near-left floor. Sample the
	// open ground on the right, away from the Fox and the wall.
	for (let y = Math.floor(off.height * 0.62); y < off.height - 16; y += 2) {
		for (let x = Math.floor(off.width * 0.72); x < off.width - 24; x += 2) {
			const rgb = pixel(off, x, y);
			if (!isFox(rgb) && dist(rgb, sky) > 36) far.push([x, y]);
		}
	}
	const mean = (image, samples) => samples.reduce((sum, [x, y]) => sum + luma(pixel(image, x, y)), 0) / Math.max(1, samples.length);
	let darkened = 0;
	for (const [x, y] of under) {
		if (luma(pixel(on, x, y)) + 24 < luma(pixel(off, x, y))) darkened++;
	}
	return {
		sky,
		ground,
		foxCount,
		under: under.length,
		far: far.length,
		darkened,
		underOff: mean(off, under),
		underOn: mean(on, under),
		farOff: mean(off, far),
		farOn: mean(on, far),
		floorSample: pixel(off, Math.floor(off.width * 0.5), Math.floor(off.height * 0.72))
	};
}

async function capture(page, url) {
	await page.goto(url);
	await page.waitForFunction(() => window.threeScene?.renderer?.info, null, { timeout: 30_000 });
	await page.evaluate(([camera, pose]) => {
		window.threeScene.setCamera(camera[0], camera[1], camera[2]);
		window.threeScene.holdPose(pose[0], pose[1]);
	}, [CAMERA, POSE]);
	await page.waitForTimeout(200);
	const png = await page.screenshot();
	return page.evaluate(async (b64) => {
		const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${b64}`)).blob());
		const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
		const ctx = canvas.getContext('2d');
		ctx.drawImage(bitmap, 0, 0);
		bitmap.close();
		const image = ctx.getImageData(0, 0, canvas.width, canvas.height);
		return { width: image.width, height: image.height, data: Array.from(image.data) };
	}, png.toString('base64')).then((frame) => ({ ...frame, png }));
}

test('three_scene ground is lit and darker under the fox when shadows are on', { timeout: 120_000 }, async () => {
	const h = await startSceneBrowser();
	try {
		const page = await h.browser.newPage({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1 });
		const off = await capture(page, `${h.url}/three-scene/?count=1&shadows=0`);
		const on = await capture(page, `${h.url}/three-scene/?count=1&shadows=1`);
		mkdirSync(screenshotDir, { recursive: true });
		writeFileSync(join(screenshotDir, 'three-scene-shadows-off.png'), off.png);
		writeFileSync(join(screenshotDir, 'three-scene-shadows-on.png'), on.png);
		const stats = measure(off, on);
		console.log('shadow check', stats);
		assert.ok(stats.foxCount > 200, `fox is missing from the frozen frame: ${JSON.stringify(stats)}`);
		assert.ok(stats.ground > 8_000, `ground pixels match the sky ${stats.sky}: ${JSON.stringify(stats)}`);
		assert.ok(dist(stats.floorSample, stats.sky) > 36, `floor sample ${stats.floorSample} matches sky ${stats.sky}`);
		assert.ok(stats.under > 40, `no ground under the fox: ${JSON.stringify(stats)}`);
		assert.ok(stats.far > 40, `no distant ground: ${JSON.stringify(stats)}`);
		assert.ok(stats.darkened > 40, `contact shadow missing: ${JSON.stringify(stats)}`);
		assert.ok(stats.underOn + 8 < stats.underOff, `contact shadow missing: ${JSON.stringify(stats)}`);
		assert.ok(Math.abs(stats.farOn - stats.farOff) < 8, `distant ground changed: ${JSON.stringify(stats)}`);
		await page.close();
	} finally {
		await h.stop();
	}
});
