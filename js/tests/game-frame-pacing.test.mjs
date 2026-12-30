import assert from 'node:assert/strict';
import test from 'node:test';
import { FramePacing, softwareAdapter } from '@hops-ops/distributed/game';

function adapter(software = false) {
	const jobs = [];
	const device = {
		adapterInfo: { isFallbackAdapter: software },
		queue: { onSubmittedWorkDone: () => new Promise((done, lost) => jobs.push({ done, lost })) }
	};
	return { device, jobs };
}

test('the world and portrait recognize software devices reported by name only', () => {
	for (const adapterInfo of [
		{ architecture: 'swiftshader' }, { description: 'Vulkan (SwiftShader Device)' },
		{ vendor: 'Mesa', architecture: 'llvmpipe' }, { description: 'Software Adapter' }
	]) {
		const { device } = adapter();
		device.adapterInfo = adapterInfo;
		assert.ok(softwareAdapter(device));
		const pacing = new FramePacing();
		assert.ok(pacing.canRender(device));
		pacing.submitted();
		assert.equal(pacing.canRender(device), false);
		assert.ok(pacing.softwareBusy);
	}
	assert.equal(softwareAdapter(), false);
});

test('a software frame shares one completion with startup and a new device resets its resolution', async () => {
	const pacing = new FramePacing();
	const cpu = adapter(true);
	assert.ok(pacing.canRender(cpu.device));
	assert.equal(pacing.pixels, 960 * 540);
	let finished = false;
	const queued = pacing.submitted();
	void queued.then(() => { finished = true; });
	await Promise.resolve();
	assert.equal(finished, false);
	assert.equal(cpu.jobs.length, 1);
	cpu.jobs[0].done();
	await queued;
	assert.equal(finished, true);
	assert.ok(pacing.canRender(adapter().device));
	assert.equal(pacing.pixels, 2_304_000);
});

test('hardware can overlap two frames, software one, and old completions cannot release a replacement', async () => {
	const pacing = new FramePacing();
	const gpu = adapter();
	for (let i = 0; i < 2; i++) {
		assert.ok(pacing.canRender(gpu.device));
		pacing.submitted();
	}
	assert.equal(pacing.canRender(gpu.device), false);
	assert.equal(pacing.softwareBusy, false);
	gpu.jobs[0].done();
	await Promise.resolve();
	assert.ok(pacing.canRender(gpu.device));
	const next = adapter(true);
	assert.ok(pacing.canRender(next.device));
	pacing.submitted();
	gpu.jobs[1].done();
	await Promise.resolve();
	assert.equal(pacing.canRender(next.device), false);
	assert.equal(pacing.softwareBusy, true);
	next.jobs[0].lost();
	await Promise.resolve();
	assert.ok(pacing.canRender(next.device));
	assert.equal(pacing.stats().inFlight, 0);
	assert.equal(pacing.softwareBusy, false);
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

test('very slow software frames accumulate across a long window, but a pause resets it', async t => {
	let time = 200;
	t.mock.method(performance, 'now', () => time);
	const pacing = new FramePacing();
	const { device } = adapter(true);
	device.queue.onSubmittedWorkDone = () => Promise.resolve();
	const render = async frames => {
		for (let i = 0; i < frames; i++) {
			assert.ok(pacing.canRender(device));
			const queued = pacing.submitted();
			time += 1100;
			await queued;
		}
	};
	await render(11);
	time += 13_000;
	await render(11);
	assert.equal(pacing.pixels, 960 * 540);
	await render(1);
	assert.equal(pacing.pixels, 768 * 432);
	await render(12);
	assert.equal(pacing.pixels, 640 * 360);
});

test('a pause while a frame is pending expires old samples, but a busy GPU does not', async t => {
	let time = 200;
	t.mock.method(performance, 'now', () => time);
	for (const active of [false, true]) {
		const pacing = new FramePacing();
		const { device, jobs } = adapter(true);
		for (let i = 0; i < 12; i++) {
			assert.ok(pacing.canRender(device));
			const queued = pacing.submitted();
			if (i === 11) {
				// In a running tab the loop keeps asking for a free GPU slot.
				for (let second = 0; second < 13; second++) {
					time += 1000;
					if (active) assert.equal(pacing.canRender(device), false);
				}
			} else time += 80;
			jobs.shift().done();
			await queued;
		}
		assert.equal(pacing.pixels, active ? 768 * 432 : 960 * 540);
		assert.equal(pacing.stats().inFlight, 0);
	}
});

test('covered draws free the GPU slot without changing the visible resolution', async t => {
	let time = 100;
	t.mock.method(performance, 'now', () => time);
	const pacing = new FramePacing();
	const initial = pacing.pixels;
	const { device } = adapter();
	device.queue.onSubmittedWorkDone = () => Promise.resolve();
	const sample = async (visible, latency) => {
		assert.ok(pacing.canRender(device));
		pacing.submitted(time, undefined, visible);
		time += latency;
		await Promise.resolve();
		assert.equal(pacing.stats().inFlight, 0);
	};
	for (let i = 0; i < 70; i++) {
		await sample(false, 4);
		time += 60;
	}
	assert.equal(pacing.pixels, initial);
	for (let i = 0; i < 40; i++) await sample(false, 60);
	assert.equal(pacing.pixels, initial);
	for (let i = 0; i < 300; i++) await sample(true, 10);
	assert.ok(pacing.pixels > initial);
});

test('repeated missed refreshes reduce the budget even when the GPU finishes in under 36 ms', async t => {
	let time = 200;
	t.mock.method(performance, 'now', () => time);
	const { device, jobs } = adapter();
	const pacing = new FramePacing();
	const initial = pacing.pixels;
	const submit = () => {
		assert.ok(pacing.canRender(device));
		pacing.submitted();
		time += 8;
	};
	submit();
	submit();
	// Many callbacks held up by one shader compile are a single interruption.
	for (let i = 0; i < 120; i++) {
		assert.equal(pacing.canRender(device), false);
		time += 8;
	}
	for (let i = 0; i < 30; i++) {
		jobs.shift().done();
		await Promise.resolve();
		submit();
	}
	assert.equal(pacing.pixels, initial);
	for (let i = 0; i < 100; i++) {
		assert.equal(pacing.canRender(device), false);
		time += 8;
		jobs.shift().done();
		await Promise.resolve();
		submit();
	}
	assert.ok(pacing.pixels < initial);
	assert.equal(pacing.stats().skipped, 220);
});

test('reattaching the same device ignores fences from its previous use', async () => {
	const pacing = new FramePacing();
	const { device, jobs } = adapter(true);
	pacing.canRender(device);
	const old = pacing.submitted(undefined, () => assert.fail('stale completion'));
	pacing.canRender(undefined);
	pacing.canRender(device);
	const current = pacing.submitted();
	jobs[0].done();
	await old;
	assert.equal(pacing.canRender(device), false);
	jobs[1].done();
	await current;
	assert.equal(pacing.stats().inFlight, 0);
});

test('optional effects stay reduced through the first recovery step, and reset on device changes', async t => {
	let time = 100;
	t.mock.method(performance, 'now', () => time);
	const pacing = new FramePacing();
	const { device } = adapter();
	device.queue.onSubmittedWorkDone = () => Promise.resolve();
	async function until(pixels, latency) {
		for (let i = 0; i < 1000 && pacing.pixels !== pixels; i++) {
			assert.ok(pacing.canRender(device));
			const queued = pacing.submitted();
			time += latency;
			await queued;
		}
		assert.equal(pacing.pixels, pixels);
	}
	await until(1_474_560, 51);
	assert.equal(pacing.constrained, false);
	await until(1_036_800, 51);
	assert.equal(pacing.constrained, true);
	await until(1_474_560, 10);
	assert.equal(pacing.constrained, true);
	await until(2_304_000, 10);
	assert.equal(pacing.constrained, false);
	await until(1_036_800, 51);
	assert.equal(pacing.constrained, true);
	pacing.canRender(adapter().device);
	assert.equal(pacing.constrained, false);
});
