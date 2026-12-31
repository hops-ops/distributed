/** Exercise actual motion textures, presented poses and the display-sized resolve. */
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { AIRFIELD_ZONE, PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { evaluateRenderer } from './helpers/renderer-fixture.mjs';

test('temporal resolution follows presented poses through corrections, cuts and a room handoff',
	{ timeout: 360_000 }, async () => {
	const result = await evaluateRenderer(480, 320, async ({ defaultSeed: seed, roomSize }) => {
		const { default: init, PitRenderer, terrainSamples } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		const body = async name => new Uint8Array(await (await fetch('/vesper/' + name + '.glb')).arrayBuffer());
		const r = await PitRenderer.mount(canvas, false, 0, false, undefined, undefined, 'upscale');
		r.setAvatars(await body('kael'), await body('lyra'));
		const hero = { k: 'hero', kind: 'player', mine: true, rx: 2, ry: -2, x: 3, y: 0, z: 0,
			hp: 100, avatar: 1, look: 818113699, gear: 26 };
		const focus = () => r.setFocus(seed, hero.rx, hero.ry);
		const point = () => [hero.rx * roomSize + hero.x, 1.2, hero.ry * roomSize + hero.y];
		const follow = () => r.setFollow(...point(), 3000);
		const sync = (elapsed = 16) => r.sync(JSON.stringify([hero]), elapsed);
		const stats = () => Array.from(r.temporalStats());
		const present = () => { r.render(0); return stats(); };
		const read = async (view = r, contrast = 35) => {
			await canvas.getContext('webgpu').getConfiguration().device.queue.onSubmittedWorkDone();
			const data = await view.readback();
			const header = new DataView(data.buffer, data.byteOffset);
			const size = [header.getUint32(0, true), header.getUint32(4, true)];
			let green = 0, blue = 0, red = 0;
			for (let i = 8; i < data.length; i += 4) {
				const r = data[i], g = data[i + 1], b = data[i + 2];
				if (g > r + contrast && g > b + contrast) green++;
				if (b > r + contrast && b > g + contrast) blue++;
				if (r > g + contrast && r > b + contrast) red++;
			}
			return { size, green, blue, red };
		};
		focus(); follow();
		r.setCamera(-Math.PI / 2, 1.34, 4.6);
		sync();
		const first = present();
		const projected = Array.from(r.project(...point()));
		const picture = await read();
		const afterRead = stats();
		r.setMotionDebug(true);
		// A prediction fully corrected before display should leave no trace.
		hero.x += 0.25; sync(0);
		hero.x -= 0.25; sync(0);
		present();
		const stable = Array.from(r.project(...point()));
		const quiet = await read();
		// Two prediction changes, only the last of which reaches the screen.
		hero.x += 0.25; sync();
		hero.x -= 0.05; sync();
		const before = stats(), moved = present();
		const object = await read();
		r.setCamera(-Math.PI / 2 + 0.04, 1.34, 4.6);
		present();
		const orbit = await read();

		// Dig one central post and restore it. A repeat is a no-op.
		const post = Math.floor(terrainSamples(seed, hero.rx, hero.ry).length / 2);
		const cut = new Uint8Array([post & 255, post >> 8, 1, 5]);
		const observe = cuts => { r.observeEarth(seed, hero.rx, hero.ry, cuts, new Uint8Array()); return present(); };
		// The gallery loses its roof without changing its 24-layer floor.
		const tunnel = new Uint8Array([post & 255, post >> 8, 1, 0xd8, 5]);
		const open = new Uint8Array([post & 255, post >> 8, 1, 0x98]);
		const edits = [cut, cut, new Uint8Array(), tunnel, open, open, new Uint8Array()].map(observe);
		hero.dead = true; sync(); present();
		hero.dead = false; sync();
		const respawn = present(), rejected = await read();

		// Freeze the camera, skeleton and simulation while changing only
		// Vesper's face and nose morphs from 6 to 0 (neutral is 3).
		// Subpixel motion needs a lower contrast threshold than walking.
		const neutral = hero.look, shape = (3 << 22) + (3 << 28);
		hero.x = 6; hero.face = -Math.PI / 2; hero.look = neutral + shape;
		follow(); r.setCamera(-Math.PI / 2, 1.41, 6);
		sync(0); present();
		sync(0); present();
		const frozen = await read(r, 3);
		hero.look = neutral - shape; sync(0); present();
		const reshaped = await read(r, 3);
		hero.look = neutral; hero.face = 0;
		r.setMotionDebug(false);

		hero.x = roomSize / 2 - 0.1; follow(); sync();
		const near = present();
		hero.rx++; hero.x = -roomSize / 2 + 0.1; focus(); follow(); sync();
		const across = present();
		r.setView('first');
		const firstPerson = present();
		r.setFramePixels(240 * 160);
		const resized = present(), pixels = await read();
		hero.rx += 5; focus(); follow(); sync();
		const warp = present();
		r.dispose(); r.free();

		const native = await PitRenderer.mount(canvas, false, 0, false, undefined, undefined, 'native');
		native.setFocus(seed, 2, -2);
		native.setFollow(2 * roomSize, 1, -2 * roomSize, 2000);
		native.setCamera(-Math.PI / 2, 0.65, 6);
		native.setMotionDebug(true);
		// Only the joint moves. Both the mesh and its parent stay put.
		for (const x of [-1, 1]) {
			const loose = [{ id: 1, still: false, pieces: [0, 0], at: [x, 0, 1], turn: [0, 0, 0, 1] }];
			native.observePieces(JSON.stringify([{ rx: 2, ry: -2, damage: [], loose }]));
			native.render(0);
		}
		const stone = await read(native);
		const nativeStats = Array.from(native.temporalStats());
		// Live software WebGPU switches to compact shading after mount.
		// The custom displacement must stay registered on the new program.
		native.spareShaders();
		native.setAvatars(await body('kael'), await body('lyra'));
		native.sync(JSON.stringify([{ ...hero, rx: 2, ry: -2, x: 0 }]), 16);
		native.render(0);
		const compact = Array.from(native.temporalStats());
		native.dispose(); native.free();
		return { first, picture, afterRead, projected, stable, quiet, before, moved, object, orbit, edits,
			respawn, rejected, frozen, reshaped, near, across, firstPerson, resized, pixels, warp, stone, nativeStats, compact };
	}, PIT_WORLD);
	assert.deepEqual(result.nativeStats.slice(0, 7), [1, 480, 320, 480, 320, 2, 0]);
	assert.ok(result.nativeStats[9] > 0 && result.stone.green > 20, JSON.stringify(result.stone));
	assert.deepEqual(result.first.slice(0, 7), [2, 360, 240, 480, 320, 1, 0]);
	assert.deepEqual(result.picture.size, [480, 320]);
	assert.deepEqual(result.afterRead, result.first);
	assert.equal(result.projected.length, 2);
	assert.deepEqual(result.projected, result.stable, 'HUD projection must stay unjittered');
	assert.equal(result.before[5], 2);
	assert.equal(result.moved[5], 3);
	const [, , , , , , , instances, matched, deformed, , commands, bytes] = result.moved;
	assert.ok(instances >= matched && matched > 0 && deformed > 0);
	assert.ok(commands > 0 && commands <= instances && bytes > 0);
	assert.equal(result.quiet.green, 0, 'a corrected prediction must not create movement');
	assert.ok(result.object.green > 50, JSON.stringify(result.object));
	assert.ok(result.object.red > result.quiet.red + 50,
		'moving the hero must reject its old silhouette on newly exposed terrain');
	assert.ok(result.orbit.blue > 5000, JSON.stringify(result.orbit));
	assert.deepEqual(result.edits.map(s => s[10]), [1, 0, 1, 1, 1, 0, 1]);
	assert.ok(result.compact[13] > result.nativeStats[13], 'compact character still has its displacement shader');
	assert.ok(result.edits.every(s => s[6] === 0));
	assert.equal(result.respawn[5], 1);
	assert.ok(result.rejected.red > 0.9 * 480 * 320, 'a respawn discards the entire view');
	assert.equal(result.frozen.green, 0, 'a frozen rig has no facial motion');
	assert.ok(result.reshaped.green > 10, JSON.stringify(result.reshaped));
	assert.equal(result.across[5], result.near[5] + 1);
	assert.equal(result.across[6], result.near[6]);
	assert.ok(result.across[8] > 0, 'a rebased player must match its previous pose');
	let resets = result.across[6];
	for (const cut of [result.firstPerson, result.resized, result.warp]) {
		assert.equal(cut[5], 1);
		assert.equal(cut[6], ++resets);
	}
	assert.deepEqual(result.resized.slice(1, 5), [180, 120, 240, 160]);
	assert.deepEqual(result.pixels.size, [240, 160]);
});

test('the presentation lens respects focus, motion confidence and subpixel velocities', async () => {
	const shader = await readFile(new URL('../../../../distributed_game_three/src/gpu/temporal/resolve.wgsl', import.meta.url), 'utf8');
	const result = await evaluateRenderer(15, 9, async source => {
		const device = await (await navigator.gpu.requestAdapter()).requestDevice();
		device.pushErrorScope('validation');
		const module = device.createShaderModule({ code: 'const UPSCALE = false;\n' + source });
		const pipeline = device.createRenderPipeline({
			layout: 'auto', vertex: { module, entryPoint: 'fullscreen' },
			fragment: { module, entryPoint: 'photograph', targets: [{ format: 'rgba8unorm' }] }
		});
		const size = [15, 9];
		const texture = (format, usage) => device.createTexture({ size, format, usage });
		const sampled = GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST;
		const scene = texture('rgba8unorm', sampled);
		// A point source on the focal plane, against a dark background.
		device.queue.writeTexture({ texture: scene, origin: [7, 4] }, new Uint8Array([255,255,255,255]), {}, [1, 1]);
		const depth = texture('depth32float', GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.RENDER_ATTACHMENT);
		const velocity = texture('rgba16float', GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.RENDER_ATTACHMENT);
		const output = texture('rgba8unorm', GPUTextureUsage.COPY_SRC | GPUTextureUsage.RENDER_ATTACHMENT);
		const lens = device.createBuffer({ size: 112, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST });
		const group = device.createBindGroup({ layout: pipeline.getBindGroupLayout(0), entries: [
			{ binding: 0, resource: { buffer: lens } }, { binding: 2, resource: depth.createView() },
			{ binding: 3, resource: velocity.createView() }, { binding: 4, resource: scene.createView() },
			{ binding: 6, resource: device.createSampler({ magFilter: 'linear', minFilter: 'linear' }) }
		] });
		const bytes = device.createBuffer({ size: 256, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
		async function photograph(distance, motion, confidence) {
			// ResolveView after the matrix and jitter. The focus is 2m, near .1m, infinite far.
			device.queue.writeBuffer(lens, 80, new Float32Array([.35, 2, 5, 1, 10, 0, 0, 0]));
			const encoder = device.createCommandEncoder();
			const attachment = (image, clearValue) => ({ view: image.createView(), loadOp: 'clear', storeOp: 'store', clearValue });
			encoder.beginRenderPass({
				colorAttachments: [attachment(velocity, [motion, 0, confidence, 0])],
				depthStencilAttachment: { view: depth.createView(), depthLoadOp: 'clear',
					depthStoreOp: 'store', depthClearValue: 1 - .1 / distance }
			}).end();
			const pass = encoder.beginRenderPass({ colorAttachments: [attachment(output, [0, 0, 0, 0])] });
			pass.setPipeline(pipeline);
			pass.setBindGroup(0, group);
			pass.draw(3);
			pass.end();
			encoder.copyTextureToBuffer({ texture: output, origin: [7, 4] }, { buffer: bytes }, [1, 1]);
			device.queue.submit([encoder.finish()]);
			await bytes.mapAsync(GPUMapMode.READ);
			const point = new Uint8Array(bytes.getMappedRange())[0];
			bytes.unmap();
			return point;
		}
		const values = [];
		for (const sample of [[2, 0, 1], [2, .01, 1], [2, 4, 0], [2, 1.6, 1], [20, 0, 1]]) {
			values.push(await photograph(...sample));
		}
		const error = await device.popErrorScope();
		device.destroy();
		if (error) throw new Error(error.message);
		return values;
	}, shader);
	assert.deepEqual(result.slice(0, 3), [255, 255, 255]);
	for (const blurred of result.slice(3)) assert.ok(blurred > 0 && blurred < 180);
});

test('removing a wall rejects only the exposed opening, including a newly visible avatar', async () => {
	const shader = name => readFile(new URL('../../../../distributed_game_three/src/gpu/' + name, import.meta.url), 'utf8');
	const result = await evaluateRenderer(9, 3, async shaders => {
		const adapter = await navigator.gpu.requestAdapter();
		const device = await adapter.requestDevice();
		device.pushErrorScope('validation');
		// A stationary surface 24 m away, first as scenery then as a tracked
		// mesh. Use both production fragment shaders with the same depth.
		const module = device.createShaderModule({ code: shaders.join('\n') + `
			fn deform(p: vec3f, n: vec3f, uv: vec2f) -> vec3f { return p; }
			@vertex fn actor(@builtin(vertex_index) i: u32) -> Endpoints {
				let xy = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
				let p = vec4f(xy * 2. - 1., 1. - .05 / 24., 1.);
				return Endpoints(p, p, p);
			}` });
		const size = [9, 3];
		const texture = (format, usage) => device.createTexture({
			format, size, usage: GPUTextureUsage.RENDER_ATTACHMENT | usage
		});
		const depth = texture('depth32float', GPUTextureUsage.TEXTURE_BINDING);
		const coverage = texture('r8unorm', GPUTextureUsage.TEXTURE_BINDING);
		const velocity = texture('rgba16float', GPUTextureUsage.COPY_SRC);
		const mask = texture('r8unorm', GPUTextureUsage.COPY_SRC);
		const identity = [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1];
		// Perspective with a 5 cm near plane. At 20 m, pixel centres lie
		// 2 m apart. Three rays on the middle row cross the removed wall.
		const params = new Float32Array(64 + 8 * 8);
		params.set([...identity, 0,0,0,0, 0,0,0,0, 20,0,0,0, ...identity,
			.45,0,0,0, 0,.15,0,0, 0,0,0,-20, 0,0,-1,20, 0,0,1,5,
			-2.25,-.9,-20.2,0, 2.25,.9,-19.8,0, // removed wall
			-10,-1,-30.2,0, -8,1,-29.8,0, // occluded by the visible surface
			-10,-10,1,0, 10,10,2,0, // behind the eye
			-7,.2,-20.2,0, -5,.8,-19.8,0, // above a parallel centre ray
			7,2,-24.2,0, 7.5,3,-23.8,0]); // restored surface, upper right
		const camera = device.createBuffer({ size: params.byteLength, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST });
		device.queue.writeBuffer(camera, 0, params);
		const resources = [{ buffer: camera }, depth.createView(), coverage.createView(), device.createSampler()];
		const bytesPerRow = 256, plane = bytesPerRow * size[1];
		const output = device.createBuffer({ size: plane * 4, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
		const encoder = device.createCommandEncoder();
		encoder.beginRenderPass({ colorAttachments: [], depthStencilAttachment: {
			view: depth.createView(), depthClearValue: 1 - .05 / 24, depthLoadOp: 'clear', depthStoreOp: 'store'
		} }).end();
		for (const [i, vertex, fragment] of [[0, 'screen', 'camera_motion'], [1, 'actor', 'object_motion']]) {
			const pipeline = await device.createRenderPipelineAsync({
				layout: 'auto', vertex: { module, entryPoint: vertex },
				fragment: { module, entryPoint: fragment, targets: [{ format: velocity.format }, { format: mask.format }] }
			});
			const group = device.createBindGroup({
				layout: pipeline.getBindGroupLayout(0),
				entries: resources.slice(0, i ? 2 : 4).map((resource, binding) => ({ binding, resource }))
			});
			const pass = encoder.beginRenderPass({ colorAttachments: [velocity, mask].map(tex => ({
				view: tex.createView(), clearValue: [0,0,0,0], loadOp: 'clear', storeOp: 'store'
			})) });
			pass.setPipeline(pipeline);
			pass.setBindGroup(0, group);
			pass.draw(3);
			pass.end();
			encoder.copyTextureToBuffer({ texture: velocity }, { buffer: output, offset: i * 2 * plane, bytesPerRow }, size);
			encoder.copyTextureToBuffer({ texture: mask }, { buffer: output, offset: (i * 2 + 1) * plane, bytesPerRow }, size);
		}
		device.queue.submit([encoder.finish()]);
		const error = await device.popErrorScope();
		if (error) throw new Error(error.message);
		await output.mapAsync(GPUMapMode.READ);
		const data = new DataView(output.getMappedRange());
		const fields = [0, 1].map(i => Array.from({ length: size[1] }, (_, y) =>
			Array.from({ length: size[0] }, (_, x) => {
				const row = i * 2 * plane + y * bytesPerRow;
				if (data.getUint8(row + plane + x) !== i * 255) throw new Error('wrong actor coverage');
				return data.getUint16(row + x * 8 + 4, true) === 0 ? '#' : '.';
			}).join('')));
		output.unmap();
		device.destroy();
		return fields;
	}, await Promise.all([shader('temporal.wgsl'), shader('temporal/objects.wgsl')]));
	const opening = ['.......#.', '...###...', '.........'];
	assert.deepEqual(result, [opening, opening]);
});

test('the Guild Hall tracks the moving door leaves and rejects their exposed interior',
	{ timeout: 240_000 }, async () => {
	const result = await evaluateRenderer(384, 216, async ({ defaultSeed: seed, roomSize }) => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		const r = await PitRenderer.mount(canvas, true, 0, false, undefined, undefined, 'native', 'low');
		const { device } = canvas.getContext('webgpu').getConfiguration();
		const encoder = GPUCommandEncoder.prototype;
		const begin = encoder.beginRenderPass;
		let spans = [];
		// Door leaves follow the eight street fixtures in a single mesh.
		// Ensure the motion draw skips their static neighbours on both sides.
		encoder.beginRenderPass = function (desc) {
			const pass = begin.call(this, desc);
			if (desc.label !== 'Temporal motion') return pass;
			let length;
			const { setIndexBuffer, drawIndexed } = pass;
			pass.setIndexBuffer = function (...args) {
				length = args[0].size / (args[1] === 'uint16' ? 2 : 4);
				return setIndexBuffer.apply(this, args);
			};
			pass.drawIndexed = function (...args) {
				const [count, , first] = args;
				if (first > 0 && first + count < length) spans.push([first, count, length]);
				return drawIndexed.apply(this, args);
			};
			return pass;
		};
		try {
			const model = async name => new Uint8Array(await (await fetch('/vesper/' + name + '.glb')).arrayBuffer());
			r.setAvatars(await model('kael'), await model('lyra'));
			const x = 20 * roomSize + 11, y = -60 * roomSize;
			r.setFocus(seed, 20, -60);
			r.setFollow(x, 1.2, y + 3.5, 3000);
			r.setCamera(-Math.PI / 2, 1.42, 4.5);
			r.setMotionDebug(true);
			r.setReducedMotion(true);
			r.worldMode(0, false, false);
			r.setDaylight(13, .25, 0, false);
			r.setWeather(3);
			for (let i = 0; i < 24; i++) {
				r.render(50);
				await device.queue.onSubmittedWorkDone();
			}
			const visitor = JSON.stringify([{ k: 'guest', kind: 'mob', rx: 20, ry: -60, x: 10.3, y: 4.23, hp: 100 }]);
			const draw = async (body, ...steps) => {
				spans = [];
				for (const dt of steps) r.sync(body, dt);
				r.render(0);
				await device.queue.onSubmittedWorkDone();
				const stats = r.temporalStats();
				const pixels = (await r.readback()).subarray(8);
				// The upper panels are above the visitor. Count object motion
				// (green) and disoccluded background (red) at the door itself.
				const [cx, cy] = r.project(x, 1.8, y + 5.1).map(Math.round);
				let green = 0, red = 0;
				for (let j = cy - 12; j <= cy + 12; j++) {
					for (let i = cx - 40; i <= cx + 40; i++) {
						const at = 4 * (j * 384 + i);
						const a = pixels[at], b = pixels[at + 1], c = pixels[at + 2];
						if (b > a + 25 && b > c + 25) green++;
						if (a > b + 25 && a > c + 25) red++;
					}
				}
				const street = r.streetPose();
				return { spans, green, red, edits: stats[10], resets: stats[6], fallen: street[11], open: street[12] };
			};
			const idle = await draw('[]', 0);
			// Two syncs can precede one presentation. They share one initial
			// rejection and one velocity draw for this channel.
			const start = await draw(visitor, 12, 12);
			const moving = await draw(visitor, 45);
			const still = await draw(visitor, 0);
			const city = Array(506).fill(0);
			city[505] = 3; // member 2020, the front door of lot two
			r.observePieces(JSON.stringify([{ rx: 20, ry: -60, city, loose: [], damage: [] }]));
			const broken = await draw(visitor, 0);
			city[497] = 1; // topple the stop sign in fixture slot two
			r.observePieces(JSON.stringify([{ rx: 20, ry: -60, city, loose: [], damage: [] }]));
			const sign = await draw(visitor, 16);
			return { idle, start, moving, still, broken, sign };
		} finally {
			encoder.beginRenderPass = begin;
			r.dispose(); r.free();
			device.destroy();
		}
	}, PIT_WORLD);
	const { idle, start, moving, still, broken, sign } = result;
	const detail = JSON.stringify(result);
	assert.equal(idle.open, 0, detail);
	assert.ok(start.open > 0 && moving.open > 0 && broken.open === 0, detail);
	assert.equal(start.edits, 1, detail);
	assert.equal(moving.edits, 0, detail);
	assert.equal(broken.edits, 1, detail);
	assert.equal(broken.resets, idle.resets, detail);
	const added = frame => frame.spans.filter(s => !idle.spans.some(old => old.join() === s.join()));
	assert.equal(added(start).length, 1, detail);
	assert.deepEqual(added(moving), added(start), detail);
	assert.deepEqual(added(still), [], detail);
	assert.equal(sign.fallen, 1, detail);
	assert.equal(added(sign).length, 1, detail);
	assert.ok(added(sign)[0][0] < added(start)[0][0], detail);
	assert.ok(moving.green > 10 && moving.red > 10 && broken.red > 10, detail);
});

test('a fallen guardian keeps joint motion after its living actor is removed',
	{ timeout: 180_000 }, async () => {
	const result = await evaluateRenderer(384, 216, async ({ defaultSeed: seed, roomSize }) => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		const r = await PitRenderer.mount(canvas, true, 0, false, undefined, undefined, 'native', 'low');
		const { device } = canvas.getContext('webgpu').getConfiguration();
		try {
			const mob = { k: 'guardian', kind: 'mob', tier: 3, rx: 2, ry: -7, x: -14.5, y: 9.6, z: 1.36 };
			r.setFocus(seed, mob.rx, mob.ry);
			r.setFollow(mob.rx * roomSize + mob.x, mob.z + 1, mob.ry * roomSize + mob.y, 3000);
			r.setCamera(2.85 - Math.PI / 2, Math.PI / 2 - .32, 5);
			r.worldMode(0, false, false);
			r.setDaylight(13, .25, 0, false);
			r.setWeather(3);
			r.setMotionDebug(true);
			const draw = async ms => {
				r.render(ms);
				await device.queue.onSubmittedWorkDone();
				const stats = r.temporalStats();
				const pixels = (await r.readback()).subarray(8);
				let green = 0;
				for (let i = 0; i < pixels.length; i += 4) {
					if (pixels[i + 1] > Math.max(pixels[i], pixels[i + 2]) + 20) green++;
				}
				return { poses: stats[7], matches: stats[8], deformed: stats[9], custom: stats[13], green };
			};
			r.sync(JSON.stringify([{ ...mob, hp: 100 }]), 16);
			r.render(0);
			r.sync(JSON.stringify([{ ...mob, hp: 0, dead: true }]), 16);
			const broken = await draw(0);
			// Drop the network actor entirely. Only the room's independent
			// stone joints move, while both camera and mesh root stay put.
			r.sync('[]', 0);
			const falling = await draw(50);
			const frozen = await draw(0);
			return { broken, falling, frozen };
		} finally {
			r.dispose(); r.free();
			device.destroy();
		}
	}, PIT_WORLD);
	const { broken, falling, frozen } = result;
	const detail = JSON.stringify(result);
	assert.ok(broken.poses > broken.matches, detail);
	assert.ok(falling.matches > 0 && falling.deformed > 0 && falling.custom > 0, detail);
	assert.ok(falling.green > frozen.green + 10, detail);
});

for (const mode of ['off', 'native', 'upscale']) {
	test('Kestrel shutter follows the displayed cockpit through cuts and resize with temporal ' + mode,
		{ timeout: 240_000 }, async t => {
		const result = await evaluateRenderer(416, 234, async ({ seed, zone, side, mode }) => {
			const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
			await init();
			const canvas = document.querySelector('canvas');
			const [rx, ry] = zone.split('.').slice(1).map(Number);
			const body = async name => new Uint8Array(await (await fetch('/vesper/' + name + '.glb')).arrayBuffer());
			const view = await PitRenderer.mount(canvas, false, 0, true, undefined, undefined, mode, 'high');
			const { device } = canvas.getContext('webgpu').getConfiguration();
			const begin = GPUCommandEncoder.prototype.beginRenderPass;
			let passes = 0;
			GPUCommandEncoder.prototype.beginRenderPass = function (desc) {
				if (desc.label === 'Kestrel shutter') passes++;
				return begin.call(this, desc);
			};
			try {
				view.setAvatars(await body('kael'), await body('lyra'));
				view.setFocus(seed, rx, ry);
				view.setView('first');
				// Slot 2 running, full rpm and power. The pilot covers a
				// metre per sample above the strip with the camera in the seat.
				const pilot = { k: 'pilot', kind: 'player', mine: true, rx, ry, hp: 100,
					x: -120, y: -10, z: 136, vx: 60, airborne: true, flight: [0xf0f08032, 0, 0, 240] };
				const step = async (rear = false, blur = true, elapsed = 1000 / 60) => {
					const before = passes;
					pilot.x++;
					view.setFollow(rx * side + pilot.x, pilot.z, ry * side + pilot.y, 1000 / 60);
					view.setFlightView(false, rear, blur);
					view.sync(JSON.stringify([pilot]), elapsed);
					view.render(1000 / 60);
					await device.queue.onSubmittedWorkDone();
					return passes - before;
				};
				const warmup = [await step(), await step(), await step(), await step()];
				const active = Array.from(view.temporalStats());
				const reverse = [await step(true), await step(true), await step()];
				const disabled = [await step(false, false), await step(), await step()];
				canvas.style.width = '448px';
				const resized = [await step(), await step()];
				pilot.x += 80;
				const jump = [await step(), await step()];
				// Bank occupies the signed upper half of the tilt word,
				// in 1/10000 radians. A sudden half-roll cuts the shutter.
				pilot.flight[1] = Math.round(Math.PI * 10000) * 65536;
				const inverted = [await step(false, true, 1000), await step()];
				const debug = [], flex = [], sweep = [];
				if (mode !== 'off') {
					view.setMotionDebug(true);
					debug.push(await step(), await step());
					// Keep the aircraft root and camera still. Only the
					// displacement shader knows how the moving surfaces bend.
					const green = async ms => {
						view.sync(JSON.stringify([pilot]), 1000);
						view.render(ms);
						await device.queue.onSubmittedWorkDone();
						const pixels = (await view.readback()).subarray(8);
						let count = 0;
						for (let i = 0; i < pixels.length; i += 4) {
							if (pixels[i + 1] > Math.max(pixels[i], pixels[i + 2]) + 20) count++;
						}
						return count;
					};
					const look = view.captureCamera();
					view.restoreCamera(new Float64Array([...look.slice(0, 6), look[6] + 1.5, look[7] + .27]));
					pilot.flight[1] = 0;
					await green(0);
					flex.push(await green(0));
					pilot.flight[0] = 0xf0f08732; // pull fully back
					flex.push(await green(0), await green(0));
					// A hovering helicopter in the centre of a rain cell.
					view.restoreCamera(look);
					Object.assign(pilot, { x: -1446, y: -817, z: 225, vx: 0, flight: [0xf0f08031, 0, 0, 240] });
					await green(0);
					sweep.push(await green(0), await green(50), await green(0));
					view.setMotionDebug(false);
				}
				view.setReducedMotion(true);
				const reduced = [await step(), await step()];
				const bytes = await view.readback();
				const width = new DataView(bytes.buffer, bytes.byteOffset).getUint32(0, true);
				return { warmup, active, reverse, disabled, resized, jump, inverted, debug, flex, sweep, reduced, width };
			} finally {
				GPUCommandEncoder.prototype.beginRenderPass = begin;
				view.dispose(); view.free(); device.destroy();
			}
		}, { seed: PIT_WORLD.defaultSeed, zone: AIRFIELD_ZONE, side: PIT_WORLD.roomSize, mode });
		t.diagnostic(JSON.stringify(result));
		assert.equal(result.warmup[0], 0);
		assert.equal(result.warmup.at(-1), 1);
		if (mode !== 'off') {
			assert.equal(result.active[3], 416);
			assert.equal(result.active[1] < result.active[3], mode === 'upscale');
			assert.deepEqual(result.debug, [0, 0]);
			for (const [still, moving, held] of [result.flex, result.sweep]) {
				assert.ok(moving > Math.max(still, held) + 10, 'wing or wiper missing object motion');
			}
		}
		assert.deepEqual(result.reverse, [0, 1, 0]);
		assert.deepEqual(result.disabled, [0, 0, 1]);
		assert.equal(result.width, 448);
		assert.deepEqual(result.resized, [0, 1]);
		assert.deepEqual(result.jump, [0, 1]);
		assert.deepEqual(result.inverted, [0, 1]);
		assert.deepEqual(result.reduced, [0, 0]);
	});
}

test('boarding a skiff adds separate poses for the hull and both oars until dismount',
	{ timeout: 180_000 }, async () => {
	const rows = await evaluateRenderer(384, 216, async ({ defaultSeed: seed, roomSize }) => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		const r = await PitRenderer.mount(canvas, true, 0, false, undefined, undefined, 'native', 'low');
		const { device } = canvas.getContext('webgpu').getConfiguration();
		try {
			const model = async name => new Uint8Array(await (await fetch('/vesper/' + name + '.glb')).arrayBuffer());
			r.setAvatars(await model('kael'), await model('lyra'));
			r.setFocus(seed, 6, 8);
			r.setFollow(6 * roomSize, 1, 8 * roomSize, 3000);
			r.setCamera(-Math.PI / 2, 1.13, 8);
			r.worldMode(0, false, false);
			r.setDaylight(13, .25, 0, false);
			const hero = { k: 'rider', kind: 'player', mine: true, avatar: 0, rx: 6, ry: 8,
				x: 0, y: 0, z: 0, vx: 0, hp: 100, face: 0 };
			const draw = async travel => {
				const vy = travel ? 3 : 0;
				hero.y += vy * .05;
				r.sync(JSON.stringify([{ ...hero, travel, vy }]), 50);
				r.render(50);
				await device.queue.onSubmittedWorkDone();
				const stats = r.temporalStats();
				return { boarded: r.skiffStats().length > 0, poses: stats[7], matches: stats[8] };
			};
			await draw(0);
			return [await draw(0), await draw(3), await draw(3), await draw(0)];
		} finally {
			r.dispose(); r.free();
			device.destroy();
		}
	}, PIT_WORLD);
	const count = rows[0].poses;
	assert.ok(count > 0);
	assert.deepEqual(rows, [
		{ boarded: false, poses: count, matches: count },
		{ boarded: true, poses: count + 3, matches: count },
		{ boarded: true, poses: count + 3, matches: count + 3 },
		{ boarded: false, poses: count, matches: count }
	]);
});
