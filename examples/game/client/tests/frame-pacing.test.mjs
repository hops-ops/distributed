import assert from 'node:assert/strict';
import test from 'node:test';
import { FramePacing, RideTimings } from '../src/mobpit/frame-pacing.ts';

function adapter(software = false) {
	const jobs = [];
	const device = {
		adapterInfo: { isFallbackAdapter: software },
		queue: { onSubmittedWorkDone: () => new Promise((done, lost) => jobs.push({ done, lost })) }
	};
	return { device, jobs };
}

test('hardware can overlap two frames, software one, and old completions cannot release a replacement', async () => {
	const pacing = new FramePacing();
	const gpu = adapter();
	for (let i = 0; i < 2; i++) {
		assert.ok(pacing.canRender(gpu.device));
		pacing.submitted();
	}
	assert.equal(pacing.canRender(gpu.device), false);
	gpu.jobs[0].done();
	await Promise.resolve();
	assert.ok(pacing.canRender(gpu.device));
	const next = adapter(true);
	assert.ok(pacing.canRender(next.device));
	pacing.submitted();
	gpu.jobs[1].done();
	await Promise.resolve();
	assert.equal(pacing.canRender(next.device), false);
	next.jobs[0].lost();
	await Promise.resolve();
	assert.ok(pacing.canRender(next.device));
	assert.equal(pacing.stats().inFlight, 0);
});

test('a single missed frame leaves the resolution alone, sustained pressure lowers it and spare capacity recovers', async t => {
	let time = 200;
	t.mock.method(performance, 'now', () => time);
	const pacing = new FramePacing();
	const { device } = adapter();
	device.queue.onSubmittedWorkDone = () => Promise.resolve();
	const sample = async elapsed => {
		assert.ok(pacing.canRender(device));
		pacing.submitted();
		time += elapsed;
		await Promise.resolve();
	};
	const pixels = pacing.pixels;
	await sample(4200);
	for (let i=0; i<110; i++) await sample(17);
	assert.equal(pacing.pixels, pixels);
	for (let i=0; i<40; i++) await sample(51);
	assert.ok(pacing.pixels < pixels);
	for (let i=0; i<400; i++) await sample(10);
	assert.ok(pacing.pixels >= pixels);
});

test('driving distinguishes deferred frames, blocked callbacks and late replies without counting time in a hidden tab', () => {
	const ride = new RideTimings();
	ride.drawn(true, 0);
	for (let t = 10; t <= 300; t += 10) ride.begin(t, 1);
	ride.drawn(true, 304);
	ride.completed(-100, 450);
	ride.completed(0, 288);
	assert.deepEqual(ride.stats(), { frame: 10, draw: 304, cpu: 4, queue: 288, reply: 290, frames: 2, stalls: 1 });
	ride.begin(310, 2);
	ride.drawn(true, 330);
	ride.pause();
	ride.begin(30_000, 15);
	ride.drawn(true, 30_010);
	ride.completed(330, 30_000);
	ride.begin(34_000, 16);
	ride.drawn(true, 34_020);
	ride.drawn(false, 34_040);
	assert.deepEqual(ride.stats(), { frame: 4000, draw: 4010, cpu: 20, queue: 288, reply: 4000, frames: 5, stalls: 2 });
	ride.drawn(true, 50_000);
	assert.equal(ride.stats().queue, 0);
	assert.equal(ride.stats().stalls, 0);
});
