import assert from 'node:assert/strict';
import test from 'node:test';
import { DrivePacing, FramePacing, RideTimings, softwareAdapter } from '../src/mobpit/frame-pacing.ts';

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

test('driving distinguishes deferred frames, blocked callbacks and late replies without counting time in a hidden tab', () => {
	const ride = new RideTimings();
	ride.drawn(true, 0);
	for (let t = 10; t <= 300; t += 10) ride.begin(t, 1);
	ride.drawn(true, 304);
	ride.completed(-100, 450);
	ride.completed(0, 288);
	assert.deepEqual(ride.stats(), { frame: 10, draw: 304, cpu: 4, queue: 288, reply: 290, hold: 0, frames: 2, stalls: 1 });
	ride.begin(310, 2);
	ride.drawn(true, 330);
	ride.pause();
	ride.begin(30_000, 15);
	ride.drawn(true, 30_010);
	ride.completed(330, 30_000);
	ride.begin(34_000, 16);
	ride.drawn(true, 34_020);
	ride.drawn(false, 34_040);
	assert.deepEqual(ride.stats(), { frame: 4000, draw: 4010, cpu: 20, queue: 288, reply: 4000, hold: 0, frames: 5, stalls: 2 });
	ride.drawn(true, 50_000);
	assert.equal(ride.stats().queue, 0);
	assert.equal(ride.stats().stalls, 0);
});

test('only repeated positions at road speed count as a stuck car', () => {
	const ride = new RideTimings();
	const submit = (ms, north, speed) => {
		ride.drawn(true, ms);
		ride.position(2, north, 0, speed);
	};
	submit(10, 22, 0);
	submit(4000, 22, 0);
	submit(4100, 22, -5);
	submit(4120, 21.96, -5);
	assert.equal(ride.stats().hold, 0);
	submit(4210, 21.958, -5);
	submit(4450, 21.96, -5);
	assert.equal(ride.stats().hold, 330);
	ride.pause();
	submit(9000, 21.96, -5);
	assert.equal(ride.stats().hold, 330);
	ride.drawn(false, 9100);
	submit(9300, 21.96, 6);
	assert.equal(ride.stats().hold, 0);
});

test('a long drive with no replies leaves room to brake, release and turn without waiting', () => {
	const tick = 1000 / 30;
	const drive = new DrivePacing(90);
	const gas = { mx: 0, my: 127, buttons: 0, shot: 0 };
	let pending = 0;
	for (let i = 0; i < 600; i++) {
		const ms = drive.interval({ ...gas, yaw: i / 10 }, pending, tick);
		if (i < 45) assert.equal(ms, tick);
		if (ms !== undefined) {
			assert.ok(ms >= tick && ms <= tick * 82);
			assert.equal(drive.stretched, ms > tick);
			pending++;
		}
	}
	assert.equal(pending, 86);
	for (const key of [{ my: 0, buttons: 1 }, { my: 0 }, { mx: -127 }, { mx: 0 }]) {
		assert.equal(drive.interval({ ...gas, ...key }, pending++, tick), tick);
	}
	assert.equal(drive.interval(gas, pending, tick), undefined);
	assert.equal(drive.interval(gas, 0, tick), tick, 'promptly resumes at full rate');
	drive.reset();
	assert.equal(drive.interval(gas, 88, tick), tick, 'another driver starts fresh');
});

test('a steering change is immediate and the next repeat carries it through a slow reply', () => {
	const tick = 1000 / 30;
	const gas = { mx: 0, my: 127, buttons: 0, shot: 0 };
	const turn = { ...gas, mx: 96 };
	for (const pending of [71, 78, 82, 83, 84]) {
		const drive = new DrivePacing(90);
		drive.interval(gas, 0, tick);
		assert.equal(drive.interval(turn, pending, tick), tick);
		assert.equal(drive.stretched, false);
		const span = drive.interval(turn, pending + 1, tick);
		assert.ok(span > tick, `no interpolation after the turn with ${pending} commands pending`);
		assert.equal(drive.stretched, true);
		assert.equal(drive.interval(turn, pending + 2, tick), undefined, 'no burst of repeats');
		assert.equal(drive.interval({ ...turn, buttons: 1 }, pending + 2, tick), tick);
	}
	const drive = new DrivePacing(90);
	assert.equal(drive.interval(turn, 85, tick), tick);
	assert.equal(drive.interval(turn, 86, tick), undefined, 'the four reserved slots are for controls');
});

test('the final repeat slots interpolate across slow replies and a brake interrupts immediately', () => {
	const drive = new DrivePacing(90);
	const tick = 1000 / 30;
	const gas = { mx: 0, my: 127, buttons: 0, shot: 0 };
	assert.equal(drive.interval(gas, 0, tick), tick);
	let age = 0;
	let span = 0;
	let pending = 82;
	for (let i = 0; i < 320; i++) {
		age++;
		const ms = drive.interval(gas, pending, tick);
		if (ms === undefined) continue;
		if (span) assert.ok(Math.abs(age - span) <= 1, `${age} ticks until next input, ${span} interpolated`);
		assert.ok(drive.stretched);
		span = ms / tick;
		age = 0;
		pending++;
	}
	assert.equal(pending, 86);
	assert.equal(drive.interval({ ...gas, buttons: 1 }, pending, tick), tick);
	assert.equal(drive.stretched, false);
});

test('a slow room can take twelve seconds to welcome a driver without prediction running dry', () => {
	const tick = 1000 / 30;
	const gas = { mx: 0, my: 127, buttons: 0, shot: 0 };
	const drive = new DrivePacing(90);
	// Several commands are already outstanding in the previous room.
	let pending = 32;
	let until = 0;
	for (let i = 0; i < 360; i++) {
		assert.ok(i <= until + 1, `interpolation ran out at tick ${i}`);
		const ms = drive.interval(gas, pending, tick);
		if (ms !== undefined) {
			pending++;
			until = i + ms / tick;
		}
	}
	assert.ok(pending >= 80 && pending < 86);
	assert.equal(drive.interval({ ...gas, my: -127 }, pending, tick), tick);
	assert.equal(drive.interval(gas, 2, tick), tick);
});

test('turning and straightening keep the car moving during a twelve-second handoff', () => {
	const tick = 1000 / 30;
	const gas = { mx: 0, my: 127, buttons: 0, shot: 0 };
	const turn = { ...gas, mx: 127 };
	// A turn and its release can interrupt two blends and draw down
	// four commands. Try both a tap and a full second at every tick.
	for (const held of [2, 32]) {
		for (let start = 0; start < 360; start++) {
			const drive = new DrivePacing(90);
			let pending = 32;
			let until = 0;
			for (let i = 0; i < 360; i++) {
				const input = i >= start && i < start + held ? turn : gas;
				const span = drive.interval(input, pending, tick);
				if (i === start || i === start + held) assert.equal(span, tick);
				if ((i - until) * tick >= 250) assert.fail(`motion ran out at ${i} after turning at ${start} for ${held} ticks`);
				if (span === undefined) continue;
				pending++;
				until = i + span / tick;
			}
			assert.ok(pending <= 86, 'four commands remain available for the driver');
		}
	}
});

test('a busy authority can drain the replay queue without a burst of stale commands', () => {
	const drive = new DrivePacing(90);
	const tick = 1000 / 30;
	let pending = 75, sent = 0;
	for (let i = 0; i < 300; i++) {
		// A slow host processes one input every three frames for ten seconds.
		if (i % 3 === 0) pending--;
		const ms = drive.interval({ mx: (i % 3) + 1, my: -127, buttons: 0, shot: 0 }, pending, tick);
		if (ms !== undefined) {
			pending++;
			sent++;
			if (i > 60) assert.ok(ms > 2 * tick && ms < 4 * tick);
		}
	}
	assert.ok(sent > 90 && sent < 110);
	assert.ok(pending < 80);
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
