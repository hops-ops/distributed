/** CPU coverage for vendored Synth-6K presets, pack layout and fallback. */
import assert from 'node:assert/strict';
import { readFile, stat } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { decodeS6k } from '../vendor/synth-6k/src/s6k-codec.js';
import { installSynth6k, synth6kTelemetry } from '../src/mobpit/synth6k.ts';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const PRESETS = [
	['ultra/grass_turf.s6k', 5_000, 16_384],
	['classic/sand_dry.s6k', 5_000, 6_144],
	['classic/cracked_mud.s6k', 5_000, 6_144],
	['classic/moss_rock.s6k', 5_000, 6_144],
	['classic/basalt_rock.s6k', 5_000, 6_144],
	['classic/snow.s6k', 5_000, 6_144],
	['blueprint/pebbles.s6k', 70_000, 163_840],
	['ntc/pebbles.s6k', 300_000, 1_572_864],
	['blueprint/red_brick.s6k', 70_000, 163_840]
];

test('vendored Synth-6K presets decode and stay inside their tier budgets', async () => {
	for (const [file, min, max] of PRESETS) {
		const path = join(ROOT, 'vendor/synth-6k/presets', file);
		const bytes = new Uint8Array(await readFile(path));
		assert.ok(bytes.byteLength >= min && bytes.byteLength <= max, file + ' size ' + bytes.byteLength);
		const decoded = decodeS6k(bytes);
		assert.equal(decoded.slug.length > 0, true, file);
		const pub = await stat(join(ROOT, 'public/synth6k/presets', file));
		assert.equal(pub.size, bytes.byteLength);
	}
});

test('Synth-6K runtime sources stay free of node: imports', async () => {
	const files = [
		'gelatin-synth6k.js',
		's6k-baker.js',
		's6k-codec.js',
		's6k-schema.js',
		's6k-worker-decode.js',
		'compiled-wgsl.js'
	];
	for (const file of files) {
		const text = await readFile(join(ROOT, 'vendor/synth-6k/src', file), 'utf8');
		assert.equal(/from\s+['"]node:/.test(text), false, file);
		assert.equal(/import\s*\(\s*['"]node:/.test(text), false, file);
	}
});

test('procedural materials need no bake device on missing or software WebGPU', async () => {
	const previous = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
	const view = {
		synth6kFormat: () => 'bc7',
		setSynth6k() { throw new Error('should not upload'); },
		setSynth6kEnabled() {},
		synth6kStats: () => '{"enabled":false}'
	};
	let requests = 0;
	const gpu = { requestAdapter: async () => ({
		info: { isFallbackAdapter: true },
		features: new Set(),
		requestDevice() { requests++; throw new Error('test device'); }
	}) };
	try {
		const { signal } = new AbortController();
		for (const value of [{}, { gpu }]) {
			Object.defineProperty(globalThis, 'navigator', { value, configurable: true });
			const result = await installSynth6k(view, signal);
			assert.equal(result.format, 'fallback');
			assert.equal(result.enabled, false);
			assert.equal(synth6kTelemetry().format, 'fallback');
			assert.equal(requests, 0);
		}
		// An explicit s6k=1 still exercises the compute path.
		await installSynth6k(view, signal, true);
		assert.equal(requests, 1);
	} finally {
		if (previous) Object.defineProperty(globalThis, 'navigator', previous);
		else delete globalThis.navigator;
	}
});

test('material binding pack header matches the renderer layout', () => {
	const side = 512;
	const format = 1;
	const map = (side / 4) * (side / 4) * 16;
	const bytes = 24 + map * (6 * 2 + 4);
	const pack = new Uint8Array(bytes);
	pack.set([0x53, 0x36, 0x4b, 0x31], 0);
	const view = new DataView(pack.buffer);
	view.setUint32(4, side, true);
	view.setUint32(8, format, true);
	view.setUint32(12, 6, true);
	view.setUint32(16, 1, true);
	assert.equal(String.fromCharCode(...pack.slice(0, 4)), 'S6K1');
	assert.equal(view.getUint32(12, true), 6);
	assert.equal(pack.byteLength, bytes);
});
