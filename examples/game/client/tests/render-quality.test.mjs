import test from 'node:test';
import assert from 'node:assert/strict';
import { QualitySamples, costsForBudget, denoiseOverride, filmName, initialTier, liveDenoising, liveRenderStyle, liveSampling, renderStyle } from '../src/mobpit/render-quality.ts';

test('only live tiered Habitats negotiates TAA, preserving explicit sampling and low settings', () => {
	for (const [params, habitats, saved, expected] of [
		['', true, null, 'auto'], ['', false, null, 'off'], ['', true, 'low', 'off'],
		['temporal=typo', true, 'high', 'auto'], ['quality=legacy', true, null, 'off'],
		['temporal=off', true, 'ultra', 'off'], ['temporal=upscale', true, null, 'upscale'],
		['temporal=native', true, 'low', 'native'], ['inspect=motion', true, null, 'native']
	]) {
		const query = new URLSearchParams(params);
		assert.equal(liveSampling(query, liveRenderStyle(query, saved), habitats), expected);
	}
	assert.equal(renderStyle(new URLSearchParams()).temporal, 'off');
});

test('ray filters follow the screen budget and queue until explicitly overridden', () => {
	for (const [query, tier, software, busy, expected] of [
		[null, 2, false, false, 1], [null, 1, false, false, 0], [null, 3, true, false, 0],
		[null, 2, false, true, 0], ['off', 2, false, false, 0], ['on', 0, false, true, 1],
		['raw', 0, true, true, 2]
	]) assert.equal(liveDenoising(denoiseOverride(query), tier, software, busy), expected);
	assert.throws(() => denoiseOverride('typo'));
	assert.deepEqual(costsForBudget({ passMs: 12, passes: [
		{ name: 'Rays / compute', coveredMs: 2 }, { name: 'Rays / Habitats lighting', coveredMs: .3 },
		{ name: 'World / scene', coveredMs: 9.7 }
	] }), [12, 0, 0, 2.3, 9.7]);
});

test('screen effects distinguish the original finish, fallback and cheapest fixed tier', () => {
	const film = new Uint32Array(18);
	assert.equal(filmName(film), 'off');
	film[7] = 5;
	assert.equal(filmName(film), 'low');
	film[17] = 1;
	assert.equal(filmName(film), 'legacy');
	film[14] = 1;
	assert.equal(filmName(film), 'basic');
});

test('a stale game URL keeps valid choices without breaking live startup', () => {
	const query = new URLSearchParams('temporal=upscale&quality=custom&inspect=old&indirect=0');
	assert.deepEqual(liveRenderStyle(query),
		renderStyle(new URLSearchParams('temporal=upscale&indirect=0')));
	assert.throws(() => renderStyle(query));
});

test('live graphics prefer a valid URL over the device choice and leave replay defaults alone', () => {
	for (const [query, saved, expected] of [
		['', 'medium', 'medium'], ['quality=bad', 'low', 'low'], ['quality=auto', 'high', 'auto'],
		['quality=ultra', 'medium', 'ultra'], ['', 'obsolete', 'auto'], ['', 'legacy', 'auto']
	]) assert.equal(liveRenderStyle(new URLSearchParams(query), saved).quality, expected);
	assert.equal(renderStyle(new URLSearchParams()).quality, 'auto');
});

test('style is portable across live, replay and device restore', () => {
	const style = renderStyle(new URLSearchParams('temporal=upscale&quality=medium&reflections=0&inspect=normals'));
	assert.equal(style.effects, 5);
	assert.equal(initialTier(style), 1);
	assert.equal(initialTier(style, true), 1);
	const adaptive = renderStyle(new URLSearchParams());
	assert.equal(initialTier(adaptive), 2);
	assert.equal(initialTier(adaptive, true), 0);
	assert.deepEqual(renderStyle(new URLSearchParams(), style), style);
	const motion = renderStyle(new URLSearchParams('inspect=motion&quality=ultra'), style);
	assert.equal(motion.motion, true);
	assert.equal(motion.temporal, 'upscale');
	assert.equal(renderStyle(new URLSearchParams('inspect=motion&temporal=off')).temporal, 'native');
	assert.equal(initialTier(motion), 3);
	assert.equal(initialTier(renderStyle(new URLSearchParams('quality=legacy'))), undefined);
	assert.throws(() => renderStyle(new URLSearchParams('inspect=anything')));
});

test('budget samples follow submitted frames, ignore detached queues and count a timestamp only once', () => {
	const samples = new QualitySamples();
	const observed = [];
	const view = { observeQuality: (at, sample) => { observed.push([at, ...sample]); return true; },
		filmStats: () => new Uint32Array([0, 1, 2, 3, 99]) };
	const profiler = { snapshot: () => ({ frames: [{id: 4, passMs: 13, passes: [
		{name: 'World / shadow depth', coveredMs: 3}, {name: 'local light clusters', coveredMs: 2},
		{name: 'World / scene', coveredMs: 7}, {name: 'Indirect / fullscreen effect', ms: 11, coveredMs: 1}
	]}] }) };
	samples.submit(10, 1);
	samples.reset();
	samples.complete(10, 8);
	samples.apply(view, profiler);
	assert.equal(observed.length, 0);
	samples.defer();
	samples.submit(20, 12);
	samples.complete(20, 24);
	assert.deepEqual(Array.from(samples.apply(view, profiler)), [0, 1, 2, 3]);
	samples.submit(40, 1);
	samples.complete(40, 6);
	samples.apply(view, profiler);
	samples.apply(view, profiler);
	assert.deepEqual(observed, [[20, 12, 24, 1, 13, 3, 2, 1, 7], [40, 1, 6, 0]]);
	// Resuming after a few covered frames starts a fresh Rust window.
	// The last mapped sample can still describe the covered scene.
	samples.reset();
	samples.reset();
	samples.submit(200, 4);
	samples.complete(200, 6);
	samples.apply(view, profiler);
	samples.submit(220, 5);
	samples.complete(220, 8);
	samples.apply(view, profiler);
	assert.deepEqual(observed.slice(2), [[200], [200, 4, 6, 0], [220, 5, 8, 0]]);
});

test('both hardware queue completions count even when one callback follows a missed refresh', () => {
	const samples = new QualitySamples();
	const rows = [];
	const view = { observeQuality: (at, sample) => { rows.push([at, ...sample]); return at === 20; },
		filmStats: () => new Uint32Array([2, 2, 2, 1]) };
	const profiler = { snapshot: () => ({ frames: [{ id: 9, passMs: 12, passes: [] }] }) };
	samples.defer();
	samples.submit(20, 5);
	samples.submit(28, 6);
	samples.complete(20, 21);
	samples.complete(28, 13);
	assert.deepEqual(Array.from(samples.apply(view, profiler) ?? []), [2, 2, 2, 1]);
	assert.deepEqual(rows, [[20, 5, 21, 1], [28, 6, 13, 0, 12, 0, 0, 0, 0]]);
	samples.apply(view, profiler);
	// Discard a completed pair if the view is hidden before the next draw.
	samples.submit(44, 5);
	samples.submit(52, 5);
	samples.complete(44, 21);
	samples.complete(52, 13);
	samples.reset();
	samples.apply(view);
	assert.equal(rows.length, 2);
});
