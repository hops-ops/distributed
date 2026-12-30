/// <reference types="@webgpu/types" />
import { softwareAdapter } from '@hops-ops/distributed/game';

/**
 * Shaders translated side by side. The renderer asks for a pipeline in the frame
 * that first needs it, and the browser translates one after the other while the
 * page stands still: 17 seconds on a first visit. Here the renderer gets a
 * stand-in at once, and what it draws with that is left out until the real one is
 * there. Not on a software renderer: the processor that translates also draws,
 * and pictures with something left out only hold up the whole one.
 */
const waiting = new Map<GPURenderPipeline, GPUDevice>();
const ready = new WeakMap<GPURenderPipeline, GPURenderPipeline>();

/** Whether what this device draws is all there. */
export function complete(device: GPUDevice | undefined): boolean {
	for (const owner of waiting.values()) if (owner === device) return false;
	return true;
}

export function translateAside(): void {
	const { createRenderPipeline } = GPUDevice.prototype;
	GPUDevice.prototype.createRenderPipeline = function (descriptor) {
		// Mob Pit redraws the scene and its shadow maps every frame. Prepare
		// both passes together so a new companion's depth shader cannot
		// block the first draw. One-shot passes such as sky lighting must
		// finish immediately because later frames reuse their output.
		const repeated = descriptor.label === 'material pipeline' || descriptor.label === 'shadow depth';
		if (!repeated || softwareAdapter(this)) return createRenderPipeline.call(this, descriptor);
		const standIn = {} as GPURenderPipeline;
		waiting.set(standIn, this);
		void this.createRenderPipelineAsync(descriptor)
			// Asked again like this, the error goes to those who listen for it.
			.catch(() => createRenderPipeline.call(this, descriptor))
			.then((pipeline) => {
				ready.set(standIn, pipeline);
				waiting.delete(standIn);
			});
		return standIn;
	};

	const pass = GPURenderPassEncoder.prototype;
	const { setPipeline } = pass;
	const without = new WeakSet<GPURenderPassEncoder>();
	pass.setPipeline = function (pipeline) {
		if (waiting.has(pipeline)) return void without.add(this);
		without.delete(this);
		setPipeline.call(this, ready.get(pipeline) ?? pipeline);
	};
	const draws: Record<string, (this: GPURenderPassEncoder, ...what: never[]) => undefined> = pass as never;
	for (const kind of ['draw', 'drawIndexed', 'drawIndirect', 'drawIndexedIndirect']) {
		const draw = draws[kind]!;
		draws[kind] = function (...what) {
			if (!without.has(this)) draw.apply(this, what);
		};
	}
}
