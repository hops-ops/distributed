import assert from 'node:assert/strict';
import test from 'node:test';
import { PlayableArrival } from '../dist/game/index.js';

test('readiness requires authority, controls, content and a subsequent completed frame', () => {
	let now = 10;
	const arrival = new PlayableArrival(['authority', 'scene', 'controls'], () => now);
	const attempt = arrival.begin('initial', 'room-a');
	now = 20;
	arrival.setReady(attempt, 'scene');
	arrival.setReady(attempt, 'controls');
	arrival.rendered(attempt);
	assert.equal(arrival.snapshot().status, 'pending');
	now = 30;
	arrival.setReady(attempt, 'authority');
	assert.equal(arrival.snapshot().firstPlayableMs, undefined);
	arrival.setReady(attempt, 'scene', false);
	arrival.rendered(attempt);
	assert.equal(arrival.snapshot().status, 'pending');
	now = 40;
	arrival.setReady(attempt, 'scene');
	now = 50;
	arrival.rendered(attempt);
	assert.deepEqual(arrival.snapshot(), {
		id: attempt, kind: 'initial', destination: 'room-a', status: 'playable', startedAt: 10,
		readyAt: { authority: 30, scene: 40, controls: 20 }, renderedAt: 50, firstPlayableMs: 40
	});
	now = 90;
	arrival.rendered(attempt);
	arrival.setReady(attempt, 'scene', false);
	assert.equal(arrival.snapshot().firstPlayableMs, 40, 'the first playable frame is a completed measurement');
});

test('new and cancelled attempts reject late gates, frames and cancellation from stale work', () => {
	let now = 0;
	const arrival = new PlayableArrival(['scene'], () => now++);
	const first = arrival.begin('initial');
	arrival.setReady(first, 'scene');
	const next = arrival.begin('handoff', 'room-b');
	assert.ok(next > first);
	arrival.setReady(first, 'scene');
	arrival.rendered(first);
	arrival.cancel(first);
	arrival.rendered(next);
	assert.equal(arrival.snapshot().status, 'pending');
	assert.deepEqual(arrival.snapshot().readyAt, {});
	arrival.setReady(next, 'scene');
	arrival.cancel(next);
	arrival.rendered(next);
	assert.equal(arrival.snapshot().status, 'cancelled');
	const reconnect = arrival.begin('reconnect', 'room-b');
	arrival.setReady(next, 'scene', true);
	arrival.setReady(reconnect, 'scene');
	arrival.rendered(reconnect);
	assert.equal(arrival.snapshot().kind, 'reconnect');
	assert.equal(arrival.snapshot().status, 'playable');
});

test('duplicate gates are idempotent and timestamps stay monotonic', () => {
	let now = 10;
	const arrival = new PlayableArrival(['controls', 'controls'], () => now);
	const attempt = arrival.begin('travel');
	now = 15;
	arrival.setReady(attempt, 'controls');
	now = 20;
	arrival.setReady(attempt, 'controls');
	const sample = arrival.snapshot();
	assert.equal(sample.readyAt.controls, 15);
	sample.readyAt.controls = 99;
	now = 5;
	arrival.rendered(attempt);
	assert.equal(arrival.snapshot().readyAt.controls, 15);
	assert.equal(arrival.snapshot().renderedAt, 15);
	assert.equal(arrival.snapshot().firstPlayableMs, 5);
});
