/** Opt-in live game benchmark. Use one browser tab and one authority at a time. */
import assert from 'node:assert/strict';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const routes = {
	grid: ['pit.0.0', { toward: 'east' }],
	meadow: ['pit.2.-7', { world: 'habitats', weather: 'clear', hour: '16.4', season: 'summer', toward: 'east', camera: 'close', grass: 'lush' }],
	sea: ['pit.6.8', { world: 'habitats', weather: 'clear', hour: '15.39', toward: 'north', sea: 'windsea', clouds: 'cloudStreets' }],
	storm: ['pit.22.-16', { world: 'habitats', weather: 'storm', hour: '15.39', toward: 'north' }]
};

function distribution(samples) {
	samples.sort((a, b) => a - b);
	const percentile = p => Number(samples[Math.floor((samples.length - 1) * p)].toFixed(2));
	return { p50: percentile(0.5), p95: percentile(0.95), p99: percentile(0.99) };
}

async function measure() {
	const { renderer, pit } = window.mobpit;
	const canvas = document.querySelector('#stage');
	const { device } = canvas.getContext('webgpu').getConfiguration();
	const adapter = device.adapterInfo;
	const raf = window.requestAnimationFrame.bind(window);
	const render = renderer.render.bind(renderer);
	const frames = [];
	let rendered = 0;
	let renderMs = 0;
	renderer.render = dt => {
		const start = performance.now();
		render(dt);
		renderMs = performance.now() - start;
		rendered++;
	};
	// Count only callbacks which actually submitted the game scene. This
	// excludes UI callbacks and skipped frames on the software adapter.
	window.requestAnimationFrame = callback => raf(at => {
		const before = rendered;
		const start = performance.now();
		callback(at);
		if (rendered !== before) frames.push({ at, renderMs, cpuMs: performance.now() - start });
	});
	const deadline = performance.now() + 90_000;
	while (frames.length < 360 && performance.now() < deadline) await new Promise(raf);
	window.requestAnimationFrame = raf;
	const timings = frames.slice(0, 360);

	// Instrument WebGPU only after timing. Hooks live on this disposable page.
	const calls = {};
	for (const [type, methods] of [
		[GPUQueue, ['submit', 'writeBuffer']],
		[GPUCommandEncoder, ['beginRenderPass', 'beginComputePass']],
		[GPURenderPassEncoder, ['draw', 'drawIndexed', 'drawIndirect', 'drawIndexedIndirect']]
	]) {
		for (const method of methods) {
			const original = type.prototype[method];
			type.prototype[method] = function (...args) {
				calls[method] = (calls[method] ?? 0) + 1;
				return original.apply(this, args);
			};
		}
	}
	const start = rendered;
	while (rendered - start < 30 && performance.now() < deadline) await new Promise(raf);
	const count = rendered - start;
	if (count < 30) throw new Error('WebGPU frame sampling timed out');
	for (const key of Object.keys(calls)) calls[key] = Number((calls[key] / count).toFixed(1));
	return {
		timings, calls, zone: pit.room(), size: [canvas.width, canvas.height],
		vendor: adapter?.vendor, architecture: adapter?.architecture, software: adapter?.isFallbackAdapter,
		grass: [...renderer.grassStats()], avatars: renderer.avatarStats()[0]
	};
}

const selected = process.argv.slice(2);
const names = selected.length ? selected : Object.keys(routes);
for (const name of names) assert.ok(Object.hasOwn(routes, name), `Unknown route ${name}`);
const harness = await startBrowserPit();
try {
	for (const name of names) {
		const [zone, params] = routes[name];
		const { page, errors } = await openPit(harness, 'webgpu', 'Perf', zone, params, undefined, { viewport: { width: 1440, height: 810 } });
		await page.waitForFunction(() => {
			const { pit, renderer } = window.mobpit;
			return pit.arrival.snapshot()?.status === 'playable' && renderer.avatarStats()[0] > 0;
		}, null, { timeout: 60_000 });
		await page.waitForTimeout(1600);
		const { timings, ...scene } = await page.evaluate(measure);
		assert.deepEqual(errors, []);
		assert.equal(new URL(page.url()).pathname, '/mobpit/webgpu/');
		assert.equal(scene.zone, zone);
		assert.equal(timings.length, 360);
		assert.ok(scene.calls.beginRenderPass > 0 && scene.avatars > 0);
		if (name === 'meadow') assert.ok(scene.grass[4] > 0, 'expected lush grass');
		console.log(JSON.stringify({
			name, browser: harness.browser.version(), frames: timings.length, ...scene,
			cpuMs: distribution(timings.map(f => f.cpuMs)),
			renderMs: distribution(timings.map(f => f.renderMs)),
			intervalMs: distribution(timings.slice(1).map((f, i) => f.at - timings[i].at))
		}));
		await page.close();
	}
} finally {
	await harness.stop();
}
