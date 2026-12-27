import assert from 'node:assert/strict';
import test from 'node:test';

import { EMPHASIS, Emphasis } from '../src/mobpit/arms/emphasis.ts';

/** Step an emphasis at `hz` for `seconds`; returns the presentation time given and the real time it took to return to 1. */
function run(e, hz, seconds = 0.4) {
	const dt = 1 / hz;
	let shown = 0,
		real = 0,
		until = 0;
	for (; real < seconds - 1e-9; real += dt) {
		shown += e.step(dt);
		if (e.on) until = real + dt;
	}
	return { shown, real, until };
}

test('the winning hit slows this client for at most 150 ms, then gives real time again', () => {
	assert.ok(EMPHASIS.seconds <= EMPHASIS.most && EMPHASIS.most === 0.15);
	for (const hz of [30, 60, 144]) {
		const e = new Emphasis();
		assert.equal(e.start('full', false), true);
		const { shown, real, until } = run(e, hz);
		assert.ok(until <= 0.15 + 1e-9, `${hz} Hz: over by ${until}`);
		// The presentation loses exactly the integral of (1 - rate) over 120 ms: 2/3 of (1 - floor) of it.
		const lost = EMPHASIS.seconds * (1 - EMPHASIS.full) * (2 / 3);
		assert.ok(Math.abs(real - shown - lost) < 1e-9, `${hz} Hz: lost ${real - shown}, not ${lost}`);
		assert.equal(e.rate, 1);
		assert.equal(e.step(0.016), 0.016, 'afterwards a frame is a frame');
	}
});

test('it runs slowest at once and never faster than real time', () => {
	const e = new Emphasis();
	e.start('full', false);
	let previous = 0;
	for (let i = 0; i < 20; i++) {
		const dt = 1 / 120,
			given = e.step(dt);
		assert.ok(given <= dt + 1e-12 && given > 0);
		assert.ok(e.rate >= previous - 1e-12, 'it eases back up');
		previous = e.rate;
	}
});

test('view motion off and reduced effects drop it; reduced view motion softens it', () => {
	const e = new Emphasis();
	assert.equal(e.start('off', false), false);
	assert.equal(e.start('full', true), false);
	assert.equal(e.on, false);
	assert.equal(e.step(0.01), 0.01);
	const soft = new Emphasis(),
		full = new Emphasis();
	soft.start('reduced', false);
	full.start('full', false);
	const a = soft.step(0.01),
		b = full.step(0.01);
	assert.ok(a > b, 'reduced is half as deep');
	assert.ok(Math.abs(a / 0.01 - EMPHASIS.reduced) < 0.01);
});
