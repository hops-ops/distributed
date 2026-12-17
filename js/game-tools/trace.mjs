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
