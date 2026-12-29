/** Frame times for 1, 20 and 100 animated Foxes, shadows off and on. */
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { fileURLToPath } from 'node:url';
import { webGpuArgs } from './helpers/webgpu-launch.mjs';
import { freePort } from './helpers/celld.mjs';

const CLIENT = fileURLToPath(new URL('../', import.meta.url));
const COUNTS = [1, 20, 100];
const WARMUP_MS = 1500;
const SAMPLE_MS = 2500;

function median(values) {
	const sorted = [...values].sort((a, b) => a - b);
	return sorted[Math.floor(sorted.length / 2)] ?? NaN;
}

function softwareAdapter(adapter) {
	const text = `${adapter?.vendor ?? ''} ${adapter?.architecture ?? ''} ${adapter?.description ?? ''}`.toLowerCase();
	return /swiftshader|llvmpipe|software|microsoft basic/.test(text);
}

async function sample(page, url) {
	await page.goto(url, { waitUntil: 'domcontentloaded' });
	await page.waitForFunction(() => window.threeScene?.renderer?.info, null, { timeout: 30_000 });
	await page.waitForTimeout(WARMUP_MS);
	const report = await page.evaluate(async (sampleMs) => {
		const start = performance.now();
		const times = [];
		let last = start;
		await new Promise((resolve) => {
			const tick = (now) => {
				times.push(now - last);
				last = now;
				if (now - start >= sampleMs) resolve();
				else requestAnimationFrame(tick);
			};
			requestAnimationFrame(tick);
		});
		times.shift();
		return {
			adapter: window.threeScene.adapterName(),
			info: window.threeScene.renderer.info(),
			times
		};
	}, SAMPLE_MS);
	return report;
}

const port = await freePort();
process.env.GAME_CODEGEN = 'external';
const vite = await createServer({
	root: CLIENT,
	server: { host: '127.0.0.1', port, strictPort: true },
	logLevel: 'warn'
});
await vite.listen();

const forceSoftware = process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1' || process.platform === 'linux';
const browser = await chromium.launch({
	headless: process.env.CHARACTER_BENCH_HEADLESS !== '0',
	args: webGpuArgs(forceSoftware)
});

try {
	const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
	const probe = await page.evaluate(async () => {
		const adapter = await navigator.gpu?.requestAdapter();
		const info = adapter?.info ?? null;
		return info
			? { vendor: info.vendor, architecture: info.architecture, device: info.device, description: info.description }
			: null;
	}).catch(() => null);

	await page.goto(`http://127.0.0.1:${port}/three-scene/?count=1&shadows=1`);
	await page.waitForFunction(() => window.threeScene?.adapterName, null, { timeout: 30_000 });
	const adapterName = await page.evaluate(() => window.threeScene.adapterName());
	const adapter = await page.evaluate(async () => {
		const gpu = await navigator.gpu?.requestAdapter();
		const info = gpu?.info ?? null;
		return info
			? { vendor: info.vendor, architecture: info.architecture, device: info.device, description: info.description }
			: null;
	});
	const software = softwareAdapter(adapter) || /swiftshader|software/i.test(adapterName);
	console.log(`adapter: ${adapterName}`);
	if (adapter) {
		console.log(`adapter.detail: vendor=${adapter.vendor} architecture=${adapter.architecture} device=${adapter.device} description=${adapter.description}`);
	}
	console.log(software ? 'timing.kind: software-rendered (not real GPU performance)' : 'timing.kind: hardware GPU');

	for (const count of COUNTS) {
		for (const shadows of [0, 1]) {
			const report = await sample(page, `http://127.0.0.1:${port}/three-scene/?count=${count}&shadows=${shadows}`);
			const med = median(report.times);
			const avg = report.times.reduce((a, b) => a + b, 0) / Math.max(1, report.times.length);
			console.log(
				`count=${count} shadows=${shadows ? 'on' : 'off'} frames=${report.times.length} median_ms=${med.toFixed(2)} mean_ms=${avg.toFixed(2)}${software ? ' software' : ''}`
			);
		}
	}
} finally {
	await browser.close();
	await vite.close();
}
