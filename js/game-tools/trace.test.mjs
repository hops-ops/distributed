import assert from 'node:assert/strict';
import test from 'node:test';
import { GameClient, GameErrorCode } from '@hops-ops/distributed/game';
import { avatar, delta, FakeNetwork, FakeScheduler, welcome } from '../tests/fixtures/game-harness.mjs';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { TransferTrace, SampleWindow, recordTrace, replayRecording, compareRecordings } from './trace.mjs';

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

async function journey(t, save = undefined) {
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
	const receipt = { room: 'a', tick: 423, generation: 1, sequence: 2 };
	if (save) await save(receipt);
	trace.mark(1, 'settlement', { ...receipt, applied: Boolean(save) });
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

const fixtureMeta = {
	initial: 'visitor-at-a', config: 'a-b-a-b', seed: 0, schema: 'avatar-1',
	build: 'sdk-1', content: 'rooms-v1', faults: [{ kind: 'delay', attempt: 3, ms: 120 }]
};
const recordingFields = ['ackSeq', 'replayed', 'settled'];

function project({ attempts }) {
	return recordTrace(fixtureMeta, recordingFields, attempts.flatMap(attempt => [
		{ attempt: attempt.attempt, room: attempt.from, tick: attempt.sourceTick,
			fields: { ackSeq: attempt.ackSeq, replayed: null, settled: null } },
		{ attempt: attempt.attempt, room: attempt.to, tick: attempt.firstTick,
			fields: { ackSeq: attempt.firstAck, replayed: attempt.replayedInputs, settled: null } },
		...attempt.markers.filter(m => m.kind === 'settlement').map(m => ({
			attempt: attempt.attempt, room: m.room, tick: m.tick,
			fields: { ackSeq: null, replayed: null, settled: m.applied }
		}))
	]));
}

test('DGT-003 unit: reject incompatible data before playback and export safe fields only', () => {
	const row = { attempt: 1, room: 'a', tick: 2, fields: { x: 4, ticket: PRIVATE } };
	const base = recordTrace({ ...fixtureMeta, account: PRIVATE }, ['x'], [row]);
	clean(base);
	assert.throws(() => recordTrace(fixtureMeta, ['ticket'], [row]), /Unsafe field/);
	assert.throws(() => recordTrace(fixtureMeta, ['x'], [{ ...row, fields: { x: PRIVATE } }]), /Unsafe field/);
	assert.throws(() => recordTrace(fixtureMeta, ['x'], [row, { ...row, tick: 1 }]), /room ticks/);
	assert.throws(() => replayRecording({ ...base, version: 2 }, fixtureMeta), /version/);
	let visited = 0;
	for (const replacement of [{ schema: 'v0' }, { seed: 42 }, { initial: 'other' }, { config: 'demo' },
		{ build: 'other' }, { content: 'v0' }, { faults: [] }]) {
		assert.throws(() => replayRecording(base, { ...fixtureMeta, ...replacement }, () => visited++),
			/Incompatible recording metadata/);
	}
	assert.equal(visited, 0);
});

test('DGT-003 contract: correlate late observations per host and identify the first difference', async t => {
	const baseline = project(await journey(t));
	const comparison = structuredClone(baseline);
	const rows = comparison.rows;
	// The two local streams are unchanged even if a source settlement
	// precedes the destination admission in the collector.
	[rows[1], rows[2]] = [rows[2], rows[1]];
	assert.ok(compareRecordings(baseline, comparison).equal);
	rows[2].fields.replayed = 99;
	rows[4].fields.ackSeq = 31;
	assert.deepEqual(compareRecordings(baseline, comparison), {
		equal: false, divergence: { attempt: 1, room: 'b', tick: 2, field: 'replayed', expected: 2, actual: 99 }
	});
	const missing = structuredClone(baseline);
	missing.rows.pop();
	assert.equal(compareRecordings(baseline, missing).divergence.field, '$present');
	assert.equal(compareRecordings(missing, baseline).divergence.actual, true);
});

test('DGT-003 journey: fresh isolated commits vs playback of recorded settlements', async t => {
	let writes = 0;
	async function fresh() {
		const dir = await mkdtemp(join(tmpdir(), 'dgt-'));
		t.after(() => rm(dir, { recursive: true, force: true }));
		const path = join(dir, 'receipt.json');
		const result = await journey(t, async receipt => {
			await writeFile(path, JSON.stringify(receipt), { flag: 'wx' });
			writes++;
		});
		assert.deepEqual(JSON.parse(await readFile(path)), { room: 'a', tick: 423, generation: 1, sequence: 2 });
		return project(result);
	}
	const baseline = await fresh();
	const copy = JSON.parse(JSON.stringify(baseline));
	for (let i = 0; i < 2; i++) {
		const outcomes = [];
		const playback = replayRecording(copy, fixtureMeta, row => outcomes.push(row));
		assert.deepEqual(outcomes, baseline.rows);
		assert.ok(compareRecordings(baseline, playback).equal);
		assert.equal(writes, 1);
	}
	assert.ok(compareRecordings(baseline, await fresh()).equal);
	assert.equal(writes, 2);
});

test('DGT-004 unit: expire by age, independently by exact serialized bytes, and reject oversized samples', () => {
	let now = 0;
	const age = new SampleWindow({ maxAgeMs: 10, now: () => now });
	age.push({ frameMs: 0 });
	now = 10;
	age.push({ frameMs: 0 });
	const both = age.snapshot();
	assert.equal(both.samples.length, 2);
	now++;
	assert.deepEqual(age.snapshot().samples.map(s => s.at), [10]);
	now = 30;
	assert.equal(age.snapshot().samples.length, 0);
	assert.equal(age.snapshot().evicted, 2);
	assert.throws(() => age.push({ at: 2 }), /clock/);

	const size = new SampleWindow({ maxAgeMs: 10000, maxBytes: both.bytes });
	for (const at of [0, 10, 20]) size.push({ at, frameMs: 0 });
	const window = size.snapshot();
	assert.equal(window.bytes, Buffer.byteLength(JSON.stringify(window.samples)));
	assert.ok(window.bytes <= both.bytes);
	assert.equal(window.evicted, 2);
	assert.equal(window.samples[0].at, 20);
	const tiny = new SampleWindow({ maxBytes: 2 });
	assert.equal(tiny.push({ at: 1 }), false);
	assert.deepEqual(tiny.snapshot(), { samples: [], bytes: 2, evicted: 1 });
});

test('DGT-004 contract: a controlled hitch retains before and after, with unavailable instruments explicit', () => {
	const window = new SampleWindow({ maxAgeMs: 500, maxBytes: 4096 });
	for (const [at, frameMs] of [[10, 10], [210, 200], [220, 10]]) {
		window.push({
			at, frameMs, pending: 0, rttMs: 15, roomMs: 4, tick: 10, attempt: 1,
			secret: PRIVATE, account: PRIVATE, ticket: PRIVATE, draft: PRIVATE, correction: PRIVATE
		});
	}
	const result = window.snapshot();
	assert.deepEqual(result.samples.map(s => s.frameMs), [10, 200, 10]);
	assert.ok(result.samples.every(s => s.pending === 0 && s.rttMs === 15 && s.roomMs === 4 &&
		s.settlementMs === null && s.correction === null));
	clean(result);
	assert.throws(() => window.push({ at: PRIVATE }), error => {
		clean(error.message);
		return error.message === 'Invalid sample clock';
	});
});

test('DGT-004 journey: a local collection budget compared with disabled collection', t => {
	// At 60 Hz allocate less than 0.6% of a frame per sample. Time just
	// collection, excluding the one-off export. Use identical input in pairs.
	const budgetUs = 95;
	const inputs = Array.from({ length: 12000 }, (_, at) => ({
		at, frameMs: at % 500 === 0 ? 120 : 15, pending: at % 8, rttMs: 18,
		roomMs: 7, settlementMs: at % 10 === 0 ? 42 : null, tick: at, attempt: 1
	}));
	function workload(enabled) {
		const window = enabled ? new SampleWindow({ maxAgeMs: 300, maxBytes: 65536 }) : null;
		const start = performance.now();
		let sum = 0;
		for (const input of inputs) {
			sum += input.frameMs;
			window?.push(input);
		}
		const elapsed = performance.now() - start;
		if (enabled) assert.equal(window.snapshot().samples.length, 301);
		return { sum, us: elapsed * 1000 / inputs.length };
	}
	workload(true);
	workload(false);
	const disabled = [], enabled = [];
	for (let i = 0; i < 5; i++) {
		const off = workload(false), on = workload(true);
		assert.equal(off.sum, on.sum);
		disabled.push(off.us);
		enabled.push(on.us);
	}
	const median = timings => timings.sort((a, b) => a - b)[2];
	const disabledUs = median(disabled), enabledUs = median(enabled);
	t.diagnostic(JSON.stringify({ samples: inputs.length, disabledUs, enabledUs, budgetUs }));
	assert.ok(enabledUs - disabledUs < budgetUs);
});
