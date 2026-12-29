import assert from 'node:assert/strict';
import test from 'node:test';
import { DrivePacing, RideTimings } from '../src/mobpit/frame-pacing.ts';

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
