import test from 'node:test';
import assert from 'node:assert/strict';
import { mountWithGpuTiming, profileGpuPasses } from '../dist/game/index.js';

test('concurrent mounts negotiate timestamps only for supported three-rs devices and restore the adapter', async t => {
	class Adapter {
		features = new Set(['timestamp-query']);
		async requestDevice(options) { return options; }
	}
	Object.defineProperty(globalThis, 'GPUAdapter', { value: Adapter, configurable: true });
	t.after(() => Reflect.deleteProperty(globalThis, 'GPUAdapter'));
	const device = new Adapter();
	const original = device.requestDevice;
	const options = { label: 'three-rs-wasm', requiredFeatures: ['float32-filterable'] };
	const { promise, resolve } = Promise.withResolvers();
	const mount = mountWithGpuTiming(async () => {
		await promise;
		return device.requestDevice(options);
	});
	try {
		await assert.rejects(mountWithGpuTiming(async () => {
			assert.equal((await device.requestDevice({ label: 'other' })).requiredFeatures, undefined);
			device.features.clear();
			assert.equal(await device.requestDevice(options), options);
			device.features.add('timestamp-query');
			throw new Error('unavailable');
		}), /unavailable/);
	} finally {
		resolve();
	}
	assert.deepEqual((await mount).requiredFeatures, ['float32-filterable', 'timestamp-query']);
	assert.deepEqual(options.requiredFeatures, ['float32-filterable']);
	assert.equal(device.requestDevice, original);
});

function setup(timestamps, ticks = [100n, 200100n, 200100n, 500100n], copy) {
	const maps = [];
	const buffers = [];
	const device = {
		features: new Set(timestamps ? ['timestamp-query'] : []),
		createBuffer({ size }) {
			const buffer = {
				data: new ArrayBuffer(size),
				destroy() { this.gone = true; },
				unmap() {},
				mapAsync() {
					const { promise, resolve, reject } = Promise.withResolvers();
					maps.push({ resolve, reject });
					return promise;
				},
				getMappedRange() { return copy ? this.data : new BigUint64Array(ticks).buffer; }
			};
			buffers.push(buffer);
			return buffer;
		},
		createQuerySet: () => ({ destroy() {} }),
		createCommandEncoder() {
			return {
				beginRenderPass() { return { draw() {}, drawIndexed() {}, drawIndirect() {}, drawIndexedIndirect() {}, end() {} }; },
				beginComputePass() { return { dispatchWorkgroups() {} }; },
				resolveQuerySet(_queries, _first, count, into) { new BigUint64Array(into.data).set(ticks.slice(0, count)); },
				copyBufferToBuffer(...args) { copy?.(...args); }, finish() {}
			};
		},
		queue: { submit() {} }
	};
	const profiler = profileGpuPasses({ getContext: () => ({ getConfiguration: () => ({ device }) }) });
	function frame(complete) {
		return profiler.capture(() => {
			const encoder = device.createCommandEncoder();
			profiler.stage('city');
			const pass = encoder.beginRenderPass({ label: 'scene' });
			pass.draw(3);
			pass.drawIndexed(12, 2);
			pass.drawIndirect();
			encoder.beginComputePass().dispatchWorkgroups(3, 4, 1);
			return 'presented';
		}, complete);
	}
	return { frame, profiler, maps, buffers, device };
}

test('counter-only profile has bounded history, restores the device on errors and rejects partial samples', () => {
	const { frame, device, profiler } = setup(false);
	const original = device.createCommandEncoder;
	assert.throws(() => profiler.capture(() => { throw new Error('test'); }), /test/);
	assert.equal(device.createCommandEncoder, original);
	for (let i = 0; i < 125; i++) assert.equal(frame(), 'presented');
	profiler.capture(() => device.createCommandEncoder().beginComputePass({ timestampWrites: {} }));
	profiler.capture(() => {
		const encoder = device.createCommandEncoder();
		for (let i = 0; i < 257; i++) encoder.beginComputePass();
	});
	assert.equal(frame(() => false), 'presented');
	const { frames, timestamps, dropped } = profiler.snapshot();
	assert.equal(frames.length, 120);
	assert.equal(frames[0].id, 6);
	assert.equal(timestamps, false);
	assert.equal(dropped, 3);
	assert.equal(frames[0].passMs, undefined);
	assert.deepEqual(frames[0].passes, [
		{ name: 'city / scene', draws: 3, indirect: 1, directTriangles: 9, dispatches: 0 },
		{ name: 'city / compute', draws: 0, indirect: 0, directTriangles: 0, dispatches: 1 }
	]);
});

test('busy slots drop measurements without delaying gameplay or reordering frames', async t => {
	Object.assign(globalThis, { GPUBufferUsage: {}, GPUMapMode: {} });
	t.after(() => {
		Reflect.deleteProperty(globalThis, 'GPUBufferUsage');
		Reflect.deleteProperty(globalThis, 'GPUMapMode');
	});
	const { frame, profiler, maps, buffers } = setup(true);
	for (let i = 0; i < 4; i++) assert.equal(frame(), 'presented');
	assert.equal(profiler.canCapture(), false);
	assert.equal(maps.length, 3);
	assert.equal(profiler.snapshot().inFlight, 3);
	maps[2].resolve();
	maps[0].resolve();
	maps[1].reject(new Error('device lost'));
	await new Promise(setImmediate);
	const { frames, dropped, inFlight } = profiler.snapshot();
	assert.deepEqual(frames.map(f => [f.id, f.passMs]), [[1, 0.5], [3, 0.5]]);
	assert.equal(dropped, 2);
	assert.equal(inFlight, 0);
	assert.equal(profiler.canCapture(), true);
	frame();
	maps[3].resolve();
	await new Promise(setImmediate);
	assert.equal(profiler.snapshot().frames.at(-1).id, 5);
	frame();
	profiler.dispose();
	assert.equal(profiler.canCapture(), false);
	maps[4].resolve();
	await new Promise(setImmediate);
	assert.deepEqual(profiler.snapshot().frames, []);
	assert.ok(buffers.every(b => b.gone));
});

test('indirect draws use the arguments at pass end, with and without GPU clocks', async t => {
	Object.assign(globalThis, { GPUBufferUsage: { COPY_SRC: 4 }, GPUMapMode: {} });
	t.after(() => {
		Reflect.deleteProperty(globalThis, 'GPUBufferUsage');
		Reflect.deleteProperty(globalThis, 'GPUMapMode');
	});
	for (const timed of [false, true]) {
		function copy(source, offset, destination, start, length) {
			new Uint8Array(destination.data, start, length).set(new Uint8Array(source.data, offset, length));
		}
		const { profiler, device, maps } = setup(timed, [0n, 1n, 2n, 4n, 5n, 6n, 7n, 9n], copy);
		profiler.capture(() => {
			const encoder = device.createCommandEncoder();
			const source = new Uint32Array([0, 0, 10, 5, 0, 0, 0, 18, 4, 0, 0]);
			const readable = { usage: 4, data: source.buffer };
			const a = encoder.beginRenderPass({});
			a.drawIndexedIndirect(readable, 8);
			a.drawIndirect(readable, 28);
			a.end();
			// A later compute pass reuses the same range.
			source[3] = 0;
			const b = encoder.beginRenderPass({});
			b.drawIndexedIndirect(readable, 8);
			b.end();
			const c = encoder.beginRenderPass({});
			c.drawIndirect(readable, 28);
			c.drawIndirect({ usage: 0 }, 0);
			c.end();
			const d = encoder.beginRenderPass({});
			for (let i = 0; i < 65; i++) d.drawIndirect(readable, 28);
			d.end();
		});
		assert.equal(maps.length, 1);
		maps[0].resolve();
		await new Promise(setImmediate);
		const { frames: [frame], dropped } = profiler.snapshot();
		assert.equal(dropped, 0);
		assert.equal(frame.passMs, timed ? 6 / 1e6 : undefined);
		assert.deepEqual(frame.passes.map(p => p.indirect), [2, 1, 2, 65]);
		assert.deepEqual(frame.passes.map(p => p.indirectTriangles), [39, 0, undefined, undefined]);
		profiler.dispose();
	}
});

test('overlapping Metal pass windows count once, retain raw timings and exclude gaps', async t => {
	Object.assign(globalThis, { GPUBufferUsage: {}, GPUMapMode: {} });
	t.after(() => {
		Reflect.deleteProperty(globalThis, 'GPUBufferUsage');
		Reflect.deleteProperty(globalThis, 'GPUMapMode');
	});
	for (const [ticks, union, shares] of [
		[[0, 10, 1, 11], 11, [10, 1]],
		[[0, 10, 4, 7], 10, [7, 3]],
		[[6, 8, 0, 2], 4, [2, 2]],
		[[0, 0, 2, 2], 0, [0, 0]]
	]) {
		const { frame, maps, profiler } = setup(true, ticks.map(t => BigInt(t) * 1000000n));
		frame();
		maps[0].resolve();
		await new Promise(setImmediate);
		const [sample] = profiler.snapshot().frames;
		assert.equal(sample.passMs, union);
		assert.deepEqual(sample.passes.map(p => p.coveredMs), shares);
		assert.deepEqual(sample.passes.map(p => p.ms), [ticks[1] - ticks[0], ticks[3] - ticks[2]]);
		profiler.dispose();
	}
	const invalid = setup(true, [2n, 1n, 3n, 4n]);
	invalid.frame();
	invalid.maps[0].resolve();
	await new Promise(setImmediate);
	assert.deepEqual(invalid.profiler.snapshot().frames, []);
	assert.equal(invalid.profiler.snapshot().dropped, 1);
	assert.equal(invalid.profiler.canCapture(), true);
	invalid.profiler.dispose();
});

test('device resources include mip chains, multisampling, typed writes and deferred pipelines', async () => {
	let written;
	const queue = { writeTexture(_destination, _data, _layout, size) { written = [...size]; }, writeBuffer() {} };
	const device = {
		features: new Set(), queue,
		createTexture: desc => ({ ...desc, destroy() {} }),
		createBuffer: desc => ({ ...desc, destroy() {} }),
		createRenderPipeline(descriptor) {
			void this.createRenderPipelineAsync(descriptor);
			return {};
		},
		createRenderPipelineAsync: async () => ({}),
		createShaderModule: () => ({})
	};
	const initial = { ...device };
	const profiler = profileGpuPasses({ getContext: () => ({ getConfiguration: () => ({ device }) }) });
	const buffer = device.createBuffer({ size: 256 });
	const texture = device.createTexture({
		format: 'rgba16float', width: 16, height: 8, depthOrArrayLayers: 4, dimension: '2d',
		mipLevelCount: 3, sampleCount: 1
	});
	const depth = device.createTexture({
		format: 'depth32float', width: 16, height: 8, depthOrArrayLayers: 1, dimension: '2d',
		mipLevelCount: 1, sampleCount: 4
	});
	device.createShaderModule({});
	device.createRenderPipeline({});
	const pipeline = device.createRenderPipelineAsync({});
	queue.writeBuffer(buffer, 0, new Float32Array(12), 2, 5);
	queue.writeTexture({ texture }, new Uint8Array(128), {}, [4, 4].values());
	const { resources } = profiler.snapshot();
	assert.equal(resources.pendingPipelines, 2);
	assert.equal(resources.shaderModules, 1);
	assert.equal(resources.pipelines, 2);
	assert.equal(resources.textureBytes, (128 + 32 + 8) * 4 * 8 + 128 * 4 * 4);
	assert.equal(resources.bufferBytes, 256);
	assert.equal(resources.uploadedBytes, 148);
	assert.deepEqual(written, [4, 4]);
	await pipeline;
	buffer.destroy();
	buffer.destroy();
	depth.destroy();
	texture.destroy();
	const current = profiler.snapshot().resources;
	assert.equal(current.pendingPipelines, 0);
	assert.equal(current.peakBytes, resources.textureBytes + 256);
	assert.equal(current.textureBytes, 0);
	assert.equal(current.bufferBytes, 0);
	profiler.dispose();
	assert.equal(device.createTexture, initial.createTexture);
	assert.equal(device.createBuffer, initial.createBuffer);
});
