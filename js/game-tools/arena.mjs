/**
 * DGT-AC-006.1. Disposable two-player cart, one client and an in-memory referee.
 * Both clients predict the last known peer input. Compare simulation positions
 * before smoothing. The byte counts are the actual arena messages, excluding
 * transport headers. These messages are private to this benchmark.
 *
 * After building js, run from the root on Node 26:
 * node --permission --allow-fs-read='*' js/game-tools/arena.mjs
 */
import { pathToFileURL } from 'node:url';
import { Predictor } from '@hops-ops/distributed/game';

// Retain only for further experiments if EVERY schedule meets every budget.
// A successful run gives no permission to change the production protocol.
export const budgets = Object.freeze({
	maxCpuRatio: 1.5,
	maxByteRatio: 0.8,
	maxExtraCorrections: 0,
	maxExtraDistance: 0,
	maxExtraResponseTicks: 0,
	maxWrites: 0
});

const initial = Object.freeze({ x: 0, peer: 0 });
const tickMs = 20;
const cart = { id: 1, name: 'cart', fields: [{ name: 'x', type: 'i32' }, { name: 'peer', type: 'i32' }] };
const step = (state, local, peer) => ({ x: state.x + 2 * local + peer, peer });

// Fixed 4.8 s input tape. Later messages must queue behind a delayed one.
function tape(delays) {
	let due = 0;
	return Object.freeze(Array.from({ length: 240 }, (_, i) => {
		const local = Math.floor(i / 13) % 2 ? -1 : 1;
		const peer = [0, 1, -1, 0, -1, 1][Math.floor(i / 7) % 6];
		due = Math.max(due, i + 1 + delays[i % delays.length]);
		return Object.freeze({ local, peer, due });
	}));
}

export const schedules = Object.freeze({
	control: tape([0]),
	jitter: tape([2, 3, 2, 8, 2, 1, 4])
});

function prediction() {
	const predictor = new Predictor({ predict: (state, local) => step(state, local, state.peer) });
	predictor.bind(1, cart, initial);
	return {
		current: () => predictor.predicted(),
		input: (tick, local) => predictor.record(tick, local, tickMs),
		confirm(tick, packet, now) {
			predictor.reconcile(tick, { peer: packet.readInt8(4), x: packet.readInt32LE(5) }, now);
			return predictor.authoritative();
		}
	};
}

function rollback() {
	// Each outstanding input owns a speculative checkpoint. A peer change
	// invalidates the oldest checkpoint and every step predicted from it.
	let confirmed = initial;
	const pending = [];
	const current = () => pending.at(-1)?.state ?? confirmed;
	return {
		current,
		input(tick, local) {
			const state = current();
			pending.push({ tick, local, state: step(state, local, state.peer) });
		},
		confirm(tick, packet) {
			if (pending[0]?.tick !== tick) throw new Error('Out-of-order arena confirmation');
			const peer = packet.readInt8(4);
			if (pending[0].state.peer !== peer) {
				let state = confirmed;
				for (const frame of pending) {
					state = step(state, frame.local, peer);
					frame.state = state;
				}
			}
			confirmed = pending.shift().state;
			return confirmed;
		}
	};
}

// Both directions carry tick + signed input. Only the SDK client receives
// the referee's position. The rollback client must reconstruct it from inputs.
function message(tick, input, x) {
	const bytes = Buffer.alloc(x === undefined ? 5 : 9);
	bytes.writeUInt32LE(tick);
	bytes.writeInt8(input, 4);
	if (x !== undefined) bytes.writeInt32LE(x, 5);
	return bytes;
}

export function runRound(variant, frames, until = frames.at(-1).due) {
	if (variant !== 'prediction' && variant !== 'rollback') throw new Error('Unknown arena variant');
	const client = variant === 'prediction' ? prediction() : rollback();
	let referee = initial;
	const queue = [];
	const corrections = { count: 0, total: 0, max: 0 };
	const response = { sameTick: 0, maxConfirmationTicks: 0 };
	let bytes = 0;
	let confirmed = 0;
	let mismatch = null;

	for (let tick = 1; tick <= until; tick++) {
		const frame = frames[tick - 1];
		if (frame) {
			const before = client.current();
			client.input(tick, frame.local);
			// Measure local response before any same-tick downlink can mask it.
			if (client.current().x - before.x === 2 * frame.local + before.peer) response.sameTick++;

			const up = message(tick, frame.local);
			referee = step(referee, up.readInt8(4), frame.peer);
			const down = message(up.readUInt32LE(), frame.peer, variant === 'prediction' ? referee.x : undefined);
			bytes += up.byteLength + down.byteLength;
			queue.push({ due: frame.due, down, expected: referee });
		}
		while (queue[0]?.due <= tick) {
			const { down, expected } = queue.shift();
			const ack = down.readUInt32LE();
			const before = client.current().x;
			const actual = client.confirm(ack, down, tick * tickMs);
			confirmed++;
			if (ack !== confirmed || actual.x !== expected.x || actual.peer !== expected.peer) {
				mismatch ??= { ack, expected, actual };
			}
			response.maxConfirmationTicks = Math.max(response.maxConfirmationTicks, tick - ack);
			const distance = Math.abs(client.current().x - before);
			if (distance) {
				corrections.count++;
				corrections.total += distance;
				corrections.max = Math.max(corrections.max, distance);
			}
		}
	}
	return { ticks: frames.length, confirmed, mismatch, final: client.current(), response, corrections, bytes };
}

export function evaluate(base, trial) {
	const failures = [];
	for (const r of [base, trial]) {
		if (r.confirmed !== r.ticks || r.mismatch || r.ticks !== base.ticks ||
			r.final.x !== base.final.x || r.final.peer !== base.final.peer) failures.push('confirmation');
		if (r.response.sameTick !== r.ticks) failures.push('input response');
		if (r.writes !== budgets.maxWrites) failures.push('writes');
	}
	const within = (measured, reference, extra) =>
		Number.isFinite(measured) && measured >= 0 && measured <= reference + extra;
	if (!within(trial.response.maxConfirmationTicks, base.response.maxConfirmationTicks, budgets.maxExtraResponseTicks)) {
		failures.push('confirmation latency');
	}
	if (!within(trial.corrections.count, base.corrections.count, budgets.maxExtraCorrections) ||
		!within(trial.corrections.max, base.corrections.max, budgets.maxExtraDistance) ||
		!within(trial.corrections.total, base.corrections.total, budgets.maxExtraDistance)) failures.push('corrections');
	if (!(trial.cpuUs > 0 && trial.cpuUs <= base.cpuUs * budgets.maxCpuRatio)) failures.push('CPU');
	if (!(trial.bytes > 0 && trial.bytes <= base.bytes * budgets.maxByteRatio)) failures.push('bytes');
	return failures;
}

const batches = 7;
const rounds = 48;

function compare(frames) {
	const data = {};
	const order = ['prediction', 'rollback'];
	for (const variant of order) {
		const writesBefore = process.resourceUsage().fsWrite;
		const result = runRound(variant, frames);
		data[variant] = { ...result, writes: process.resourceUsage().fsWrite - writesBefore, samples: [] };
	}
	// Discard one warm-up batch, then alternate order. Measure the whole round,
	// including the referee, message encoding, delivery and observations.
	for (let batch = 0; batch <= batches; batch++) {
		for (const variant of order) {
			const writesBefore = process.resourceUsage().fsWrite;
			const start = process.cpuUsage();
			for (let i = 0; i < rounds; i++) {
				const result = runRound(variant, frames);
				if (result.mismatch || result.confirmed !== frames.length) {
					throw new Error('Inconsistent confirmation in timed arena round');
				}
			}
			const { user, system } = process.cpuUsage(start);
			data[variant].writes += process.resourceUsage().fsWrite - writesBefore;
			if (batch > 0) data[variant].samples.push((user + system) / rounds);
		}
		order.reverse();
	}
	for (const result of Object.values(data)) {
		result.cpuUs = result.samples.toSorted((a, b) => a - b)[Math.floor(batches / 2)];
	}
	return { ...data, failures: evaluate(data.prediction, data.rollback) };
}

export function benchmark() {
	const writesDenied = process.permission?.has('fs.write') === false;
	const results = {};
	for (const [name, frames] of Object.entries(schedules)) results[name] = compare(frames);
	const retain = writesDenied && Object.values(results).every((r) => r.failures.length === 0);
	return {
		budgets, tickMs, initial, batches, rounds, writesDenied, results,
		decision: retain ? 'retain' : 'reject',
		scope: 'disposable experiment only'
	};
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	console.log(JSON.stringify(benchmark(), null, 2));
}
