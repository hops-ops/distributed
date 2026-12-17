import assert from 'node:assert/strict';
import test from 'node:test';
import { GameClient, GameErrorCode } from '@hops-ops/distributed/game';
import { avatar, delta, FakeNetwork, FakeScheduler, welcome } from '../tests/fixtures/game-harness.mjs';
import { TransferTrace } from './trace.mjs';

const PRIVATE = 'sentinel-private-draft';
const clean = value => assert.ok(!JSON.stringify(value).includes(PRIVATE), 'private data in diagnostics');

function unit() {
	const t = new TransferTrace({ run: 'control', actor: 'pilot' });
	assert.deepEqual(t.snapshot(), { run: 'control', actor: 'pilot', attempts: [] });
	assert.throws(() => t.mark(0, 'ownership', { room: 'a' }), /Unrelated/);
	assert.throws(() => new TransferTrace({ run: 'control', actor: 'a b' }), /alias/);
}

// Same binary codec and GameClient as the browser. The test owns each room's
// inputs and clock independently. No network services or shared saves.
async function fixture(t, recovery) {
	const network = new FakeNetwork();
	const clock = new FakeScheduler();
	const client = new GameClient({
		url: id => 'ws://game.test/' + id,
		ticket: () => PRIVATE,
		socket: network.factory,
		scheduler: clock,
		reconnect: false,
		handoffRecovery: recovery,
		prediction: {
			controlledEntity: () => 1,
			predict: (state, dx) => ({ x: state.x + dx }),
			encodeInput: dx => Uint8Array.of(dx),
			handoffFrame: state => state
		}
	});
	const trace = new TransferTrace({ run: 'passage', actor: 'visitor', now: clock.now });
	const detach = trace.attach(client);
	t.after(() => { detach(); client.close(); });
	network.onMessage = (conn, msg) => {
		if (msg.type === 'Hello' && network.connections.length === 1) {
			conn.send(welcome({ zoneId: 'a', serverTick: 419 }));
		}
	};
	await client.connect('a');
	network.last('a').send(delta({ creates: [avatar(1, 0)], serverTick: 420 }));
	const cross = async (to, ackSeq) => {
		network.last(client.authority.zoneId).send({ type: 'Handoff', targetZone: to, transferTicket: PRIVATE, ackSeq });
		await clock.advance(7);
		return network.last(to);
	};
	return { network, clock, client, trace, cross };
}

async function contract(t) {
	for (const mode of ['return', 'rejoin-source']) {
		const { trace, network, cross, clock } = await fixture(t, mode);
		const refused = await cross('b', 0);
		refused.send({ type: 'Error', code: GameErrorCode.ZONE_FULL, message: PRIVATE });
		await clock.advance(3);
		const back = network.last('a');
		back.send(welcome({ zoneId: 'a', serverTick: 424 }));
		back.send(delta({ serverTick: 425, creates: [avatar(1, 1)] }));
		const [failure, recovery] = trace.snapshot().attempts;
		assert.equal(failure.outcome, 'failed');
		assert.equal(failure.firstTick, null);
		assert.equal(failure.welcomeMs, null);
		assert.equal(recovery.recovers, failure.attempt);
		assert.equal(recovery.stage, mode === 'return' ? 'return' : 'recovery');
		assert.equal(recovery.outcome, 'complete');
		assert.equal(recovery.firstTick, 425);
		assert.deepEqual(recovery.markers, []);
		clean(trace.snapshot());
	}
}

async function journey(t) {
	const { trace, client, clock, cross } = await fixture(t);
	client.sendInput(1);
	client.sendInput(2);
	const target = await cross('b', 1);
	client.sendInput(3);
	target.send(welcome({ zoneId: 'b', serverTick: 1 }));
	await clock.advance(4);
	target.send(delta({ serverTick: 2, ackSeq: 1, creates: [avatar(1, 5)] }));
	assert.deepEqual(target.inputs().map(i => i.payload[0]), [2, 3]);
	target.send(delta({ serverTick: 3, ackSeq: 2, updates: [{ id: 1, mask: 1, fields: [14] }] }));
	const home = await cross('a', 2);
	home.send(welcome({ zoneId: 'a', serverTick: 512 }));
	home.send(delta({ serverTick: 513, creates: [avatar(1, 2)] }));
	const delayed = await cross('b', 0);
	delayed.send(welcome({ zoneId: 'b', serverTick: 7 }));
	await clock.advance(124);
	delayed.send(delta({ serverTick: 8, creates: [avatar(1, 3)] }));
	trace.mark(trace.current, 'ownership', { room: 'b', tick: 8, generation: 3, ticket: PRIVATE });
	trace.mark(1, 'settlement', { room: 'a', tick: 423, generation: 1, sequence: 2, applied: true });
	assert.throws(() => trace.mark(3, 'ownership', { room: 'other' }), /Unrelated/);
	const [first, second, third] = trace.snapshot().attempts;
	assert.deepEqual([first.sourceTick, first.welcomeTick, first.firstTick], [420, 1, 2]);
	assert.equal(first.ackSeq, 1);
	assert.deepEqual(first.pending, [2]);
	assert.deepEqual(first.forwarded, [{ sourceSeq: 2, destinationSeq: 1 }]);
	assert.equal(first.replayedInputs, 2);
	assert.ok(first.corrections.some(c => c.tick === 3 && c.ackSeq === 2));
	assert.equal(first.markers[0].kind, 'settlement');
	assert.equal(second.sourceTick, 3);
	assert.deepEqual(second.markers, []);
	assert.equal(third.markers[0].generation, 3);
	assert.deepEqual([first, third].map(a => [a.attempt, a.to, a.outcome, a.welcomeMs, a.durationMs]), [
		[1, 'b', 'complete', 7, 11], [3, 'b', 'complete', 7, 131]
	]);
	clean(trace.snapshot());
	return trace.snapshot();
}

test('DGT-002 public aliases and attempt scope', unit);
test('DGT-002 refused admission, native return and fresh rejoin', contract);
test('DGT-002 repeated destinations, delayed delta, late settlement and local ticks', journey);

test('DGT-002 onward admission before an intermediate frame or delta', async t => {
	const { trace, cross, client } = await fixture(t);
	const middle = await cross('b', 0);
	middle.send(welcome({ zoneId: 'b', serverTick: 3 }));
	client.sendInput(9);
	const end = await cross('c', 0);
	end.send(welcome({ zoneId: 'c', serverTick: 202 }));
	end.send(delta({ serverTick: 203, creates: [avatar(1, 1)] }));
	const [first, next] = trace.snapshot().attempts;
	assert.equal(first.outcome, 'forwarded');
	assert.equal(first.firstTick, null);
	assert.equal(next.sourceTick, 3);
	assert.equal(next.firstTick, 203);
	assert.deepEqual(next.forwarded, [{ sourceSeq: 1, destinationSeq: 1 }]);
});
