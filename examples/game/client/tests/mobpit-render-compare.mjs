/**
 * Run deterministic views without a gateway. Pass a directory containing a
 * second build via MOBPIT_BASE_RENDERER to compare both in the same browser.
 * Optional files include rendered pixels from the retained frame, unaffected
 * by UI panels, CSS scaling or the canvas compositor.
 */
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { webGpuArgs } from './helpers/webgpu-launch.mjs';
import { scenes } from '../src/mobpit/replay-scenes.ts';

const output = process.env.MOBPIT_RENDER_REPORT;
const baseline = process.env.MOBPIT_BASE_RENDERER;
const candidate = process.env.MOBPIT_RENDERER;
const builds = baseline ? ['before', 'after'] : ['after'];
// Alternate order to avoid systematically warming the GPU for one build.
const rounds = Number(process.env.MOBPIT_RENDER_ROUNDS ?? 1);
assert.ok(Number.isSafeInteger(rounds) && rounds >= 1 && rounds <= 30);
const schedule = Array.from({ length: rounds }, (_, i) =>
	(i % 2 ? [...builds].reverse() : builds).map(build => ({ build, round: i + 1 }))).flat();
const selected = process.argv.slice(2);
const names = selected.length ? selected : Object.keys(scenes);
for (const name of names) assert.ok(Object.hasOwn(scenes, name), name);
if (output) await mkdir(output, { recursive: true });
process.env.GAME_CODEGEN = 'external';
const vite = await createServer({ server: { host: '127.0.0.1', port: 0, strictPort: false, watch: null }, logLevel: 'warn',
	optimizeDeps: { entries: ['mobpit/replay/index.html'] } });
let browser;
try {
	await vite.listen();
	browser = await chromium.launch({
		channel: 'chromium', headless: true, executablePath: process.env.MOBPIT_CHROMIUM,
		args: webGpuArgs(process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1')
	});
	for (const name of names) {
		for (const { build, round } of schedule) {
			const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
			page.setDefaultTimeout(120_000);
			const errors = [];
			page.on('pageerror', error => {
				errors.push(error.message);
				console.error(name, build, error.message);
			});
			page.on('requestfailed', request => console.warn(request.url().slice(0, 140), request.failure()?.errorText));
			page.on('crash', () => console.error(name, build, 'page crashed'));
			page.on('console', msg => { if (msg.type() === 'error' || msg.text().startsWith('[replay]')) console.error(msg.text().slice(0, 900)); });
			const renderer = build === 'before' ? baseline : candidate;
			if (renderer) {
				// The reference clips have no pending pointer input. Older
				// builds expose the same lens angles in orbit coordinates.
				const js = await readFile(resolve(renderer, 'mobpit_renderer.js'), 'utf8');
				const compat = `
if (!PitRenderer.prototype.restoreCamera) {
	PitRenderer.prototype.restoreCamera = function ([yaw, pitch, distance, , , , lookYaw, lookPitch]) {
		if (this.view() === 'first') {
			this.look((this.aimYaw() - lookYaw) / 0.0025, (this.aimPitch() - lookPitch) / 0.0025);
			return;
		}
		this.setCamera(yaw - Math.PI / 2, Math.PI / 2 - pitch, distance);
	};
}`;
				await page.route('**/mobpit_renderer.js', route =>
					route.fulfill({ body: js + compat, contentType: 'application/javascript' }));
				await page.route('**/mobpit_renderer_bg.wasm', route =>
					route.fulfill({ path: resolve(renderer, 'mobpit_renderer_bg.wasm'), contentType: 'application/wasm' }));
			}
			await page.addInitScript(() => {
				window.draws = [];
				const startTime = performance.now();
				const report = () => {
					const seconds = Math.round((performance.now() - startTime) / 1000);
					const status = document.getElementById('status');
					const frame = document.getElementById('position');
					console.info('[replay]', location.search, seconds + ' s', status?.hidden ? frame?.textContent : status?.textContent);
				};
				setInterval(report, 30_000);
				const native = requestAnimationFrame.bind(window);
				window.requestAnimationFrame = fn => native(t => {
					const progress = document.querySelector('progress');
					const last = progress?.value;
					const start = performance.now();
					fn(t);
					if (progress && progress.value > last) {
						window.draws.push({ at: t, cpu: performance.now() - start });
					}
				});
			});
			const query = new URLSearchParams(process.env.MOBPIT_RENDER_QUERY);
			query.set('scene', name);
			query.set('benchmark', '1');
			const url = new URL('mobpit/replay/?' + query, vite.resolvedUrls.local[0]);
			await page.goto(url.href, { waitUntil: 'domcontentloaded' });
			await page.waitForFunction(() => {
				const progress = document.querySelector('progress');
				const status = document.getElementById('status');
				return progress.value === progress.max || (!status.hidden && !status.textContent.startsWith('Preparing'));
			}, undefined, { timeout: 420_000 });
			assert.deepEqual(errors, []);
			await page.waitForFunction(() => !window.replay?.graphics().inFlight, undefined, { timeout: 60_000 });
			const stats = await page.evaluate(async () => {
				const status = document.getElementById('status');
				if (!status.hidden) throw new Error(status.textContent);
				const canvas = document.querySelector('canvas');
				const device = canvas.getContext('webgpu').getConfiguration().device;
				await device.queue.onSubmittedWorkDone();
				const { vendor, architecture, isFallbackAdapter } = device.adapterInfo;
				const { frames, ...graphics } = window.replay.graphics();
				const scored = (frames ?? []).filter(f => f.id > 60);
				const rows = window.draws.slice(60);
				const sorted = a => a.sort((a,b) => a - b);
				const describe = a => {
					sorted(a);
					return [0.5, 0.95, 0.99].map(p => Number(a[Math.ceil(a.length * p) - 1]?.toFixed(2)));
				};
				return {
					vendor, architecture, isFallbackAdapter, width: canvas.width, height: canvas.height,
					frames: window.draws.length, graphics,
					measured: scored.length,
					gpuPassMs: describe(scored.flatMap(f => f.passMs ?? [])),
					gpuMovingMs: describe(scored.filter(f => f.id <= 210).flatMap(f => f.passMs ?? [])),
					gpuHoldMs: describe(scored.filter(f => f.id > 210).flatMap(f => f.passMs ?? [])),
					sample: frames?.at(-1)?.passes.map(p => [p.name, p.ms, p.coveredMs]),
					intervalMs: describe(rows.slice(1).map((r,i) => r.at - rows[i].at)),
					cpuMs: describe(rows.map(r => r.cpu)),
					passMs: document.getElementById('time').textContent,
					passes: [...document.querySelectorAll('#passes div')].map(row => [row.firstChild.textContent, row.lastChild.textContent])
				};
			});
			assert.ok(stats.frames === 240 && stats.width > 0 && stats.height > 0);
			if (stats.graphics.timestamps) {
				// Setup can exceed 256 passes during streaming. Require every
				// scored frame, including the expensive ones, in both builds.
				assert.equal(stats.measured, 180,
					name + ' ' + build + ' missing scored GPU samples (' + stats.graphics.dropped + ' dropped total)');
			}
			if (process.env.MOBPIT_WEBGPU_SWIFTSHADER !== '1') assert.ok(!stats.isFallbackAdapter, 'hardware WebGPU required');
			const report = { name, build, round, settings: Object.fromEntries(query), ...stats };
			console.log(JSON.stringify({ ...report, sample: undefined }));
			if (output) {
				const prefix = resolve(output, name + '-' + build + (rounds > 1 ? '-' + round : ''));
				await writeFile(prefix + '.json', JSON.stringify(report, null, 2));
				if (process.env.MOBPIT_RENDER_VIEWER === '1') await page.screenshot({ path: prefix + '-viewer.png' });
				const download = page.waitForEvent('download');
				await page.locator('#save').click();
				await (await download).saveAs(prefix + '.png');
			}
			await page.close();
		}
	}
} finally {
	await browser?.close();
	await vite.close();
}
