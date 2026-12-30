import { trackResources, type GpuResourceStats } from './gpu-resources.js';

/**
 * Opt-in per-pass timings on the actual WebGPU queue. Wrap a synchronous
 * draw (including its submissions). Nothing waits for a fence or mapped
 * buffer. Unsupported hardware still reports pass labels and draw counts.
 */
export interface GpuPassSample {
	name: string;
	/** End minus beginning in ms. Zero can mean a rounded browser clock. */
	ms?: number;
	/** Share of the union attributed to the earliest finishing active pass. */
	coveredMs?: number;
	draws: number;
	indirect: number;
	/** Assumes triangle lists. Does not count indirect commands. */
	directTriangles: number;
	/** GPU-determined triangle lists. Present only when every indirect draw in this pass was readable. */
	indirectTriangles?: number;
	dispatches: number;
}

export interface GpuFrameSample {
	/** Submission sequence, including skipped measurements. */
	id: number;
	passes: GpuPassSample[];
	/** Union of measured pass intervals. Parallel work is counted once. */
	passMs?: number;
	/** Bytes written on the queue during this synchronous draw. */
	uploadedBytes?: number;
	/** Synchronous pipeline and shader creation time on the CPU. */
	compileCallMs?: number;
}

export interface GpuPassProfiler {
	/** Only synchronous work is measured. Supply an optional check after
	 * drawing to skip incomplete frames during shader warmup. */
	capture<T>(draw: () => T, completeFrame?: () => boolean): T;
	/** Group passes that have generic names, e.g. a chain of fullscreen effects. */
	stage(name: string): void;
	/** True when a measurement can start. Only offline players should
	 * defer a draw for profiling. A live capture drops busy samples. */
	canCapture(): boolean;
	snapshot(): {
		timestamps: boolean;
		dropped: number;
		inFlight: number;
		resources?: GpuResourceStats;
		frames: GpuFrameSample[];
	};
	dispose(): void;
}

// The pinned three-rs renderer requests its own device. Request the extra
// feature only while mounting it and only when offered by that adapter.
// Concurrent mounts share a single guard and restore the previous method.
let mounts = 0;
let restore: (() => void) | undefined;
export async function mountWithGpuTiming<T>(mount: () => Promise<T>): Promise<T> {
	if (typeof GPUAdapter === 'undefined') return mount();
	const proto = GPUAdapter.prototype;
	if (!mounts) {
		const original = proto.requestDevice;
		function request(this: GPUAdapter, descriptor?: GPUDeviceDescriptor) {
			if (descriptor?.label !== 'three-rs-wasm') return original.call(this, descriptor);
			if (this.features.has('timestamp-query')) {
				const features = new Set(descriptor.requiredFeatures);
				features.add('timestamp-query');
				descriptor = { ...descriptor, requiredFeatures: [...features] };
			}
			const pending = original.call(this, descriptor);
			return pending.then(device => {
				trackResources(device);
				return device;
			});
		}
		if (!Reflect.set(proto, 'requestDevice', request)) return mount();
		restore = () => {
			if (proto.requestDevice === request) proto.requestDevice = original;
		};
	}
	mounts++;
	try {
		return await mount();
	} finally {
		if (--mounts === 0) {
			restore?.();
			restore = undefined;
		}
	}
}

const MAX_PASSES = 256;
const HISTORY = 120;
const TIMING_BYTES = MAX_PASSES * 16;
const MAX_INDIRECT = 64;
const DRAW_BYTES = 8;

function makeSlot(device: GPUDevice, timestamps: boolean) {
	const clock = timestamps ? {
		queries: device.createQuerySet({ type: 'timestamp', count: MAX_PASSES * 2 }),
		resolve: device.createBuffer({
			size: TIMING_BYTES, usage: GPUBufferUsage.QUERY_RESOLVE | GPUBufferUsage.COPY_SRC
		})
	} : undefined;
	const offset = clock ? TIMING_BYTES : 0;
	let buffer: GPUBuffer | undefined;
	return {
		clock, offset, busy: false,
		// A counter-only profile without readable draws requires no buffers.
		get read() {
			return buffer ??= device.createBuffer({
				size: offset + DRAW_BYTES * MAX_INDIRECT, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ
			});
		},
		dispose() {
			clock?.queries.destroy();
			clock?.resolve.destroy();
			buffer?.destroy();
		}
	};
}

type Slot = ReturnType<typeof makeSlot>;

// A tile renderer can begin most of the frame's vertex stages before the
// first fragment stage finishes. Summing those windows can overstate cost
// by an order of magnitude. Keep the raw spans, then count each covered
// interval once. Attribution to the first pass to finish is an estimate.
function measure(frame: GpuFrameSample, ticks: BigUint64Array) {
	const spans = frame.passes.map((pass, i) => ({
		pass, start: ticks[i * 2], end: ticks[i * 2 + 1], covered: 0n
	}));
	if (spans.some(s => s.end < s.start)) throw new Error('Invalid GPU timestamp order');
	const starts = spans.slice().sort((a, b) => Number(a.start - b.start));
	const active: typeof spans = [];
	let total = 0n;
	let at = starts[0].start;
	let i = 0;
	while (i < starts.length || active.length) {
		while (i < starts.length && starts[i].start <= at) {
			const span = starts[i++];
			let k = active.length;
			while (k && active[k - 1].end < span.end) k--;
			active.splice(k, 0, span);
		}
		const next = active.at(-1);
		if (!next) {
			at = starts[i].start;
			continue;
		}
		const until = i < starts.length && starts[i].start < next.end ? starts[i].start : next.end;
		next.covered += until - at;
		total += until - at;
		at = until;
		if (at === next.end) active.pop();
	}
	for (const { pass, start, end, covered } of spans) {
		pass.ms = Number(end - start) / 1e6;
		pass.coveredMs = Number(covered) / 1e6;
	}
	frame.passMs = Number(total) / 1e6;
}

async function readback(device: GPUDevice, slot: Slot, frame: GpuFrameSample, draws: GpuPassSample[]) {
	const count = frame.passes.length;
	const { clock, read, offset } = slot;
	if (clock) {
		const encoder = device.createCommandEncoder({ label: 'frame profiler' });
		encoder.resolveQuerySet(clock.queries, 0, count * 2, clock.resolve, 0);
		encoder.copyBufferToBuffer(clock.resolve, 0, read, 0, count * 16);
		device.queue.submit([encoder.finish()]);
	}
	const length = draws.length ? offset + DRAW_BYTES * draws.length : count * 16;
	await read.mapAsync(GPUMapMode.READ, 0, length);
	try {
		const data = read.getMappedRange(0, length);
		if (clock) measure(frame, new BigUint64Array(data, 0, count * 2));
		if (draws.length) {
			const args = new Uint32Array(data, offset, draws.length * 2);
			const totals = new Map<GpuPassSample, { commands: number; triangles: number }>();
			for (const [i, sample] of draws.entries()) {
				const sum = totals.get(sample) ?? { commands: 0, triangles: 0 };
				sum.commands++;
				sum.triangles += Math.floor(args[i * 2] / 3) * args[i * 2 + 1];
				totals.set(sample, sum);
			}
			for (const [sample, sum] of totals) {
				if (sample.indirect === sum.commands) sample.indirectTriangles = sum.triangles;
			}
		}
	} finally {
		read.unmap();
	}
}

function observeRender(encoder: GPUCommandEncoder, pass: GPURenderPassEncoder, sample: GpuPassSample,
	slot: Slot, draws: GpuPassSample[]) {
	const { draw, drawIndexed, drawIndirect, drawIndexedIndirect } = pass;
	pass.draw = function (...args) {
		sample.draws++;
		sample.directTriangles += Math.floor(args[0] / 3) * (args[1] ?? 1);
		draw.apply(this, args);
	};
	pass.drawIndexed = function (...args) {
		sample.draws++;
		sample.directTriangles += Math.floor(args[0] / 3) * (args[1] ?? 1);
		drawIndexed.apply(this, args);
	};
	// The first two words of both indirect commands are vertex/index count
	// and instance count. Copy at pass end, before another pass can reuse
	// the argument buffer. The slot maps once alongside the timestamps.
	let pending: [GPUBuffer, number][] | undefined;
	function indirect(buffer: GPUBuffer, offset: number) {
		sample.draws++;
		sample.indirect++;
		if (!buffer || !(buffer.usage & GPUBufferUsage.COPY_SRC) ||
			draws.length + (pending?.length ?? 0) >= MAX_INDIRECT) return;
		if (!pending) {
			const copies = pending = [] as [GPUBuffer, number][];
			const end = pass.end;
			pass.end = function () {
				end.call(this);
				for (const [src, at] of copies) {
					if (draws.length === MAX_INDIRECT) break;
					encoder.copyBufferToBuffer(src, at, slot.read, slot.offset + DRAW_BYTES * draws.length, DRAW_BYTES);
					draws.push(sample);
				}
			};
		}
		pending.push([buffer, offset]);
	}
	pass.drawIndirect = function (...args) {
		drawIndirect.apply(this, args);
		indirect(...args);
	};
	pass.drawIndexedIndirect = function (...args) {
		drawIndexedIndirect.apply(this, args);
		indirect(...args);
	};
}

/** Attach after canvas configuration. Keep a separate profiler per device.
 * Passes with an existing timestamp owner or more than 256 passes make the
 * whole sample incomplete, so it cannot masquerade as an unusually fast frame.
 * History retains 120 submissions by default, up to 600 for offline studies.
 */
export function profileGpuPasses(canvas: HTMLCanvasElement | OffscreenCanvas, historySize = HISTORY): GpuPassProfiler | undefined {
	const device = canvas.getContext('webgpu')?.getConfiguration()?.device;
	if (!device || !Object.isExtensible(device)) return;
	const timestamps = device.features.has('timestamp-query');
	const slots = Array.from({ length: 3 }, () => makeSlot(device, timestamps));
	const resources = trackResources(device);
	const limit = Number.isFinite(historySize) ? Math.min(600, Math.max(1, Math.floor(historySize))) : HISTORY;
	const history: GpuFrameSample[] = [];
	let dropped = 0, serial = 0, disposed = false, active = false;
	let stage = '';

	function record(frame: GpuFrameSample) {
		if (disposed) return;
		// The three maps can settle out of order.
		let at = history.length;
		while (at && history[at - 1].id > frame.id) at--;
		history.splice(at, 0, frame);
		if (history.length > limit) history.shift();
	}

	return {
		stage(name) { stage = name; },
		canCapture() { return !disposed && !active && slots.some(s => !s.busy); },
		capture(draw, completeFrame) {
			if (active || disposed) return draw();
			const slot = slots.find(s => !s.busy);
			if (!slot) {
				dropped++;
				const result = draw();
				serial++;
				return result;
			}
			const passes: GpuPassSample[] = [];
			const draws: GpuPassSample[] = [];
			let complete = true;
			stage = '';
			function begin(descriptor: GPUComputePassDescriptor | GPURenderPassDescriptor, fallback: string) {
				const i = passes.length * 2;
				if (descriptor.timestampWrites || passes.length >= MAX_PASSES) {
					complete = false;
					return;
				}
				const label = descriptor.label || fallback;
				const name = stage && stage !== label ? stage + ' / ' + label : label;
				const sample = { name, draws: 0, indirect: 0, directTriangles: 0, dispatches: 0 };
				passes.push(sample);
				const timestampWrites = slot?.clock && {
					querySet: slot.clock.queries, beginningOfPassWriteIndex: i, endOfPassWriteIndex: i + 1
				};
				return { sample, timestampWrites };
			}
			// Wrap only this device and its new encoders. Never instrument a
			// second canvas (e.g. the fitting room) on a different device.
			const previous = Object.getOwnPropertyDescriptor(device, 'createCommandEncoder');
			const create = device.createCommandEncoder;
			device.createCommandEncoder = function (desc) {
				const encoder = create.call(this, desc);
				const { beginRenderPass, beginComputePass } = encoder;
				encoder.beginRenderPass = function (descriptor) {
					const item = begin(descriptor, 'render');
					if (!item) return beginRenderPass.call(this, descriptor);
					const pass = beginRenderPass.call(this, { ...descriptor, timestampWrites: item.timestampWrites });
					observeRender(encoder, pass, item.sample, slot, draws);
					return pass;
				};
				encoder.beginComputePass = function (descriptor = {}) {
					const item = begin(descriptor, 'compute');
					if (!item) return beginComputePass.call(this, descriptor);
					const pass = beginComputePass.call(this, { ...descriptor, timestampWrites: item.timestampWrites });
					const { dispatchWorkgroups, dispatchWorkgroupsIndirect } = pass;
					pass.dispatchWorkgroups = function (...args) {
						item.sample.dispatches++;
						dispatchWorkgroups.apply(this, args);
					};
					pass.dispatchWorkgroupsIndirect = function (...args) {
						item.sample.dispatches++;
						dispatchWorkgroupsIndirect.apply(this, args);
					};
					return pass;
				};
				return encoder;
			};
			const bytes = resources?.stats.uploadedBytes ?? 0;
			const creation = resources?.stats.compileCallMs ?? 0;
			active = true;
			let result;
			try {
				result = draw();
			} finally {
				active = false;
				if (previous) Object.defineProperty(device, 'createCommandEncoder', previous);
				else Reflect.deleteProperty(device, 'createCommandEncoder');
			}
			const id = ++serial;
			if (!complete || (passes.length && completeFrame && !completeFrame())) dropped++;
			else if (passes.length && !disposed) {
				const frame: GpuFrameSample = { id, passes };
				if (resources) {
					frame.uploadedBytes = resources.stats.uploadedBytes - bytes;
					frame.compileCallMs = resources.stats.compileCallMs - creation;
				}
				if (slot.clock || draws.length) {
					slot.busy = true;
					void readback(device, slot, frame, draws).then(() => record(frame), () => { dropped++; })
						.finally(() => { slot.busy = false; });
				} else record(frame);
			}
			return result;
		},
		snapshot() {
			return { timestamps, dropped, resources: resources && { ...resources.stats }, inFlight: slots.filter(s => s.busy).length, frames: history.slice() };
		},
		dispose() {
			if (disposed) return;
			disposed = true;
			history.length = 0;
			resources?.dispose();
			for (const slot of slots) slot.dispose();
		}
	};
}
