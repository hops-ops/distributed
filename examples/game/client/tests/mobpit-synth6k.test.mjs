/** CPU coverage for vendored Synth-6K presets, pack layout and fallback. */
import assert from 'node:assert/strict';
import { readFile, stat } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { decodeS6k } from '../vendor/synth-6k/src/s6k-codec.js';
import { atlasLayout } from '../src/mobpit/synth6k-bake.ts';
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

test('a software adapter can keep procedural surfaces without starting a texture worker', async () => {
	const view = { synth6kFormat() { assert.fail('unexpected texture request'); } };
	const result = await installSynth6k(view, new AbortController().signal, false, false);
	assert.equal(result.reason, 'Software adapter');
	assert.equal(result.uploaded, false);
	assert.equal(synth6kTelemetry().enabled, false);
});

test('only hardware or explicit software baking requests a device on a cache miss', async (t) => {
	const previous = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
	t.after(() => {
		if (previous) Object.defineProperty(globalThis, 'navigator', previous);
		else delete globalThis.navigator;
	});
	// The content hash and cache lookup precede device creation.
	t.mock.method(globalThis, 'fetch', async () => new Response(new Uint8Array(16)));
	const view = {
		synth6kFormat: () => 'bc7',
		setSynth6k() { throw new Error('should not upload'); },
		setSynth6kEnabled() {},
		synth6kStats: () => '{"enabled":false}'
	};
	for (const [software, allow, devices, message] of [
		[undefined, false, 0, /WebGPU unavailable/],
		[true, false, 0, /procedural materials/],
		[true, true, 1, /reached baker/],
		[false, false, 1, /reached baker/]
	]) {
		let requests = 0;
		const gpu = { requestAdapter: async () => ({
			info: { isFallbackAdapter: software },
			async requestDevice() { requests++; throw new Error('reached baker'); }
		}) };
		const value = software === undefined ? {} : { gpu };
		Object.defineProperty(globalThis, 'navigator', { value, configurable: true });
		const result = await installSynth6k(view, new AbortController().signal, allow);
		assert.equal(result.format, 'fallback');
		assert.equal(result.enabled, false);
		assert.equal(synth6kTelemetry().format, 'fallback');
		assert.match(result.reason, message);
		assert.equal(requests, devices);
	}
});

test('the baker writes each map into its layer with aligned rows and a checked pack header', () => {
	for (const [format, code, bytes] of [['rgba8', 0, 512 * 512 * 4], ['bc7', 1, 128 * 128 * 16], ['astc', 2, 128 * 128 * 16]]) {
		const { header, size, bytesPerRow, offset, valid } = atlasLayout(format);
		assert.equal(String.fromCharCode(...header.slice(0, 4)), 'S6K1');
		assert.equal(header.length, 24);
		const view = new DataView(header.buffer);
		assert.deepEqual([4, 8, 12, 16, 20].map(i => view.getUint32(i, true)), [512, code, 6, 1, 0]);
		assert.equal(size, 16 * bytes * (1 + 1 / 4 + 1 / 16 + 1 / 64));
		assert.equal(bytesPerRow % 256, 0);
		assert.equal(bytesPerRow * (code ? 128 : 512), bytes);
		const layers = Array.from({ length: 8 }, (_, i) => [offset(i, false) / bytes, offset(i, true) / bytes]);
		assert.deepEqual(layers, [[0, 6], [1, 7], [2, 8], [3, 9], [4, 10], [5, 11], [12, 13], [14, 15]]);
		// Smaller copies follow in the same order, with rows WebGPU can still copy.
		assert.deepEqual([1, 2, 3].map(level => offset(0, false, level) / bytes), [16, 20, 21]);
		assert.equal(offset(7, true, 3) + bytes / 64, size);
		assert.equal((bytesPerRow >> 3) % 256, 0);
		const pack = new Uint8Array(header.length + size);
		pack.set(header);
		assert.ok(valid(pack));
		assert.ok(!valid(pack.subarray(0, pack.length - 1)));
		pack[8] ^= 1;
		assert.ok(!valid(pack));
	}
});
