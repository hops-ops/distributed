import assert from 'node:assert/strict';
import test from 'node:test';
import { GameplayTelemetry } from '../src/mobpit/telemetry.ts';

test('gameplay timings separate submitted intervals, callback work and GPU queue time', () => {
	const log = new GameplayTelemetry();
	const clock = { synced: true, rtt: 83, jitter: 7 };
	log.submit(0, 8, 3, 0, clock);
	log.defer();
	log.corrected(0.75);
	log.corrected(0.1);
	log.submit(20, 10, 5, 2, { ...clock, synced: false, rtt: 999 });
	log.completed(0, 22);
	log.completed(20, 12);
	log.submit(80, 12, 0, 0);
	assert.deepEqual(log.snapshot(80), {
		frames: 3, durationMs: 80, fps: 25, frameP95Ms: 60, cpuP95Ms: 12, queueP95Ms: 22,
		rttP95Ms: 83, jitterP95Ms: 7, stalls: 1, deferred: 1,
		maxPending: 5, maxWaiting: 2, corrections: 2, maxCorrectionMetres: 0.75
	});
	const recent = log.snapshot(5050);
	assert.equal(recent.frames, 1);
	assert.equal(recent.fps, undefined);
	assert.equal(recent.queueP95Ms, undefined);
	assert.equal(recent.rttP95Ms, undefined);
	assert.equal(recent.corrections, 0);
});

test('a pause clears pending counters and fences, and a long session wraps safely', () => {
	const log = new GameplayTelemetry();
	for (let i = 0; i < 3000; i++) log.submit(i * 5, 2, 1, 0);
	const full = log.snapshot(15000);
	assert.equal(full.frames, 1000);
	assert.equal(full.fps, 200);
	log.defer();
	log.corrected(20);
	log.reset();
	log.submit(30000, 3, 0, 0);
	log.completed(14995, 15010);
	const fresh = log.snapshot(30000);
	assert.equal(fresh.deferred + fresh.corrections, 0);
	assert.equal(fresh.frameP95Ms, undefined);
	assert.equal(fresh.queueP95Ms, undefined);
});
