/**
 * Client-side prediction and server reconciliation for the locally
 * controlled entity (`PROTOCOL.md` §7.1 `ack_seq`).
 *
 * Every sent input is applied immediately through the app's `predict` and
 * kept until the server acknowledges it. On each authoritative Delta the
 * predictor rebases: authoritative state + replay of inputs with
 * `seq > ack_seq`. Any difference between what was displayed and the rebased
 * prediction is resolved per field:
 *
 * - `ease`    – adopt the rebased value but carry the visual error as an
 *               offset that decays linearly to zero over `durationMs`.
 * - `snap`    – adopt the rebased value immediately.
 * - `replace` – the field is server-owned: show the authoritative value as
 *               is, never replaying inputs over it (hp, score, …).
 */
import { angleDelta, defaultInterpolationMode, interpolateValue, wrapAngle, type EntityFields } from './replica.js';
import { canonicalizeField, type FieldValue, type GameKindDef } from './schema.js';

export type CorrectionPolicy =
	/**
	 * Ease the visual error out over `durationMs`. An error larger than
	 * `snapAbove` cuts instead — every eased field of the entity at once (a
	 * teleport such as a respawn moves x and y together; easing it would
	 * slide the entity across the floor).
	 */
	| Readonly<{ mode: 'ease'; durationMs?: number; snapAbove?: number }>
	| Readonly<{ mode: 'snap' }>
	| Readonly<{ mode: 'replace' }>;

/** Per kind name → per field name → policy. */
export type CorrectionPolicies = Readonly<
	Record<string, Readonly<Record<string, CorrectionPolicy>>>
>;

export type PredictFn<TInput> = (
	state: EntityFields,
	input: TInput,
	dtMs: number
) => Readonly<Record<string, FieldValue>>;

export type PredictorOptions<TInput> = Readonly<{
	predict: PredictFn<TInput>;
	corrections?: CorrectionPolicies;
	/** Policy for fields not listed. Default `{ mode: 'ease', durationMs: 100 }`. */
	defaultCorrection?: CorrectionPolicy;
	/** Inputs kept unacknowledged before the oldest is dropped. Default 256. */
	maxPending?: number;
	/**
	 * Round every predicted step through the field's wire quantization.
	 * Enable only when the server simulation itself canonicalizes state each
	 * tick (`FieldType::canonicalize`); otherwise the server keeps full
	 * precision and per-step rounding would drift. Default false.
	 */
	canonicalize?: boolean;
	/** Differences at or below this are ignored (no correction). Default 1e-6. */
	epsilon?: number;
}>;

export type PendingInput<TInput> = Readonly<{
	seq: number;
	input: TInput;
	dtMs: number;
}>;

/** Divergence observed by one reconciliation (predicted − rebased). */
export type Correction = Readonly<{
	ackSeq: number;
	replayed: number;
	/** Per numeric field: previous prediction minus rebased prediction. */
	errors: Readonly<Record<string, number>>;
	/** Fields whose prediction diverged and how each was resolved. */
	resolved: Readonly<Record<string, CorrectionPolicy['mode']>>;
}>;

type Offset = { value: number; start: number; durationMs: number; angle: boolean };
/** The last step drawn as motion: from what was shown at `at` to the prediction over `durationMs`. */
type Blend = { from: Record<string, FieldValue>; at: number; durationMs: number };

const DEFAULT_CORRECTION: CorrectionPolicy = Object.freeze({ mode: 'ease', durationMs: 100 });

export class Predictor<TInput> {
	readonly #options: PredictorOptions<TInput>;
	#kind: GameKindDef | undefined;
	#entityId: number | undefined;
	#pending: PendingInput<TInput>[] = [];
	#authoritative: Record<string, FieldValue> | undefined;
	#predicted: Record<string, FieldValue> | undefined;
	#offsets = new Map<string, Offset>();
	#blend: Blend | undefined;
	#lastAck = 0;

	constructor(options: PredictorOptions<TInput>) {
		this.#options = options;
	}

	get entityId(): number | undefined {
		return this.#entityId;
	}

	get kind(): GameKindDef | undefined {
		return this.#kind;
	}

	get pending(): readonly PendingInput<TInput>[] {
		return this.#pending;
	}

	get lastAck(): number {
		return this.#lastAck;
	}

	/** True when an entity is bound and its authoritative state is known. */
	get active(): boolean {
		return this.#predicted !== undefined;
	}

	/**
	 * Bind (or rebind) the controlled entity. Switching from one entity to
	 * another clears pending inputs (they belonged to the previous binding);
	 * inputs recorded while no entity or this same entity was bound belong
	 * to it and are replayed onto `authoritative` (those after `ackSeq`, the
	 * last input `authoritative` includes, when known).
	 */
	bind(entityId: number | undefined, kind?: GameKindDef, authoritative?: EntityFields, ackSeq?: number): void {
		if (entityId === undefined || (this.#entityId !== undefined && this.#entityId !== entityId)) {
			this.#pending = [];
			this.#lastAck = 0;
		}
		if (ackSeq !== undefined && ackSeq > this.#lastAck) this.#lastAck = ackSeq;
		this.#pending = this.#pending.filter((p) => p.seq > this.#lastAck);
		this.#entityId = entityId;
		this.#kind = entityId === undefined ? undefined : kind;
		this.#offsets.clear();
		this.#blend = undefined;
		this.#authoritative = authoritative === undefined ? undefined : { ...authoritative };
		let predicted: Record<string, FieldValue> | undefined = authoritative === undefined ? undefined : { ...authoritative };
		if (predicted !== undefined) for (const p of this.#pending) predicted = this.#step(predicted, p.input, p.dtMs);
		this.#predicted = predicted;
	}

	/**
	 * One predicted step of `state` without recording it (e.g. continuing a
	 * prediction through a handoff, before the target knows the entity).
	 */
	step(state: EntityFields, input: TInput, dtMs: number): EntityFields {
		return this.#step({ ...state }, input, dtMs);
	}

	/**
	 * Continue a step across a translated zone boundary. Only motion moves
	 * to the new frame. The connection owns acknowledgements and replay.
	 */
	translated(endpoint: EntityFields): Predictor<TInput> {
		const motion = new Predictor(this.#options);
		motion.#kind = this.#kind;
		motion.#predicted = { ...endpoint };
		motion.#blend = this.#translatedBlend(endpoint);
		motion.#offsets = new Map(this.#offsets);
		return motion;
	}

	/** Shift the start and end together, retaining the original step clock. */
	#translatedBlend(endpoint: EntityFields): Blend | undefined {
		const blend = this.#blend;
		const previous = this.#predicted;
		const kind = this.#kind;
		if (blend === undefined || previous === undefined || kind === undefined) return undefined;
		const from: Record<string, FieldValue> = { ...endpoint };
		for (const { name, type } of kind.fields) {
			// Discrete fields have no motion to translate. Subtracting a
			// previous mode or packed flag word can invent an invalid value.
			const mode = defaultInterpolationMode(type);
			if (mode === 'step') continue;
			const value = blend.from[name];
			const was = previous[name];
			const next = endpoint[name];
			if (typeof value !== 'number' || typeof was !== 'number' || typeof next !== 'number') continue;
			from[name] = mode === 'angle' ? wrapAngle(value + angleDelta(was, next)) : value + (next - was);
		}
		return { ...blend, from };
	}

	/**
	 * Show `shown` now and ease into the prediction (each `ease` field by its
	 * policy), e.g. what was drawn before a handoff rebound the entity.
	 */
	easeFrom(shown: EntityFields, now: number, motion?: Predictor<TInput>): void {
		const predicted = this.#predicted;
		const kind = this.#kind;
		if (predicted === undefined || kind === undefined) return;
		const epsilon = this.#options.epsilon ?? 1e-6;
		const cut = this.#teleported(shown, predicted);
		// Transit can end partway through a step. Keep the rest of that
		// step separate from any actual difference the authority returned.
		if (motion !== undefined && !cut) this.#blend = motion.#translatedBlend(predicted);
		const before = motion?.current(now) ?? shown;
		const after = motion === undefined ? predicted : this.#blendedFrom(predicted, now);
		for (const field of kind.fields) {
			const policy = this.#policy(field.name);
			const from = before[field.name];
			const to = after[field.name];
			if (policy.mode !== 'ease' || typeof from !== 'number' || typeof to !== 'number') continue;
			const was = shown[field.name];
			const next = predicted[field.name];
			const angle = field.type === 'angle';
			if (!cut && motion !== undefined && typeof was === 'number' && typeof next === 'number'
				&& Math.abs(angle ? angleDelta(was, next) : next - was) <= epsilon) {
				// Acknowledging the same step must not restart a running ease.
				const offset = motion.#offsets.get(field.name);
				if (offset !== undefined) this.#offsets.set(field.name, offset);
				else this.#offsets.delete(field.name);
				continue;
			}
			const value = angle ? -angleDelta(from, to) : from - to;
			const duration = policy.durationMs ?? 100;
			if (Math.abs(value) > epsilon && duration > 0 && !cut) {
				this.#offsets.set(field.name, { value, start: now, durationMs: duration, angle });
			} else {
				this.#offsets.delete(field.name);
			}
		}
	}

	/** True when an `ease` field with `snapAbove` moved further than that (a teleport). */
	#teleported(shown: EntityFields, next: EntityFields): boolean {
		const kind = this.#kind;
		if (kind === undefined) return false;
		for (const field of kind.fields) {
			const policy = this.#policy(field.name);
			if (policy.mode !== 'ease' || policy.snapAbove === undefined) continue;
			const from = shown[field.name];
			const to = next[field.name];
			if (typeof from !== 'number' || typeof to !== 'number') continue;
			const value = field.type === 'angle' ? -angleDelta(from, to) : from - to;
			if (Math.abs(value) > policy.snapAbove) return true;
		}
		return false;
	}

	/** New session (Welcome): sequence numbers restart, pending inputs are void. */
	resetSession(): void {
		this.#pending = [];
		this.#lastAck = 0;
	}

	/**
	 * Record an input that was sent with `seq` and apply it to the
	 * prediction. Inputs recorded before authoritative state is known are
	 * kept and replayed once it arrives.
	 *
	 * With `now`, `current` draws the step as motion: from what it showed at
	 * `now` to the new prediction over `dtMs` (fixed-timestep interpolation;
	 * the entity is drawn up to one input interval behind its prediction, so
	 * a 30 Hz step reads smooth on a faster display). Without it the
	 * prediction is drawn as is.
	 */
	record(seq: number, input: TInput, dtMs: number, now?: number): void {
		this.#pending.push({ seq, input, dtMs });
		const max = this.#options.maxPending ?? 256;
		if (this.#pending.length > max) this.#pending.splice(0, this.#pending.length - max);
		this.advance(input, dtMs, now);
	}

	/** Advance a pose without adding an input to the connection's replay queue. */
	advance(input: TInput, dtMs: number, now?: number): void {
		if (this.#predicted !== undefined) {
			const shown = now === undefined ? undefined : this.#blended(now);
			this.#predicted = this.#step(this.#predicted, input, dtMs);
			this.#blend = shown === undefined ? undefined : { from: shown, at: now!, durationMs: dtMs };
		}
	}

	/**
	 * Rebase onto authoritative state after a Delta. `authoritative` is the
	 * entity's latest server fields (or undefined if it is not visible).
	 */
	reconcile(ackSeq: number, authoritative: EntityFields | undefined, now: number): Correction | undefined {
		if (ackSeq > this.#lastAck) this.#lastAck = ackSeq;
		this.#pending = this.#pending.filter((p) => p.seq > this.#lastAck);
		if (authoritative === undefined || this.#kind === undefined) return undefined;
		const before = this.#predicted === undefined ? undefined : this.current(now);
		const previous = this.#predicted;
		this.#authoritative = { ...authoritative };

		let rebased: Record<string, FieldValue> = { ...authoritative };
		for (const p of this.#pending) rebased = this.#step(rebased, p.input, p.dtMs);

		const errors: Record<string, number> = {};
		const resolved: Record<string, CorrectionPolicy['mode']> = {};
		const epsilon = this.#options.epsilon ?? 1e-6;
		// A teleport is a cut, not a misprediction to slide over.
		const cut = before !== undefined && this.#teleported(before, rebased);
		// Keep the step's motion: shift its start by the correction, so only
		// the error itself is eased (dropping the blend would stall the entity
		// for the rest of the step on every Delta).
		this.#blend = cut ? undefined : this.#translatedBlend(rebased);
		const after = this.#blendedFrom(rebased, now);
		for (const field of this.#kind.fields) {
			const name = field.name;
			const policy = this.#policy(name);
			const angle = field.type === 'angle';
			if (policy.mode === 'replace') {
				rebased[name] = authoritative[name];
				this.#offsets.delete(name);
			}
			if (previous === undefined || before === undefined) continue;
			const oldValue = previous[name];
			const newValue = rebased[name];
			if (typeof oldValue === 'number' && typeof newValue === 'number') {
				const error = angle ? -angleDelta(oldValue, newValue) : oldValue - newValue;
				const shown = before[name];
				const target = after[name];
				const drawn = typeof target === 'number' ? target : newValue;
				const visual =
					typeof shown === 'number'
						? angle
							? -angleDelta(shown, drawn)
							: shown - drawn
						: 0;
				if (Math.abs(error) > epsilon) {
					errors[name] = error;
					resolved[name] = cut && policy.mode === 'ease' ? 'snap' : policy.mode;
				}
				if (policy.mode === 'ease') {
					const duration = policy.durationMs ?? 100;
					if (Math.abs(error) <= epsilon && !cut && this.#offsets.has(name)) {
						// Nothing new to correct: the running ease goes on as
						// scheduled (restarting it on every Delta would stretch a
						// correction far past `durationMs`).
					} else if (Math.abs(visual) > epsilon && duration > 0 && !cut) {
						this.#offsets.set(name, { value: visual, start: now, durationMs: duration, angle });
					} else {
						this.#offsets.delete(name);
					}
				} else {
					this.#offsets.delete(name);
				}
			} else if (!sameValue(oldValue, newValue)) {
				resolved[name] = policy.mode === 'ease' ? 'snap' : policy.mode;
			}
		}
		this.#predicted = rebased;
		return { ackSeq: this.#lastAck, replayed: this.#pending.length, errors, resolved };
	}

	/** Latest authoritative fields seen for the controlled entity. */
	authoritative(): EntityFields | undefined {
		return this.#authoritative;
	}

	/** Prediction without visual smoothing. */
	predicted(): EntityFields | undefined {
		return this.#predicted;
	}

	/** Prediction with the step blend and decaying correction offsets applied (what to render). */
	current(now: number): EntityFields | undefined {
		const predicted = this.#blended(now);
		if (predicted === undefined) return undefined;
		if (this.#offsets.size === 0) return predicted;
		const out: Record<string, FieldValue> = { ...predicted };
		for (const [name, offset] of this.#offsets) {
			const k = 1 - (now - offset.start) / offset.durationMs;
			const value = predicted[name];
			if (k <= 0 || typeof value !== 'number') {
				this.#offsets.delete(name);
				continue;
			}
			const shifted = value + offset.value * Math.min(1, k);
			out[name] = offset.angle ? wrapAngle(shifted) : shifted;
		}
		return out;
	}

	/** The prediction partway through its last step at `now` (no offsets). */
	#blended(now: number): Record<string, FieldValue> | undefined {
		const predicted = this.#predicted;
		return predicted === undefined ? undefined : this.#blendedFrom(predicted, now);
	}

	#blendedFrom(target: Record<string, FieldValue>, now: number): Record<string, FieldValue> {
		const blend = this.#blend;
		const kind = this.#kind;
		if (blend === undefined || kind === undefined) return target;
		const t = blend.durationMs > 0 ? (now - blend.at) / blend.durationMs : 1;
		if (t >= 1) return target;
		const out: Record<string, FieldValue> = { ...target };
		for (const field of kind.fields) {
			const from = blend.from[field.name];
			const to = target[field.name];
			if (from === undefined || to === undefined) continue;
			out[field.name] = interpolateValue(defaultInterpolationMode(field.type), from, to, Math.max(0, t));
		}
		return out;
	}

	/** Remaining visual correction per field (diagnostics/tests). */
	visualError(now: number): Readonly<Record<string, number>> {
		const out: Record<string, number> = {};
		for (const [name, offset] of this.#offsets) {
			const k = 1 - (now - offset.start) / offset.durationMs;
			if (k > 0) out[name] = offset.value * Math.min(1, k);
		}
		return out;
	}

	#policy(field: string): CorrectionPolicy {
		const kindName = this.#kind?.name ?? '';
		return (
			this.#options.corrections?.[kindName]?.[field] ??
			this.#options.defaultCorrection ??
			DEFAULT_CORRECTION
		);
	}

	#step(state: Record<string, FieldValue>, input: TInput, dtMs: number): Record<string, FieldValue> {
		const next = { ...state, ...this.#options.predict(state, input, dtMs) };
		const kind = this.#kind;
		if (kind !== undefined) {
			for (const field of kind.fields) {
				if (this.#policy(field.name).mode === 'replace') {
					next[field.name] = state[field.name];
				} else if (this.#options.canonicalize ?? false) {
					next[field.name] = canonicalizeField(field, next[field.name]);
				}
			}
		}
		return next;
	}
}

function sameValue(a: FieldValue | undefined, b: FieldValue | undefined): boolean {
	if (a instanceof Uint8Array && b instanceof Uint8Array) {
		return a.length === b.length && a.every((v, i) => v === b[i]);
	}
	return a === b;
}
