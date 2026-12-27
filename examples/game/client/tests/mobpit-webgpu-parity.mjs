/** Repeatable Babylon vs Three/WebGPU comparison on the same seed, camera, viewport and inputs. */
import assert from 'node:assert/strict';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { sleep } from './helpers/demo-server.mjs';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const screenshotDir = process.env.MOBPIT_WEBGPU_SCREENSHOTS;
const VIEW = { alpha: -Math.PI / 2, beta: 0.95, radius: 20 };
const SHALLOW = { alpha: -Math.PI / 2, beta: 1.4, radius: 18 };
const ZONE = 'pit.0.0';
const GESTURE = [
	{ x: 640, y: 350 },
	{ x: 740, y: 390 }
];

async function imageDifference(page, captures) {
	return page.evaluate(
		async (images) => {
			const pixels = await Promise.all(
				images.map(async (image) => {
					const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${image}`)).blob());
					const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
					const context = canvas.getContext('2d');
					context.drawImage(bitmap, 0, 0);
					bitmap.close();
					return context.getImageData(0, 0, canvas.width, canvas.height).data;
				})
			);
			let total = 0;
			for (let i = 0; i < pixels[0].length; i += 4) {
				for (let channel = 0; channel < 3; channel++) total += Math.abs(pixels[0][i + channel] - pixels[1][i + channel]);
			}
			return total / ((pixels[0].length / 4) * 3);
		},
		captures.map((capture) => capture.toString('base64'))
	);
}

async function deviceReport(page, webgpu) {
	return page.evaluate(async (gpu) => {
		const adapter = gpu ? await navigator.gpu?.requestAdapter() : null;
		const info = adapter?.info ?? (adapter?.requestAdapterInfo ? await adapter.requestAdapterInfo() : null);
		return {
			backend: gpu ? window.mobpit.renderer.info() : 'babylon-webgl',
			adapter: info
				? { vendor: info.vendor, architecture: info.architecture, device: info.device, description: info.description }
				: null,
			userAgent: navigator.userAgent
		};
	}, webgpu);
}

async function freeze(tab, pose) {
	await tab.page.evaluate((fixedPose) => {
		const g = window.mobpit;
		const mine = g.client.render().find((e) => e.predicted);
		const fixed = { ...mine, fields: { ...mine.fields, ...fixedPose, face: 0, hp: 100, dead: false, swing: 0 } };
		g.client.render = () => [fixed];
		const world = g.pit.world.bind(g.pit);
		g.pit.world = () => ({ ...world(), weather: 1 });
	}, pose);
	await tab.page.addStyleTag({ content: 'body > :not(.stage), .labels { visibility: hidden !important; }' });
}

async function pinCamera(tab, camera) {
	await tab.page.evaluate((view) => window.mobpit.setCamera(view.alpha, view.beta, view.radius), camera);
}

async function replayGesture(tab) {
	const { page } = tab;
	await page.bringToFront();
	await page.mouse.move(GESTURE[0].x, GESTURE[0].y);
	await page.mouse.down();
	await page.mouse.move(GESTURE[1].x, GESTURE[1].y, { steps: 12 });
	await page.mouse.up();
	await page.waitForTimeout(1300);
	return page.evaluate(() => window.mobpit.cameraState());
}

async function capturePair(tabs, name) {
	const captures = await Promise.all(tabs.map(({ page }) => page.screenshot()));
	if (screenshotDir) {
		mkdirSync(screenshotDir, { recursive: true });
		captures.forEach((capture, i) => writeFileSync(join(screenshotDir, `${name}-${i === 0 ? 'babylon' : 'webgpu'}.png`), capture));
	}
	return captures;
}

test('Babylon and WebGPU match on seed, camera, floors, corners, crossing and remount', { timeout: 300_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const tabs = await Promise.all([openPit(h, 'babylon', 'ParityBabylon', ZONE), openPit(h, 'webgpu', 'ParityGpu', ZONE)]);
		const seeds = await Promise.all(tabs.map(({ page }) => page.evaluate(() => window.mobpit.pit.hello().seed)));
		assert.equal(seeds[0], seeds[1], 'same world seed');
		const devices = [await deviceReport(tabs[0].page, false), await deviceReport(tabs[1].page, true)];
		console.log('parity devices', JSON.stringify(devices));
		assert.match(devices[1].backend, /three-rs-wasm/);

		for (const tab of tabs) {
			await freeze(tab, { x: 4.5, y: 4.5, z: 0 });
			await pinCamera(tab, VIEW);
		}
		await sleep(800);
		let captures = await capturePair(tabs, 'floors-join');
		let error = await imageDifference(tabs[0].page, captures);
		console.log('connected floors mean RGB error', error.toFixed(2));
		const capture = await tabs[1].page.evaluate(async () => {
			// Copy before the browser presents the swapchain. Compare both
			// images here to avoid sending millions of JS numbers to Node.
			const { renderer } = window.mobpit;
			const canvas = document.querySelector('#stage');
			const { width, height } = canvas;
			const context = new OffscreenCanvas(width, height).getContext('2d');
			renderer.render(0);
			context.drawImage(canvas, 0, 0);
			const bytes = await renderer.readback();
			const header = new DataView(bytes.buffer, bytes.byteOffset, 8);
			const pixels = context.getImageData(0, 0, width, height).data;
			let total = 0;
			let lit = 0;
			for (let i = 0; i < pixels.length; i += 4) {
				if (pixels[i] | pixels[i + 1] | pixels[i + 2]) lit++;
				for (let c = 0; c < 3; c++) total += Math.abs(pixels[i + c] - bytes[8 + i + c]);
			}
			return {
				expected: [width, height, pixels.length + 8],
				actual: [header.getUint32(0, true), header.getUint32(4, true), bytes.length],
				lit, error: total / (width * height * 3)
			};
		});
		assert.deepEqual(capture.actual, capture.expected);
		assert.ok(capture.lit > 0 && capture.error < 1, `readback mean RGB error ${capture.error}`);
		const floorError = error;

		for (const tab of tabs) {
			await freeze(tab, { x: 16.5, y: 16.5, z: 0 });
			await pinCamera(tab, VIEW);
		}
		await sleep(800);
		captures = await capturePair(tabs, 'outside-corner');
		error = await imageDifference(tabs[0].page, captures);
		console.log('outside wall corner mean RGB error', error.toFixed(2));
		const cornerError = error;

		const moving = [];
		for (const tab of tabs) {
			await freeze(tab, { x: 4.5, y: 4.5, z: 0 });
			await pinCamera(tab, SHALLOW);
		}
		// The previous pose was 17 m away in the corner. Let the 120 ms
		// camera follow settle before measuring the six 35 cm moves below.
		// Otherwise the first delta measures the teleport past a pillar.
		await sleep(1200);
		for (let frame = 0; frame < 6; frame++) {
			for (const tab of tabs) {
				await freeze(tab, { x: 4.5 + frame * 0.35, y: 4.5, z: 0 });
				await pinCamera(tab, SHALLOW);
			}
			await sleep(120);
			const pair = await capturePair(tabs, `shallow-move-${frame}`);
			moving.push(pair);
		}
		const flicker = [];
		for (let i = 1; i < moving.length; i++) {
			flicker.push(await imageDifference(tabs[1].page, [moving[i - 1][1], moving[i][1]]));
		}
		const median = [...flicker].sort((a, b) => a - b)[Math.floor(flicker.length / 2)];
		const peak = Math.max(...flicker);
		console.log('shallow moving frame deltas', { flicker, median, peak });
		const flickerPeak = peak;
		const flickerMedian = median;

		for (const tab of tabs) await pinCamera(tab, VIEW);
		const before = await Promise.all(tabs.map((tab) => tab.page.evaluate(() => window.mobpit.cameraState())));
		const after = await Promise.all(tabs.map((tab) => replayGesture(tab)));
		const deltas = after.map((state, i) => [state[0] - before[i][0], state[1] - before[i][1], state[2] - before[i][2]]);
		console.log('recorded orbit deltas', deltas);
		assert.ok(Math.abs(deltas[0][0] - deltas[1][0]) < 0.15, 'orbit yaw');
		assert.ok(Math.abs(deltas[0][1] - deltas[1][1]) < 0.1, 'orbit pitch');

		const gpu = tabs[1];
		await gpu.page.evaluate(() => window.mobpit.remountRenderer());
		await gpu.page.waitForTimeout(400);
		await pinCamera(gpu, VIEW);
		const remountBefore = await gpu.page.evaluate(() => window.mobpit.cameraState());
		const remountAfter = await replayGesture(gpu);
		const remountDelta = remountAfter[0] - remountBefore[0];
		console.log('remount orbit yaw', { first: deltas[1][0], remount: remountDelta });
		assert.ok(Math.abs(remountDelta - deltas[1][0]) < 0.08, 'one orbit response after remount');

		await Promise.all(tabs.map(({ page }) => page.close()));

		const walker = await openPit(h, 'webgpu', 'ParityWalk', 'pit.23.-6');
		const pos = () =>
			walker.page.evaluate(() => {
				const p = window.mobpit.pit;
				const me = p.me();
				return { x: me?.fields.x, y: me?.fields.y, zone: p.room() };
			});
		const align = Date.now() + 10_000;
		while (Math.abs((await pos()).y) > 0.55 && Date.now() < align) {
			const current = await pos();
			const key = current.y > 0 ? 'KeyS' : 'KeyW';
			await walker.page.keyboard.down(key);
			await walker.page.waitForTimeout(100);
			await walker.page.keyboard.up(key);
		}
		const startZone = (await pos()).zone;
		await walker.page.keyboard.down('KeyD');
		const crossed = Date.now() + 30_000;
		while ((await pos()).zone === startZone && Date.now() < crossed) {
			await walker.page.waitForTimeout(200);
		}
		await walker.page.keyboard.up('KeyD');
		const away = await pos();
		assert.notEqual(away.zone, startZone, `crossed out of ${startZone}`);
		await pinCamera(walker, VIEW);
		if (screenshotDir) {
			mkdirSync(screenshotDir, { recursive: true });
			writeFileSync(join(screenshotDir, 'webgpu-crossing.png'), await walker.page.screenshot());
		}
		await walker.page.keyboard.down('KeyA');
		const rejoined = Date.now() + 30_000;
		while ((await pos()).zone !== startZone && Date.now() < rejoined) {
			await walker.page.waitForTimeout(200);
		}
		await walker.page.keyboard.up('KeyA');
		assert.equal((await pos()).zone, startZone, 'rejoined the start room');
		await pinCamera(walker, VIEW);
		if (screenshotDir) writeFileSync(join(screenshotDir, 'webgpu-rejoin.png'), await walker.page.screenshot());
		assert.deepEqual(walker.errors, []);
		await walker.page.close();
		assert.ok(floorError < 8, `connected floors: ${floorError.toFixed(2)}`);
		assert.ok(cornerError < 8, `outside wall corner: ${cornerError.toFixed(2)}`);
		assert.ok(flickerPeak < flickerMedian * 3 + 4, `depth flicker peak ${flickerPeak.toFixed(2)} vs median ${flickerMedian.toFixed(2)}`);
	} finally {
		await h.stop();
	}
});
