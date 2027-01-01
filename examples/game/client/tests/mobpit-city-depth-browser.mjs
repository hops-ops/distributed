/** Verify the selected city draw ranges on the real camera and sun passes. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { evaluateRenderer } from './helpers/renderer-fixture.mjs';

test('a street opens over an excavation and the sun still sees every facade group',
	{ timeout: 240_000 }, async () => {
	const result = await evaluateRenderer(384, 216, async ({ defaultSeed: seed, roomSize }) => {
		const { default: init, PitRenderer, terrainSamples } = await import('/mobpit_renderer.js');
		await init();
		// three-rs specializes away opened() on solid walls. Identify the
		// resulting pipelines, then follow their index buffers into the sun pass.
		const modules = new WeakMap(), pipelines = new WeakMap();
		const device = GPUDevice.prototype;
		const create = device.createShaderModule;
		device.createShaderModule = function (spec) {
			const module = create.call(this, spec);
			if (spec.code.includes('fn masonry(') && spec.code.includes('fn front(')) {
				modules.set(module, spec.code.includes('fn opened(') ? 'cut' : 'solid');
			} else if (spec.code.includes('fn river_mix(')) modules.set(module, 'bed');
			else if (spec.code.includes('fn street_contacts(')) modules.set(module, 'street');
			return module;
		};
		for (const name of ['createRenderPipeline', 'createRenderPipelineAsync']) {
			const build = device[name];
			device[name] = function (spec) {
				const remember = pipeline => {
					pipelines.set(pipeline, modules.get(spec.fragment?.module));
					return pipeline;
				};
				const out = build.call(this, spec);
				return out.then ? out.then(remember) : remember(out);
			};
		}
		let draws = [];
		const open = GPUCommandEncoder.prototype.beginRenderPass;
		GPUCommandEncoder.prototype.beginRenderPass = function (desc) {
			const pass = open.call(this, desc);
			const { setPipeline, setIndexBuffer, drawIndexed } = pass;
			let kind, buffer, stride;
			pass.setPipeline = function (p) {
				kind = desc.label === 'shadow depth' ? 'sun' : pipelines.get(p);
				return setPipeline.call(this, p);
			};
			pass.setIndexBuffer = function (...args) {
				buffer = args[0];
				stride = args[1] === 'uint16' ? 2 : 4;
				return setIndexBuffer.apply(this, args);
			};
			pass.drawIndexed = function (...args) {
				if (kind) draws.push({ pass, kind, buffer, stride, first: args[2] ?? 0, count: args[0] });
				return drawIndexed.apply(this, args);
			};
			return pass;
		};
		const canvas = document.querySelector('canvas');
		const r = await PitRenderer.mount(canvas, true, 0, false, undefined, undefined, 'off', 'high');
		const { queue } = canvas.getContext('webgpu').getConfiguration().device;
		const camera = (x, y, yaw, pitch) => {
			r.setFollow(20 * roomSize + x, 1.2, -60 * roomSize + y, 3000);
			r.setCamera(yaw - Math.PI / 2, Math.PI / 2 - pitch, 6.5);
		};
		const center = async () => {
			const pixels = (await r.readback()).subarray(8);
			const sample = [];
			for (let y = 100; y < 116; y++) {
				const first = (384 * y + 184) * 4;
				sample.push(...pixels.subarray(first, first + 16 * 4));
			}
			return sample;
		};
		const frame = async (steps = 1, elapsed = 50) => {
			for (let i = 0; i < steps; i++) {
				draws = [];
				r.render(elapsed);
				await queue.onSubmittedWorkDone();
			}
			const count = role => draws.filter(d => d.kind === role).reduce((n, d) => n + d.count, 0);
			const walls = draws.filter(d => d.kind === 'cut' || d.kind === 'solid');
			const buffers = new Set(walls.map(d => d.buffer));
			let mixedShadows = 0;
			for (const b of buffers) {
				const wall = walls.filter(d => d.buffer === b);
				const sun = draws.filter(d => d.buffer === b && d.kind === 'sun');
				if (sun.length && new Set(wall.map(d => d.kind)).size > 1) mixedShadows++;
				for (const pass of new Set(sun.map(d => d.pass))) {
					let end = 0;
					for (const d of sun.filter(d => d.pass === pass).sort((a, b) => a.first - b.first)) {
						if (d.first !== end) throw Error('city shadow ranges have a gap or overlap');
						end += d.count;
					}
					// WebGPU pads an odd number of 16-bit indices to four bytes.
					if (Math.ceil(end * wall[0].stride / 4) * 4 !== b.size) {
						throw Error('city shadow ends before the last triangle');
					}
				}
			}
			const largest = Math.max(0, ...[...buffers].map(b => b.size));
			return { street: count('street'), bed: count('bed'), solid: count('solid'),
				cut: count('cut'), largest, mixedShadows };
		};
		try {
			r.setFocus(seed, 20, -60);
			r.worldMode(0, false, false);
			r.setDaylight(13, .25, 0, false);
			r.setWeather(0);
			camera(0, 0, 0, 1.52);
			const intact = await frame(5);
			const pavement = await center();
			// Let the terrain edits upload while holding the lighting and
			// exposure at the same instant for all three pixel comparisons.
			const post = Math.floor(terrainSamples(seed, 20, -60).length / 2);
			r.observeEarth(seed, 20, -60, new Uint8Array([post & 255, post >> 8, 1, 5]), new Uint8Array());
			const dug = await frame(3, 0);
			const hole = await center();
			r.observeEarth(seed, 20, -60, new Uint8Array(), new Uint8Array());
			const filled = await frame(3, 0);
			const restored = await center();
			const exposed = hole.filter((v, i) => Math.abs(pavement[i] - v) > 8
				&& Math.abs(restored[i] - v) > 8 && Math.abs(pavement[i] - restored[i]) < 4).length;
			camera(8.75, 1.9, -.11, .18);
			const front = await frame(16);
			const city = Array(129).fill(0);
			city[128] = 3 << 2; // Guild Hall south bay
			r.observePieces(JSON.stringify([{ rx: 20, ry: -60, damage: [], city, loose: [] }]));
			const breach = await frame(3);
			r.spareShaders();
			const compact = await frame();
			return { intact, dug, filled, exposed, front, breach, compact };
		} finally {
			r.free();
		}
	}, PIT_WORLD);
	const { intact, dug, filled, front, breach, compact } = result;
	const detail = JSON.stringify(result);
	assert.ok(intact.bed === 0 && dug.bed > 0 && filled.bed === 0, detail);
	assert.ok(dug.street > intact.street && intact.street === filled.street, detail);
	assert.ok(result.exposed > 100, detail);
	for (const view of [front, breach]) assert.ok(view.mixedShadows > 0, detail);
	assert.notEqual(front.largest, breach.largest, detail);
	assert.ok(compact.solid === 0 && compact.cut > 0, detail);
});
