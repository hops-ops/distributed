import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { chromium } from 'playwright';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { webGpuArgs } from './helpers/webgpu-launch.mjs';

function launch() {
	return chromium.launch({
		channel: 'chromium',
		executablePath: process.env.MOBPIT_CHROMIUM,
		headless: true,
		args: webGpuArgs(process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1')
	});
}

// A single renderer keeps the exact same camera, streamed rooms, draw order
// and exposure for all three paths. No game server or wall clock is involved.
test('Coppercross windows, wet streets and fog agree with exhaustive lighting', { timeout: 180_000 }, async () => {
	const browser = await launch();
	try {
		const page = await browser.newPage();
		await page.route('http://localhost/**', route => {
			const key = new URL(route.request().url()).pathname.slice(1);
			if (!key) return route.fulfill({
				contentType: 'text/html', body: '<canvas style="width:384px;height:216px"></canvas>'
			});
			if (!['mobpit_renderer.js', 'mobpit_renderer_bg.wasm'].includes(key)) return route.abort();
			return route.fulfill({
				path: fileURLToPath(new URL('../public/mobpit-renderer/' + key, import.meta.url)),
				contentType: key.endsWith('.wasm') ? 'application/wasm' : 'text/javascript'
			});
		});
		await page.goto('http://localhost/');
		const result = await page.evaluate(async ({ defaultSeed, roomSize }) => {
			const glue = await import('/mobpit_renderer.js');
			await glue.default();
			const canvas = document.querySelector('canvas');
			const r = await glue.PitRenderer.mount(canvas, true);
			const { device } = canvas.getContext('webgpu').getConfiguration();
			const errors = [];
			device.addEventListener('uncapturederror', event => errors.push(event.error.message));
			try {
				const rx = 20, ry = -60, x = rx * roomSize, y = ry * roomSize;
				r.setReducedMotion(true);
				r.setDaylight(22.1, 0.36, 0, false);
				r.setWeather(1); // Rain
				r.setFocus(defaultSeed, rx, ry);
				r.setFollow(x, 2, y, 4000);
				r.setCamera(-Math.PI / 2, 1.42, 6.5);
				// Keep streaming and pipeline warmup cheap on software WebGPU.
				// The captures below switch to the full light set.
				r.setLightBudget(8);
				for (let i = 0; i < 32; i++) {
					r.render(1000 / 60);
					await device.queue.onSubmittedWorkDone();
				}
				const draw = async (mode = 0, budget = 0) => {
					r.setLightBudget(budget);
					r.setLightMode(mode);
					r.render(0);
					const pixels = await r.readback();
					return { pixels: pixels.slice(8), stats: [...r.localLightStats()] };
				};
				const first = await draw();
				const changes = frame => frame.pixels.reduce((n, v, i) =>
					n + Number(i % 4 !== 3 && Math.abs(v - first.pixels[i]) > 2), 0);
				const repeat = changes(await draw());
				const direct = changes(await draw(1));
				const fallback = await draw(2);
				const capped = await draw(0, 1);
				r.effects(JSON.stringify([{
					id: 'blast', points: [[x, y + 2, 0.14]], color: 0xffc363,
					radius: 1.56, born: 0, opacity: 1, look: { kind: 'blast', age: 0.04, clearance: 0.14 }
				}]));
				// Keep the particle and its age fixed. Changing reduced motion
				// must immediately suppress the light, including an active burst.
				const muted = await draw();
				r.setReducedMotion(false);
				const burst = await draw();
				r.setReducedMotion(true);
				const mutedAgain = await draw();
				r.setReducedMotion(false);
				r.effects('[]');
				const cleared = await draw();
				return {
					errors, repeat, direct, forced: changes(fallback), reduced: changes(capped),
					stats: first.stats, fallback: fallback.stats, capped: capped.stats,
					burst: burst.stats[1], muted: muted.stats[1], mutedAgain: mutedAgain.stats[1], cleared: cleared.stats[1]
				};
			} finally {
				r.free();
			}
		}, PIT_WORLD);
		assert.deepEqual(result.errors, []);
		const { stats, fallback, capped } = result;
		assert.ok(stats[1] > 40 && stats[2] === 0, 'test should cover more than the old array allowed');
		assert.ok(stats[3] > 0 && stats[6] > 0 && stats[4] < stats[1] && stats[7] < stats[1], 'pruned surface and air lists');
		assert.ok(stats[5] === 0 && stats[8] === 0, 'a typical market view should fit both lists');
		assert.ok(fallback[5] > 0 && fallback[8] > 0 && fallback[11] === 2, 'forced overflow in both passes');
		assert.ok(result.repeat < 32, 'the reference view should have settled');
		assert.ok(result.direct <= result.repeat + 8 && result.forced <= result.repeat + 8, JSON.stringify(result));
		assert.ok(result.reduced > result.repeat + 100, 'lights should visibly contribute to the frame');
		assert.equal(capped[1], 1);
		assert.equal(capped[2] + 1, stats[1]);
		assert.ok(capped[9] < stats[9] && capped[10] === stats[10], 'only the active prefix is uploaded');
		assert.equal(result.muted, stats[1]);
		assert.equal(result.burst, stats[1] + 1);
		assert.equal(result.mutedAgain, stats[1]);
		assert.equal(result.cleared, stats[1]);
	} finally {
		await browser.close();
	}
});

// Give every cell every source. This isolates the packed depth mask from
// the Rust projection, which has its own coverage and ordering tests.
async function checkLightMasks(page) {
	const folder = new URL('../../../../distributed_game_three/src/cluster/', import.meta.url);
	const shaders = await Promise.all(['layout', 'assign', 'query'].map(name =>
		readFile(new URL(name + '.wgsl', folder), 'utf8')));
	// A smaller source array keeps the test independent of the world budget.
	const declarations = 'const DG_CAPACITY = 192u; const DG_BINS = vec3<u32>(20,12,15); const DG_STEP = 8.;';
	return page.evaluate(async source => {
		const adapter = await navigator.gpu.requestAdapter();
		const gpu = await adapter.requestDevice();
		try {
			gpu.pushErrorScope('validation');
			const module = gpu.createShaderModule({ code: source });
			const pipeline = entryPoint => gpu.createComputePipeline({
				layout: 'auto', compute: { module, entryPoint }
			});
			const assign = pipeline('main');
			const verify = pipeline('check_mask');
			const checkLists = pipeline('check_lists');
			const depths = [0.015625, 2, 4, 6, 8, 10, 16, 32, 112, 114, 116, 118, 120, 320, 20000];
			// One extra source is entirely beyond the tested ray segment.
			const count = depths.length + 1;
			const stride = 257;
			const allCells = [0, 19 | (11 << 8) | (14 << 16), (19 << 16) | (11 << 24)];
			const upload = new Float32Array((192 + 1) * 20);
			const bits = new Uint32Array(upload.buffer);
			bits.set([count, 1 + Math.ceil(count / 2), count, 0], 16);
			const storage = gpu.createBuffer({
				size: upload.byteLength + 20 * 12 * 16 * stride * 4,
				usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST
			});
			const result = gpu.createBuffer({
				size: count * 4, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC
			});
			const read = gpu.createBuffer({
				size: count * 4, usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST
			});
			const run = async (check, groupsCount) => {
				gpu.queue.writeBuffer(storage, 0, upload);
				const encoder = gpu.createCommandEncoder();
				for (const [step, buffers, groups] of [
					[assign, [storage], [1, 20, 12]], [check, [storage, result], [groupsCount]]
				]) {
					const pass = encoder.beginComputePass();
					pass.setPipeline(step);
					pass.setBindGroup(0, gpu.createBindGroup({
						layout: step.getBindGroupLayout(0),
						entries: buffers.map((buffer, binding) => ({ binding, resource: { buffer } }))
					}));
					pass.dispatchWorkgroups(...groups);
					pass.end();
				}
				encoder.copyBufferToBuffer(result, 0, read, 0, read.size);
				gpu.queue.submit([encoder.finish()]);
				await read.mapAsync(GPUMapMode.READ);
				const status = new Uint32Array(read.getMappedRange()).slice(0, groupsCount);
				read.unmap();
				return status;
			};
			const failures = [];
			// Symmetric, very wide, narrow and off-centre perspective lenses.
			for (const [fx, fy, shift] of [[1, 1, 0], [.012, .025, .1], [36, 72, -.25], [.7, 1.2, .52]]) {
				upload.set([fx, 0, 0, 0, 0, fy, 0, 0, shift, -shift, -1, -1, 0, 0, -.1, 0]);
				for (let i = 0; i < count; i++) {
					const depth = depths[i] ?? 2;
					const x = i % 2 ? .5 : 0;
					const y = i % 3 ? -.5 : 0;
					const point = [depth * (x + shift) / fx, depth * (y - shift) / fy, -depth];
					const offset = (i + 1) * 20;
					// At the eye, then exact tangencies at tile and depth edges.
					const center = i === 0 ? [0, 0, 0] : [point[0], point[1], point[2] - 1];
					if (i === count - 1) center[2] = -80;
					upload.set([...center, 1, ...point], offset);
					bits.set(allCells, offset + 16);
					upload[offset + 19] = 1;
				}
				const status = await run(verify, count);
				for (let i = 0; i < depths.length; i++) {
					if (status[i] !== 0) failures.push({ fx, depth: depths[i], rejected: status[i] });
				}
				// Check the masks actually prune, including the air at the end of the ray.
				if (fx === 1 && status[count - 1] !== 3) failures.push({ fx, control: status[count - 1] });
			}
			// Alternate short and overflowing lists on the same buffer. In each
			// short list keep a gap just before the last surviving source.
			upload.set([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, -1, -1, 0, 0, -.1, 0]);
			for (const [total, hits, expected] of [
				[95, 79, 95], [96, 79, 79], [190, 80, 80], [190, 81, 190],
				[191, 79, 191], [190, 0, 0], [190, 1, 1]
			]) {
				bits.set([total, stride, 512, 0], 16);
				for (let i = 0; i < total; i++) {
					const hit = i + 1 < hits || (hits > 0 && i + 1 === total);
					const offset = (i + 1) * 20;
					upload.set([0, 0, hit ? -4 : -900, hit ? 20 : 1], offset);
					bits.set(allCells, offset + 16);
					upload[offset + 19] = hit ? 20 : 1;
				}
				const lists = await run(checkLists, 9);
				// The ninth ray is longer than the last cached air interval.
				if (!lists.every((value, i) => value === (i === 8 ? total : expected))) {
					failures.push({ total, hits, expected, lists: [...lists] });
				}
			}
			const error = await gpu.popErrorScope();
			if (error) failures.push(error.message);
			return failures;
		} finally {
			gpu.destroy();
		}
	}, [declarations, ...shaders, maskCheck].join('\n'));
}

const maskCheck = `
@group(0) @binding(1) var<storage,read_write> rejected: array<u32>;

@compute @workgroup_size(1)
fn check_mask(@builtin(global_invocation_id) id: vec3<u32>) {
	let i = id.x;
	let p = dg_lights.sources[i].power;
	let cell = dg_cluster(p);
	let clip = dg_lights.view_projection * vec4(p, 1.);
	let air = dg_air(clip.xy * (.5 / clip.w) + .5);
	let surface_missed = (dg_entry(cell, i) & dg_depth_bit(p)) != 0u;
	let air_missed = dg_entry(air, i) > dg_air_limit(p);
	let wrong_index = dg_index(cell, i) != i || dg_index(air, i) != i;
	rejected[i] = select(0u, 1u, surface_missed) | select(0u, 2u, air_missed) | select(0u, 4u, wrong_index);
}

@compute @workgroup_size(1)
fn check_lists(@builtin(global_invocation_id) id: vec3<u32>) {
	let slot = f32(id.x % 4u);
	let p = vec3(0., 0., -1. - 2. * slot);
	var list = dg_surface_list(p, dg_depth_bit(p));
	if id.x >= 4u {
		let end = vec3(0., 0., -1. - 8. * f32(id.x - 4u));
		list = dg_air_list(vec2(.5), dg_air_limit(end));
	}
	rejected[id.x] = list.count;
	for (var i = 0u; i < list.count; i++) {
		let expected = select(i, dg_lights.count - 1u, i + 1u == list.count);
		if dg_index(list, i) != expected { rejected[id.x] = 0xffffffffu; }
	}
}
`;

test('Packed masks keep edge contacts and preserve source order across short list overflows', async () => {
	const browser = await launch();
	try {
		const page = await browser.newPage();
		await page.route('http://localhost/**', route => route.fulfill({ contentType: 'text/html', body: '' }));
		await page.goto('http://localhost/');
		assert.deepEqual(await checkLightMasks(page), []);
	} finally {
		await browser.close();
	}
});
