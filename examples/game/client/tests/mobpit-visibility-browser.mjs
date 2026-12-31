/** Keep the camera and clock fixed while switching between indirect,
 * exhaustive and streamed geometry. No gateway or zone is needed to draw
 * across a room boundary. The live handoff suite tests those separately. */
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { chromium } from 'playwright';
import { AIRFIELD_ZONE, PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { rendererAsset } from './helpers/renderer-fixture.mjs';
import { webGpuArgs } from './helpers/webgpu-launch.mjs';

// Separate contexts isolate the devices and prototype overrides.
let browser;
test.after(() => browser?.close());

async function canvas(t) {
	browser ??= await chromium.launch({
		channel: 'chromium', headless: true, executablePath: process.env.MOBPIT_CHROMIUM,
		args: webGpuArgs(process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1')
	});
	const page = await browser.newPage({ viewport: { width: 864, height: 486 } });
	t.after(() => page.context().close());
	const origin = 'http://127.0.0.1:28071/';
	const errors = [];
	page.on('pageerror', error => errors.push(error.message));
	page.on('console', message => {
		if (message.type() === 'error') errors.push(message.text());
	});
	t.after(() => assert.deepEqual(errors, []));
	await page.route(origin + '**', route => {
		const name = new URL(route.request().url()).pathname.slice(1);
		if (!name) return route.fulfill({
			contentType: 'text/html',
			body: '<body style="margin:0"><canvas style="width:100%;height:100%"></canvas></body>'
		});
		const file = rendererAsset(name);
		return file ? route.fulfill({ path: file }) : route.fulfill({ status: 404 });
	});
	await page.goto(origin);
	return page;
}

test('grass compaction preserves living roots, flower dots and both ends of a full range', async t => {
	const page = await canvas(t);
	const load = file => readFile(new URL('../../renderer/src/render/grass/' + file, import.meta.url), 'utf8');
	// Feed the shipping packer a full pair and a sparse pair. Tag each root
	// with its lane so a missing or overwritten blade cannot pass by count.
	const code = (await load('frame.wgsl')).replace('WARNING_CAPACITY', '1') + `
		struct Blade { root:vec4f, tip:vec4f }
		struct View { eye:vec4f, starts:vec4u, near_end:f32, far_end:f32 }
		const turf = View(vec4f(0), vec4u(0,127,128,255), 5.5, 22.);
		fn grow(id:u32, batch:u32) -> Blade {
			let lane = id % 64u;
			if id >= 128u && lane % 5u == 4u { return Blade(); }
			let flower = lane == 0u || lane == 32u;
			let edge = array(5.5,11.5,22.,25.)[batch >> 1u];
			let distance = edge - select(0.,1.,lane % 3u == 0u);
			return Blade(vec4f(distance,0.,0.,select(1.,-1.,flower)),vec4f(f32(id+1u),0.,0.,4.));
		}
	` + await load('pack.wgsl');
	const lists = await page.evaluate(async code => {
		const device = await (await navigator.gpu.requestAdapter()).requestDevice();
		const pipeline = await device.createComputePipelineAsync({
			layout: 'auto', compute: { module: device.createShaderModule({ code }) }
		});
		const store = size => device.createBuffer({
			size, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC | GPUBufferUsage.COPY_DST
		});
		const patches = store(16), stems = store(264 * 32), draws = store(5 * 20);
		device.queue.writeBuffer(patches, 0, new Uint32Array([0, 2, 4, 6]));
		const read = device.createBuffer({ size: draws.size + stems.size, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
		const encoder = device.createCommandEncoder();
		const pass = encoder.beginComputePass();
		pass.setPipeline(pipeline);
		pass.setBindGroup(0, device.createBindGroup({
			layout: pipeline.getBindGroupLayout(0), entries: [patches, stems, draws].map((buffer, i) =>
				({ binding: 4 + 2 * i, resource: { buffer } }))
		}));
		pass.dispatchWorkgroups(4);
		pass.end();
		encoder.copyBufferToBuffer(draws, 0, read, 0, draws.size);
		encoder.copyBufferToBuffer(stems, 0, read, draws.size, stems.size);
		device.queue.submit([encoder.finish()]);
		await read.mapAsync(GPUMapMode.READ);
		const bytes = read.getMappedRange();
		const commands = new Uint32Array(bytes, 0, 25);
		const blades = new Float32Array(bytes, draws.size);
		const result = [0, 127, 128, 255, 263].map((start, level) =>
			Array.from({ length: commands[level * 5 + 1] }, (_, i) =>
				blades[(start + (level === 0 || level === 2 ? i : -i)) * 8 + 4] - 1).sort((a, b) => a - b));
		read.unmap();
		device.destroy();
		return result;
	}, code);
	const expected = [[], [], [], [], [0, 32, 64]];
	for (let id = 0; id < 256; id++) {
		const lane = id % 64, level = Math.floor(id / 64);
		if (id >= 128 && lane % 5 === 4) continue;
		const collapsed = lane % 3 !== 0 && (level === 0 || (level === 2 && lane !== 32));
		expected[level + Number(collapsed)].push(id);
	}
	assert.deepEqual(lists, expected);
});

test('a one-pixel opening in an odd-sized depth map keeps the matching instance',
	t => depthOpening(t, [97, 59], false));
test('four fused mips match the source footprint and feed the remaining odd reductions',
	t => depthOpening(t, [96, 64], true));
test('a bounded pyramid keeps a large box when four corners miss its interior',
	t => depthOpening(t, [96, 64], true, true));

async function depthOpening(t, size, fused, bounded = false) {
	const page = await canvas(t);
	const source = name => readFile(new URL('../../../../distributed_game_three/src/gpu/visibility/' + name + '.wgsl', import.meta.url), 'utf8');
	const result = await page.evaluate(async ({ shaders: [depthSource, selection], size, fused, bounded }) => {
		const adapter = await navigator.gpu.requestAdapter();
		const device = await adapter.requestDevice();
		device.pushErrorScope('validation');
		const module = device.createShaderModule({ code: depthSource });
		const compute = (entryPoint, shader = module) =>
			device.createComputePipelineAsync({ layout: 'auto', compute: { entryPoint, module: shader } });
		const [first, reduce, select] = await Promise.all([
			compute(fused ? 'first_four' : 'first'), compute('reduce'), compute('main', device.createShaderModule({ code: selection }))
		]);
		const depth = device.createTexture({
			size, format: 'depth32float', usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING
		});
		const paint = device.createRenderPipeline({
			layout: 'auto',
			vertex: { module: device.createShaderModule({ code: `
				@vertex fn vertex(@builtin(vertex_index) i:u32) -> @builtin(position) vec4<f32> {
					return vec4(array<vec2<f32>,3>(vec2(-1.,-1.),vec2(-1.,3.),vec2(3.,-1.))[i],1.,1.);
				}` }) },
			depthStencil: { format: 'depth32float', depthWriteEnabled: true, depthCompare: 'always' }
		});
		const [width, height] = size.map(n => n >> 1);
		const levels = bounded ? 4 : Math.floor(Math.log2(width)) + 1;
		const pyramid = device.createTexture({
			size: [width, height], format: 'r32float', mipLevelCount: levels,
			usage: GPUTextureUsage.STORAGE_BINDING | GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_SRC
		});
		// In front, behind, outside, behind a solid region, crossing the near
		// plane and behind the last pixel in both directions.
		const box = (x,y,z,r) => [x-r, y-r, z-r, 0, x+r, y+r, z+r, 0];
		const boxes = [
			box(0,0,.1,.05), box(0,0,.8,.012), box(1.8,0,.2,.08),
			box(-.8,.8,.7,.03), box(0,0,.01,.03), box(.99,-.99,.8,.01)
		];
		if (bounded) boxes.push(box(0,0,.66,.33));
		const storage = GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC;
		const allocate = (size, usage = storage) => device.createBuffer({ size, usage: usage | GPUBufferUsage.COPY_DST });
		// A western grove can begin after many resident records. A
		// visible sentinel on either side must never reach the draw.
		const start = bounded ? 1 : 0;
		const records = bounded ? [boxes[0], ...boxes, boxes[0]] : boxes;
		const frame = allocate(112, GPUBufferUsage.UNIFORM);
		const params = new Float32Array([1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1, 0,0,0,0, ...size,0,1, 0,0,0,0]);
		new Uint32Array(params.buffer)[24] = start;
		new Uint32Array(params.buffer).set([boxes.length, 1, 1], 16);
		device.queue.writeBuffer(frame, 0, params);
		const regions = allocate(records.length * 32);
		device.queue.writeBuffer(regions, 0, new Float32Array(records.flat()));
		const ids = allocate(records.length * 4);
		device.queue.writeBuffer(ids, 0, new Uint32Array(records.map((_, i) => i - start + 1)));
		const visible = allocate(boxes.length * 4);
		const command = allocate(32, storage | GPUBufferUsage.INDIRECT);
		// Row zero holds counters and instance IDs. The four tile levels
		// each fit in a 256-byte row and sum to less than twice the base height.
		const output = allocate(256 * (1 + height * 2), GPUBufferUsage.MAP_READ);
		const bindings = device.createBindGroup({
			layout: select.getBindGroupLayout(0),
			entries: [...[frame, regions, ids, visible, command].map((buffer, binding) => ({ binding, resource: { buffer } })),
				{ binding: 5, resource: pyramid.createView() }]
		});
		const results = [];
		for (const hole of [undefined, [width, height], size.map(n => n - 1)]) {
			device.queue.writeBuffer(command, 0, new Uint32Array([36, 0, 0, 0, 0, 0, boxes.length, 0]));
			const encoder = device.createCommandEncoder();
			const draw = encoder.beginRenderPass({
				colorAttachments: [], depthStencilAttachment: {
					view: depth.createView(), depthLoadOp: 'clear', depthClearValue: .25, depthStoreOp: 'store'
				}
			});
			if (hole) {
				draw.setScissorRect(...hole, 1, 1);
				draw.setPipeline(paint);
				draw.draw(3);
			}
			draw.end();
			const pass = encoder.beginComputePass();
			let previous = depth.createView();
			for (let i = 0; i < levels;) {
				const span = i === 0 && fused ? 4 : 1;
				const outputs = Array.from({ length: span }, (_, j) =>
					pyramid.createView({ baseMipLevel: i + j, mipLevelCount: 1 }));
				const step = i ? reduce : first;
				pass.setPipeline(step);
				pass.setBindGroup(0, device.createBindGroup({
					layout: step.getBindGroupLayout(0),
					entries: [{ binding: Number(i > 0), resource: previous },
						...outputs.map((resource, j) => ({ binding: j + 2, resource }))]
				}));
				pass.dispatchWorkgroups(Math.ceil(Math.max(1, width >> i) / 8), Math.ceil(Math.max(1, height >> i) / 8));
				previous = outputs.at(-1);
				i += span;
			}
			pass.end();
			const cull = encoder.beginComputePass();
			cull.setPipeline(select);
			cull.setBindGroup(0, bindings);
			cull.dispatchWorkgroups(1);
			cull.end();
			encoder.copyBufferToBuffer(command, 0, output, 0, 32);
			encoder.copyBufferToBuffer(visible, 0, output, 32, boxes.length * 4);
			if (!bounded) encoder.copyTextureToBuffer({ texture: pyramid, mipLevel: levels - 1 }, { buffer: output, offset: 100 }, [1, 1]);
			if (fused) {
				let row = 1;
				for (let i = 0; i < 4; i++) {
					encoder.copyTextureToBuffer({ texture: pyramid, mipLevel: i },
						{ buffer: output, offset: row * 256, bytesPerRow: 256 }, [width >> i, height >> i]);
					row += height >> i;
				}
			}
			device.queue.submit([encoder.finish()]);
			await output.mapAsync(GPUMapMode.READ);
			const data = output.getMappedRange();
			const words = new Uint32Array(data);
			const pixels = new Float32Array(data);
			if (fused) {
				let row = 1;
				for (let i = 0; i < 4; i++) {
					for (let y = 0; y < (height >> i); y++, row++) {
						for (let x = 0; x < (width >> i); x++) {
							const open = hole && x === (hole[0] >> (i + 1)) && y === (hole[1] >> (i + 1));
							if (pixels[row * 64 + x] !== (open ? 1 : .25)) throw new Error(`Wrong depth at mip ${i}, ${x},${y}`);
						}
					}
				}
			}
			results.push({
				root: pixels[25], hidden: words[5], ids: Array.from(words.slice(8, 8 + words[1])).sort()
			});
			output.unmap();
		}
		const error = await device.popErrorScope();
		if (error) throw new Error(error.message);
		device.destroy();
		return results;
	}, { size, fused, bounded, shaders: await Promise.all([source('depth'), source('select')]) });
	if (bounded) {
		// There is no single root, and the wide instance is never rejected.
		assert.deepEqual(result.map(r => r.ids), [[1, 5, 7], [1, 2, 5, 7], [1, 5, 6, 7]]);
		return;
	}
	assert.deepEqual(result, [
		{ root: .25, hidden: 3, ids: [1, 5] },
		{ root: 1, hidden: 2, ids: [1, 2, 5] },
		{ root: 1, hidden: 2, ids: [1, 5, 6] }
	]);
}

test('Kestrel ridge occlusion preserves the exhaustive draw with the camera held still',
	{ timeout: 180_000 }, async t => {
	const page = await canvas(t);
	const { culled, full, changed, turned, dispatches, info } = await page.evaluate(async ({ zone, world }) => {
		const glue = await import('/mobpit_renderer.js');
		await glue.default();
		const surface = document.querySelector('canvas');
		const view = await glue.PitRenderer.mount(surface, false, 0, true);
		const { queue } = surface.getContext('webgpu').getConfiguration().device;
		// This fixture submits up to fifteen full frames without the
		// game pacer. Drain those draws before timing out a buffer map.
		const read = async () => {
			await queue.onSubmittedWorkDone();
			return view.readback();
		};
		const [x, y] = zone.split('.').slice(1).map(Number);
		view.setFocus(world.defaultSeed, x, y);
		view.setFollow(x * world.roomSize, 1.6, y * world.roomSize - 10, 2000);
		view.setCamera(-Math.PI / 2, 1.38, 9);
		view.setGeometryBudget(2);
		const draw = async enabled => {
			view.setLod(enabled);
			const frame = view.visibilityStats()[13];
			view.render(0);
			let pixels = await read();
			for (let i = 0; i < 3 && view.visibilityStats()[13] === frame; i++) {
				for (let k = 0; k < 15; k++) view.render(0);
				pixels = await read();
			}
			return { stats: Array.from(view.visibilityStats().slice(8, 14)), pixels };
		};
		const difference = (a, b) => {
			let diff = 0;
			for (let i = 0; i < a.length; i++) if (Math.abs(a[i] - b[i]) > 8) diff++;
			return diff / a.length;
		};
		const a = await draw(true);
		// Hold the image for a second frame, then make a large camera
		// turn. The first frame after it must already have the new list.
		const dispatches = [];
		const compute = GPUComputePassEncoder.prototype;
		const dispatch = compute.dispatchWorkgroups;
		compute.dispatchWorkgroups = function (...args) {
			if (this.label === 'Farthest depth') dispatches.push(args.slice(0, 2));
			return dispatch.apply(this, args);
		};
		try {
			view.render(0);
			view.setCamera(.13, 1.38, 9);
			view.render(0);
		} finally {
			compute.dispatchWorkgroups = dispatch;
		}
		const selected = await read();
		view.setLod(false);
		view.render(0);
		const exhaustive = await read();
		view.setCamera(-Math.PI / 2, 1.38, 9);
		const b = await draw(false);
		return { culled: a.stats, full: b.stats, changed: difference(a.pixels, b.pixels),
			turned: difference(selected, exhaustive), dispatches, info: view.info() };
	}, { zone: AIRFIELD_ZONE, world: PIT_WORLD });
	const [patches, land, trees, forest, hidden, sample] = culled;
	t.diagnostic(JSON.stringify({ culled, full, changed, turned }));
	assert.ok(sample > 0, info);
	assert.deepEqual(dispatches, [[32, 18]], 'only the turn needs a single 16×16 tile dispatch');
	assert.ok(land > 0 && land < patches);
	assert.ok(forest > 0 && forest < trees);
	assert.ok(hidden > 0 && forest + hidden < trees);
	assert.deepEqual(full.slice(0, 5), [patches, patches, trees, trees, 0]);
	assert.ok(full[5] > sample);
	// Atomic compaction changes the order of depth ties.
	assert.ok(changed < .001, 'missing visible geometry');
	assert.ok(turned < .001, 'stale selection on a camera turn');
});

test('rejecting only the optional Kestrel depth pipeline falls back to direct draws',
	{ timeout: 180_000 }, async t => {
	const page = await canvas(t);
	const result = await page.evaluate(async ({ zone, world }) => {
		const glue = await import('/mobpit_renderer.js');
		await glue.default();
		// A validation error exercises the renderer's device error scope.
		// Keep the real adapter, shader compilation and scene intact.
		const create = GPUDevice.prototype.createRenderPipeline;
		GPUDevice.prototype.createRenderPipeline = function (description) {
			if (description.label === 'Island occluders') {
				description = { ...description, multisample: { count: 3 } };
			}
			return create.call(this, description);
		};
		let view;
		try {
			view = await glue.PitRenderer.mount(document.querySelector('canvas'), false, 0, true);
		} finally {
			GPUDevice.prototype.createRenderPipeline = create;
		}
		const [x, y] = zone.split('.').slice(1).map(Number);
		view.setFocus(world.defaultSeed, x, y);
		view.setFollow(x * world.roomSize, 1.6, y * world.roomSize - 10, 2000);
		view.setCamera(-Math.PI / 2, 1.38, 9);
		view.render(0);
		await document.querySelector('canvas').getContext('webgpu').getConfiguration().device.queue.onSubmittedWorkDone();
		const image = await view.readback();
		return { info: view.info(), sample: view.visibilityStats()[13], triangles: view.triangles(), range: new Set(image).size };
	}, { zone: AIRFIELD_ZONE, world: PIT_WORLD });
	assert.match(result.info, /direct draws .*Island occluders/);
	assert.equal(result.sample, 0);
	assert.ok(result.triangles > 1_000_000 && result.range > 128);
});

test('the hillside streams detail within budget, draws a resident base and survives a handoff',
	{ timeout: 180_000 }, async t => {
	const page = await canvas(t);
	const { low, full, high, crossing, draws } = await page.evaluate(async world => {
		const glue = await import('/mobpit_renderer.js');
		await glue.default();
		const view = await glue.PitRenderer.mount(document.querySelector('canvas'), true);
		// The two meshlet templates have 40 and 128 triangles. Switching
		// to the full sheet empties the coarse list, then restores it.
		const draws = [];
		const encoder = GPURenderPassEncoder.prototype;
		const indexed = encoder.drawIndexed;
		const focus = x => {
			view.setFocus(world.defaultSeed, x, -7);
			view.setFollow(x * world.roomSize, 6, -7 * world.roomSize, 2000);
		};
		const draw = count => Array.from({ length: count }, () => {
			const batch = [];
			draws.push(batch);
			encoder.drawIndexed = function (...args) {
				const [indices, instances] = args;
				if (indices === 3 * 40 || indices === 3 * 128) batch.push([indices, instances]);
				return indexed.apply(this, args);
			};
			try {
				view.render(0);
			} finally {
				encoder.drawIndexed = indexed;
			}
			return Array.from(view.visibilityStats());
		});
		focus(2);
		view.setCamera(-Math.PI / 2, 1.38, 9);
		view.setGeometryBudget(0);
		const low = draw(3);
		view.setLod(false);
		const full = draw(Math.ceil(low[0][1] / 128) + 1);
		view.setLod(true);
		view.setGeometryBudget(2);
		const high = draw(2);
		focus(3);
		const crossing = draw(5);
		await view.readback();
		return { low, full, high, crossing, draws };
	}, PIT_WORLD);
	t.diagnostic(JSON.stringify({ low: low[0], full: full.at(-1), high: high[0], crossing: crossing.at(-1) }));
	for (const [i, frame] of [...low, ...full, ...high, ...crossing].entries()) {
		const [tier, total, visible, fine, resident, uploads, bytes, budget] = frame;
		for (const [indices, count] of [[3 * 40, visible - fine], [3 * 128, fine]]) {
			const submitted = draws[i].some(([length, instances]) => length === indices && instances === count);
			assert.equal(submitted, count > 0, `frame ${i}, expected ${count} instances for ${indices} indices`);
		}
		assert.ok(visible > 0 && visible <= total);
		assert.ok(fine <= visible && fine <= resident);
		assert.ok(uploads <= resident && bytes <= budget);
		assert.equal(uploads === 0, bytes === 0);
		assert.ok(tier === 0 || tier === 2);
	}
	assert.ok(low[0][2] < low[0][1]);
	assert.ok(low[0][3] < low[0][2]);
	assert.ok(low[0][4] <= 16);
	const total = full.at(-1)[1];
	assert.deepEqual(full.at(-1).slice(2, 6), [total, total, total, 0]);
	assert.ok(high[0][7] > low[0][7]);
	assert.ok(high[0][3] > 0 && high[0][3] < total);
	assert.deepEqual(crossing.map(frame => frame[14]), [4, 3, 2, 1, 0]);
	assert.equal(crossing.at(-1)[15] - high.at(-1)[15], 5);
});

test('an excavation and a refill reach a watched road before its mesh can change',
	{ timeout: 120_000 }, async t => {
	const page = await canvas(t);
	const result = await page.evaluate(async ({ defaultSeed: seed, roomSize }) => {
		const glue = await import('/mobpit_renderer.js');
		await glue.default();
		const view = await glue.PitRenderer.mount(document.querySelector('canvas'), false);
		try {
			const x = 2, y = -2;
			// Retain the northern mesh while the original room owns the car.
			view.setFocus(seed, x, y);
			view.setFocus(seed, x, y - 1);
			const side = Math.sqrt(glue.terrainSamples(seed, x, y).length);
			const rows = [];
			for (let row = 3; row < 27; row++) {
				const start = row * side + Math.floor(side / 2) - 5;
				rows.push(start & 255, start >> 8, 16, ...Array(16).fill(18));
			}
			const cuts = new Uint8Array(rows), fill = new Uint8Array();
			const upload = bytes => view.observeEarth(seed, x, y, bytes, new Uint8Array());
			const survey = bytes => glue.pitStepEarth(seed, x, y, bytes);
			const gas = new Float64Array([0, 127, 0, 0, 0, 0, 0]);
			const predict = () => {
				// Northbound car 121, with the signed north preview still
				// relative to the old origin. Replay the same four inputs.
				const drive = (1 << 20) | 121;
				let car = new Float64Array([2.06, roomSize / 2 + 1.1, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 5, drive, 0]);
				for (let i = 0; i < 4; i++) car = view.streetStep(car.subarray(0, 15), gas, seed, x, y - 1, 2);
				return [...car];
			};
			const floor = upload(fill) && predict();
			const early = survey(cuts) && predict(), drawn = upload(cuts) && predict();
			const refill = survey(fill) && predict(), restored = upload(fill) && predict();
			return { floor, early, drawn, refill, restored };
		} finally {
			view.free();
		}
	}, PIT_WORLD);
	assert.ok(Object.values(result).every(car => car[15] === 2));
	assert.notDeepEqual(result.drawn, result.floor, 'the test car must cross the affected soil');
	assert.deepEqual(result.early, result.drawn);
	assert.deepEqual(result.refill, result.floor);
	assert.deepEqual(result.restored, result.floor);
});

test('the first handoff replay keeps watched masonry until the focused update arrives',
	{ timeout: 120_000 }, async t => {
	const page = await canvas(t);
	const result = await page.evaluate(async seed => {
		const glue = await import('/mobpit_renderer.js');
		await glue.default();
		const view = await glue.PitRenderer.mount(document.querySelector('canvas'), false);
		try {
			const x = 20, y = -60;
			const update = city => view.observePieces(JSON.stringify([{ rx: x, ry: y, damage: [], city, loose: [] }]));
			// Car 121 drives north into the Guild Hall's south bay. Use
			// the same contact as street/tests.rs for both replays.
			const car = new Float64Array([8.5, 2.75, 0, 14, 0, 0, 0, 0, 0, 0, 0, 0, 5, (1 << 20) | 121, 0]);
			const step = () => [...glue.pitStepFields(car, new Float64Array(7), seed, x, y)];
			const breach = Array(129).fill(0);
			breach[128] = 3 << 2;
			view.setFocus(seed, x - 1, y);
			const intact = step();
			view.primePrediction(seed, x - 1, y);
			const watch = update(breach);
			const wrongSeed = view.primePrediction(seed + 1, x, y);
			const primed = view.primePrediction(seed, x, y);
			const early = step();
			view.setFocus(seed, x, y);
			const published = JSON.parse(update(breach));
			const focused = step();
			update([]);
			const repaired = step();
			// A stale observer must not replace a focused repair, even
			// when priming again after leaving the prediction slot.
			view.setFocus(seed, x - 1, y);
			view.primePrediction(seed, x - 1, y);
			update(breach);
			view.primePrediction(seed, x, y);
			return { intact, watch, wrongSeed, primed, early, published, focused, repaired, again: step() };
		} finally {
			view.free();
		}
	}, PIT_WORLD.defaultSeed);
	assert.equal(result.watch, undefined);
	assert.equal(result.wrongSeed, false);
	assert.equal(result.primed, true);
	assert.equal(result.published.city[128], 3 << 2, 'focus must still publish to targeting');
	assert.ok(result.intact[3] < 0 && result.focused[3] > 12, 'car must hit the wall only while intact');
	assert.deepEqual(result.early, result.focused);
	assert.deepEqual(result.repaired, result.intact);
	assert.deepEqual(result.again, result.repaired);
});

test('replacing a terrain surface drops its strip bounds, and restoring the soil restores the view',
	{ timeout: 120_000 }, async t => {
	const page = await canvas(t);
	const result = await page.evaluate(async ({ defaultSeed: seed, roomSize }) => {
		const glue = await import('/mobpit_renderer.js');
		await glue.default();
		const view = await glue.PitRenderer.mount(document.querySelector('canvas'), false);
		const x = 2, y = -2;
		view.setFocus(seed, x, y);
		view.setCamera(-Math.PI / 2, .69, 8);
		view.setFollow(x * roomSize + 5, 1, y * roomSize, 2000);
		// An absolute five-row excavation report over the dry lane.
		const cuts = [];
		const side = Math.sqrt(glue.terrainSamples(seed, x, y).length);
		const center = Math.floor(side * side / 2) + 10;
		for (let row = -2; row <= 2; row++) {
			const start = center + row * side - 2;
			cuts.push(start & 255, start >> 8, 5, 3, 6, 9, 6, 3);
		}
		const edit = new Uint8Array(cuts);
		const capture = async report => {
			if (!view.observeEarth(seed, x, y, report, new Uint8Array())) throw new Error('lost the local room');
			view.render(0);
			return view.readback();
		};
		const wrongSeed = view.observeEarth(seed + 1, x, y, edit, new Uint8Array());
		for (let i = 0; i < 3; i++) view.render(0);
		const initial = await capture(new Uint8Array());
		const cut = await capture(edit);
		const repeated = await capture(edit);
		const back = await capture(new Uint8Array());
		let changed = 0;
		for (let i = 0; i < initial.length; i++) {
			if (initial[i] === back[i] && cut[i] === repeated[i] && Math.abs(cut[i] - initial[i]) > 10) changed++;
		}
		const levels = quality => {
			view.setLod(quality !== null);
			if (quality !== null) view.setGeometryBudget(quality);
			view.render(0);
			return Array.from(view.lodCounts());
		};
		return { wrongSeed, changed, low: levels(0), ultra: levels(3), full: levels(null) };
	}, PIT_WORLD);
	t.diagnostic(JSON.stringify(result));
	assert.equal(result.wrongSeed, false);
	const count = levels => levels.reduce((a, b) => a + b, 0);
	assert.deepEqual(result.full, [count(result.low), 0, 0]);
	assert.equal(count(result.ultra), count(result.low));
	assert.ok(result.ultra[0] > result.low[0]);
	assert.ok(result.changed > 100, 'no repeatable terrain change, channels=' + result.changed);
});
