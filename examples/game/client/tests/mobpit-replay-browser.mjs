/** Round trip a real predicted game view through the offline player. */
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { pathToFileURL } from 'node:url';
import { chromium } from 'playwright';
import { writeComparison } from './helpers/render-report.mjs';
import { compareFrames } from './helpers/render-pixels.mjs';
import { recordingFromJson } from '../src/mobpit/render-recording.ts';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const output = process.env.MOBPIT_RENDER_REPORT;
const software = process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1';

test('a local comparison link restores the selected picture and timing sample', async t => {
	const dir = await mkdtemp(join(tmpdir(), 'render-comparison-'));
	t.after(() => rm(dir, { recursive: true, force: true }));
	const browser = await chromium.launch({
		channel: 'chromium', headless: true, executablePath: process.env.MOBPIT_CHROMIUM, args: ['--disable-gpu']
	});
	t.after(() => browser.close());
	const page = await browser.newPage();
	const errors = [];
	page.on('pageerror', error => errors.push(error.message));
	const png = await page.screenshot({ clip: { x: 0, y: 0, width: 2, height: 2 } });
	for (const suffix of ['.png', '-moving.png']) await writeFile(join(dir, 'fixture' + suffix), png);
	const reports = [];
	for (const name of ['market', 'flight']) for (const round of [1, 2]) for (const build of ['before', 'after']) {
		reports.push({
			name, round, build, file: 'fixture', label: 'Untrusted </script> label', inputs: name, frames: 240, moving: 225,
			cpuMs: [2, 2], cpuSamples: Array(30).fill(2), queueMs: [7, 7], queueSamples: Array(30).fill(7), intervalMs: [16, 17],
			graphics: { film: [], lights: [], temporal: [] }
		});
	}
	await writeComparison(dir, reports);
	const url = pathToFileURL(join(dir, 'index.html')).href;
	await page.goto(url);
	await page.getByRole('navigation').getByText('Flight').click();
	await page.locator('#round').selectOption('2');
	await page.locator('#frame').selectOption('240');
	await page.locator('#metric').selectOption('queueSamples');
	await page.locator('#sample').fill('233');
	const link = page.url();
	assert.ok(link.startsWith(url + '#scene=flight&'), link);
	assert.equal(new URLSearchParams(new URL(link).hash.slice(1)).get('sample'), '233', link);
	await page.goto('about:blank');
	await page.goto(link);
	assert.deepEqual(errors, []);
	assert.equal(await page.locator('nav [aria-current="true"]').textContent(), 'Flight');
	assert.equal(await page.locator('#round').inputValue(), '2');
	assert.equal(await page.locator('#frame').inputValue(), '240');
	assert.equal(await page.locator('#metric').inputValue(), 'queueSamples');
	assert.match(await page.locator('#sample').getAttribute('aria-valuetext'), /Frame 233 .*Before 7.00 ms/);
	assert.equal(await page.locator('#title').textContent(), reports[0].label);

	// Old links to removed rounds and unsupported metrics have safe defaults.
	await page.goto(url + '#scene=missing&round=3&sample=99999&metric=gpuMs');
	await page.waitForFunction(() => document.getElementById('round').value === '1');
	assert.equal(await page.locator('#metric').inputValue(), 'cpuSamples');
	assert.equal(await page.locator('#sample').inputValue(), '225');
	assert.deepEqual(errors, []);
});

async function download(page, label) {
	const [transfer] = await Promise.all([
		page.waitForEvent('download'), page.getByRole('button', { name: label }).click()
	]);
	const chunks = [];
	for await (const chunk of await transfer.createReadStream()) chunks.push(chunk);
	return Buffer.concat(chunks);
}

// No HUD. Preserve the full retained target at the instant of export.
async function picture(page) {
	const png = await page.evaluate(async () => {
		const bytes = await window.liveFrame;
		const header = new DataView(bytes.buffer, bytes.byteOffset);
		const canvas = document.createElement('canvas');
		canvas.width = header.getUint32(0, true);
		canvas.height = header.getUint32(4, true);
		const image = new ImageData(new Uint8ClampedArray(bytes.subarray(8)), canvas.width, canvas.height);
		canvas.getContext('2d').putImageData(image, 0, 0);
		return canvas.toDataURL().split(',')[1];
	});
	return Buffer.from(png, 'base64');
}

async function ready(page, position) {
	await page.waitForFunction(position => {
		const status = document.getElementById('status');
		return (status.hidden && !document.getElementById('restart').disabled &&
			document.getElementById('play').textContent === 'Play' &&
			Number(document.getElementById('position').dataset.frame) === position) ||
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
		const inspector = await page.evaluate(() => {
			const panel = document.querySelector('details.render-inspector');
			const box = panel.getBoundingClientRect();
			const save = panel.querySelector('button').getBoundingClientRect();
			const hits = ['.pit-rooms canvas', '.pit-xp', '.vr-launch', '.fp-launch'].filter(selector => {
				const b = document.querySelector(selector)?.getBoundingClientRect();
				return b?.width && b.height && b.right > box.left && box.right > b.left &&
					b.bottom > box.top && box.bottom > b.top;
			});
			return { hits, visible: panel.open && save.width > 0 && save.top >= box.top && save.bottom <= box.bottom };
		});
		assert.deepEqual(inspector, { hits: [], visible: true }, 'HUD controls and Export view stay accessible');
		if (output) {
			await page.locator('.render-inspector summary').click();
			await page.locator('.pit-arrival').waitFor({ state: 'detached' });
			await page.screenshot({ path: join(output, 'live-meadow.png') });
			await page.locator('.render-inspector summary').click();
		}
		// A worker can deliver a close mesh between submissions. Record
		// the first sync allowed to use it, independently of playback speed.
		const dog = 1 << (3 - 1);
		if (!software) {
			await page.evaluate(() => window.mobpit.renderer.prepareCompanion(3));
			await page.waitForFunction(bit => !!(window.mobpit.renderer.companionReady() & bit), dog);
		}
		// Change the aspect ratio and wait for a submitted frame. The
		// replay must keep odd dimensions even on a different display density.
		await page.setViewportSize({ width: 919, height: 561 });
		await page.waitForFunction(() => {
			const frames = window.mobpit.recording().frames;
			return frames.some(frame => frame.size?.[0] === 919 && frame.size?.[1] === 561);
		});
		if (!software) {
			// Give exported hardware takes a complete 180-frame score window
			// after warm-up, even on a machine with a slow screen refresh.
			await page.waitForFunction(min => {
				const capture = window.mobpit.graphics().capture;
				return capture.frames >= min || !!capture.reason;
			}, output ? 240 : 41);
		}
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
		if (!software) {
			const masks = take.frames.flatMap(f => f.commands.filter(c => c[0] === 'setCompanionReady').map(c => c[1]));
			assert.ok(masks.length > 1 && !(masks[0] & dog) && masks.at(-1) & dog);
		}
		const names = new Set(take.frames.flatMap(frame => frame.commands.map(command => command[0])));
		for (const name of ['setFocus', 'setFollow', 'setGrass', 'pitStepEarth', 'sync']) assert.ok(names.has(name), name);
		assert.doesNotMatch(data.toString(), /"(?:(?:access|refresh)[_-]?)?token"|"ticket"|"authorization"|bearer /i);
		// Local synthetic session only. Never include the take in a timing report.
		if (output) await writeFile(join(output, 'meadow.view.json'), data, { mode: 0o600 });
		await page.close();

		// A new browser context has no page state, cookies or local credentials.
		const player = await h.browser.newPage({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 2 });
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
			// Let the subsequent deep-link reload open normally.
			if (new URLSearchParams(location.search).has('frame') || location.search.includes('benchmark')) return;
			// Exercise the page fallback (and its owned device) on the first visit.
			// The deep link below uses a transferred canvas on the same browser.
			HTMLCanvasElement.prototype.transferControlToOffscreen = undefined;
			const fetchModel = window.fetch;
			window.fetch = function (input, ...args) {
				if (String(input).includes('/mobpit-renderer/vesper/')) {
					window.startedWardrobe = true;
					window.fetch = fetchModel;
				}
				return fetchModel.call(this, input, ...args);
			};
			const original = GPUCanvasContext.prototype.configure;
			GPUCanvasContext.prototype.configure = function (descriptor) {
				original.call(this, descriptor);
				if (this.canvas.id !== 'stage') return;
				GPUCanvasContext.prototype.configure = original;
				window.overlap = window.startedWardrobe === true;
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
		assert.equal(await player.locator('#stage').getAttribute('data-renderer'), 'page');
		await player.waitForFunction(() => window.firstDeviceLoss === 'destroyed');
		assert.ok(await player.evaluate(() => window.overlap), 'wardrobe fetch started during the abandoned mount');
		const timeline = player.getByRole('slider', { name: 'Seek to frame' });
		await timeline.press('ArrowRight');
		await ready(player, 2);
		assert.equal(new URL(player.url()).searchParams.get('frame'), '2');
		await player.reload();
		await ready(player, 2);
		assert.equal(await player.locator('#stage').getAttribute('data-renderer'), 'worker');
		// The page no longer owns a context that can block its UI during GPU uploads.
		await assert.rejects(player.locator('#stage').evaluate(canvas => canvas.getContext('webgpu')), /InvalidStateError|transferred/i);
		await timeline.press('Home');
		await ready(player, 1);
		await player.locator('#file').setInputFiles({ name: 'play.view.json', mimeType: 'application/json', buffer: data });
		await ready(player, 1);
		assert.equal(await player.locator('#scene').inputValue(), '');
		await player.locator('#step').click();
		await ready(player, 2);
		assert.equal(new URL(player.url()).searchParams.has('frame'), false);
		// Browser history can retain the document while releasing its GPU.
		await player.evaluate(() => {
			for (const type of ['pagehide', 'pageshow']) {
				window.dispatchEvent(new PageTransitionEvent(type, { persisted: true }));
			}
		});
		await ready(player, 2);
		assert.equal(await player.locator('#stage').getAttribute('data-renderer'), 'worker');
		assert.equal(await player.locator('#scene').inputValue(), '');
		await player.locator('#play').click();
		await ready(player, take.frames.length);
		await player.waitForFunction(() => !window.replay.graphics().inFlight);
		const geometry = await player.evaluate(() => window.replay.graphics().work);
		const monitor = await player.locator('#monitor').boundingBox();
		for (const control of ['#transport', '#save']) {
			const box = await player.locator(control).boundingBox();
			assert.ok(box.y >= 0 && box.y + box.height <= 720, control + ' fits alongside the full pass list');
		}
		console.log('average triangles', { direct: geometry.directTriangles, indirect: geometry.indirectTriangles });
		assert.ok(geometry.directTriangles > 0 && geometry.indirectTriangles > 0);
		assert.ok(Math.abs(geometry.triangles - geometry.directTriangles - geometry.indirectTriangles) <= 1);
		await player.getByRole('button', { name: 'Counters' }).click();
		await player.locator('#counters').getByText('Geometry', { exact: true }).waitFor();
		assert.ok(await player.locator('#passes').isHidden());
		assert.deepEqual(await player.locator('#monitor').boundingBox(), monitor);
		assert.equal(await player.locator('#position').evaluate(p => Number(p.dataset.frame)), take.frames.length);
		if (output) await player.screenshot({ path: join(output, 'replay-counters.png') });
		await player.getByRole('button', { name: 'GPU passes' }).click();
		await player.locator('#passes').waitFor();
		assert.equal(await player.locator('#passes > div').count(), geometry.passes.length);
		const png = await download(player, 'Save frame as PNG');
		assert.equal(png.subarray(1, 4).toString(), 'PNG');
		const delta = await compareFrames(player, original, png);
		console.log('live vs replay', { frames: take.frames.length, ...delta });
		if (output) {
			await writeFile(join(output, 'exported-frame.png'), original);
			await writeFile(join(output, 'replayed-frame.png'), png);
		}
		// Allow individual leaves and asynchronous LOD changes while
		// guarding both full-size detail and the overall composition.
		assert.ok(delta.rgb.mean < 8 && delta.rgb.p95 < 30, 'full-size retained frame');
		assert.ok(delta.thumbnail.mean < 5 && delta.thumbnail.p95 < 20, 'coarse scene colours');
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
		// Change sampling in the same task as the seek so no animation
		// frame can finish it first, even for a short software capture.
		await timeline.press('Home');
		await ready(player, 1);
		await timeline.evaluate(slider => {
			slider.valueAsNumber = 3;
			slider.dispatchEvent(new Event('input'));
			slider.dispatchEvent(new Event('change'));
			const sampling = document.getElementById('temporal');
			sampling.value = 'native';
			sampling.dispatchEvent(new Event('change'));
		});
		await ready(player, 3);
		assert.equal(await player.locator('#temporal').inputValue(), 'native');
		if (!software) {
			// A benchmark should never briefly load a reference scene first.
			await player.goto(h.url + '/mobpit/replay/?benchmark=1&paired=1&capture=1&profile=off&end=40');
			await player.waitForFunction(() => !!window.replay);
			assert.equal(await player.evaluate(() => window.replay.draws().length), 0);
			await player.locator('#file').setInputFiles({ name: 'play.view.json', mimeType: 'application/json', buffer: data });
			await ready(player, 10);
			assert.equal(await player.locator('#stage').getAttribute('data-renderer'), 'page');
			assert.equal(await player.evaluate(() => window.replay.graphics().inFlight), 0);
			assert.equal(await player.evaluate(() => JSON.parse(window.replay.reference()).frames.length), 40);
			for (const end of [25, 40]) {
				await player.evaluate(end => window.replay.playTo(end), end);
				await ready(player, end);
				await player.waitForFunction(() => window.replay.draws().every(row => Number.isFinite(row.queue)));
				assert.equal(await player.evaluate(() => window.replay.draws().length), end);
			}
			// A sequence may only export the exact pose that is held. Compare
			// decoded pixels, since different PNG encoders can be lossless.
			await assert.rejects(player.evaluate(() => window.replay.png(39)), /Frame is not ready/);
			const encoded = await player.evaluate(() => window.replay.png(40));
			assert.ok(encoded.startsWith('data:image/png;base64,'));
			const streamed = Buffer.from(encoded.split(',')[1], 'base64');
			const saved = await download(player, 'Save frame as PNG');
			assert.equal((await compareFrames(player, saved, streamed)).rgb.peak, 0);
			assert.equal(await player.evaluate(() => window.replay.draws().length), 40);
		}
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
