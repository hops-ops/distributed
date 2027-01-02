/** Opt-in live game benchmark. Use one browser tab and one authority at a time. */
import { checkMetal, distribution, observeQueue } from '../../../../distributed_game_three/benchmarks/metal.mjs';
import assert from 'node:assert/strict';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage } from './helpers/demo-server.mjs';
import { market, walk } from './helpers/coppercross.mjs';
import { delayRoomAdmission, openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const admissionDelay = Number(process.env.MOBPIT_DRIVE_DELAY_MS ?? 0);
assert.ok(Number.isSafeInteger(admissionDelay) && admissionDelay >= 0, 'invalid drive delay');

const latencyMs = Number(process.env.MOBPIT_DRIVE_LATENCY_MS ?? 0);
assert.ok(Number.isSafeInteger(latencyMs) && latencyMs >= 0 && latencyMs <= 2000, 'invalid drive latency');

const routes = {
	metal: [market, { world: 'habitats', season: 'summer', weather: 'clear', hour: '17.28', toward: 'north' }],
	retina: ['pit.0.0', { world: 'habitats', season: 'summer', weather: 'clear', hour: '16.4', toward: 'east' }],
	drive: [market, { world: 'habitats', season: 'summer', weather: 'clear', hour: '17.28', toward: 'north' }],
	grid: ['pit.0.0', { world: 'grid', toward: 'east' }],
	crowd: ['pit.0.0', { world: 'grid', toward: 'east' }],
	meadow: ['pit.2.-7', { world: 'habitats', weather: 'clear', hour: '16.4', season: 'summer', toward: 'east', camera: 'close', grass: 'lush' }],
	sea: ['pit.6.8', { world: 'habitats', weather: 'clear', hour: '15.39', toward: 'north', sea: 'windsea', clouds: 'cloudStreets' }],
	storm: ['pit.22.-16', { world: 'habitats', weather: 'storm', hour: '15.39', toward: 'north' }]
};


// Take the parked red car across the city limits, brake and reverse back
// along the same lane. The road, room traffic and inputs are all live.
async function prepareDrive(page) {
	if (await page.locator('dialog.vr').isVisible()) await page.keyboard.press('Escape');
	await walk(page, 3.51, 8.68);
	await page.waitForFunction(() => window.mobpit.renderer.streetRide() === 'Car');
	await page.keyboard.press('KeyF');
	await page.waitForFunction(() => {
		const { client, renderer } = window.mobpit;
		return (client.predictor.authoritative()?.drive & 255) === 121 && renderer.streetPose()[16] === 1;
	});
	if (admissionDelay) {
		await delayRoomAdmission(page, 'pit.20.-59', admissionDelay, { nextOnly: true, playerOnly: true });
	}
	await page.exposeFunction('driveCourse', async () => {
		for (const key of ['KeyW', 'Space', 'KeyS', 'Space']) {
			await page.keyboard.down(key);
			try {
				await page.waitForFunction(key => {
					const { renderer, client, pit } = window.mobpit;
					const p = client.predictor.authoritative();
					if (!p) return false;
					if ((p.drive & 255) !== 121) throw new Error('Lost the market car in ' + pit.room());
					if (key === 'Space') return [p, pit.me()?.fields].every(s => s && Math.hypot(s.vx, s.vy) < 0.09);
					const north = renderer.streetPose()[1];
					return key === 'KeyW' ? north >= -2306 : north <= -2386;
				}, key, { timeout: 60_000 });
			} finally {
				await page.keyboard.up(key);
			}
		}
	});
}

async function measure({ name, count: target }) {
	const crowd = name === 'crowd';
	const drive = name === 'drive';
	const { renderer, pit } = window.mobpit;
	const canvas = document.querySelector('#stage');
	const { device } = canvas.getContext('webgpu').getConfiguration();
	const adapter = device.adapterInfo;
	const raf = window.requestAnimationFrame.bind(window);
	const sync = renderer.sync.bind(renderer);
	const render = renderer.render.bind(renderer);
	const frames = [];
	const sizes = [];
	const retina = name === 'retina' || name === 'metal';
	let rendered = 0;
	let syncMs = 0;
	let renderMs = 0;
	renderer.sync = (json, dt) => {
		if (crowd) {
			// This is a renderer stress test. Only the local player joins
			// the authority. Add two rows of independent rigs on the client.
			const rows = JSON.parse(json);
			const me = rows.find(row => row.mine);
			if (me) {
				for (let i = 0; i < 8; i++) {
					rows.push({
						k: `perf-${i}`, kind: 'player', avatar: i % 2, hp: 100,
						rx: me.rx, ry: me.ry, x: me.x + (i % 4 - 1.5) * 1.75,
						y: me.y + (i < 4 ? 2.5 : -2.5), z: me.z, face: i
					});
				}
				json = JSON.stringify(rows);
			}
		}
		const start = performance.now();
		sync(json, dt);
		syncMs = performance.now() - start;
	};
	if (crowd) {
		for (let i = 0; i < 60; i++) await new Promise(raf);
	}
	const initial = window.mobpit.feel().pacing;
	renderer.render = dt => {
		if (retina) renderer.look(4, 0);
		const start = performance.now();
		render(dt);
		renderMs = performance.now() - start;
		if (retina) {
			const last = sizes.at(-1);
			if (last?.width !== canvas.width || last?.height !== canvas.height) {
				sizes.push({ frame: rendered, width: canvas.width, height: canvas.height });
			}
		}
		rendered++;
	};
	// Count only callbacks which actually submitted the game scene. This
	// excludes UI callbacks and skipped frames on the software adapter.
	window.requestAnimationFrame = callback => raf(at => {
		const before = rendered;
		const start = performance.now();
		callback(at);
		if (rendered !== before) frames.push({ at, syncMs, renderMs, cpuMs: performance.now() - start });
	});
	const handoffs = [];
	if (drive) {
		window.mobpit.client.on('handoffMetrics', ({ to, outcome, durationMs, welcomeMs, replayedInputs }) =>
			handoffs.push({ to, outcome, ms: Math.round(durationMs), welcomeMs: Math.round(welcomeMs), replayedInputs }));
		await window.driveCourse();
	}
	// Allow the same time per frame on the longer Retina route. The
	// slowest Metal configurations take over 90 seconds for 1,080 frames.
	const deadline = performance.now() + target * 250;
	while (!drive && frames.length < target && performance.now() < deadline) await new Promise(raf);
	window.requestAnimationFrame = raf;
	const timings = drive ? frames : frames.slice(0, target);
	const gameplay = window.mobpit.performance();
	const deferred = window.mobpit.feel().pacing.skipped - initial.skipped;
	const queue = name === 'metal' ? await window.finishQueueMeasurement(device.queue) : undefined;
	const ride = drive ? window.mobpit.feel().ride : undefined;

	// Instrument WebGPU only after timing. Hooks live on this disposable page.
	const calls = { shadowPasses: 0, shadowDraws: 0, shadowTriangles: 0 };
	const shadows = new WeakSet();
	const indirect = [];
	let triangles = 0;
	renderer.render = dt => {
		indirect.length = 0;
		render(dt);
		rendered++;
	};
	for (const [type, methods] of [
		[GPUQueue, ['submit', 'writeBuffer']],
		[GPUCommandEncoder, ['beginRenderPass', 'beginComputePass']],
		[GPUComputePassEncoder, ['dispatchWorkgroups']],
		[GPURenderPassEncoder, ['draw', 'drawIndexed', 'drawIndirect', 'drawIndexedIndirect']]
	]) {
		for (const method of methods) {
			const original = type.prototype[method];
			type.prototype[method] = function (...args) {
				calls[method] = (calls[method] ?? 0) + 1;
				if (method === 'beginRenderPass' && args[0].label === 'shadow depth') {
					const pass = original.apply(this, args);
					shadows.add(pass);
					calls.shadowPasses++;
					return pass;
				}
				if (method === 'writeBuffer') {
					const [, , data, offset = 0, size] = args;
					const unit = data.BYTES_PER_ELEMENT ?? 1;
					const bytes = size == null ? data.byteLength - offset * unit : size * unit;
					calls.bufferBytes = (calls.bufferBytes ?? 0) + bytes;
				}
				if (method === 'drawIndexed' || method === 'draw') {
					const count = args[0] * (args[1] ?? 1) / 3;
					triangles += count;
					if (shadows.has(this)) {
						calls.shadowDraws++;
						calls.shadowTriangles += count;
					}
				}
				if (method === 'drawIndexedIndirect') indirect.push(args);
				return original.apply(this, args);
			};
		}
	}
	const start = rendered;
	while (rendered - start < 30 && performance.now() < deadline) await new Promise(raf);
	const count = rendered - start;
	if (count < 30) throw new Error('WebGPU frame sampling timed out');
	// A new frame can begin while the readback promise below settles.
	const averages = Object.fromEntries(Object.entries(calls).map(([key, n]) => [key, Number((n / count).toFixed(1))]));
	const directTriangles = Math.round(triangles / count);
	// Read back just the last frame's five-word indexed commands. The live
	// renderer never waits for the GPU to count the surviving grass blades.
	const grass = [...renderer.grassStats()];
	let indirectTriangles = 0;
	if (indirect.length) {
		const readback = device.createBuffer({ size: 20 * indirect.length, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
		const encoder = device.createCommandEncoder();
		for (const [i, [buffer, offset]] of indirect.entries()) {
			encoder.copyBufferToBuffer(buffer, offset, readback, 20 * i, 20);
		}
		device.queue.submit([encoder.finish()]);
		await readback.mapAsync(GPUMapMode.READ);
		const words = new Uint32Array(readback.getMappedRange());
		for (let i = 0; i < words.length; i += 5) indirectTriangles += words[i] * words[i + 1] / 3;
		readback.unmap();
		readback.destroy();
	}
	// Keep the camera fixed after timing. Verify both directions on the same
	// device, where three-rs retains the second layer in its atlas.
	const shadowProbe = [];
	if (name === 'metal') {
		const modes = [true, false, true];
		renderer.render = dt => {
			if (!modes.length) return render(dt);
			renderer.setDetailShadows(modes.shift());
			const { shadowPasses, shadowDraws, shadowTriangles } = calls;
			render(dt);
			shadowProbe.push({
				passes: calls.shadowPasses - shadowPasses,
				draws: calls.shadowDraws - shadowDraws,
				triangles: Math.round(calls.shadowTriangles - shadowTriangles)
			});
		};
		while (modes.length && performance.now() < deadline) await new Promise(raf);
	}
	return {
		timings, queue, deferred, gameplay, ...(shadowProbe.length && { shadowProbe }), ...(retina && { sizes }), ...(drive && { handoffs, ride, longestHoldMs: Math.round(ride.hold) }), calls: averages, zone: pit.room(), size: [canvas.width, canvas.height],
		vendor: adapter?.vendor, architecture: adapter?.architecture, software: adapter?.isFallbackAdapter,
		directTriangles, grass, indirectTriangles, oceanCompute: renderer.oceanCompute(), avatars: renderer.avatarStats()[0]
	};
}

const shadows = process.env.MOBPIT_SHADOWS;
if (shadows) assert.ok(['wide', 'full'].includes(shadows), 'expected wide or full shadows');
const selected = process.argv.slice(2);
const names = selected.length ? selected : Object.keys(routes).filter(name => !['drive', 'retina', 'metal'].includes(name));
for (const name of names) assert.ok(Object.hasOwn(routes, name), `Unknown route ${name}`);
const harness = await startBrowserPit();
try {
	for (const name of names) {
		const [zone, params] = routes[name];
		if (shadows) params.shadows = shadows;
		// For comparisons, such as MOBPIT_PERF_PARAMS=wildlife=0.
		Object.assign(params, Object.fromEntries(new URLSearchParams(process.env.MOBPIT_PERF_PARAMS ?? '')));
		const retina = name === 'retina' || name === 'metal';
		const count = retina ? 1080 : 360;
		const { page, errors } = await openPit(harness, 'Perf', zone, params, undefined, {
			viewport: retina ? { width: 1728, height: 1030 } : { width: 1440, height: 810 },
			deviceScaleFactor: retina ? 2 : 1
		});
		await page.waitForFunction(() => {
			const { pit, renderer } = window.mobpit;
			return pit.arrival.snapshot()?.status === 'playable' && renderer.avatarStats()[0] > 0;
		}, null, { timeout: 60_000 });
		await page.waitForTimeout(1600);
		if (name === 'metal') await page.evaluate(observeQueue);
		if (name === 'drive') await prepareDrive(page);
		const net = name === 'drive' && latencyMs
			? new DevApi({ base: harness.server.httpUrl, name: () => 'Perf', storage: memoryStorage() }) : undefined;
		if (net) await net.setNetSim({ latencyMs, jitterMs: 0, loss: 0 });
		const { timings, queue, ...scene } = await page.evaluate(measure, { name, count }).finally(async () => {
			if (net) await net.setNetSim({ latencyMs: 0, jitterMs: 0, loss: 0 });
		});
		assert.deepEqual(errors, []);
		assert.equal(new URL(page.url()).pathname, '/mobpit/');
		assert.equal(scene.zone, zone);
		if (name === 'drive') {
			assert.deepEqual(scene.handoffs.map(h => [h.to, h.outcome]),
				[-59, -58, -57, -58, -59, -60].map(y => ['pit.20.' + y, 'complete']));
			assert.ok(timings.length > 1 && scene.ride.frames > 0);
			scene.latencyMs = latencyMs;
			if (admissionDelay) {
				const first = scene.handoffs[0];
				assert.ok(first.welcomeMs >= admissionDelay - 2, 'the actual player admission was not delayed');
				const { PIT_RULES } = await import('../src/generated/mobpit/constants.ts');
				assert.ok(first.replayedInputs <= PIT_RULES.inputCapacity);
				if (admissionDelay >= 1000) assert.ok(first.replayedInputs > 0);
				// A car frozen in place can still complete every handoff.
				// Distinguish a long hold with live draws from a browser
				// that wasn't submitting frames while the room was late.
				assert.ok(scene.ride.draw < 1000, `no frames submitted for ${scene.ride.draw} ms`);
				if (admissionDelay <= 12_000) {
					assert.ok(scene.longestHoldMs < 1000,
						`moving car held for ${scene.longestHoldMs} ms, longest draw gap ${scene.ride.draw} ms`);
				}
			}
		} else assert.equal(timings.length, count);
		assert.ok(scene.calls.beginRenderPass > 0 && scene.avatars > 0);
		if (name === 'crowd') assert.ok(scene.avatars >= 9, 'expected the local player and eight animated peers');
		if (name === 'meadow') {
			assert.ok(scene.grass[4] > 0, 'expected lush grass');
			assert.ok(scene.calls.drawIndexedIndirect > 0 && scene.calls.drawIndexedIndirect <= 5, 'expected at most five grass draws');
			assert.ok(scene.indirectTriangles > 0 && scene.indirectTriangles <= scene.grass[4], 'expected grass within the candidate budget');
		}
		if (queue) {
			scene.queueMs = distribution(queue);
			assert.deepEqual(scene.shadowProbe.map(f => f.passes), [2, 1, 2]);
			assert.ok(scene.gameplay.frames > 1 && scene.gameplay.queueP95Ms > 0, 'missing gameplay timing samples');
			assert.ok(scene.calls.shadowPasses >= 1 && scene.calls.shadowDraws > 0, 'missing sun shadow pass');
			if (shadows) {
				assert.equal(scene.gameplay.shadows, shadows);
				assert.equal(scene.calls.shadowPasses, shadows === 'full' ? 2 : 1);
			}
			checkMetal(scene, timings, process.env.METAL_P95_MS);
		}
		console.log(JSON.stringify({
			name, browser: harness.browser.version(), frames: timings.length, ...scene,
			fps: Number((1000 * (timings.length - 1) / (timings.at(-1).at - timings[0].at)).toFixed(1)),
			cpuMs: distribution(timings.map(f => f.cpuMs)),
			syncMs: distribution(timings.map(f => f.syncMs)),
			renderMs: distribution(timings.map(f => f.renderMs)),
			intervalMs: distribution(timings.slice(1).map((f, i) => f.at - timings[i].at))
		}));
		await page.close();
	}
} finally {
	await harness.stop();
}
