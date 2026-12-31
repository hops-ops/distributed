/// <reference types="@webgpu/types" />
import { FramePacing, softwareAdapter, mountWithGpuTiming, profileGpuPasses, type GpuPassProfiler } from '@hops-ops/distributed/game';
import { avatarLoader, type AvatarBindings } from './avatars.ts';
import type { RendererBindings } from './renderer-assets.ts';
import type { InstrumentedView } from './render-inspector.ts';
import { playFrame, viewSoil, type CaptureOptions, type RenderFrame, type SoilBinding } from './render-recording.ts';
import { applyStyle, type RenderStyle } from './render-quality.ts';

interface View extends InstrumentedView {
	view(): string;
	cameraState(): Float64Array;
	aimYaw(): number;
	aimPitch(): number;
	setAvatars(kael: Uint8Array, lyra: Uint8Array): void;
	restoreCamera(sample: Float64Array): void;
	setRecordedDisplay?(width: number, height: number, density: number): void;
	readback(): Promise<Uint8Array>;
	spareShaders?(): void;
	free(): void;
}
export interface Bindings extends RendererBindings, AvatarBindings, SoilBinding {
	terrainSamples(seed: number, rx: number, ry: number): Float32Array;
	PitRenderer: {
		readonly prototype: Partial<View>;
		mount(canvas: HTMLCanvasElement | OffscreenCanvas, habitats: boolean, practice: number, airfield: boolean,
			guardians?: undefined, software?: () => boolean, temporal?: string, quality?: string, inspect?: boolean): Promise<View>;
	};
}

export type Setup = CaptureOptions & {
	style: RenderStyle;
	size: number[];
	profile: boolean;
	benchmarkFrames?: number;
	avatars?: number;
	pinQuality: boolean;
	prepareTransport: boolean;
	denoise?: number;
	mirrorMesh: boolean;
	spare: boolean;
};

type Draw = { at: number; cpu: number; queue?: number };

// The benchmark keeps synchronous access to precisely the same presentation
// boundary as the worker. No worker messaging or UI time enters the samples.
export class ReplayOutput {
	private readonly canvas: HTMLCanvasElement | OffscreenCanvas;
	private readonly module: Bindings;
	private readonly fail: (reason: string) => void;
	private readonly signal: AbortSignal;
	private install?: ReturnType<typeof avatarLoader>;
	private soil?: ReturnType<typeof viewSoil>;
	private device?: GPUDevice;
	private profiler?: GpuPassProfiler;
	private pacing?: FramePacing;
	private setup!: Setup;
	private mountStart = 0;
	private startup?: { mountMs: number; firstSubmitMs?: number };
	readonly draws: Draw[] = [];
	view?: View;

	constructor(canvas: HTMLCanvasElement | OffscreenCanvas, module: Bindings, signal: AbortSignal, fail: (reason: string) => void) {
		this.canvas = canvas;
		this.module = module;
		this.signal = signal;
		this.fail = fail;
	}

	close() {
		this.profiler?.dispose();
		this.profiler = undefined;
		this.pacing = undefined;
		this.soil?.clear();
		this.soil = undefined;
		try { this.view?.free(); } catch { /* the device may already be lost */ }
		this.view = undefined;
		if (this.device) this.canvas.getContext('webgpu')?.unconfigure();
		this.device?.destroy();
		this.device = undefined;
	}

	async open(setup: Setup) {
		const { canvas, module, signal } = this;
		this.setup = setup;
		const { style, size, benchmarkFrames, avatars, profile } = setup;
		this.draws.length = 0;
		this.soil = viewSoil(module);
		this.soil.mirrorMesh = setup.mirrorMesh;
		const currentDevice = () => canvas.getContext('webgpu')?.getConfiguration()?.device;
		const open = () => module.PitRenderer.mount(canvas, setup.habitats, setup.practice, setup.airfield,
			undefined, () => setup.compact || softwareAdapter(currentDevice()),
			style.temporal, style.quality, style.inspect !== 0 || setup.prepareTransport);
		const prepare = () => avatarLoader(signal, () => this.view, module.prepareAvatars);
		// Overlap the wardrobe fetch with device setup on interactive views.
		// A benchmark separates model preparation from mount time.
		if (!benchmarkFrames && avatars !== undefined) this.install ??= prepare();
		if (benchmarkFrames) this.mountStart = performance.now();
		try {
			this.view = await (profile ? mountWithGpuTiming(open) : open());
		} finally {
			// Configuration can succeed before a shader fails to compile.
			this.device = currentDevice();
			if (signal.aborted) this.close();
		}
		signal.throwIfAborted();
		if (benchmarkFrames) this.startup = { mountMs: performance.now() - this.mountStart };
		const { device, view } = this;
		if (!device || !view) throw new Error('This viewer needs WebGPU');
		view.setRecordedDisplay?.(size[0], size[1], size[2]);
		applyStyle(view, style);
		if (setup.denoise !== undefined) {
			if (!view.setDenoising) throw new Error('Renderer build lacks setDenoising');
			view.setDenoising(setup.denoise);
		}
		device.addEventListener('uncapturederror', event => {
			if (device === this.device) this.fail(event.error.message);
		});
		void device.lost.then(loss => { if (device === this.device) this.fail('Device lost. ' + loss.message); });
		if (profile) {
			this.profiler = profileGpuPasses(canvas, benchmarkFrames);
			if (this.profiler) view.setPassListener?.(this.profiler.stage);
		}
		// Timestamp slots bound benchmarks. All other runs use the live queue gate.
		if (!benchmarkFrames || !this.profiler?.snapshot().timestamps) {
			this.pacing = new FramePacing();
			this.pacing.canRender(device);
		}
		if (avatars !== undefined) {
			this.install ??= prepare();
			if (avatars === 0 && !await this.install(view)) return;
		}
		if (setup.spare && softwareAdapter(device)) view.spareShaders?.();
	}

	async wardrobe() {
		return this.install?.(this.view!);
	}

	canDraw() {
		return (!this.pacing || this.pacing.canRender(this.device)) &&
			(!this.setup.benchmarkFrames || !this.profiler || this.profiler.canCapture());
	}

	draw(frame: RenderFrame) {
		const view = this.view!;
		if (frame.size) view.setRecordedDisplay?.(frame.size[0], frame.size[1], frame.size[2]);
		const benchmark = !!this.setup.benchmarkFrames;
		const draw = () => {
			const at = benchmark ? performance.now() : 0;
			playFrame(view, frame, this.setup.pinQuality, this.soil, this.setup.denoise !== undefined);
			if (benchmark) {
				const end = performance.now();
				this.draws.push({ at, cpu: end - at });
				if (this.draws.length === 1 && this.startup) this.startup.firstSubmitMs = end - this.mountStart;
			}
		};
		if (this.profiler) this.profiler.capture(draw);
		else draw();
		const row = benchmark ? this.draws.at(-1) : undefined;
		this.pacing?.submitted(undefined, row ? (_, elapsed) => { row.queue = elapsed; } : undefined);
	}

	async settled() {
		const device = this.device;
		await device?.queue.onSubmittedWorkDone();
		// A queue fence can finish before the last profiler map.
		while (device === this.device && this.profiler?.snapshot().inFlight) {
			await new Promise(resolve => setTimeout(resolve, 8));
		}
	}

	snapshot(counters = true) {
		const view = counters ? this.view : undefined;
		return {
			...this.profiler?.snapshot(),
			software: softwareAdapter(this.device),
			startup: this.startup,
			width: this.canvas.width, height: this.canvas.height,
			surface: Array.from(view?.surfaceStats() ?? []),
			film: Array.from(view?.filmStats?.() ?? []),
			temporal: Array.from(view?.temporalStats?.() ?? []),
			lights: Array.from(view?.localLightStats?.() ?? []),
			visibility: Array.from(view?.visibilityStats?.() ?? [])
		};
	}

	async readback() {
		const source = this.view;
		// Keep the readback watchdog separate from cold shader preparation.
		await this.device?.queue.onSubmittedWorkDone();
		if (!source || source !== this.view) throw new Error('Frame changed during export');
		return source.readback();
	}
}

export type ReplayStats = ReturnType<ReplayOutput['snapshot']>;
