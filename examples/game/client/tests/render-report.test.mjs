import test from 'node:test';
import assert from 'node:assert/strict';
import { comparisons, renderQuery } from './helpers/render-report.mjs';

test('benchmark settings match the values read by the viewer', () => {
	const query = renderQuery('?quality=medium&temporal=upscale&profile=off');
	assert.deepEqual(Object.fromEntries(query), { quality: 'medium', temporal: 'upscale', profile: 'off' });
	assert.equal(renderQuery().size, 0);
	for (const text of ['quality=medium&quality=high', '%74emporal=native&temporal=off', 'profile&profile=off']) {
		assert.throws(() => renderQuery(text), /Duplicate renderer option/);
	}
});

const sample = (build, round, cpuSamples, cpuBlocks) => ({
	name: 'forest', inputs: 'same camera', build, round, cpuSamples, cpuBlocks
});
const a = sample('before', 1, [2, 2, 8, 8], [2, 8]);
const b = sample('after', 1, [1, 1, 5, 5], [1, 5]);

test('the scene table pools unsorted timings and pairs blocks within each round', () => {
	const c = sample('before', 2, [4, 4, 7, 7], [4, 7]);
	const d = sample('after', 2, [6, 6, 7, 7], [6, 7]);
	const [scene] = comparisons([a, b, d, c]);
	assert.deepEqual(scene.rounds, [[a, b], [c, d]]);
	assert.deepEqual(scene.cpuSamples, {
		median: [4, 5], p95: [8, 7], blocks: 4, wins: 2, change: -0.5
	});
	assert.equal(scene.gpuMs, undefined);
	const [sequential] = comparisons([a, { ...b, cpuBlocks: undefined }]);
	assert.deepEqual(sequential.cpuSamples, { median: [2, 1], p95: [8, 5] });
});

test('repeated comparisons need exactly one candidate for the same recorded view', () => {
	assert.throws(() => comparisons([a]), /Missing/);
	assert.throws(() => comparisons([a, b, { ...b, round: 2 }]), /Missing baseline/);
	assert.throws(() => comparisons([a, b, a]), /Duplicate/);
	assert.throws(() => comparisons([a, b, b]), /Duplicate/);
	assert.throws(() => comparisons([a, { ...b, inputs: 'different' }]), /Different/);
	assert.throws(() => comparisons([a, b, ...[a, b].map(r => ({ ...r, round: 2, inputs: 'changed' }))]), /Different/);
});

test('different modes can share a binary but each side must keep its mode across rounds', () => {
	const aa = { ...a, settings: { quality: 'high', temporal: 'off' } };
	const bb = { ...b, settings: { quality: 'high', temporal: 'upscale' } };
	const second = [{ ...aa, round: 2 }, { ...bb, round: 2, settings: { temporal: 'upscale', quality: 'high' } }];
	assert.equal(comparisons([aa, bb, ...second])[0].rounds.length, 2);
	for (const arm of [0, 1]) {
		const changed = structuredClone(second);
		changed[arm].settings.quality = 'medium';
		assert.throws(() => comparisons([aa, bb, ...changed]), /settings changed/);
	}
});

test('comparisons keep timing conditions and each renderer binary fixed', () => {
	for (const change of [{ paired: false }, { width: 1 }, { graphics: { timestamps: true } },
		{ graphics: { timestamps: false } }, { architecture: 'other' }]) {
		assert.throws(() => comparisons([a, { ...b, ...change }]), /Incompatible/);
	}
	const first = { ...a, binary: { sha256: 'old', bindingsSha256: 'one' } };
	const second = { ...b, binary: { sha256: 'new', bindingsSha256: 'two' } };
	const again = { ...second, round: 2 };
	for (const key of ['sha256', 'bindingsSha256']) {
		const binary = { ...first.binary, [key]: 'swapped' };
		assert.throws(() => comparisons([first, second, { ...first, round: 2, binary }, again]), /changed/);
	}
	assert.equal(comparisons([first, second, { ...first, round: 2 }, again])[0].rounds.length, 2);
});
