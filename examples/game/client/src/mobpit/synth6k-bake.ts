/// <reference types="@webgpu/types" />
/** Build the 16-layer terrain and masonry atlas on an isolated WebGPU
 * device. Keep the vendor runtime out of the initial game module graph. */
import { PersistentPureCache, contentHash, openPureCacheStore } from '@hops-ops/distributed/game/preparation';
import { createGelatinSynth6k } from '../../vendor/synth-6k/src/gelatin-synth6k.js';

const SIDE = 512;
// Down to 64², where a row of any format is still the 256 bytes that WebGPU copies.
const LEVELS = 4;
const TERRAIN = [
	'ultra/grass_turf.s6k', 'classic/sand_dry.s6k', 'classic/cracked_mud.s6k',
	'classic/moss_rock.s6k', 'classic/basalt_rock.s6k', 'classic/snow.s6k'
];
const PRESETS = [...TERRAIN, 'ntc/pebbles.s6k', 'blueprint/pebbles.s6k'];
const HEADER = 24;
const FORMATS = { rgba8: 0, bc7: 1, astc: 2 } as const;
type Format = keyof typeof FORMATS;

export type Atlas = {
	packed: Uint8Array<ArrayBuffer>;
	format: Format;
	presetBytes: number;
	bakeMs: number;
	cached: boolean;
	bakerCompression?: { bc7: boolean; astc: boolean };
};

/** The Rust pack reader expects terrain colors, terrain normals, then the
 * wall and floor pairs, all in full size, then all in half size, and so on. */
export function atlasLayout(format: Format) {
	const header = new Uint8Array(HEADER);
	header.set([0x53, 0x36, 0x4b, 0x31]); // S6K1
	const view = new DataView(header.buffer);
	view.setUint32(4, SIDE, true);
	view.setUint32(8, FORMATS[format], true);
	view.setUint32(12, TERRAIN.length, true);
	view.setUint32(16, 1, true);
	const bytesPerRow = SIDE * 4;
	const map = bytesPerRow * (format === 'rgba8' ? SIDE : SIDE / 4);
	// Each level takes a quarter of the one before.
	const start = (level: number) => map * PRESETS.length * 2 * 4 * (1 - 4 ** -level) / 3;
	const size = start(LEVELS);
	const offset = (i: number, normal: boolean, level = 0) => start(level) + map / 4 ** level * (i < TERRAIN.length
		? i + (normal ? TERRAIN.length : 0) : 2 * i + Number(normal));
	const valid = (data: Uint8Array) => data.byteLength === HEADER + size && header.every((byte, i) => byte === data[i]);
	return { header, bytesPerRow, size, offset, valid };
}

async function bake(presets: Uint8Array[], format: Format, allowSoftware: boolean, signal?: AbortSignal) {
	const adapter = await navigator.gpu.requestAdapter({ powerPreference: 'high-performance' })
		?? await navigator.gpu.requestAdapter();
	if (!adapter) throw new Error('No WebGPU adapter');
	// An atlas cache hit is still useful on a CPU adapter. On a miss,
	// compiling and running 16 maps competes with both visible canvases.
	if (adapter.info?.isFallbackAdapter && !allowSoftware) {
		throw new Error('Using procedural materials on a software adapter (s6k=1 to bake)');
	}
	// An uncaptured error on the game's device would trigger renderer recovery.
	const requiredFeatures: GPUFeatureName[] = [];
	if (format === 'bc7') requiredFeatures.push('texture-compression-bc');
	if (format === 'astc') requiredFeatures.push('texture-compression-astc');
	const device = await adapter.requestDevice({ requiredFeatures });
	const { header, bytesPerRow, size, offset } = atlasLayout(format);
	try {
		const baker = createGelatinSynth6k(device);
		const stage = device.createBuffer({ size, usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST });
		device.pushErrorScope('validation');
		try {
			// The baker shares scratch between materials. Keep its jobs ordered,
			// copying each pair before destroying it. Map the entire pack once.
			for (const [i, bytes] of presets.entries()) {
				signal?.throwIfAborted();
				const material = await baker.bakeMaterial(bytes, {
					size: SIDE, format, generateMips: true,
					antiRepeat: i < TERRAIN.length ? null : { uvRepeat: 4, seed: 11 }
				});
				try {
					const encoder = device.createCommandEncoder();
					for (const [texture, normal] of [[material.tex0, false], [material.tex1, true]] as const) {
						if (!texture) throw new Error('Missing Synth-6K texture');
						for (let level = 0; level < LEVELS; level++) {
							const side = SIDE >> level;
							encoder.copyTextureToBuffer({ texture, mipLevel: level },
								{ buffer: stage, bytesPerRow: bytesPerRow >> level, offset: offset(i, normal, level) }, [side, side]);
						}
					}
					device.queue.submit([encoder.finish()]);
				} finally {
					material.destroy();
				}
			}
			const validation = device.popErrorScope();
			await stage.mapAsync(GPUMapMode.READ);
			const error = await validation;
			if (error) throw new Error(error.message);
			const packed = new Uint8Array(header.length + size);
			packed.set(header);
			packed.set(new Uint8Array(stage.getMappedRange()), header.length);
			return { packed, compression: { bc7: baker.supportsBC, astc: baker.supportsASTC } };
		} finally {
			stage.destroy();
			baker.releaseScratch();
			baker.dispose();
		}
	} finally {
		device.destroy();
	}
}

export async function prepareAtlas(wanted: string, signal?: AbortSignal, allowSoftware = false): Promise<Atlas> {
	const format: Format = wanted.startsWith('bc7') ? 'bc7' : wanted.startsWith('astc') ? 'astc' : 'rgba8';
	const presets = await Promise.all(PRESETS.map(async file => {
		const response = await fetch('/synth6k/presets/' + file, { signal });
		if (!response.ok) throw new Error('Missing Synth-6K preset ' + file);
		return new Uint8Array(await response.arrayBuffer());
	}));
	const presetBytes = presets.reduce((total, bytes) => total + bytes.byteLength, 0);
	// A single slot bounds storage. Change the revision with the baker or
	// its parameters. The ordered hashes cover every shipped preset byte.
	const { header, size, valid } = atlasLayout(format);
	const hashes = await Promise.all(presets.map(bytes => contentHash(bytes.buffer))).catch(() => undefined);
	const key = hashes && [SIDE, format, ...hashes].join(':');
	const timeout = 500;
	let written!: () => void;
	const flushed = new Promise<void>(resolve => { written = resolve; });
	const cache = new PersistentPureCache<Uint8Array<ArrayBuffer>>({
		identity: () => 'synth6k-6.1.0-atlas-v2',
		open: () => openPureCacheStore(indexedDB, { database: 'mobpit-synth6k-v1', store: 'maps', timeout }),
		slots: 1, maxBytes: header.length + size, timeout,
		encode: packed => packed.buffer,
		decode: buffer => {
			const packed = new Uint8Array(buffer);
			return valid(packed) ? packed : undefined;
		},
		report: written
	});
	let bakeMs = 0;
	let bakerCompression: Atlas['bakerCompression'];
	try {
		const packed = await cache.get(key, true, async () => {
			signal?.throwIfAborted();
			const start = performance.now();
			const data = await bake(presets, format, allowSoftware, signal);
			bakeMs = Math.round((performance.now() - start) * 10) / 10;
			bakerCompression = data.compression;
			return data.packed;
		});
		// The page terminates this worker on receipt. Let its bounded
		// background write finish before transferring the result.
		if (cache.stats.misses && !cache.stats.fallbacks) await flushed;
		return { packed, format, presetBytes, bakeMs, bakerCompression, cached: cache.stats.hits > 0 };
	} finally {
		cache.dispose();
	}
}
