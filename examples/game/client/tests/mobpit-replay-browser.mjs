/** Round trip a real predicted game view through the offline player. */
import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import test from 'node:test';
import { recordingFromJson } from '../src/mobpit/render-recording.ts';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const output = process.env.MOBPIT_RENDER_REPORT;
const software = process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1';

async function download(page, label) {
	const [transfer] = await Promise.all([
		page.waitForEvent('download'), page.getByRole('button', { name: label }).click()
	]);
	const chunks = [];
	for await (const chunk of await transfer.createReadStream()) chunks.push(chunk);
	return Buffer.concat(chunks);
}

// Compare the retained colour target at the instant of export, with no HUD,
// at a scale that tolerates individual leaves or asynchronous LOD changes.
async function picture(page, png) {
	return page.evaluate(async encoded => {
		let frame;
		if (encoded) {
			const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
			frame = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
		} else {
			const bytes = await window.liveFrame;
			const header = new DataView(bytes.buffer, bytes.byteOffset);
			const width = header.getUint32(0, true), height = header.getUint32(4, true);
			frame = await createImageBitmap(new ImageData(new Uint8ClampedArray(bytes.subarray(8)), width, height));
		}
		const ctx = new OffscreenCanvas(32, 20).getContext('2d');
		ctx.imageSmoothingQuality = 'high';
		ctx.drawImage(frame, 0, 0, 32, 20);
		const rgb = Array.from(ctx.getImageData(0, 0, 32, 20).data).filter((_, i) => i % 4 !== 3);
		const size = [frame.width, frame.height];
		frame.close();
		return { size, rgb };
	}, png?.toString('base64'));
}

async function ready(page, position) {
	await page.waitForFunction(position => {
		const status = document.getElementById('status');
		return (status.hidden && !document.getElementById('restart').disabled &&
			document.getElementById('play').textContent === 'Play' &&
			document.querySelector('progress').value === position) ||
			(!status.hidden && !status.textContent.startsWith('Preparing'));
	}, position);
	const status = page.locator('#status');
	assert.equal(await status.isHidden(), true, await status.textContent());
}

test('a live meadow capture replays locally, steps, switches output and saves retained pixels',
	{ timeout: 720_000 }, async () => {
	const h = await startBrowserPit();
	try {
		if (output) await mkdir(output, { recursive: true });
		const { page, errors } = await openPit(h, 'webgpu', 'ReplayViewer', 'pit.2.-7',
			{ world: 'habitats', grass: 'lush', camera: 'close', profile: 'gpu', record: '1' },
			p => p.setDefaultTimeout(210_000),
			{ viewport: { width: 1024, height: 640 }, deviceScaleFactor: software ? 0.25 : 1 });
		await page.waitForFunction(() => {
			const api = window.mobpit;
			const stats = api.graphics();
			return stats?.capture?.reason || (api.pit.arrival.snapshot()?.status === 'playable' &&
				stats.capture.frames > 3 && stats.costs.samples > 0 && api.renderer.grassStats()[4] > 0);
		});
		const result = await page.evaluate(() => {
			const api = window.mobpit;
			const { capture, costs, film, visibility, resources } = api.graphics();
			return { capture, draws: costs.draws, bytes: resources?.uploadedBytes,
				film: [...film], visibility: [...visibility], grass: [...api.renderer.grassStats()],
				info: api.renderer.info(), status: api.pit.arrival.snapshot()?.status };
		});
		console.log('meadow capture', result);
		assert.equal(result.capture.reason, undefined);
		assert.equal(result.status, 'playable');
		assert.match(result.info, /three-rs-wasm.*WebGPU/i);
		assert.ok(result.draws > 0 && result.bytes > 0 && result.grass[4] > 0);
		assert.ok(result.film[7] > 0 && result.visibility[1] > 0);
		if (output) {
			await page.locator('.render-inspector summary').click();
			await page.locator('.pit-arrival').waitFor({ state: 'detached' });
			await page.screenshot({ path: join(output, 'live-meadow.png') });
			await page.locator('.render-inspector summary').click();
		}
		// Change the aspect ratio and wait for a submitted frame. The
		// replay must keep odd dimensions even on a different display density.
		await page.setViewportSize({ width: 919, height: 561 });
		await page.waitForFunction(() => {
			const frames = window.mobpit.recording().frames;
			return frames.some(frame => frame.size?.[0] === 919 && frame.size?.[1] === 561);
		});
		await page.locator('.render-inspector button').evaluate(button => {
			button.addEventListener('click', () => {
				window.liveFrame = window.mobpit.renderer.readback();
			}, { capture: true, once: true });
		});
		const data = await download(page, 'Export view');
		const original = await picture(page);
		if (software) assert.equal(result.film[3], 0);
		const take = recordingFromJson(data.toString());
		assert.ok(take.frames.length >= result.capture.frames && take.avatars !== undefined);
		const names = new Set(take.frames.flatMap(frame => frame.commands.map(command => command[0])));
		for (const name of ['setFocus', 'setFollow', 'setGrass', 'pitStepEarth', 'sync']) assert.ok(names.has(name), name);
		assert.doesNotMatch(data.toString(), /"(?:(?:access|refresh)[_-]?)?token"|"ticket"|"authorization"|bearer /i);
		await page.close();

		// A new browser context has no page state, cookies or local credentials.
		const player = await h.browser.newPage({ viewport: { width: 1280, height: 820 }, deviceScaleFactor: 2 });
		player.setDefaultTimeout(210_000);
		player.on('pageerror', error => errors.push(error.message));
		player.on('request', request => {
			const path = new URL(request.url()).pathname;
			if (/^\/(?:api|zones|auth|account|graphql)(?:\/|$)/.test(path)) errors.push(path);
		});
		player.on('websocket', socket => {
			if (!socket.url().includes('?token=')) errors.push(new URL(socket.url()).pathname);
		});
		// Exercise back navigation after the first configure but before
		// mount resolves. The abandoned device must retire before playback.
		await player.addInitScript(() => {
			const original = GPUCanvasContext.prototype.configure;
			GPUCanvasContext.prototype.configure = function (descriptor) {
				original.call(this, descriptor);
				if (this.canvas.id !== 'stage') return;
				GPUCanvasContext.prototype.configure = original;
				void descriptor.device.lost.then(loss => { window.firstDeviceLoss = loss.reason; });
				queueMicrotask(() => {
					for (const type of ['pagehide', 'pageshow']) {
						window.dispatchEvent(new PageTransitionEvent(type, { persisted: true }));
					}
				});
			};
		});
		await player.goto(h.url + '/mobpit/replay/?scene=doorway&paused');
		await ready(player, 1);
		await player.waitForFunction(() => window.firstDeviceLoss === 'destroyed');
		await player.locator('#file').setInputFiles({ name: 'play.view.json', mimeType: 'application/json', buffer: data });
		await ready(player, 1);
		assert.equal(await player.locator('#scene').inputValue(), '');
		await player.locator('#step').click();
		await ready(player, 2);
		// Browser history can retain the document while releasing its GPU.
		await player.evaluate(() => {
			for (const type of ['pagehide', 'pageshow']) {
				window.dispatchEvent(new PageTransitionEvent(type, { persisted: true }));
			}
		});
		await ready(player, 2);
		assert.equal(await player.locator('#scene').inputValue(), '');
		await player.locator('#play').click();
		await ready(player, take.frames.length);
		const geometry = await player.evaluate(() => window.replay.graphics().work);
		console.log('average triangles', { direct: geometry.directTriangles, indirect: geometry.indirectTriangles });
		assert.ok(geometry.directTriangles > 0 && geometry.indirectTriangles > 0);
		await player.getByRole('button', { name: 'Counters' }).click();
		await player.locator('#counters').getByText('Geometry', { exact: true }).waitFor();
		assert.ok(await player.locator('#passes').isHidden());
		assert.equal(await player.locator('progress').evaluate(p => p.value), take.frames.length);
		if (output) await player.screenshot({ path: join(output, 'replay-counters.png') });
		await player.getByRole('button', { name: 'GPU passes' }).click();
		await player.locator('#passes').waitFor();
		const png = await download(player, 'Save frame as PNG');
		assert.equal(png.subarray(1, 4).toString(), 'PNG');
		const replay = await picture(player, png);
		assert.deepEqual(replay.size, original.size);
		const error = original.rgb.map((v, i) => Math.abs(v - replay.rgb[i])).sort((a, b) => a - b);
		const mean = error.reduce((sum, e) => sum + e, 0) / error.length;
		const p95 = error[Math.floor(error.length * 0.95)];
		console.log('live vs replay · 32×20 RGB', { frames: take.frames.length, mean, p95 });
		assert.ok(mean < 5 && p95 < 20, 'retained frame should reproduce the live scene');
		if (output) await player.screenshot({ path: join(output, 'replay-meadow.png') });

		// A paused inspection starts with clean history and holds the same frame.
		await player.locator('#inspect').selectOption('normals');
		await ready(player, take.frames.length);
		const inspected = await player.evaluate(() => window.replay.graphics().film);
		assert.equal(inspected[12], 2);
		assert.equal(inspected[13], 0);
		await player.setViewportSize({ width: 385, height: 780 });
		assert.ok(await player.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
		if (output) await player.screenshot({ path: join(output, 'replay-narrow.png'), fullPage: true });
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
