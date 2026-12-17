import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { benchmark, evaluate, runRound, schedules } from './arena.mjs';

test('DGT-AC-006.1 unit: late peer reversals replay all unconfirmed cart steps', () => {
	const frames = [
		{ local: 1, peer: 1, due: 3 },
		{ local: 1, peer: -1, due: 3 },
		{ local: -1, peer: 0, due: 3 }
	];
	for (const variant of ['prediction', 'rollback']) {
		const r = runRound(variant, frames);
		assert.equal(r.confirmed, 3);
		assert.equal(r.mismatch, null);
		assert.deepEqual(r.response, { sameTick: 3, maxConfirmationTicks: 2 });
		// Positions before delivery and after the three confirmations: 2, 5, 1, 2.
		assert.deepEqual(r.corrections, { count: 3, total: 8, max: 4 });
		assert.deepEqual(r.final, { x: 2, peer: 0 });
	}
});

test('DGT-AC-006.1 contract: interrupted delivery and over-budget trials are rejected', () => {
	const base = { ...runRound('prediction', schedules.jitter), writes: 0, cpuUs: 100 };
	const trial = { ...runRound('rollback', schedules.jitter), writes: 0, cpuUs: 150 };
	assert.deepEqual(evaluate(base, trial), []);
	const interrupted = runRound('rollback', schedules.jitter, schedules.jitter.at(-1).due - 1);
	assert.ok(interrupted.confirmed < interrupted.ticks);
	for (const [reason, change] of [
		['confirmation', interrupted],
		['confirmation', { mismatch: { ack: 1 } }],
		['confirmation', { final: { ...trial.final, x: -1 } }],
		['input response', { response: { ...trial.response, sameTick: 239 } }],
		['confirmation latency', { response: { ...trial.response, maxConfirmationTicks: 9 } }],
		['corrections', { corrections: { ...trial.corrections, count: 35 } }],
		['corrections', { corrections: { ...trial.corrections, total: 223 } }],
		['corrections', { corrections: { ...trial.corrections, max: 11 } }],
		['corrections', { corrections: { ...trial.corrections, max: undefined } }],
		['writes', { writes: 1 }],
		['CPU', { cpuUs: 151 }],
		['CPU', { cpuUs: undefined }],
		['bytes', { bytes: Math.floor(base.bytes * 0.8) + 1 }]
	]) {
		assert.ok(evaluate(base, { ...trial, ...change }).includes(reason), reason);
	}
});

function readOnlyBenchmark() {
	if (process.permission?.has('fs.write') === false) return benchmark();
	const flag = process.allowedNodeEnvironmentFlags.has('--permission') ? '--permission' : '--experimental-permission';
	const path = fileURLToPath(new URL('./arena.mjs', import.meta.url));
	const child = spawnSync(process.execPath, [flag, '--allow-fs-read=*', path], {
		encoding: 'utf8', env: {}
	});
	assert.equal(child.status, 0, child.error?.message ?? child.stderr);
	return JSON.parse(child.stdout);
}

test('DGT-AC-006.1 journey: compare SDK prediction and rollback with writes denied', (t) => {
	const report = readOnlyBenchmark();
	assert.equal(report.writesDenied, true);
	assert.deepEqual(Object.keys(report.results), ['control', 'jitter']);
	for (const [name, { prediction, rollback, failures }] of Object.entries(report.results)) {
		for (const r of [prediction, rollback]) {
			assert.equal(r.writes, 0);
			assert.equal(r.confirmed, 240);
			assert.equal(r.mismatch, null);
			assert.deepEqual(r.final, { x: 10, peer: -1 });
			assert.deepEqual(r.response, { sameTick: 240, maxConfirmationTicks: name === 'control' ? 0 : 8 });
			assert.deepEqual(r.corrections, name === 'control'
				? { count: 34, total: 45, max: 2 }
				: { count: 34, total: 222, max: 10 });
			assert.equal(r.samples.length, report.batches);
			assert.ok(r.cpuUs > 0);
		}
		assert.equal(prediction.bytes, 3360);
		assert.equal(rollback.bytes, 2400);
		assert.deepEqual(failures, evaluate(prediction, rollback));
	}
	// A slow trial is a valid reject decision. Avoid a flaky CPU threshold in CI.
	const pass = Object.values(report.results).every(({ failures }) => failures.length === 0);
	assert.equal(report.decision, pass ? 'retain' : 'reject');
	t.diagnostic(JSON.stringify(report));
});
