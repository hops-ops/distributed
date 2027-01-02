import assert from 'node:assert/strict';
import test from 'node:test';

import { AdaptiveDelay, GameClient, InputPacer } from '@hops-ops/distributed/game';

import { FakeNetwork, FakeScheduler, avatar, delta, welcome } from './fixtures/game-harness.mjs';

const zoneWith = (clock, patchRate = 20) => ({ connection: { clock, welcome: { patchRate } } });

test('AdaptiveDelay targets rtt/2 + 2 patches + 2 jitter, clamped and slewed', () => {
	const delay = new AdaptiveDelay();
	const unsynced = zoneWith({ rtt: 0, jitter: 0, synced: false });
	assert.equal(delay.target(unsynced), 100, 'two 20 Hz patches before any Pong');
	assert.equal(delay.sample(unsynced, 0), 100, 'first sample jumps to the target');

	const slow = zoneWith({ rtt: 400, jitter: 20, synced: true });
	assert.equal(delay.target(slow), 200 + 100 + 40);
	assert.equal(delay.sample(slow, 100), 125, 'at most 25 ms per 100 ms');
	assert.equal(delay.sample(slow, 100), 125, 'same instant, same value');
	assert.equal(delay.settled(slow), false);
	for (let t = 200; t <= 1_200; t += 100) delay.sample(slow, t);
	assert.equal(delay.value, 340);
	assert.equal(delay.settled(slow), true);

	// Clamped to maxMs and to the patch-based minimum.
	assert.equal(delay.target(zoneWith({ rtt: 5_000, jitter: 0, synced: true })), 800);
	assert.equal(delay.target(zoneWith({ rtt: 0, jitter: 0, synced: true }, 10)), 200);
	const tuned = new AdaptiveDelay({ minMs: 50, maxMs: 300, patchIntervals: 1, jitterFactor: 0 });
	assert.equal(tuned.target(zoneWith({ rtt: 10, jitter: 99, synced: true })), 55);
	assert.equal(tuned.target(zoneWith({ rtt: 1_000, jitter: 0, synced: true })), 300);
});

test('InputPacer sends one input per tick from any frame rate and caps catch-up', () => {
	let tickRate = 30;
	const pacer = new InputPacer({ tickRate: () => tickRate, maxPerUpdate: 3 });
	let sent = 0;
	const send = (dt) => {
		assert.ok(Math.abs(dt - 1000 / tickRate) < 1e-9);
		sent += 1;
	};
	// 120 Hz display for one second → 30 inputs.
	for (let i = 0; i <= 120; i += 1) pacer.update((i * 1000) / 120, send);
	assert.equal(sent, 30);
	// A 2 s stall sends at most 3 and drops the rest of the backlog.
	sent = 0;
	assert.equal(pacer.update(3_000, send), 3);
	assert.equal(pacer.update(3_001, send), 1, 'at most one interval carried over');
	// Rate follows the server tick rate.
	tickRate = 60;
	pacer.reset();
	sent = 0;
	for (let i = 0; i <= 60; i += 1) pacer.update(10_000 + (i * 1000) / 60, send);
	assert.equal(sent, 60);
	assert.equal(new InputPacer({ rate: 10 }).intervalMs, 100);
});

test('GameClient: adaptive delay by default, fixed when configured, prediction toggles at runtime', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	network.onMessage = (conn, m) => {
		if (m.type === 'Hello') conn.send(welcome({ serverTime: 10_000 }));
	};
	const client = new GameClient({
		url: (zone) => `ws://game.test/zones/${zone}`,
		ticket: () => 't',
		socket: network.factory,
		scheduler,
		pingIntervalMs: 60_000,
		prediction: {
			encodeInput: (dx) => new Uint8Array([dx & 0xff]),
			predict: (s, dx, dt) => ({ x: s.x + (dx * dt) / 1000 }),
			controlledEntity: () => 1,
			smoothSteps: false
		}
	});
	await client.connect('z1');
	const zone = client.authority;
	const delay = client.adaptiveDelay(zone);
	assert.ok(delay instanceof AdaptiveDelay);
	assert.equal(client.interpolationDelay(zone), 100);
	// A measured 300 ms RTT moves the delay up gradually.
	zone.connection.clock.observe(0, 10_150, 300);
	scheduler.time = 400;
	const moved = client.interpolationDelay(zone);
	assert.ok(moved > 100 && moved < delay.target(zone), `slewing: ${moved}`);

	network.last('z1').send(delta({ creates: [avatar(1, 0)] }));
	await scheduler.advance(1);
	client.sendInput(50, 1000);
	const predicted = () => client.render().find((e) => e.id === 1);
	assert.equal(predicted().predicted, true);
	assert.ok(Math.abs(predicted().fields.x - 50) < 0.01, `${predicted().fields.x}`);
	client.setPredictionEnabled(false);
	assert.equal(client.predictionEnabled, false);
	assert.equal(predicted().predicted, false);
	assert.ok(Math.abs(predicted().fields.x) < 0.01, 'authoritative state when prediction is off');
	client.sendInput(50, 1000);
	client.setPredictionEnabled(true);
	assert.ok(Math.abs(predicted().fields.x - 100) < 0.01, 'inputs kept recording while off');
	client.close();

	const fixed = new GameClient({
		url: (zone) => `ws://game.test/zones/${zone}`,
		ticket: () => 't',
		socket: network.factory,
		scheduler,
		interpolationDelayMs: 70
	});
	await fixed.connect('z1');
	assert.equal(fixed.interpolationDelay(fixed.authority), 70);
	assert.equal(fixed.adaptiveDelay(fixed.authority), undefined);
	fixed.close();
});

test('GameClient: the controlled entity moves smoothly through each predicted step (smoothSteps)', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	network.onMessage = (conn, m) => {
		if (m.type === 'Hello') conn.send(welcome({ serverTime: 10_000 }));
	};
	const client = new GameClient({
		url: (zone) => `ws://game.test/zones/${zone}`,
		ticket: () => 't',
		socket: network.factory,
		scheduler,
		pingIntervalMs: 60_000,
		prediction: {
			encodeInput: (dx) => new Uint8Array([dx & 0xff]),
			predict: (s, dx, dt) => ({ x: s.x + (dx * dt) / 1000 }),
			controlledEntity: () => 1
		}
	});
	await client.connect('z1');
	network.last('z1').send(delta({ creates: [avatar(1, 0)] }));
	await scheduler.advance(1);
	const start = scheduler.time;
	client.sendInput(50, 1000); // +50 over the next 1000 ms
	const x = () => client.render().find((e) => e.id === 1).fields.x;
	assert.ok(Math.abs(x()) < 0.01, `drawn from where it was: ${x()}`);
	scheduler.time = start + 500;
	assert.ok(Math.abs(x() - 25) < 0.01, `halfway through the step: ${x()}`);
	scheduler.time = start + 1000;
	assert.ok(Math.abs(x() - 50) < 0.01, `the prediction at the end of the step: ${x()}`);
	client.close();
});

/** Plays for `seconds` against a room `away(t)` ms away that takes one input a tick,
 * and up to four when they come late. It answers `patchRate` times a second, on a
 * clock of its own. `network(t)` is false while nothing gets through to the room.
 * Returns the unanswered inputs and the inputs sent, second by second. */
async function play({ seconds, roomRate = 30, patchRate = 20, away = () => 40, network: open = () => true }) {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	const later = (ms, run) => scheduler.setTimeout(run, ms);
	let room;
	let queue = [];
	let held = [];
	const arrive = (m) => {
		if (!open(scheduler.time)) held.push(m);
		else if (m.type === 'Input') queue.push(m.seq);
		else if (m.type === 'Ping') {
			const pong = { type: 'Pong', clientTime: m.clientTime, serverTime: 10_000 + scheduler.time };
			later(away(scheduler.time), () => room.send(pong));
		}
	};
	network.onMessage = (conn, m) => {
		if (m.type === 'Hello') (room = conn).send(welcome({ serverTime: 10_000 }));
		else later(away(scheduler.time), () => arrive(m));
	};
	const client = new GameClient({
		url: (zone) => `ws://game.test/zones/${zone}`,
		ticket: () => 't',
		socket: network.factory,
		scheduler,
		prediction: {
			encodeInput: (dx) => new Uint8Array([dx]),
			predict: (s, dx) => ({ x: s.x + dx }),
			controlledEntity: () => 1
		}
	});
	await client.connect('z1');
	room.send(delta({ creates: [avatar(1, 0)] }));

	let [credits, ackSeq, serverTick] = [4, 0, 100];
	const tick = () => {
		if (open(scheduler.time)) for (const m of held.splice(0)) arrive(m);
		credits = Math.min(4, credits + 1);
		for (; credits > 0 && queue.length > 0; credits -= 1) ackSeq = queue.shift();
		serverTick += 1;
		later(1000 / roomRate, tick);
	};
	tick();
	const patch = () => {
		const answer = delta({ serverTick, ackSeq });
		later(away(scheduler.time), () => room.send(answer));
		later(1000 / patchRate, patch);
	};
	later(17, patch);
	const pacer = new InputPacer({ tickRate: () => 30, waiting: () => client.waitingInputs });
	let sent = 0;
	const frame = () => {
		sent += pacer.update(scheduler.time, (dt) => client.sendInput(1, dt));
		later(1000 / 60, frame);
	};
	frame();
	const story = [];
	for (let s = 0; s < seconds; s += 1) {
		sent = 0;
		await scheduler.advance(1000);
		story.push({ pending: client.pendingInputCount, sent });
	}
	client.close();
	return story;
}

test('inputs that a stalled network held up do not stay in the queue of the room', async () => {
	const calm = await play({ seconds: 8 });
	assert.ok(calm.every(({ sent }) => sent >= 29 && sent <= 31), `full pace: ${JSON.stringify(calm)}`);
	const usual = calm.at(-1).pending;
	assert.ok(usual <= 4, `${usual} inputs under way at 80 ms`);

	const stalled = await play({ seconds: 8, network: (t) => t < 2_100 || t > 2_600 });
	assert.ok(stalled[2].pending > usual + 5, `held up: ${JSON.stringify(stalled)}`);
	assert.ok(stalled.at(-1).pending <= usual + 1, `still waiting: ${JSON.stringify(stalled)}`);
	assert.ok(stalled.at(-1).sent >= 29, `full pace again: ${JSON.stringify(stalled)}`);
});

test('a deep input queue drains promptly after a two second stall', async () => {
	const story = await play({ seconds: 11, network: t => t < 2100 || t > 4100 });
	assert.ok(story[3].pending > 40 && story.every(s => s.sent >= 14), JSON.stringify(story));
	assert.ok(story[9].pending <= story[1].pending + 2, JSON.stringify(story));
	assert.ok(story[10].sent >= 29, JSON.stringify(story));
});

test('a longer way to the room, or one that answers rarely, is no queue', async () => {
	const least = (story) => Math.min(...story.map(({ sent }) => sent));
	const farther = await play({ seconds: 12, away: (t) => (t < 4_050 ? 40 : 200) });
	assert.ok(least(farther) >= 29, JSON.stringify(farther));
	for (const patchRate of [5, 10, 30]) {
		const story = await play({ seconds: 12, patchRate });
		assert.ok(least(story.slice(4)) >= 29, `${patchRate} Hz: ${JSON.stringify(story)}`);
	}
});

test('a room that runs slower than its rate does not fall further and further behind', async () => {
	const story = await play({ seconds: 20, roomRate: 28 });
	assert.ok(story.at(-1).pending <= story[2].pending + 3, JSON.stringify(story));
});

test('inputs that waited in one room do not slow the player down in the next', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	network.onMessage = (conn, m) => {
		if (m.type === 'Hello') conn.send(welcome({ zoneId: conn.zoneId, serverTime: 10_000 }));
		// The next room has not answered a Ping yet.
		if (m.type === 'Ping' && conn.zoneId === 'z1') conn.send({ type: 'Pong', clientTime: m.clientTime, serverTime: 10_000 });
	};
	const client = new GameClient({
		url: (zone) => `ws://game.test/zones/${zone}`,
		ticket: () => 't',
		socket: network.factory,
		scheduler,
		prediction: { encodeInput: () => new Uint8Array(1), predict: (s) => s, controlledEntity: () => 1 }
	});
	await client.connect('z1');
	await scheduler.advance(1_100);
	for (let i = 0; i < 7; i += 1) client.sendInput(1);
	for (let i = 0; i < 30; i += 1) network.last('z1').send(delta({ serverTick: 101 + i }));
	assert.equal(client.waitingInputs, 7);
	await client.connect('z2');
	network.last('z2').send(delta({ creates: [avatar(1, 0)] }));
	assert.equal(client.waitingInputs, 0);
	client.close();
});

test('one duplicate buys exactly one synchronous prediction and restarts the tick clock', () => {
	let waiting = 0;
	const pacer = new InputPacer({ rate: 20, waiting: () => waiting });
	const sent = [];
	const idle = () => pacer.dispatch(0, () => sent.push('idle'));
	const move = dt => pacer.dispatch(undefined, () => sent.push(dt));
	pacer.update(0, idle);
	pacer.update(50, idle);
	assert.equal(pacer.tryImmediate(51, move), false);
	pacer.update(100, idle);
	waiting = 1;
	assert.equal(pacer.tryImmediate(101, move), false);
	waiting = 0;
	assert.equal(pacer.tryImmediate(102, move), true);
	assert.equal(pacer.tryImmediate(103, move), false);
	assert.equal(pacer.update(151, move), 0);
	assert.equal(pacer.update(152, move), 1);
	assert.deepEqual(sent, ['idle', 50, 50]);
});

test('idle pressure keeps actions, releases, mode changes and periodic refreshes', () => {
	const pacer = new InputPacer({ rate: 20, pending: () => 12 });
	const sent = [];
	for (let now = 0; now <= 1500; now += 50) {
		const key = now === 200 ? undefined : now >= 350 ? 1 : 0;
		pacer.update(now, () => pacer.dispatch(key, () => sent.push(now)));
	}
	assert.deepEqual(sent, [50, 200, 250, 350, 850, 1350]);
	pacer.update(1550, () => {});
	assert.equal(pacer.tryImmediate(1551, () => assert.fail()), false);
	pacer.reset();
	assert.equal(pacer.tryImmediate(1552, () => assert.fail()), false);
});

test('independent neutral commands reserve an immediate tick without banking repeats', () => {
	let pending = 0, waiting = 0;
	const pacer = new InputPacer({ rate: 20, pending: () => pending, waiting: () => waiting });
	const sent = [];
	const neutral = () => pacer.dispatch('fight:1', () => sent.push('neutral'), 0);
	const edge = value => pacer.dispatch(undefined, () => sent.push(value), 0);
	for (let now = 0; now <= 400; now += 50) pacer.update(now, neutral);
	assert.deepEqual(sent, ['neutral'], 'no duplicates, even with no pending-input pressure');
	assert.equal(pacer.tryImmediate(401, () => edge('grab')), true);
	assert.deepEqual(sent, ['neutral', 'grab']);
	for (let now = 451; now <= 1051; now += 50) pacer.update(now, neutral);
	assert.deepEqual(sent, ['neutral', 'grab', 'neutral', 'neutral'], 'first release and keepalive remain');
	assert.equal(pacer.tryImmediate(1052, () => edge('grab')), true);
	pacer.update(1102, () => edge('guard'));
	pacer.update(1152, () => edge('guard'));
	pacer.update(1202, neutral);
	pacer.update(1252, () => pacer.dispatch(0, () => sent.push('walk idle')));
	pacer.update(1302, () => pacer.dispatch(0, () => sent.push('walk idle')));
	pacer.update(1352, () => pacer.dispatch(0, () => sent.push('walk idle')));
	assert.deepEqual(sent.slice(-6), ['grab', 'guard', 'guard', 'neutral', 'walk idle', 'walk idle'],
		'guard, release and ordinary idle use their normal pacing');
});

test('a rejected send cannot establish or renew the idle baseline', () => {
	const pacer = new InputPacer({ rate: 20 });
	let attempts = 0;
	const idle = () => pacer.dispatch('idle', () => ++attempts === 2 ? 0 : undefined);
	for (const now of [0, 50, 100]) pacer.update(now, idle);
	assert.equal(attempts, 2);
	assert.equal(pacer.tryImmediate(101, () => assert.fail()), false);
	pacer.update(150, idle);
	assert.equal(attempts, 2, 'sequence zero was accepted');
	pacer.update(200, idle);
	assert.equal(attempts, 3);
	assert.equal(pacer.tryImmediate(201, () => assert.fail()), false);
});
