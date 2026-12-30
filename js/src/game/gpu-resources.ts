/**
 * Optional WebGPU diagnostics on one profiled device. Report logical
 * allocations. Browser and driver padding, aliasing and cache residency
 * are not exposed by WebGPU. Dropped JS handles are retired on collection.
 */
export interface GpuResourceStats {
	bufferBytes: number;
	textureBytes: number;
	peakBytes: number;
	buffers: number;
	textures: number;
	unknownTextures: number;
	bufferWrites: number;
	textureWrites: number;
	uploadedBytes: number;
	shaderModules: number;
	pipelines: number;
	/** CPU time spent synchronously inside shader and pipeline creation. */
	compileCallMs: number;
	longestCallMs: number;
	/** Synchronous creation calls that occupied a CPU for > 2 ms. */
	slowCalls: number;
	pendingPipelines: number;
	/** Total asynchronous creation latency. Concurrent requests overlap. */
	pipelineLatencyMs: number;
}

function block(format: GPUTextureFormat): [number, number, number] | undefined {
	if (format.startsWith('bc')) return [4, 4, /^bc[14]-/.test(format) ? 8 : 16];
	if (format.startsWith('etc2') || format.startsWith('eac')) return [4, 4, /^etc2-rgba8|^eac-rg/.test(format) ? 16 : 8];
	const astc = /^astc-(\d+)x(\d+)-/.exec(format);
	if (astc) return [+astc[1], +astc[2], 16];
	if (format.startsWith('rgba32')) return [1, 1, 16];
	if (/^rgba16|^rg32|^depth32float-stencil8/.test(format)) return [1, 1, 8];
	if (/^rgba8|^bgra8|^rg16|^r32|^rgb10|^rg11|^rgb9|^depth24|^depth32/.test(format)) return [1, 1, 4];
	if (/^rg8|^r16|^depth16/.test(format)) return [1, 1, 2];
	if (/^r8|^stencil8/.test(format)) return [1, 1, 1];
}

function allocation(texture: GPUTexture) {
	const layout = block(texture.format);
	if (!layout) return 0;
	const [x, y, size] = layout;
	let bytes = 0;
	let { width, height, depthOrArrayLayers: layers } = texture;
	for (let i = 0; i < texture.mipLevelCount; i++) {
		bytes += Math.ceil(width / x) * Math.ceil(height / y) * size * layers * texture.sampleCount;
		width = Math.max(1, width >> 1);
		height = Math.max(1, height >> 1);
		if (texture.dimension === '3d') layers = Math.max(1, layers >> 1);
	}
	return bytes;
}

function written(format: GPUTextureFormat, extent: GPUExtent3D) {
	const layout = block(format);
	if (!layout) return 0;
	const [x, y, size] = layout;
	const [w, h = 1, d = 1] = Symbol.iterator in extent ? [...extent] : [extent.width, extent.height, extent.depthOrArrayLayers];
	return Math.ceil(w! / x) * Math.ceil(h / y) * d * size;
}

type Allocation = { kind: 'bufferBytes' | 'textureBytes'; bytes: number; live: boolean };

function track(device: GPUDevice) {
	const stats: GpuResourceStats = {
		bufferBytes: 0, textureBytes: 0, peakBytes: 0, buffers: 0, textures: 0, unknownTextures: 0,
		bufferWrites: 0, textureWrites: 0, uploadedBytes: 0, shaderModules: 0, pipelines: 0,
		compileCallMs: 0, longestCallMs: 0, slowCalls: 0, pendingPipelines: 0, pipelineLatencyMs: 0
	};
	const restore: (() => void)[] = [];
	function patch<T extends object, K extends keyof T>(target: T, key: K, replace: T[K]) {
		if (typeof target[key] !== 'function') return;
		const prior = Object.getOwnPropertyDescriptor(target, key);
		if (!Reflect.set(target, key, replace)) return;
		restore.push(() => {
			if (target[key] !== replace) return;
			if (prior) Object.defineProperty(target, key, prior);
			else Reflect.deleteProperty(target, key);
		});
	}
	function release(entry: Allocation) {
		if (!entry.live) return;
		entry.live = false;
		stats[entry.kind] -= entry.bytes;
		if (entry.kind === 'bufferBytes') stats.buffers--;
		else {
			stats.textures--;
			if (!entry.bytes) stats.unknownTextures--;
		}
	}
	const freed = new FinalizationRegistry(release);
	function retain<T extends GPUTexture | GPUBuffer>(resource: T, kind: Allocation['kind'], bytes: number) {
		if (kind === 'bufferBytes') stats.buffers++;
		else {
			stats.textures++;
			if (!bytes) stats.unknownTextures++;
		}
		stats[kind] += bytes;
		stats.peakBytes = Math.max(stats.peakBytes, stats.bufferBytes + stats.textureBytes);
		const entry = { kind, bytes, live: true };
		freed.register(resource, entry, entry);
		const destroy = resource.destroy;
		if (destroy) Reflect.set(resource, 'destroy', function(this: T) {
			if (this === resource) {
				release(entry);
				freed.unregister(entry);
			}
			return destroy.call(this);
		});
		return resource;
	}

	const { createBuffer, createTexture, createShaderModule, createRenderPipeline, createComputePipeline,
		createRenderPipelineAsync, createComputePipelineAsync, queue } = device;
	patch(device, 'createBuffer', desc => retain(createBuffer.call(device, desc), 'bufferBytes', desc.size));
	patch(device, 'createTexture', desc => {
		const texture = createTexture.call(device, desc);
		return retain(texture, 'textureBytes', allocation(texture));
	});
	// A framework can fulfill createRenderPipeline with a placeholder
	// and an async pipeline created on the same device. Count the outer
	// request once and retain the inner promise's completion latency.
	let creating = false;
	function compile<T>(kind: 'pipelines' | 'shaderModules', call: () => T): T {
		if (creating) return call();
		creating = true;
		stats[kind]++;
		const start = performance.now();
		try { return call(); }
		finally {
			creating = false;
			const ms = performance.now() - start;
			stats.compileCallMs += ms;
			stats.longestCallMs = Math.max(stats.longestCallMs, ms);
			if (ms > 2) stats.slowCalls++;
		}
	}
	function pipeline<T>(promise: Promise<T>) {
		stats.pendingPipelines++;
		const start = performance.now();
		const complete = () => {
			stats.pendingPipelines--;
			stats.pipelineLatencyMs += performance.now() - start;
		};
		void promise.then(complete, complete);
		return promise;
	}
	patch(device, 'createShaderModule', desc =>
		compile('shaderModules', () => createShaderModule.call(device, desc)));
	patch(device, 'createRenderPipeline', desc =>
		compile('pipelines', () => createRenderPipeline.call(device, desc)));
	patch(device, 'createComputePipeline', desc =>
		compile('pipelines', () => createComputePipeline.call(device, desc)));
	patch(device, 'createRenderPipelineAsync', desc =>
		pipeline(compile('pipelines', () => createRenderPipelineAsync.call(device, desc))));
	patch(device, 'createComputePipelineAsync', desc =>
		pipeline(compile('pipelines', () => createComputePipelineAsync.call(device, desc))));
	const { writeBuffer, writeTexture, copyExternalImageToTexture } = queue;
	patch(queue, 'writeBuffer', (...args) => {
		const [, , data, offset = 0, size] = args;
		const stride = 'BYTES_PER_ELEMENT' in data ? Number(data.BYTES_PER_ELEMENT) : 1;
		stats.uploadedBytes += size === undefined ? Math.max(0, data.byteLength - offset * stride) : size * stride;
		stats.bufferWrites++;
		return writeBuffer.apply(queue, args);
	});
	patch(queue, 'writeTexture', (...args) => {
		stats.textureWrites++;
		// Snapshot a one-shot iterable before measuring it. Forward the same
		// extent even when the caller supplied a generator.
		const extent = args[3];
		const size = Symbol.iterator in extent ? Array.from(extent) : extent;
		stats.uploadedBytes += written(args[0].texture.format, size);
		return Reflect.apply(writeTexture, queue, [args[0], args[1], args[2], size]);
	});
	patch(queue, 'copyExternalImageToTexture', (...args) => {
		stats.textureWrites++;
		const extent = args[2];
		const size = Symbol.iterator in extent ? Array.from(extent) : extent;
		stats.uploadedBytes += written(args[1].texture.format, size);
		return Reflect.apply(copyExternalImageToTexture, queue, [args[0], args[1], size]);
	});
	return {
		stats,
		dispose() {
			for (const undo of restore) undo();
			restore.length = 0;
			devices.delete(device);
		}
	};
}

const devices = new WeakMap<GPUDevice, ReturnType<typeof track>>();

/** Begin tracking when the selected device is requested, before the first allocation. */
export function trackResources(device: GPUDevice) {
	if (!devices.has(device) && device?.queue && typeof FinalizationRegistry !== 'undefined') {
		devices.set(device, track(device));
	}
	return devices.get(device);
}
