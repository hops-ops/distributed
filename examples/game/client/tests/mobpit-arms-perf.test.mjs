import assert from 'node:assert/strict';
import test from 'node:test';

import { ArmsPerf, FRAME_RING, Ring, percentile } from '../src/mobpit/arms/perf.ts';

/** Begin frames at these intervals (ms) after `start` (a fresh first frame at 1000 ms without one), returning the last frame's start. */
function frames(perf, intervals, start) {
	let at = start ?? 1000;
	if (start === undefined) perf.begin(at);
	for (const dt of intervals) perf.begin((at += dt));
	return at;
}

test('frame percentiles come from the frames drawn while a firearm is up, by nearest rank', () => {
	assert.equal(percentile([], 0.5), undefined);
	assert.deepEqual(
		[0.5, 0.95, 0.99, 1].map((p) => percentile([1, 2, 3, 4, 5, 6, 7, 8, 9, 10], p)),
		[5, 10, 10, 10]
	);
	const ranks = Array.from({ length: 100 }, (_, i) => i + 1);
	assert.deepEqual(
		[0.5, 0.95, 0.99].map((p) => percentile(ranks, p)),
		[50, 95, 99]
	);

	const perf = new ArmsPerf();
	// Holstered frames do not count, however slow.
	let at = frames(perf, [80, 90]);
	perf.armed = true;
	// 100 armed frames of 1..100 ms, shuffled.
	const intervals = Array.from({ length: 100 }, (_, i) => i + 1).sort((a, b) => ((a * 37) % 101) - ((b * 37) % 101));
	at = frames(perf, intervals, at);
	perf.armed = false;
	perf.begin(at + 500);
	const s = perf.snapshot().frames;
	assert.deepEqual(s, { count: 100, median: 50, p95: 95, p99: 99, max: 100 });

	// The ring keeps the last FRAME_RING frames.
	const ring = new Ring(FRAME_RING);
	for (let i = 1; i <= FRAME_RING + 10; i++) ring.push(i);
	assert.equal(ring.count, FRAME_RING);
	assert.equal(ring.sorted()[0], 11);
	perf.reset();
	assert.equal(perf.snapshot().frames.count, 0);
});

test('each first event is charged the interval of the frame it happened in, once', () => {
	const perf = new ArmsPerf();
	perf.armed = true;
	let at = frames(perf, [16, 16]);
	perf.first('shot');
	perf.first('blast');
	perf.end(at + 41); // 41 ms of its own work, the rest waiting for the screen
	perf.begin((at += 48)); // the frame with the first shot took 48 ms
	perf.first('hit'); // between frames: a report from the room
	perf.begin((at += 20));
	perf.first('shot');
	perf.begin((at += 70)); // a later shot is not the first
	const { first } = perf.snapshot();
	assert.deepEqual(first, { shot: 48, hit: 20, reload: undefined, blast: 48 });
	assert.deepEqual(perf.snapshot().firstWork, { shot: 41, hit: undefined, reload: undefined, blast: 41 });
	perf.reset();
	assert.deepEqual(perf.snapshot().first, first, 'first events are first since the page loaded');
});

test('input to flash runs from the input event to the frame after the one that drew the flash', () => {
	const perf = new ArmsPerf();
	perf.armed = true;
	perf.begin(1000);
	perf.press(1003.5); // the mouse button's own time
	perf.begin(1016.7); // this frame fires, but the flash is not ready to draw
	perf.shot();
	perf.begin(1033.4);
	perf.drawn(); // the next render draws it
	perf.begin(1050.1); // that frame is presented from here
	assert.deepEqual(perf.snapshot().inputToFlash, { count: 1, median: 46.6, p95: 46.6, p99: 46.6, max: 46.6 });
	assert.equal(perf.snapshot().inputToShot.max, 13.2, 'the shot left in the first frame after the press');

	// A held trigger's later rounds have no press of their own, and a stale press fires nothing.
	perf.shot();
	perf.drawn();
	perf.begin(1066.8);
	perf.press(1070);
	perf.begin(1700);
	perf.shot();
	perf.drawn();
	perf.begin(1716.7);
	assert.equal(perf.snapshot().inputToFlash.count, 1);

	// A shot whose flash is never drawn (behind a scope) is counted, not timed.
	perf.press(1720);
	perf.begin(1733.4);
	perf.shot();
	for (let t = 1750; t < 2900; t += 16.7) perf.begin(t);
	const s = perf.snapshot();
	assert.equal(s.inputToFlash.count, 1);
	assert.equal(s.unflashed, 1);
});

test('a command sampled during GPU backpressure uses its own clock and waits for a new flash', () => {
	const perf = new ArmsPerf();
	perf.begin(200);
	perf.drawn();
	perf.end(208);
	perf.press(214);
	perf.shot(227);
	perf.begin(233);
	assert.equal(perf.snapshot().inputToShot.median, 13);
	assert.equal(perf.snapshot().inputToFlash.count, 0);
	perf.drawn();
	perf.begin(247);
	assert.equal(perf.snapshot().inputToFlash.median, 33);
});
