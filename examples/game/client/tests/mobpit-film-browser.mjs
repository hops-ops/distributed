/** Shader validation on a device, including changes to the live graph. */
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import test from 'node:test';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { stages } from '../src/mobpit/render-quality.ts';
import { evaluateRenderer, wardrobe } from './helpers/renderer-fixture.mjs';

const output = process.env.MOBPIT_RENDER_REPORT;
const options = { timeout: 420_000 };

// Exercise the production WGSL with analytically known inputs. A fixed
// plane through the near clip has a depth of zero in conventional WebGPU.
test('the film resolves near normals, linear probes and light paths through adjoining rooms', options, async () => {
	const shader = file => readFile(new URL('../../../../distributed_game_three/src/gpu/optics/' + file + '.wgsl', import.meta.url), 'utf8');
	const source = (await shader('view')) + (await shader('field')) + (await shader('surface'))
		.replace('@binding(0)', '@binding(2)').replace('depth_multisampled_2d', 'depth_2d')
		+ (await shader('air')).split('fn effect(')[0];
	const results = await evaluateRenderer(4, 4, async source => {
		const device = await (await navigator.gpu.requestAdapter()).requestDevice();
		const gpu = GPUBufferUsage;
		const tex = GPUTextureUsage;
		const bytes = 11 * 16;
		const output = device.createBuffer({ size: bytes, usage: gpu.STORAGE | gpu.COPY_SRC });
		const read = device.createBuffer({ size: bytes, usage: gpu.MAP_READ | gpu.COPY_DST });
		const depth = device.createTexture({ size: [1920, 1080], format: 'depth32float',
			usage: tex.RENDER_ATTACHMENT | tex.TEXTURE_BINDING });
		const probes = device.createTexture({ size: [13, 7 * 13], format: 'rgba16float',
			usage: tex.COPY_DST | tex.TEXTURE_BINDING });
		// One lit cell (1, 1/2, 1/4, 1) with dark neighbours.
		device.queue.writeTexture({ texture: probes, origin: [6, 6 * 7 + 3] },
			new Uint16Array([0x3c00, 0x3800, 0x3400, 0x3c00]), {}, [1, 1]);
		const sampler = device.createSampler({ minFilter: 'linear', magFilter: 'linear' });
		const module = device.createShaderModule({ code: source + `
			@group(0) @binding(0) var<storage, read_write> output: array<vec4f,11>;
			var<private> params:array<vec4f,16>;
			// Both rooms are sunlit. A sample in the outdoor notch would
			// be dark, even if the total length happened to be correct.
			fn sunlight(p:vec4f,soft:f32)->f32 {
				return select(1.,0.,p.x>2. && p.z<4.);
			}
			fn through(p:vec3f,d:vec3f,limit:f32)->f32 {
				let shadow=mat4x4f(vec4(1.,0.,0.,0.),vec4(0.,1.,0.,0.),
					vec4(0.,0.,1.,0.),vec4(0.,0.,0.,1.));
				return local_scattering(p,normalize(d),limit,shadow,vec2(.5));
			}
			@compute @workgroup_size(1)
			fn run() {
				let distances=array(.2,1.,3.);
				for (var i=0; i<6; i++) {
					params[0]=vec4(.9,.5,distances[i%3],500.);
					params[1]=vec4(select(vec2(1280.,720.),vec2(1920.,1080.),i>=3),0.,0.);
					output[i]=effect(vec2(.5));
				}
				params[9]=vec4(0.,0.,0.,1.);
				let lit=vec3(18.,6.,18.);
				let far=vec3(99.,6.,18.);
				output[6]=irradiance(lit+vec3(1.5,0.,0.));
				output[7]=irradiance(lit+vec3(1.5,1.,1.5));
				output[8]=vec4(rain_exposure(lit), rain_exposure(lit+vec3(3.,0.,0.)),
					rain_exposure(far),irradiance(far).w);
				params[0]=vec4(0.,0.,0.,3.);
				params[2].w=.15;
				params[10]=vec4(0.,0.,2.,6.);
				params[5].w=2.;
				params[6]=vec4(4.,4.,6.,0.);
				let start=vec3(0.,1.,1.);
				let diagonal=vec3(1.,0.,1.);
				let east=vec3(1.,0.,0.);
				output[9]=vec4(through(start,diagonal,7.),
					through(vec3(4.,1.,5.),-diagonal,7.),
					through(start,diagonal,3.5),through(vec3(1.,1.,5.),east,8.));
				output[10]=vec4(through(vec3(2.25,1.,5.),east,.875),
					through(vec3(2.25,1.,2.),east,8.),
					through(vec3(1.,4.,5.),east,8.),through(start,east,1.25));
			}
		` });
		const pipeline = await device.createComputePipelineAsync({ layout: 'auto', compute: { module, entryPoint: 'run' } });
		const encoder = device.createCommandEncoder();
		encoder.beginRenderPass({ colorAttachments: [], depthStencilAttachment: {
			view: depth.createView(), depthLoadOp: 'clear', depthStoreOp: 'store', depthClearValue: 0
		} }).end();
		const pass = encoder.beginComputePass();
		pass.setPipeline(pipeline);
		for (const [id, bindings] of [[{ buffer: output }], [probes.createView(), sampler, depth.createView()]].entries()) {
			pass.setBindGroup(id, device.createBindGroup({ layout: pipeline.getBindGroupLayout(id),
				entries: bindings.map((resource, binding) => ({ binding, resource })) }));
		}
		pass.dispatchWorkgroups(1);
		pass.end();
		encoder.copyBufferToBuffer(output, 0, read, 0, bytes);
		device.queue.submit([encoder.finish()]);
		await read.mapAsync(GPUMapMode.READ);
		const values = Array.from(new Float32Array(read.getMappedRange()));
		read.unmap();
		device.destroy();
		return values;
	}, source);
	const expected = [
		...[.2, 1, 3, .2, 1, 3].flatMap(z => [0, 0, -1, z]),
		.5, .25, .125, .5, .125, .0625, .03125, .125, 1, 0, 0, 1,
		...[3 * Math.SQRT2, 3 * Math.SQRT2, 2 * Math.SQRT2, 3, .875, 0, 0, 1.25]
			.map(metres => 1 - Math.exp(-.15 * metres))
	];
	results.forEach((v, i) => assert.ok(Math.abs(v - expected[i]) < .002, 'word ' + i + ' = ' + v));
});


test('the rainy HDR pipeline changes live inputs, retires scratch textures and resumes temporal output', options, async () => {
	const result = await evaluateRenderer(512, 288, async ({ seed, side, count, save }) => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		const r = await PitRenderer.mount(canvas, true, 0, false, undefined, undefined, 'upscale', 'high');
		const { device } = canvas.getContext('webgpu').getConfiguration();
		const errors = [];
		device.addEventListener('uncapturederror', event => errors.push(event.error.message));
		const open = GPUCommandEncoder.prototype.beginRenderPass;
		const shadowWidths = [];
		let fullscreen = 0;
		GPUCommandEncoder.prototype.beginRenderPass = function (descriptor) {
			const pass = open.call(this, descriptor);
			if (descriptor.label === 'fullscreen effect') fullscreen++;
			if (descriptor.label === 'shadow depth') {
				const viewport = pass.setViewport;
				pass.setViewport = function (...args) {
					shadowWidths.push(args[2]);
					return viewport.apply(this, args);
				};
			}
			return pass;
		};
		let displayTargets = 0, temporalDepths = 0;
		// Hold the same references a cached draw could. Replacing the atlas
		// must release the allocation without waiting for garbage collection.
		const shadowAtlases = new Set();
		const liveShadows = () => [...shadowAtlases].map(t => [t.width, t.depthOrArrayLayers]);
		const createTexture = GPUDevice.prototype.createTexture;
		GPUDevice.prototype.createTexture = function (descriptor) {
			const texture = createTexture.call(this, descriptor);
			if (descriptor.label === 'shadow atlas' && texture.width > 1) shadowAtlases.add(texture);
			if (texture.format === 'rgba16float' && texture.width === 512 && texture.height === 288) {
				displayTargets++;
			}
			if (descriptor.label === 'Last temporal depth') temporalDepths++;
			return texture;
		};
		const dispose = GPUTexture.prototype.destroy;
		const retired = [];
		GPUTexture.prototype.destroy = function () {
			shadowAtlases.delete(this);
			if (['rgba16float', 'rg16float'].includes(this.format)) retired.push([this.width, this.height]);
			return dispose.call(this);
		};
		try {
			r.setReducedMotion(true);
			r.setFocus(seed, 20, -60);
			r.worldMode(0, false, false);
			r.setFollow(20 * side, 1.2, -60 * side, 3000);
			r.setCamera(5.1 - Math.PI / 2, Math.PI / 2 - .32, 9.5);
			r.setDaylight(20.5, .25, 0, false);
			r.setWeather(1);
			r.setLightBudget(32);
			// A replay can open on an inspection before its first temporal sample.
			r.inspectFilm(2, 7);
			r.render(0);
			await device.queue.onSubmittedWorkDone();
			const startup = { temporal: [...r.temporalStats()], bytes: r.filmStats()[6] };
			r.inspectFilm(0, 7);
			for (let i = 0; i < 32; i++) {
				r.render(1000 / 60);
				await device.queue.onSubmittedWorkDone();
			}
			const read = async (stage, mask = 7) => {
				r.inspectFilm(stage, mask);
				fullscreen = 0;
				r.render(0);
				await device.queue.onSubmittedWorkDone();
				const data = await r.readback();
				const header = new DataView(data.buffer, data.byteOffset);
				const width = header.getUint32(0, true), height = header.getUint32(4, true);
				const pixels = data.subarray(8);
				let min = 255, max = 0, sum = 0, dark = 0, bright = 0;
				for (let i = 0; i < pixels.length; i += 4) {
					const v = (pixels[i] + 2 * pixels[i + 1] + pixels[i + 2]) / 4;
					sum += v;
					if (v < 64) dark++;
					if (v > 205) bright++;
					min = Math.min(min, v);
					max = Math.max(max, v);
				}
				let png;
				if (save) {
					const image = document.createElement('canvas');
					image.width = width;
					image.height = height;
					const ctx = image.getContext('2d');
					ctx.putImageData(new ImageData(new Uint8ClampedArray(pixels), width, height), 0, 0);
					png = image.toDataURL().split(',')[1];
				}
				const area = width * height;
				return { stage, width, height, mean: sum / area, range: max - min, png, fullscreen,
					dark: dark / area, bright: bright / area,
					temporal: [...r.temporalStats()], film: [...r.filmStats()] };
			};
			const views = [await read(0)];
			retired.length = 0;
			for (let i = 1; i < count; i++) views.push(await read(i));
			const retiredAtRaw = retired.slice();
			const targetsAtRaw = displayTargets;
			r.render(0);
			await device.queue.onSubmittedWorkDone();
			const moreTargets = displayTargets - targetsAtRaw;
			retired.length = 0;
			const back = await read(0);
			const freedStill = retired.some(([w, h]) => w === 512 && h === 288);
			// Switch between raw, contact-shaded and fully lit HDR inputs
			// without resizing either the scene or the display.
			const colors = displayTargets, depths = temporalDepths;
			const allocations = () => [displayTargets - colors, temporalDepths - depths];
			const bypass = await read(0, 0);
			// These lights can use an identical scratch slot. History
			// depends on what it holds, not just its texture identity.
			const indirect = await read(0, 1), air = await read(0, 4), sameAir = await read(0, 4);
			const resets = [indirect, air, sameAir].map(v => v.temporal[6]);
			const levels = [], lowShadows = [], residentShadows = [];
			for (const tier of [0, 1, 3, 2]) {
				r.setQuality(tier);
				r.setLightBudget(32);
				levels.push(await read(0));
				if (tier === 0) {
					for (const enabled of [true, false]) {
						r.setDetailShadows(enabled);
						shadowWidths.length = 0;
						r.render(0);
						await device.queue.onSubmittedWorkDone();
						lowShadows.push(shadowWidths.slice());
						residentShadows.push(liveShadows());
					}
				}
			}
			const first = await read(0);
			const transitions = allocations();
			r.setFramePixels(320 * 180);
			// Switching to normals retires the last HDR source. A pending
			// motion preview must never bind that previous frame's texture.
			r.setMotionDebug(true);
			const inspection = await read(2);
			r.setMotionDebug(false);
			const small = await read(0);
			r.setFramePixels(512 * 288);
			const restored = await read(0);
			const resized = allocations();
			// Use deterministic submission and timestamp samples to exercise
			// the actual Wasm policy without depending on host load. Draw after
			// each change to verify the bound resources match the new plan.
			const adaptive = [];
			let at = 0;
			for (const sample of [
				[18, 5, 0], [4, 12, 0, 20, 2, 1, 14],
				[4, 12, 0, 20, 14, 1, 2], [4, 12, 0, 20, 2, 14, 1]
			]) {
				r.observeQuality(at, new Float32Array());
				let changes = 0;
				const cost = new Float32Array(sample);
				for (let i = 0; i <= 75; i++, at += 20) if (r.observeQuality(at, cost)) changes++;
				r.render(0);
				await device.queue.onSubmittedWorkDone();
				const film = r.filmStats();
				adaptive.push([changes, ...film.slice(0, 4), film[13]]);
			}
			r.setFrameBudgets(2, 2, 2, 2);
			r.render(0);
			await device.queue.onSubmittedWorkDone();
			const resumed = [...r.filmStats()];
			// Hold the lens, sun, scene size and film tier fixed. A lighting
			// change still affects pixels whose motion and depth are unchanged.
			const direct = [];
			const before = r.temporalStats()[6];
			const present = async () => {
				r.render(0);
				await device.queue.onSubmittedWorkDone();
				direct.push([r.temporalStats()[6] - before, r.localLightStats()[1]]);
			};
			r.setFrameBudgets(2, 0, 2, 2);
			await present();
			r.setLightBudget(64);
			await present();
			r.setLightBudget(17);
			await present();
			r.setDetailShadows(false);
			await present();
			// A tier restoration and the live shadow override can both run
			// before a draw. No reset for a transient close map or light cap.
			r.setFrameBudgets(2, 0, 2, 2);
			r.setLightBudget(17);
			r.setDetailShadows(false);
			await present();
			r.setFrameBudgets(2, 0, 0, 2);
			r.setLightBudget(17);
			await present();
			r.setFrameBudgets(2, 2, 2, 2);
			await present();
			residentShadows.push(liveShadows());
			// At noon the town no longer submits window lights. Even on
			// a device without timestamp queries, reduce a budget that
			// actually affects this view and retain the cap for night.
			r.setDaylight(13, .25, 0, false);
			r.setFrameBudgets(2, 2, 2, 0);
			r.render(0);
			await device.queue.onSubmittedWorkDone();
			const lights = r.localLightStats()[1];
			const slowQueue = new Float32Array([4, 40, 0]);
			for (let i = 0; i <= 75; i++, at += 20) r.observeQuality(at, slowQueue);
			r.render(0);
			await device.queue.onSubmittedWorkDone();
			const noon = [...r.filmStats().slice(0, 4)];
			return { startup, views, back, bypass, levels, first, inspection, small, restored, errors, retiredAtRaw,
				lowShadows, residentShadows, moreTargets, freedStill, resets, transitions, resized, adaptive, resumed, direct, lights, noon };
		} finally {
			GPUCommandEncoder.prototype.beginRenderPass = open;
			GPUDevice.prototype.createTexture = createTexture;
			GPUTexture.prototype.destroy = dispose;
			r.free();
			device.destroy();
		}
	}, { seed: PIT_WORLD.defaultSeed, side: PIT_WORLD.roomSize, count: stages.length, save: !!output });
	const { views, back, bypass, levels, first, small, restored, errors, retiredAtRaw } = result;
	console.log('film stages', views.map(v => [stages[v.stage], v.mean.toFixed(1), v.range, v.film[13]]));
	if (output) {
		await mkdir(output, { recursive: true });
		for (const v of views) {
			await writeFile(join(output, 'film-' + stages[v.stage] + '.png'), Buffer.from(v.png, 'base64'));
		}
	}
	assert.deepEqual(errors, []);
	// Normals and reconstruction each need one scene-sized RGBA16F texture.
	assert.deepEqual(result.startup.temporal.slice(0, 6), [2, 384, 216, 512, 288, 0]);
	assert.equal(result.startup.bytes, 384 * 216 * 16);
	assert.deepEqual(result.inspection.temporal.slice(0, 5), [2, 240, 135, 320, 180]);
	assert.equal(result.inspection.film[6], 240 * 135 * 16);
	assert.equal(result.inspection.temporal[5], first.temporal[5]);
	assert.ok(views[2].fullscreen > 0);
	assert.equal(result.inspection.fullscreen, views[2].fullscreen, 'no motion overlay on normals');
	assert.deepEqual(result.direct.map(([resets]) => resets), [1, 1, 2, 3, 3, 4, 5],
		'reject stale lighting once per change in the presented light cap or shadow maps');
	assert.deepEqual(result.direct.slice(0, 6).map(([, count]) => count), [64, 64, 17, 17, 17, 17]);
	assert.ok(result.direct.at(-1)[1] > 64);
	assert.deepEqual(result.adaptive, [
		[1, 1, 2, 2, 2, 7], [1, 1, 2, 2, 1, 5], [1, 1, 2, 1, 1, 5], [1, 1, 1, 1, 1, 5]
	]);
	assert.deepEqual(result.resumed.slice(0, 4), [2, 2, 2, 2]);
	assert.equal(result.resumed[13], 7);
	assert.ok(result.lights <= 64, 'daytime sources fit the smallest list');
	assert.deepEqual(result.noon, [2, 2, 1, 0]);
	assert.equal(result.moreTargets, 0, 'repeat inspection reuses the display texture');
	assert.ok(result.freedStill, 'normal resolve retires the unjittered display texture');
	assert.equal(result.resets[0] + 1, result.resets[1]);
	assert.equal(result.resets[1], result.resets[2]);
	assert.deepEqual(result.transitions, [0, 0], 'changing illumination retains both color histories and depth');
	// Each resize replaces depth. Only the return to 512×288 counts
	// toward the original display-size color allocations.
	assert.deepEqual(result.resized, [2, 2]);
	assert.ok(levels.every(v => v.range > 0));
	assert.deepEqual(result.lowShadows, [[2048, 2048], [1024]], 'each map must fill its atlas layer');
	assert.deepEqual(result.residentShadows, [[[2048, 2]], [[1024, 1]], [[2048, 2]]],
		'only the current atlas remains allocated after manual and adaptive shadow changes');
	const initial = views[0];
	// A washed-out intersection can still have black pixels and white lamps.
	// Measure the area they cover in this fixed 20:30 view through the rain.
	assert.ok(initial.dark > .2, 'wet asphalt and unlit façades stay dark between pools of light');
	assert.ok(initial.bright > .001 && initial.bright < .06, 'lamps remain bright and local in mist');
	assert.deepEqual(initial.temporal.slice(0, 5), [2, 384, 216, 512, 288]);
	assert.equal(initial.film[13], 7);
	assert.ok(initial.film[4] > initial.film[5] && initial.film[6] > 0);
	assert.ok(initial.film[8] > 0 && initial.film[9] > 0 && initial.film[11] > 0);
	assert.ok(initial.film[15] > 0, 'intact city members intercept diffuse probe lighting');
	console.log('probe paths', { blocked: initial.film[15], newTests: initial.film[16] });
	for (const v of views) {
		assert.deepEqual([v.width, v.height], [512, 288]);
		assert.equal(v.film[12], v.stage);
		assert.equal(v.temporal[5], initial.temporal[5], 'debug views are not history samples');
		assert.ok(v.range > 0, stages[v.stage] + ' must have spatial variation');
	}
	assert.deepEqual(views.map(v => v.film[13]), [7, 0, 0, 1, 2, 4, 1, 0, 0, 0, 0]);
	assert.equal(views.at(-1).film[6], 0, 'raw scene owns no pool targets');
	assert.ok(retiredAtRaw.some(([w, h]) => w === 384 && h === 216), 'release scene-resolution scratch targets');
	assert.equal(back.temporal[6], initial.temporal[6] + 1);
	assert.equal(bypass.film[13], 0);
	assert.ok(bypass.film[6] < initial.film[6]);
	assert.deepEqual(levels.map(v => v.film[13]), [0, 5, 7, 7]);
	assert.ok(levels[2].film[6] > levels[3].film[6]);
	assert.ok(small.width < first.width && small.height < first.height);
	assert.equal(restored.width, first.width);
	assert.equal(restored.height, first.height);
	assert.ok(restored.temporal[6] >= first.temporal[6] + 2);
});

test('dry streets and delayed wall replacements agree with probe and temporal history', options, async () => {
	const result = await evaluateRenderer(448, 252, async ({ defaultSeed: seed, roomSize }) => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		const r = await PitRenderer.mount(canvas, true, 0, false, undefined, undefined, 'native', 'high');
		const { device } = canvas.getContext('webgpu').getConfiguration();
		try {
			r.setReducedMotion(true);
			r.setFocus(seed, 20, -60);
			r.worldMode(0, false, false);
			r.setFollow(20 * roomSize + 12, 1.2, -60 * roomSize + 1.9, 3000);
			r.setCamera(5.1 - Math.PI / 2, Math.PI / 2 - .32, 6.5);
			r.setDaylight(20.5, .25, 0, false);
			r.setWeather(3);
			r.setLightBudget(32);
			const draw = async dt => {
				r.render(dt);
				await device.queue.onSubmittedWorkDone();
				const film = r.filmStats(), temporal = r.temporalStats();
				return { resets: temporal[6], edits: temporal[10], probes: film[11], rebuilt: film[10],
					sources: film[8], lit: film[9], mask: film[13] };
			};
			for (let i = 0; i < 32; i++) await draw(50);
			// A dry finish still reflects local lamps and the surrounding sky.
			// The stage remains available without rain or an exposed floor.
			r.inspectFilm(4, 7);
			const inspection = await draw(0);
			const data = (await r.readback()).subarray(8);
			const dryReflection = data.some((v, i) => i % 4 !== 3 && v > 0);
			r.inspectFilm(0, 7);
			const night = await draw(0);
			// The author can scrub solar time with animation paused. Keep
			// the cached masonry survey and update just the light field.
			r.setDaylight(13, .25, 0, false);
			const noon = await draw(0);
			r.setDaylight(20.5, .25, 0, false);
			const back = await draw(0);
			r.setDaylight(20.5, .25, 0, false);
			const frames = [await draw(0)];
			const remove = (rx, member) => {
				const city = Array((member >> 2) + 1).fill(0);
				city[member >> 2] = 3 << (2 * (member & 3));
				return { rx, ry: -60, city, loose: [], damage: [] };
			};
			// The subject is eight metres from the eastern boundary, just
			// outside the seven-metre priority band for that second block.
			// Freeze time so a periodic survey cannot cover a missed edit.
			r.observePieces(JSON.stringify([remove(20, 513), remove(21, 1280)]));
			for (let i = 0; i < 3; i++) frames.push(await draw(0));
			// The articulated entry leaves have their own draw. Keep the
			// south bay open and change just the Guild Hall's front door.
			const door = remove(20, 2016 + 2 * 2);
			door.city[128] = 3 << 2;
			r.observePieces(JSON.stringify([door]));
			const swung = await draw(0);
			// Scrub an occupied car into and out of a paused view. Direct
			// headlamps and their diffuse spill must disappear together.
			const body = async name => new Uint8Array(await (await fetch('/vesper/' + name + '.glb')).arrayBuffer());
			r.setAvatars(await body('kael'), await body('lyra'));
			const car = { k: 'remote', kind: 'player', rx: 20, ry: -60,
				x: 10, y: 0, z: 0, hp: 100, drive: 121, travel: 5 };
			const parked = await draw(0);
			const beams = [];
			for (const actors of [[car], [], []]) {
				r.sync(JSON.stringify(actors), 0);
				const state = await draw(0);
				beams.push([state.probes - parked.probes, r.localLightStats()[0]]);
			}
			const fire = [];
			const baseline = r.temporalStats()[6];
			for (const lit of [true, false, false, true]) {
				if (!r.setFire('brazier', 'auto', lit)) throw Error('fire preset unavailable');
				fire.push((await draw(0)).resets - baseline);
			}
			return { dryReflection, inspection, night, noon, back, frames, door: swung, beams, fire };
		} finally {
			r.free();
			device.destroy();
		}
	}, PIT_WORLD);
	console.log('city replacements', result);
	assert.equal(result.inspection.mask, 2);
	assert.ok(result.dryReflection, 'dry polished materials reflect their surroundings');
	const [before, hall, east, settled] = result.frames;
	const { night, noon, back } = result;
	assert.ok(night.sources > noon.sources && night.lit > noon.lit, 'noon removes lamp bounce on paused views');
	assert.deepEqual([back.sources, back.lit], [night.sources, night.lit]);
	assert.deepEqual([noon, back, before].map(frame => frame.resets - night.resets), [1, 2, 2],
		'only changes to the sun discard temporal lighting');
	assert.deepEqual([noon.probes, back.probes, before.probes].map(n => n - night.probes), [1, 2, 2]);
	assert.equal(noon.rebuilt + back.rebuilt, 0, 'relighting reuses the shelter survey');
	assert.equal(before.mask & 2, 2);
	assert.deepEqual(result.frames.map(f => f.edits), [0, 1, 1, 0], 'invalidate each wall on its own mesh swap');
	assert.deepEqual(result.frames.map(f => f.probes - before.probes), [0, 1, 2, 2]);
	assert.ok(hall.rebuilt > 0 && east.rebuilt > 0);
	assert.equal(result.door.probes, settled.probes, 'an articulated door change needs no survey');
	assert.deepEqual(result.beams.map(([updates]) => updates), [1, 2, 2],
		'paused headlights refresh the field only when they change');
	assert.equal(result.beams[0][1] - result.beams[1][1], 2, 'both headlamps leave the direct list');
	assert.deepEqual(result.fire, [0, 1, 1, 2], 'discard earlier illumination only on a hearth switch');
	assert.equal(settled.resets, before.resets, 'local changes retain the rest of the view');
});

test('Guild Hall window bars, swinging doors and a wall breach change the developed image locally', options, async () => {
	const light = await evaluateRenderer(640, 360, async ({ defaultSeed: seed, roomSize, wardrobe }) => {
		const { default: init, PitRenderer, prepareAvatars } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		const r = await PitRenderer.mount(canvas, true, 0, false, undefined, undefined, 'native', 'high');
		const { device } = canvas.getContext('webgpu').getConfiguration();
		try {
			const library = await prepareAvatars(new Uint8Array(await (await fetch('/' + wardrobe)).arrayBuffer()));
			try { library.install(r); } finally { library.free(); }
			const rx = 20, ry = -60;
			r.setFocus(seed, rx, ry);
			r.worldMode(0, false, true);
			r.setDetailShadows(true);
			r.setWeather(3);
			r.setDaylight(8.7, .25, 0, false);
			const aim = (x, y, eye, bearing, pitch) => {
				r.setCamera(bearing - Math.PI / 2, Math.PI / 2 - pitch, 3.5);
				r.setFollow(rx * roomSize + x, eye, ry * roomSize + y, 5000);
			};
			const expose = async (count, visitors = []) => {
				const packet = JSON.stringify(visitors);
				for (let i = 0; i < count + 5; i++) {
					const ms = i < count ? 33 : 0;
					r.sync(packet, ms);
					r.render(ms);
					await device.queue.onSubmittedWorkDone();
				}
				const image = await r.readback();
				const size = new DataView(image.buffer, image.byteOffset);
				const w = size.getUint32(0, true), h = size.getUint32(4, true);
				// Use broad regions of the 16:9 frame to allow for subpixel
				// differences in shadow filtering and temporal jitter.
				return (x0, y0, x1, y1) => {
					const values = [];
					for (let y = Math.round(y0 * h); y < y1 * h; y++) {
						for (let x = Math.round(x0 * w); x < x1 * w; x++) {
							const k = 8 + 4 * (y * w + x);
							values.push(.2126 * image[k] + .7152 * image[k + 1] + .0722 * image[k + 2]);
						}
					}
					values.sort((a, b) => a - b);
					const n = values.length;
					return { mean: values.reduce((a, b) => a + b, 0) / n,
						range: values[Math.floor(.95 * n)] - values[Math.floor(.05 * n)],
						white: values.filter(v => v > 243).length / n };
				};
			};
			aim(10.9, 7.45, .79, 3.14, .23);
			const rug = sample => sample(.44, .49, .57, .56).mean;
			const shadow = sample => sample(.444, .694, .544, .83).mean;
			const closed = await expose(48);
			const open = await expose(34, [{ k: 'guest', kind: 'mob', rx, ry, x: 10.3, y: 4.23, hp: 100 }]);
			aim(9.1, 6.1, .62, 3.48, .32);
			const boards = sample => sample(.462, .62, .693, .918);
			const intact = boards(await expose(32));
			const city = Array(506).fill(0);
			city[128] = 3 << 2; // south bay
			city[505] = 3; // neighbouring section
			r.observePieces(JSON.stringify([{ rx, ry, city, loose: [], damage: [] }]));
			const broken = boards(await expose(35));
			return { rug: rug(open) - rug(closed), shadow: shadow(open) - shadow(closed),
				window: closed(.18, .555, .305, .702), intact, broken, fallback: r.filmStats()[14] };
		} finally {
			r.free();
			device.destroy();
		}
	}, { ...PIT_WORLD, wardrobe });
	console.log('Guild Hall sunlight', light);
	assert.equal(light.fallback, 0);
	assert.ok(light.window.range > 35, 'mullions separate bright patches on the floor');
	assert.ok(light.rug > 35 && Math.abs(light.shadow) < 18, 'opening the doors lights only the near end of the rug');
	assert.ok(light.broken.mean > light.intact.mean + 6, 'removing the wall admits direct light');
	assert.ok(Math.max(light.intact.white, light.broken.white) < .15, 'the sunlit boards retain their finish');
});

test('Play frames the same walker across displays and lights cotton in street shade and sun', options, async () => {
	const readings = await evaluateRenderer(640, 360, async ({ defaultSeed: seed, roomSize, wardrobe }) => {
		const { default: init, PitRenderer, prepareAvatars } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		const r = await PitRenderer.mount(canvas, true, 0, false, undefined, undefined, 'native', 'high');
		const { device } = canvas.getContext('webgpu').getConfiguration();
		try {
			const library = await prepareAvatars(new Uint8Array(await (await fetch('/' + wardrobe)).arrayBuffer()));
			try { library.install(r); } finally { library.free(); }
			const rx = 20, ry = -60, x = 0, y = -6;
			const person = JSON.stringify([{ k: 'hero', kind: 'player', mine: true, avatar: 1, rx, ry, x, y, z: 0,
				hp: 100, look: 818113699, gear: 26, face: Math.PI / 2 }]);
			r.setFocus(seed, rx, ry);
			r.worldMode(0, false, true);
			r.setDetailShadows(true);
			r.setWeather(3);
			r.setCameraBearing(-Math.PI / 2);
			r.setReducedMotion(true);
			r.setCameraPreset('exploration');
			r.setReducedMotion(false);
			r.setFollow(rx * roomSize + x, 1.2, ry * roomSize + y, 5000);
			const frame = async dt => {
				r.sync(person, dt);
				r.render(dt);
				await device.queue.onSubmittedWorkDone();
			};
			// Let the block and its shadow casters arrive. Hold the pose
			// and weather fixed while the two lighting histories settle.
			r.setDaylight(15.6, .25, 0, false);
			for (let i = 0; i < 36; i++) await frame(33);
			const measure = async hour => {
				r.setDaylight(hour, .25, 0, false);
				for (let i = 0; i < 14; i++) await frame(0);
				const [cx, cy] = r.project(rx * roomSize + x, 1.18, ry * roomSize + y);
				const image = await r.readback();
				const width = new DataView(image.buffer, image.byteOffset).getUint32(0, true);
				const rgba = image.subarray(8);
				// The final frame includes sky behind every cutout. A replay
				// saved as PNG must not expose the hair's coverage mask.
				let transparent = 0;
				for (let i = 3; i < rgba.length; i += 4) if (rgba[i] !== 255) transparent++;
				const samples = [];
				for (let j = -20; j < 20; j++) for (let i = -12; i < 12; i++) {
					const k = 4 * ((Math.round(cy) + j) * width + Math.round(cx) + i);
					samples.push(.2126 * rgba[k] + .7152 * rgba[k + 1] + .0722 * rgba[k + 2]);
				}
				samples.sort((a, b) => a - b);
				return { median: samples[480], range: samples[912] - samples[48], transparent };
			};
			const shade = await measure(15.6), sun = await measure(12.5);
			// At constant height the native camera reveals more world on
			// each side without changing the shoulder shift in pixels.
			const views = [];
			for (const width of [640, 480, 840]) {
				canvas.style.width = width + 'px';
				await frame(0);
				// In the close orbit the feet are below the crop. Project visible
				// landmarks so a missing point cannot masquerade as a short walker.
				const at = height => r.project(rx * roomSize + x, height, ry * roomSize + y);
				const [, head] = at(1.8), [shoulder] = at(1.41), [, waist] = at(1);
				views.push({ width, head: head / canvas.clientHeight, waist: waist / canvas.clientHeight,
					offset: width / 2 - shoulder, feetVisible: at(0).length > 0 });
			}
			return { shade, sun, views, fallback: r.filmStats()[14] };
		} finally {
			r.free();
			device.destroy();
		}
	}, { ...PIT_WORLD, wardrobe });
	console.log('Play cotton', readings);
	assert.equal(readings.fallback, 0);
	assert.equal(readings.shade.transparent + readings.sun.transparent, 0, 'developed frames are opaque');
	assert.ok(readings.shade.median > 95 && readings.shade.median < 195, 'cotton retains detail in open shade');
	assert.ok(readings.sun.median > readings.shade.median + 12, 'the hemisphere cannot wash out the sun');
	assert.ok(readings.sun.range > 16, 'the sun resolves the drape across the back');
	for (const { width, head, waist, offset, feetVisible } of readings.views) {
		assert.ok(Math.abs(head - .297) < .004, `head position at ${width}px`);
		assert.ok(Math.abs(waist - .702) < .004, `waist position at ${width}px`);
		assert.ok(Math.abs(offset - 64.4) < 2, `shoulder shift at ${width}px`);
		assert.equal(feetVisible, false, `close shoulder crop at ${width}px`);
	}
});

test('compact Auto defers transport until an upgrade and tolerates a resize while compiling', options, async () => {
	const result = await evaluateRenderer(256, 144, async () => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		const create = GPUDevice.prototype.createShaderModule;
		let optional = 0, local = false;
		GPUDevice.prototype.createShaderModule = function (descriptor) {
			if (descriptor.code.includes('fn leave_tile(') || descriptor.code.includes('fn sample_field(')) optional++;
			if (descriptor.code.includes('fn exposure(') && !descriptor.code.includes('var regions:')) local = true;
			return create.call(this, descriptor);
		};
		let view;
		try {
			view = await PitRenderer.mount(canvas, true, 0, false, undefined, () => true, 'off', 'auto', false);
			// Start with wet surfaces so reflections can run as soon as we upgrade.
			view.setDaylight(20.5, 0.25, 0, false);
			view.setWeather(1);
			view.render(16);
			const startup = { optional, local, stages: [...view.filmStats()] };
			const ready = view.prepareQuality(3);
			// Continue drawing with a different depth attachment before the
			// asynchronous preparation can borrow the live view again.
			canvas.style.width = '208px';
			canvas.style.height = '117px';
			view.render(16);
			await ready;
			view.setQuality(3);
			view.render(16);
			await canvas.getContext('webgpu').getConfiguration().device.queue.onSubmittedWorkDone();
			return { ...startup, upgraded: [...view.filmStats()], repeated: !!view.prepareQuality(2) };
		} finally {
			GPUDevice.prototype.createShaderModule = create;
			view?.free();
		}
	});
	assert.equal(result.optional, 0);
	assert.deepEqual(result.stages.slice(0, 4), [0, 0, 0, 0]);
	assert.equal(result.local, true);
	assert.equal(result.stages[7], 2, 'world and local development only');
	assert.equal(result.stages[6], 0, 'no intermediate exposure or glow textures');
	assert.equal(result.stages[14], 0);
	assert.deepEqual(result.upgraded.slice(0, 4), [3, 3, 3, 3]);
	assert.equal(result.upgraded[13], 7);
	assert.equal(result.upgraded[14], 0);
	assert.equal(result.repeated, false, 'later switches reuse the compiled effects');
});

test('an unsupported optional shader leaves a usable photographic WebGPU scene', options, async () => {
	const result = await evaluateRenderer(320, 180, async seed => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		// Exercise the real effect validation scope, not a mocked renderer.
		const create = GPUDevice.prototype.createShaderModule;
		let rejected = 0;
		GPUDevice.prototype.createShaderModule = function (descriptor) {
			if (descriptor.code.includes('fn leave_tile(')) {
				rejected++;
				descriptor = { ...descriptor, code: 'invalid shader for the optional reflection test' };
			}
			return create.call(this, descriptor);
		};
		let view;
		try {
			view = await PitRenderer.mount(canvas, true, 0, false, undefined, undefined, 'off', 'high');
			view.setFocus(seed, 2, -7);
			view.setFollow(65.5, 2.56, -270.4, 2000);
			view.render(16);
			// First use can include cold pipeline work. Test the fallback
			// pixels after submission, independently of the map watchdog.
			await canvas.getContext('webgpu').getConfiguration().device.queue.onSubmittedWorkDone();
			const pixels = await view.readback();
			return { rejected, info: view.info(), stats: [...view.filmStats()], drawn: pixels.length };
		} finally {
			GPUDevice.prototype.createShaderModule = create;
			view?.free();
		}
	}, PIT_WORLD.defaultSeed);
	assert.equal(result.rejected, 1);
	assert.match(result.info, /basic film/);
	assert.equal(result.stats[3], 0);
	assert.equal(result.stats[7], 5, 'basic film omits both bloom and contacts');
	assert.equal(result.stats[13], 0);
	assert.equal(result.stats[14], 1);
	assert.equal(result.drawn, 8 + 320 * 180 * 4);
});
