// Standalone ESM, shared unchanged by local Node drivers and browser observers.
// The driver supplies public aliases. Never copy a protocol message, an input,
// a refusal string or a player record into a report.
function check(ok, reason) {
	if (!ok) throw new TypeError(reason);
}

function alias(value) {
	check(typeof value === 'string' && /^[\w.-][\w.:+-]{0,127}$/.test(value), 'Invalid diagnostic alias');
	return value;
}

function count(value) {
	check(Number.isSafeInteger(value) && value >= 0, 'Invalid diagnostic counter');
	return value;
}

function attemptRecord(attempt, from, to, stage, started) {
	return {
		attempt, from: alias(from), to: alias(to), stage, started,
		sourceTick: null, ackSeq: null, pending: null, forwarded: null,
		welcomeTick: null, firstTick: null, firstAck: null, welcomeMs: null,
		durationMs: null, replayedInputs: null, outcome: 'pending',
		corrections: [], markers: []
	};
}

/**
 * One observer per alias during an explicitly scoped scenario. Ticks are local
 * to the enclosing room. sourceTick is the last *observed* source tick, never
 * an estimate of the host tick that issued the ticket. Missing data stays null.
 */
export class TransferTrace {
	#run;
	#actor;
	#attempts = [];
	#attached = false;
	#now;

	constructor({ run, actor, now = () => performance.now() }) {
		this.#run = alias(run);
		this.#actor = alias(actor);
		this.#now = now;
	}

	get current() {
		return this.#attempts.length || null;
	}

	// The caller supplies the original attempt even if settlement is late.
	mark(attempt, kind, { room, tick, generation, sequence, applied }) {
		const entry = this.#attempts[count(attempt) - 1];
		check(entry && (room === entry.from || room === entry.to), 'Unrelated room or attempt');
		check(kind === 'ownership' || kind === 'settlement', 'Unknown transfer marker');
		entry.markers.push({
			kind, room, tick: tick == null ? null : count(tick),
			generation: generation == null ? null : count(generation),
			sequence: sequence == null ? null : count(sequence),
			applied: typeof applied === 'boolean' ? applied : null
		});
	}

	snapshot() {
		return structuredClone({ run: this.#run, actor: this.#actor, attempts: this.#attempts });
	}

	attach(client) {
		check(!this.#attached, 'Already observing a client');
		this.#attached = true;
		let sourceTick = client.authority?.replica.serverTick ?? null;
		let current;
		let destinationSeqs;
		let failedAt;
		const begin = (from, to, stage, started) => {
			current = attemptRecord(this.#attempts.length + 1, from, to, stage, started);
			this.#attempts.push(current);
			destinationSeqs = null;
		};
		// A failed destination may return on the native ticket or rejoin the
		// source on a fresh credential. Neither route emits another Handoff.
		const recover = () => {
			const prior = current;
			begin(prior.from, prior.from, 'recovery', failedAt);
			current.recovers = prior.attempt;
		};
		const subscriptions = [
			client.on('handoff', ({ from, to, message }) => {
				begin(from, to, 'target', this.#now());
				current.sourceTick = sourceTick;
				current.ackSeq = message.ackSeq;
				current.pending = client.predictor?.pending
					.filter(p => p.seq > message.ackSeq).map(p => p.seq) ?? null;
				sourceTick = null;
			}),
			client.on('authority', (room, welcome) => {
				sourceTick = welcome.serverTick;
				if (current?.outcome === 'failed' && room === current.from) recover();
				if (room !== current?.to || current.outcome !== 'pending') return;
				current.welcomeTick = welcome.serverTick;
				current.welcomeMs = this.#now() - current.started;
				// GameClient flushes pending inputs before notifying authority.
				destinationSeqs = client.predictor?.pending.map(p => p.seq) ?? null;
			}),
			client.on('delta', (room, delta) => {
				if (room !== client.authority?.zoneId) return;
				sourceTick = delta.serverTick;
				if (room !== current?.to || current.firstTick !== null || current.welcomeTick === null) return;
				current.firstTick = delta.serverTick;
				current.firstAck = delta.ackSeq;
				if (current.stage === 'recovery') {
					current.durationMs = this.#now() - current.started;
					current.outcome = 'complete';
				}
			}),
			client.on('handoffMetrics', metrics => {
				if (!current) return;
				if (metrics.stage === 'return') {
					if (current.outcome === 'failed') recover();
					current.stage = 'return';
				}
				current.outcome = metrics.outcome;
				if (metrics.outcome === 'failed') failedAt = this.#now();
				current.durationMs = metrics.durationMs;
				current.welcomeMs = metrics.welcomeMs ?? null;
				current.replayedInputs = metrics.replayedInputs;
				// The SDK carries the source suffix first and then new commands
				// sampled in transit. Never infer a mapping from a truncated queue.
				if (metrics.replayedInputs === 0) current.forwarded = [];
				else if (current.pending && destinationSeqs?.[0] === 1 &&
					destinationSeqs.length >= metrics.replayedInputs && current.pending.length <= metrics.replayedInputs) {
					current.forwarded = current.pending.map((sourceSeq, i) => ({
						sourceSeq, destinationSeq: destinationSeqs[i]
					}));
				}
			}),
			client.on('correction', ({ ackSeq, replayed, resolved }) => {
				if (!current || current.to !== client.authority?.zoneId) return;
				current.corrections.push({
					at: this.#now(), tick: client.authority.replica.serverTick, ackSeq, replayed,
					fields: Object.keys(resolved).length
				});
			})
		];
		return () => {
			for (const unsubscribe of subscriptions) unsubscribe();
			this.#attached = false;
		};
	}
}

// A short *observation* recording. The driver registers the safe scalar
// fields and a reproducible fixture (initial condition + config). The raw
// host tape may contain admission claims and must stay outside diagnostics.
function metadata(meta) {
	const { build, schema, content, config, initial, seed, faults } = meta;
	check(Array.isArray(faults) && faults.length <= 256, 'Invalid fault schedule');
	return {
		build: alias(build), schema: typeof schema === 'number' ? count(schema) : alias(schema),
		content: alias(content), config: alias(config), initial: alias(initial), seed: count(seed),
		faults: faults.map(({ attempt, kind, ms, actor, room }) => {
			check(['delay', 'stall', 'refusal', 'loss', 'jitter', 'reorder', 'transfer'].includes(kind),
				'Unknown fault');
			const fault = { attempt: count(attempt), kind, ms: count(ms) };
			if (actor != null) fault.actor = alias(actor);
			if (room != null) fault.room = alias(room);
			return fault;
		})
	};
}

function channel({ attempt, room, actor }) {
	return [actor ?? '', attempt, room].join('/');
}

export function recordTrace(meta, fields, rows) {
	check(Array.isArray(fields) && fields.length > 0 && fields.length <= 64 &&
		new Set(fields).size === fields.length, 'Invalid field registration');
	for (const field of fields) {
		check(typeof field === 'string' && /^[a-zA-Z][\w-]{0,63}$/.test(field) &&
			!/ticket|credential|account|principal|secret|token|draft|password|nonce|payload|constructor/i.test(field),
			'Unsafe field registration');
	}
	check(Array.isArray(rows) && rows.length > 0 && rows.length <= 4096, 'Invalid recording length');
	const ticks = new Map();
	const observations = rows.map(row => {
		const observation = {
			attempt: count(row.attempt), room: alias(row.room), tick: count(row.tick), fields: {}
		};
		if (row.actor != null) observation.actor = alias(row.actor);
		const key = channel(observation);
		check((ticks.get(key) ?? 0) <= row.tick, 'Out-of-order room ticks');
		ticks.set(key, row.tick);
		for (const field of fields) {
			check(Object.hasOwn(row.fields, field), 'Missing registered field');
			const value = row.fields[field];
			check(value === null || typeof value === 'boolean' || Number.isFinite(value), 'Unsafe field value');
			observation.fields[field] = value;
		}
		return observation;
	});
	return { version: 1, meta: metadata(meta), fields: fields.slice(), rows: observations };
}

// Validate the entire recording before delivering any observations. This
// plays recorded outcomes only. A fresh execution runs the fixture separately.
export function replayRecording(recording, expectedMeta, visit) {
	check(recording?.version === 1, 'Incompatible recording version');
	const copy = recordTrace(recording.meta, recording.fields, recording.rows);
	check(JSON.stringify(copy.meta) === JSON.stringify(metadata(expectedMeta)), 'Incompatible recording metadata');
	if (visit) {
		for (const row of copy.rows) visit(structuredClone(row));
	}
	return copy;
}

// Preserve order within each host visit. Interleaved messages from different
// hosts may arrive in different orders. Break ties using the reference trace,
// never by comparing one room's tick number with another's.
export function compareRecordings(reference, candidate) {
	const left = replayRecording(reference, reference.meta);
	const right = replayRecording(candidate, left.meta);
	check(JSON.stringify(left.fields) === JSON.stringify(right.fields), 'Incompatible field registration');
	const byVisit = new Map();
	for (const row of right.rows) {
		const key = channel(row);
		if (!byVisit.has(key)) byVisit.set(key, { next: 0, rows: [] });
		byVisit.get(key).rows.push(row);
	}
	const mismatch = (row, field, expected, actual) => {
		const divergence = { attempt: row.attempt, room: row.room, tick: row.tick, field, expected, actual };
		if (row.actor !== undefined) divergence.actor = row.actor;
		return { equal: false, divergence };
	};
	for (const row of left.rows) {
		const group = byVisit.get(channel(row));
		const other = group?.rows[group.next++];
		if (!other) return mismatch(row, '$present', true, false);
		if (row.tick !== other.tick) return mismatch(row, '$tick', row.tick, other.tick);
		for (const field of left.fields) {
			if (row.fields[field] !== other.fields[field]) {
				return mismatch(row, field, row.fields[field], other.fields[field]);
			}
		}
	}
	for (const { next, rows } of byVisit.values()) {
		if (next < rows.length) return mismatch(rows[next], '$present', false, true);
	}
	return { equal: true, divergence: null };
}

const instruments = [
	'frameMs', 'pending', 'rttMs', 'roomMs', 'settlementMs',
	'correction', 'deltaBytes', 'factCommands', 'attempt', 'tick'
];

/**
 * Retains an age- and size-bounded sample array on one local clock. The byte
 * budget is for the JSON samples, brackets and separators included. All keys
 * are fixed ASCII and values are finite numbers or null. No replay payload.
 * Supply now for automatic expiration when sampling stops, or use explicit
 * timestamps (snapshot(at)) for a manually driven fixture clock.
 */
export class SampleWindow {
	#maxAgeMs;
	#maxBytes;
	#now;
	#at = 0;
	#bytes = 2;
	#evicted = 0;
	#samples = [];

	constructor({ maxAgeMs = 5000, maxBytes = 65536, now } = {}) {
		check(Number.isFinite(maxAgeMs) && maxAgeMs >= 0 && count(maxBytes) >= 2, 'Invalid sample limits');
		this.#maxAgeMs = maxAgeMs;
		this.#maxBytes = maxBytes;
		this.#now = now;
	}

	#discard() {
		const oldest = this.#samples.shift();
		this.#bytes -= oldest.bytes + Number(this.#samples.length > 0);
		this.#evicted++;
	}

	#advance(at) {
		check(Number.isFinite(at) && at >= this.#at, 'Invalid sample clock');
		this.#at = at;
		while (this.#samples.length && at - this.#samples[0].sample.at > this.#maxAgeMs) this.#discard();
	}

	push(input) {
		const at = input.at ?? this.#now?.();
		this.#advance(at);
		const sample = { at };
		for (const key of instruments) sample[key] = Number.isFinite(input[key]) ? input[key] : null;
		const bytes = JSON.stringify(sample).length;
		if (bytes + 2 > this.#maxBytes) {
			this.#evicted++;
			return false;
		}
		while (this.#samples.length && this.#bytes + 1 + bytes > this.#maxBytes) this.#discard();
		this.#bytes += bytes + Number(this.#samples.length > 0);
		this.#samples.push({ sample, bytes });
		return true;
	}

	snapshot(at = this.#now?.() ?? this.#at) {
		this.#advance(at);
		return {
			samples: this.#samples.map(({ sample }) => ({ ...sample })),
			bytes: this.#bytes, evicted: this.#evicted
		};
	}
}
