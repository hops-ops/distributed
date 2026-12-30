import test from 'node:test';
import assert from 'node:assert/strict';
import { QualitySamples, initialTier, liveRenderStyle, renderStyle } from '../src/mobpit/render-quality.ts';

test('a stale game URL keeps valid choices without breaking live startup', () => {
	const query = new URLSearchParams('temporal=upscale&quality=custom&inspect=old&indirect=0');
	assert.deepEqual(liveRenderStyle(query),
		renderStyle(new URLSearchParams('temporal=upscale&indirect=0')));
	assert.throws(() => renderStyle(query));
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
	assert.deepEqual(observed, [[20, 12, 24, 1, 13, 3, 2, 1], [40, 1, 6, 0]]);
});
