/** Synth-6K v6.1.0 PBR bake for Mob Pit habitats.
 *
 * Presets decode once at load. The baker writes BC7, ASTC or RGBA8 maps that
 * match the renderer device, then releases compute scratch. WebGL2 / missing
 * WebGPU leaves the procedural materials untouched.
 */
import { createGelatinSynth6k, decodeS6k } from './synth6k-runtime.ts';

const ROOT = '/synth6k/presets/';
const SIDE = 512;
const TERRAIN_LAYERS = 6;
const MAGIC = [0x53, 0x36, 0x4b, 0x31]; // S6K1

export type Synth6kFormat = 'bc7' | 'astc' | 'rgba8' | 'fallback';

export type Synth6kTelemetry = {
	format: Synth6kFormat;
	side: number;
	enabled: boolean;
	uploaded: boolean;
	presetBytes: number;
	decodedVram: number;
	decodeMs: number;
	bakeMs: number;
	reason?: string;
};

export type Synth6kTarget = {
	synth6kFormat(): string;
	setSynth6k(data: Uint8Array): void;
	setSynth6kEnabled(on: boolean): void;
	synth6kStats(): string;
};

type GpuNav = Navigator & {
	gpu?: {
		requestAdapter(opts?: { powerPreference?: string }): Promise<GpuAdapterLike | null>;
	};
};

type GpuAdapterLike = {
	info?: { isFallbackAdapter?: boolean };
	features: { has(name: string): boolean };
	requestDevice(desc?: { requiredFeatures?: string[] }): Promise<GpuDeviceLike>;
};

type GpuDeviceLike = {
	features: { has(name: string): boolean };
	destroy(): void;
	lost: Promise<unknown>;
};

type Baked = {
	format0: string;
	isBC?: boolean;
	isASTC?: boolean;
	isCompressed?: boolean;
	bakeMs: number;
	residentBytes: number;
	readMipRGBA8(which: 0 | 1): Promise<Uint8Array>;
	readMipRawBytes(which: 0 | 1): Promise<Uint8Array>;
	destroy(): void;
};

const TERRAIN: { layer: number; file: string }[] = [
	{ layer: 0, file: 'ultra/grass_turf.s6k' },
	{ layer: 1, file: 'classic/sand_dry.s6k' },
	{ layer: 2, file: 'classic/cracked_mud.s6k' },
	{ layer: 3, file: 'classic/moss_rock.s6k' },
	{ layer: 4, file: 'classic/basalt_rock.s6k' },
	{ layer: 5, file: 'classic/snow.s6k' }
];

const HERO = {
	wall: 'ntc/pebbles.s6k',
	floor: 'blueprint/pebbles.s6k'
} as const;

let last: Synth6kTelemetry = fallbackTelemetry('not started');

export function synth6kTelemetry(): Synth6kTelemetry {
	return last;
}

function fallbackTelemetry(reason: string): Synth6kTelemetry {
	return {
		format: 'fallback',
		side: SIDE,
		enabled: false,
		uploaded: false,
		presetBytes: 0,
		decodedVram: 0,
		decodeMs: 0,
		bakeMs: 0,
		reason
	};
}

function formatCode(format: string): number {
	if (format === 'bc7' || format.startsWith('bc7')) return 1;
	if (format === 'astc' || format.startsWith('astc')) return 2;
	return 0;
}

function mapBytes(side: number, format: number): number {
	return format === 0 ? side * side * 4 : (side / 4) * (side / 4) * 16;
}

async function fetchPreset(file: string, signal: AbortSignal): Promise<Uint8Array> {
	const response = await fetch(ROOT + file, { signal });
	if (!response.ok) throw new Error('Missing Synth-6K preset ' + file);
	return new Uint8Array(await response.arrayBuffer());
}

async function bakeDevice(allowSoftware: boolean): Promise<{ device: GpuDeviceLike; owned: boolean } | undefined> {
	// Bake on a helper device. The renderer treats any uncaptured error on its
	// own device as fatal and falls back to Babylon.
	const gpu = (navigator as GpuNav).gpu;
	if (!gpu) return undefined;
	const adapter = await gpu.requestAdapter({ powerPreference: 'high-performance' })
		?? await gpu.requestAdapter();
	// This third device bakes sixteen 512² maps. On a CPU adapter its
	// compute jobs can monopolize the adapter the game and preview share.
	// Use the procedural materials there unless explicitly asked to bake.
	if (!adapter || (adapter.info?.isFallbackAdapter && !allowSoftware)) return undefined;
	const requiredFeatures: string[] = [];
	if (adapter.features.has('texture-compression-bc')) requiredFeatures.push('texture-compression-bc');
	if (adapter.features.has('texture-compression-astc')) requiredFeatures.push('texture-compression-astc');
	const device = await adapter.requestDevice({ requiredFeatures });
	return { device, owned: true };
}

function packHeader(side: number, format: number, bytes: number): Uint8Array {
	const out = new Uint8Array(bytes);
	out.set(MAGIC, 0);
	const view = new DataView(out.buffer);
	view.setUint32(4, side, true);
	view.setUint32(8, format, true);
	view.setUint32(12, TERRAIN_LAYERS, true);
	view.setUint32(16, 1, true);
	return out;
}

async function readMap(baked: Baked, which: 0 | 1, format: number): Promise<Uint8Array> {
	if (format === 0) return baked.readMipRGBA8(which);
	return baked.readMipRawBytes(which);
}

export async function installSynth6k(
	view: Synth6kTarget,
	signal: AbortSignal,
	allowSoftware = false
): Promise<Synth6kTelemetry> {
	const started = performance.now();
	last = { ...fallbackTelemetry('baking'), reason: 'baking' };
	if (typeof navigator === 'undefined' || !(navigator as GpuNav).gpu) {
		last = fallbackTelemetry('WebGPU unavailable');
		return last;
	}
	let owned: GpuDeviceLike | undefined;
	try {
		const wanted = view.synth6kFormat();
		const gpu = await bakeDevice(allowSoftware);
		if (!gpu) {
			last = fallbackTelemetry('No hardware WebGPU adapter');
			return last;
		}
		owned = gpu.device;
		const s6k = createGelatinSynth6k(gpu.device as never);
		const formatName = s6k.supportsBC ? 'bc7' : s6k.supportsASTC ? 'astc' : 'rgba8';
		if (wanted !== formatName && wanted !== 'rgba8') {
			// The renderer created its maps for the wgpu device. Bake to that
			// format when the helper device disagrees, otherwise stay on RGBA8.
		}
		const format = formatCode(wanted === 'rgba8' ? 'rgba8' : wanted);
		const bakeFormat = format === 1 ? 'bc7' : format === 2 ? 'astc' : 'rgba8';
		const uploadFormat = wanted === 'rgba8' ? 0 : format;
		const uploadBake = uploadFormat === 0 ? 'rgba8' : bakeFormat;
		let presetBytes = 0;
		let bakeMs = 0;
		let decodedVram = 0;
		const map = mapBytes(SIDE, uploadFormat);
		const packed = packHeader(SIDE, uploadFormat, 24 + map * (TERRAIN_LAYERS * 2 + 4));
		let offset = 24;
		const write = (bytes: Uint8Array) => {
			if (bytes.length !== map) throw new Error('Synth-6K map size mismatch');
			packed.set(bytes, offset);
			offset += map;
		};

		const bakeOne = async (file: string, antiRepeat: boolean) => {
			const bytes = await fetchPreset(file, signal);
			presetBytes += bytes.byteLength;
			decodeS6k(bytes);
			const baked = await s6k.bakeMaterial(bytes, {
				size: SIDE,
				format: uploadBake,
				generateMips: false,
				antiRepeat: antiRepeat ? { uvRepeat: 4, seed: 11 } : null
			}) as Baked;
			bakeMs += baked.bakeMs;
			decodedVram += baked.residentBytes;
			const albedo = await readMap(baked, 0, uploadFormat);
			const normal = await readMap(baked, 1, uploadFormat);
			baked.destroy();
			await new Promise((resolve) => setTimeout(resolve, 0));
			return { albedo, normal };
		};

		const terrainAlb: Uint8Array[] = [];
		const terrainNrm: Uint8Array[] = [];
		for (const slot of TERRAIN) {
			const maps = await bakeOne(slot.file, false);
			terrainAlb[slot.layer] = maps.albedo;
			terrainNrm[slot.layer] = maps.normal;
		}
		for (const layer of terrainAlb) write(layer);
		for (const layer of terrainNrm) write(layer);
		const wall = await bakeOne(HERO.wall, true);
		write(wall.albedo);
		write(wall.normal);
		const floor = await bakeOne(HERO.floor, true);
		write(floor.albedo);
		write(floor.normal);
		s6k.releaseScratch();
		s6k.dispose();
		view.setSynth6k(packed);
		const stats = JSON.parse(view.synth6kStats()) as { enabled?: boolean; uploaded?: boolean };
		last = {
			format: (formatName as Synth6kFormat) || 'rgba8',
			side: SIDE,
			enabled: Boolean(stats.enabled),
			uploaded: Boolean(stats.uploaded),
			presetBytes,
			decodedVram,
			decodeMs: Math.round((performance.now() - started) * 10) / 10,
			bakeMs: Math.round(bakeMs * 10) / 10
		};
		return last;
	} catch (error) {
		last = fallbackTelemetry(error instanceof Error ? error.message : String(error));
		return last;
	} finally {
		try {
			owned?.destroy();
		} catch {
			/* device already lost */
		}
	}
}

export function bindSynth6kControls(
	panel: HTMLElement,
	view: Synth6kTarget | undefined,
	signal: AbortSignal
): void {
	const toggle = panel.querySelector<HTMLInputElement>('[name=synth6k]');
	const status = panel.querySelector<HTMLElement>('#habitat-synth6k-status');
	if (!toggle || !status) return;
	const paint = () => {
		const t = last;
		status.textContent = t.format === 'fallback'
			? 'Synth-6K fallback · ' + (t.reason ?? 'procedural materials')
			: `${t.format} · ${(t.presetBytes / 1024).toFixed(1)} KiB presets · ${(t.decodedVram / 1048576).toFixed(2)} MiB VRAM · ${t.decodeMs} ms`;
		toggle.checked = t.enabled;
		toggle.disabled = !view || t.format === 'fallback';
	};
	paint();
	toggle.addEventListener('input', () => {
		if (!view) return;
		try {
			view.setSynth6kEnabled(toggle.checked);
			last = { ...last, enabled: toggle.checked };
		} catch {
			toggle.checked = last.enabled;
		}
		paint();
	}, { signal });
}
