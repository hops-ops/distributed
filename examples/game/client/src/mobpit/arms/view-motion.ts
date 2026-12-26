// The first-person view's own weight (ARMS-REQ-007): a kick on each shot, a
// dip on landing scaled by the fall, a bob on the stride, a roll into a
// strafe, a widening at a sprint, a knock away from whoever struck the body,
// the weapon lagging a jump and the roll of a lean. Plain arithmetic with no Babylon or DOM
// import at load, so node:test can load it.
//
// The offset is cosmetic. FieldArms applies it to the camera after the aim
// for the frame has been read, so it never changes where a round goes or what
// the room is told. Every effect is a function of elapsed time or eases at a
// fixed rate, so it reads the same at 30 and 120 frames a second, and every
// one comes to rest at exactly zero.
import type { ViewMotion as Mode } from './arms-settings.ts';
import { leanRoll } from './lean.ts';

export type { Mode as ViewMode };

/**
 * Bounds at full, which the tests hold. Reduced halves every one and drops the
 * bob and the roll. Lengths in metres, angles in degrees, times in seconds.
 */
export const LIMITS = {
	/** A shot pitches the view up and pushes it back, and is gone `kick.settle` after the last shot. */
	kick: { pitch: 0.9, back: 0.012, settle: 0.15, most: 1.2 },
	/** A landing dips the eye by up to `depth`, in proportion to the fall between `soft` and `hard` m/s. */
	dip: { depth: 0.07, soft: 1.5, hard: 12, settle: 0.32 },
	/** The stride: down at each footfall and across once a pair of steps. */
	bob: { up: 0.012, side: 0.006, stride: 0.78, run: 4.2 },
	/** Into a strafe at a full run, eased at `rate` degrees a second. */
	roll: { most: 1.5, rate: 7.5 },
	/** The horizontal field of view at a sprint, eased in and out. */
	widen: { most: 4, in: 12, out: 16, from: 2, full: 5 },
	/** Struck: the view turns away from the source, and is back after `settle`. */
	knock: { most: 2, settle: 0.3 },
	/** The weapon lags the body's vertical speed in the air and settles after landing. */
	lag: { most: 0.03, perSpeed: 0.004, land: 0.02, pitch: 40, omega: 14 }
} as const;

/** Bound on any one impulse a later effect adds through `impulse` (suppression's flinch, a lean's settle). */
export const IMPULSE = { most: 3, longest: 1.5 } as const;

/** What the body did this frame. */
export type ViewFrame = {
	/** Seconds since the last frame. */
	dt: number;
	/** Metres walked so far: the stride's phase (the weapon's bob reads the same). */
	travel: number;
	/** Horizontal speed, m/s. */
	speed: number;
	/** Movement across the view, -1 full left to 1 full right. */
	strafe: number;
	sprint: boolean;
	air: boolean;
	/** Vertical speed, m/s, up positive. */
	vertical: number;
	/** Leaning out of cover (ARMS-REQ-017), -1 full left to 1 full right: the view rolls toward it (lean.ts `leanRoll`). */
	lean?: number;
};

/**
 * In view space: `x` right, `y` up, `z` forward (metres); `pitch` up, `yaw`
 * right and `roll` clockwise as seen (degrees); `widen` added to the
 * horizontal field of view (degrees). `weapon` is the drawn weapon's own lag,
 * `y` metres and `pitch` degrees, which never touches the camera.
 */
export type ViewOffset = {
	x: number;
	y: number;
	z: number;
	pitch: number;
	yaw: number;
	roll: number;
	widen: number;
	weapon: { y: number; pitch: number };
};

export const still = (): ViewOffset => ({ x: 0, y: 0, z: 0, pitch: 0, yaw: 0, roll: 0, widen: 0, weapon: { y: 0, pitch: 0 } });

/** Is every part of the offset exactly zero? */
export const isStill = (o: ViewOffset) =>
	o.x === 0 && o.y === 0 && o.z === 0 && o.pitch === 0 && o.yaw === 0 && o.roll === 0 && o.widen === 0 && o.weapon.y === 0 && o.weapon.pitch === 0;

/** How much of each amplitude a setting keeps, and whether the bob and the roll stay. */
export const SCALE: Record<Mode, { amplitude: number; sway: boolean }> = {
	off: { amplitude: 0, sway: false },
	reduced: { amplitude: 0.5, sway: false },
	full: { amplitude: 1, sway: true }
};

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));
/** Toward `target` by at most `step`, arriving exactly. */
const toward = (v: number, target: number, step: number) => (v < target ? Math.min(target, v + step) : Math.max(target, v - step));
/** Zero at both ends, rising fast to 1 at a third of the way and easing back with no slope at the end. */
export const envelope = (u: number) => (u <= 0 || u >= 1 ? 0 : 6.75 * u * (1 - u) * (1 - u));

/** One timed impulse: amplitudes per channel scaled by the envelope over `length` seconds. */
type Pulse = { age: number; length: number; pitch: number; yaw: number; back: number; drop: number; kind: 'kick' | 'dip' | 'knock' | 'impulse' };

/**
 * The view's motion. Tell it what happened (`kick`, `land`, `knock`,
 * `impulse`), then `step` once a frame for the offset to apply. The mode is
 * read every step, so a changed setting applies on the next frame; `off`
 * clears every effect and returns exact zeros.
 */
export class ViewMotion {
	mode: Mode = 'full';
	#pulses: Pulse[] = [];
	#bob = 0;
	#roll = 0;
	#widen = 0;
	#lag = { x: 0, v: 0 };
	readonly #out = still();
	/**
	 * Each effect's own share of the last offset, as applied (after the setting's scale), so a
	 * check can measure one effect while others run: degrees, metres.
	 */
	readonly parts = { kick: 0, back: 0, dip: 0, bobUp: 0, bobSide: 0, roll: 0, lean: 0, widen: 0, knockPitch: 0, knockYaw: 0, impulsePitch: 0, impulseYaw: 0, lag: 0 };

	/** A round left the weapon. `strength` 0..1, the weapon's own kick against the heaviest. */
	kick(strength: number) {
		const s = clamp(strength, 0, 1);
		this.#add({ kind: 'kick', length: LIMITS.kick.settle, pitch: LIMITS.kick.pitch * s, back: LIMITS.kick.back * s });
	}

	/** The body touched down falling at `speed` m/s. Below a step's speed nothing dips. */
	land(speed: number) {
		const d = LIMITS.dip, k = clamp((speed - d.soft) / (d.hard - d.soft), 0, 1);
		if (k > 0) this.#add({ kind: 'dip', length: d.settle, drop: d.depth * k });
		// The weapon carries on down a little and comes back.
		this.#lag.v -= LIMITS.lag.land * clamp(speed / d.hard, 0, 1) * LIMITS.lag.omega;
	}

	/**
	 * Struck from `bearing` radians off the view (0 ahead, positive to the
	 * right): the view turns away from it. `strength` 0..1.
	 */
	knock(bearing: number, strength = 1) {
		const a = LIMITS.knock.most * clamp(strength, 0, 1);
		this.#add({ kind: 'knock', length: LIMITS.knock.settle, pitch: a * Math.cos(bearing), yaw: -a * Math.sin(bearing) });
	}

	/**
	 * A turn of the view by `pitch` up and `yaw` right (degrees) that rises and
	 * is gone after `seconds`, for effects that come later (a flinch under fire).
	 * Bounded by IMPULSE and scaled by the setting like every other effect.
	 */
	impulse(pitch: number, yaw: number, seconds: number) {
		const m = IMPULSE.most;
		this.#add({ kind: 'impulse', length: clamp(seconds, 0.05, IMPULSE.longest), pitch: clamp(pitch, -m, m), yaw: clamp(yaw, -m, m) });
	}

	#add(p: Partial<Pulse> & Pick<Pulse, 'kind' | 'length'>) {
		if (this.mode === 'off') return;
		this.#pulses.push({ age: 0, pitch: 0, yaw: 0, back: 0, drop: 0, ...p });
		if (this.#pulses.length > 16) this.#pulses.shift();
	}

	/** Everything at rest, now. */
	reset() {
		this.#pulses.length = 0;
		this.#bob = this.#roll = this.#widen = this.#lag.x = this.#lag.v = 0;
	}

	/** Nothing left to settle. */
	get quiet() {
		return !this.#pulses.length && this.#bob === 0 && this.#roll === 0 && this.#widen === 0 && this.#lag.x === 0 && this.#lag.v === 0;
	}

	/** Advance by one frame and return the offset (the same object each time). */
	step(f: ViewFrame): ViewOffset {
		const o = this.#out, dt = Math.max(0, f.dt);
		if (this.mode === 'off') {
			this.reset();
			Object.assign(o, still());
			for (const key in this.parts) this.parts[key as keyof typeof this.parts] = 0;
			return o;
		}
		const scale = SCALE[this.mode];

		// Timed impulses: each an envelope of its own age.
		let kickPitch = 0, back = 0, drop = 0, knockPitch = 0, knockYaw = 0, pitch = 0, yaw = 0;
		for (let i = this.#pulses.length - 1; i >= 0; i--) {
			const p = this.#pulses[i];
			p.age += dt;
			if (p.age >= p.length) {
				this.#pulses.splice(i, 1);
				continue;
			}
			const e = envelope(p.age / p.length);
			if (p.kind === 'kick') kickPitch += p.pitch * e;
			else if (p.kind === 'knock') (knockPitch += p.pitch * e), (knockYaw += p.yaw * e);
			else (pitch += p.pitch * e), (yaw += p.yaw * e);
			back += p.back * e;
			drop += p.drop * e;
		}
		// Overlapping impulses of one kind add up to that kind's bound and no further.
		const k = LIMITS.kick;
		kickPitch = Math.min(kickPitch, k.most);
		back = Math.min(back, k.back * (k.most / k.pitch));
		drop = Math.min(drop, LIMITS.dip.depth);
		const knock = Math.hypot(knockPitch, knockYaw), over = knock > LIMITS.knock.most ? LIMITS.knock.most / knock : 1;
		knockPitch *= over;
		knockYaw *= over;
		const impulsePitch = clamp(pitch, -IMPULSE.most, IMPULSE.most), impulseYaw = clamp(yaw, -IMPULSE.most, IMPULSE.most);
		pitch = impulsePitch + knockPitch;
		yaw = impulseYaw + knockYaw;

		// Eased toward targets at fixed rates: exact arrival, the same at any frame rate.
		const b = LIMITS.bob, run = clamp(f.speed / b.run, 0, 1);
		this.#bob = toward(this.#bob, f.air ? 0 : run, 3 * dt);
		this.#roll = toward(this.#roll, clamp(f.strafe, -1, 1) * run * LIMITS.roll.most, LIMITS.roll.rate * dt);
		const w = LIMITS.widen, sprint = f.sprint ? clamp((f.speed - w.from) / (w.full - w.from), 0, 1) * w.most : 0;
		this.#widen = toward(this.#widen, sprint, (sprint > this.#widen ? w.in : w.out) * dt);

		// The weapon's lag: a critically damped follow of a target set by the vertical speed, solved exactly over dt.
		const l = LIMITS.lag;
		const target = f.air ? clamp(-f.vertical * l.perSpeed, -l.most, l.most) : 0;
		const decay = Math.exp(-l.omega * dt), error = this.#lag.x - target, slope = this.#lag.v + l.omega * error;
		this.#lag.x = target + (error + slope * dt) * decay;
		this.#lag.v = (this.#lag.v - l.omega * slope * dt) * decay;
		this.#lag.x = clamp(this.#lag.x, -l.most - l.land, l.most + l.land);
		if (target === 0 && Math.abs(this.#lag.x) < 1e-5 && Math.abs(this.#lag.v) < 1e-4) this.#lag.x = this.#lag.v = 0;

		const phase = (f.travel / b.stride) * Math.PI, sway = scale.sway ? 1 : 0, a = scale.amplitude;
		const s = Math.sin(phase);
		o.x = this.#bob === 0 || !sway ? 0 : b.side * this.#bob * s * a;
		o.y = (this.#bob === 0 || !sway ? 0 : -b.up * this.#bob * s * s * a) - drop * a;
		o.z = -back * a;
		o.pitch = (kickPitch + pitch) * a;
		o.yaw = yaw * a;
		// The lean's roll is the lean's own: kept at reduced, at half (`leanRoll`), where the strafe's goes.
		const lean = leanRoll(f.lean ?? 0, this.mode);
		o.roll = (sway ? this.#roll * a : 0) + lean;
		o.widen = this.#widen * a;
		o.weapon.y = this.#lag.x * a;
		o.weapon.pitch = this.#lag.x * l.pitch * a;
		// No signed zeros: an idle offset is exactly the identity.
		for (const key of ['x', 'y', 'z', 'pitch', 'yaw', 'roll', 'widen'] as const) if (o[key] === 0) o[key] = 0;
		if (o.weapon.y === 0) o.weapon.y = o.weapon.pitch = 0;
		const q = this.parts, bobbing = this.#bob !== 0 && sway;
		q.kick = kickPitch * a;
		q.back = back * a;
		q.dip = drop * a;
		q.bobUp = bobbing ? b.up * this.#bob * s * s * a : 0;
		q.bobSide = bobbing ? b.side * this.#bob * s * a : 0;
		q.roll = o.roll - lean;
		q.lean = lean;
		q.widen = o.widen;
		q.knockPitch = knockPitch * a;
		q.knockYaw = knockYaw * a;
		q.impulsePitch = impulsePitch * a;
		q.impulseYaw = impulseYaw * a;
		q.lag = o.weapon.y;
		return o;
	}
}

/**
 * Takes each landing the motor reports exactly once. The motor keeps a landing on its motion
 * until the body leaves the ground again, so a frame that runs several motor ticks still sees
 * it; this tells a new landing from one already read by identity.
 */
export class Touchdowns {
	#last?: object;
	/** The fall speed of a landing not read before, or undefined. */
	read(motion: { landing?: { fall: number } } | undefined): number | undefined {
		const l = motion?.landing;
		if (!l || l === this.#last) return;
		this.#last = l;
		return l.fall;
	}
}

/** A shot's kick strength for a weapon whose first kick climbs `up` degrees: the shotgun's is 1. */
export const kickStrength = (up: number) => clamp(up / 4.6, 0.15, 1);
