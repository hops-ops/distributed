// A thumbstick behind a firearm (ARMS-REQ-006): the player's dead zone, response
// curve, rates, sights multiplier, invert and turn ramp, and the three bounded
// assists. Slowdown and following live here and in field-arms.ts; the third,
// drawing a round onto a body, is the room's (server/rooms/src/zone/arms.rs
// `DRAW`). The bounds here are hard limits, asserted in client/tests/arms-pad.test.mjs:
// following adds at most `FOLLOW` of a body's angular motion, and the nudge turns
// at most `NUDGE.most` toward a body inside `NUDGE.reach`. Assist is for a
// thumbstick alone: zero with a centred stick and for a mouse. Plain arithmetic,
// no Babylon or DOM import, so node:test can load it.
import type { ArmsOptions, Curve } from './arms-settings.ts';
import { nearScene, type Stance } from './regions.ts';
import { clear } from './sight.ts';

const D = Math.PI / 180;
const clamp = (v: number, lo = 0, hi = 1) => Math.max(lo, Math.min(hi, v));

/** Radians a second at full deflection before the player's multipliers: the game's own rates before these options. */
export const RATE = { yaw: 3.4, pitch: 2.3 } as const;
/**
 * The turn ramp: once the stick has sat at `full` deflection or more across for `delay` seconds, extra speed
 * (the `turnRamp` option, a share of the base rate) comes in over `rise` seconds. Across only, and only at the
 * hip: it fades out as the sights come up. Below full deflection, or before the delay, the rate is the curve's.
 */
export const RAMP = { full: 0.95, delay: 0.2, rise: 0.4 } as const;
/** The most of a body's angular motion that following adds to the view (ARMS-AC-006.1). */
export const FOLLOW = 0.6;
/** How far off the reticle a body may be (measured to its capsules) for following to act; it fades to nothing there. */
export const FOLLOW_REACH = 4 * D;
/** A body's angular motion above this in one frame is a jump (a body drawn anew, a teleport), not motion to follow. */
export const FOLLOW_JUMP = 10 * D;
/** Slowdown: the stick's rate falls by `depth` on a body, fading out over `fade` beyond it plus `margin` (radians). */
export const SLOW = { depth: 0.45, fade: 0.25, margin: 0.012 } as const;
/** The nudge as the sights come up (ARMS-AC-006.2): toward a visible body inside `reach`, by at most `most`. */
export const NUDGE = { reach: 5 * D, most: 3 * D } as const;

export type StickOptions = Pick<ArmsOptions, 'deadZone' | 'curve' | 'stickX' | 'stickY' | 'stickSights' | 'stickInvertY' | 'turnRamp'>;

/** A radial dead zone: nothing inside `zone`, and the rest rescaled to reach full deflection at the rim. As `gamepad.ts` at 0.16. */
export function deadZone(x: number, y: number, zone: number): [number, number] {
	const mag = Math.hypot(x, y);
	const scale = mag > zone ? Math.min(1, (mag - zone) / (1 - zone)) / mag : 0;
	return [x * scale, y * scale];
}

/**
 * Deflection (after the dead zone, -1..1) to a share of the full rate. `standard` is the curve drawn before
 * these options, v (0.45 + 0.55 |v|); `linear` follows the stick; `dynamic` is finer near the centre, v |v|.
 */
export function respond(v: number, curve: Curve): number {
	if (curve === 'linear') return v;
	if (curve === 'dynamic') return v * Math.abs(v);
	return v * (0.45 + 0.55 * Math.abs(v));
}

/** How far the turn ramp is in (0..1), from how long the stick has sat at full deflection across. */
export class Ramp {
	#held = 0;
	step(across: number, dt: number): number {
		this.#held = Math.abs(across) >= RAMP.full ? this.#held + dt : 0;
		return clamp((this.#held - RAMP.delay) / RAMP.rise);
	}
	reset() {
		this.#held = 0;
	}
}

/**
 * The view's turn rate from the right stick, radians a second: `yaw` to take from the view's yaw (stick right
 * turns right) and `pitch` to add to its pitch (stick down looks down), as `controls.ts` applies them.
 * `rx`, `ry`: the raw axes. `ramp`: from `Ramp.step`. `aimed`: how far the sights are up (0..1). `look`:
 * the focal ratio and any slowdown, as for the mouse. `deflection` is how far the stick is out after the dead zone.
 */
export function stickTurn(rx: number, ry: number, o: StickOptions, ramp = 0, aimed = 0, look = 1) {
	const [x, y] = deadZone(rx, ry, o.deadZone);
	const sights = 1 + (o.stickSights - 1) * aimed;
	const extra = 1 + o.turnRamp * ramp * (1 - aimed);
	return {
		yaw: respond(x, o.curve) * RATE.yaw * o.stickX * sights * look * extra,
		pitch: respond(y, o.curve) * RATE.pitch * o.stickY * sights * look * (o.stickInvertY ? -1 : 1),
		deflection: Math.hypot(x, y),
		across: x
	};
}

/** Slowdown on a body: the factor on the stick's rate, 1 - `SLOW.depth` on it, back to 1 a little way off. `miss`: radians off its capsules; `distance`: metres. */
export function slowdown(miss: number, distance: number): number {
	const near = clamp(1 - miss / (Math.atan2(SLOW.fade, distance) + SLOW.margin));
	return 1 - SLOW.depth * near;
}

/**
 * Following: the share of a body's angular motion added to the view this frame. Zero unless assist is on,
 * a thumbstick (never a mouse) steers and is out of its dead zone, and the body is seen; at most `FOLLOW`,
 * fading to nothing at `FOLLOW_REACH` off the body.
 */
export function followShare(o: { assist: boolean; stick: boolean; deflection: number; visible: boolean; miss: number }): number {
	if (!o.assist || !o.stick || !(o.deflection > 0) || !o.visible) return 0;
	return FOLLOW * clamp(1 - o.miss / FOLLOW_REACH);
}

/**
 * The view's turn from following, radians: `share` (from `followShare`) of the body's own motion across the view
 * since the last frame, `yaw` and `pitch` in the view's terms. Nothing for a jump bigger than `FOLLOW_JUMP`.
 */
export function follow(share: number, motion: { yaw: number; pitch: number }): { yaw: number; pitch: number } {
	const k = Math.min(FOLLOW, Math.max(0, share));
	if (!k || !(Math.hypot(motion.yaw, motion.pitch) <= FOLLOW_JUMP)) return { yaw: 0, pitch: 0 };
	return { yaw: motion.yaw * k, pitch: motion.pitch * k };
}

/**
 * The nudge as the sights come up: the whole turn (radians, the view's yaw and pitch) toward a body `off`
 * radians away in yaw and pitch, at most `NUDGE.most`, or nothing beyond `NUDGE.reach`, with the switch off,
 * for a mouse or when the body is not seen. `field-arms.ts` spends it as the sights rise, so it is all
 * given within the weapon's time to sights.
 */
export function nudge(o: { on: boolean; stick: boolean; visible: boolean }, off: { yaw: number; pitch: number }): { yaw: number; pitch: number } {
	const angle = Math.hypot(off.yaw, off.pitch);
	if (!o.on || !o.stick || !o.visible || !(angle <= NUDGE.reach) || angle === 0) return { yaw: 0, pitch: 0 };
	const k = Math.min(1, NUDGE.most / angle);
	return { yaw: off.yaw * k, pitch: off.pitch * k };
}

/** The share of a planned turn given between two eased sights positions (0..1): all of it by the time the sights are up. */
export function spend(before: number, now: number): number {
	const ease = (t: number) => ((t = clamp(t)), t * t * (3 - 2 * t));
	return Math.max(0, ease(now) - ease(before));
}

/** A dual-rumble effect for a firearm event. */
export const RUMBLE = {
	fire: { duration: 70, strongMagnitude: 0.35, weakMagnitude: 0.55 },
	hit: { duration: 160, strongMagnitude: 0.7, weakMagnitude: 0.4 },
	kill: { duration: 260, strongMagnitude: 0.9, weakMagnitude: 0.7 }
} as const;
export type RumbleKind = keyof typeof RUMBLE;
type Actuator = { playEffect?(type: 'dual-rumble', params: Record<string, number>): Promise<unknown>; reset?(): Promise<unknown> };

/**
 * Rumble on firing, on being struck and on a kill, through the pad's `vibrationActuator`. Obeys the `rumble`
 * option at once: off, nothing plays and what is playing is stopped. A browser or pad without an actuator, or
 * one that refuses, leaves play uninterrupted.
 */
export class Rumble {
	/** Effects asked of the actuator, by kind, and stops: for checks. */
	readonly count = { fire: 0, hit: 0, kill: 0, stop: 0 };
	#on: () => boolean;
	constructor(on: () => boolean) {
		this.#on = on;
	}
	play(pad: { connected?: boolean; vibrationActuator?: unknown } | undefined, kind: RumbleKind) {
		if (!this.#on() || !pad?.connected) return;
		const motor = pad.vibrationActuator as Actuator | null | undefined;
		if (!motor?.playEffect) return;
		try {
			this.count[kind]++;
			void motor.playEffect('dual-rumble', { startDelay: 0, ...RUMBLE[kind] })?.catch?.(() => undefined);
		} catch { /* Haptics refused: play goes on. */ }
	}
	/** Switched off: stop whatever is playing now. */
	stop(pad: { vibrationActuator?: unknown } | undefined) {
		const motor = pad?.vibrationActuator as Actuator | null | undefined;
		if (!motor?.reset) return;
		try {
			this.count.stop++;
			void motor.reset()?.catch?.(() => undefined);
		} catch { /* As above. */ }
	}
}

type P = { x: number; y: number; z: number };
/** A body assist may look for (field-arms.ts `Target`): feet in scene space, and a person's capsules when it has a pose. */
export type Sought = P & { key: string; height: number; radius: number; pose?: { stance: Stance; facing?: number } };
export type Seen = { key: string; miss: number; distance: number; point: P; chest: P };

/**
 * The body nearest the reticle that the eye can see, within assist's reach: its angle off the view's line measured
 * to its capsules (0 on it), its distance and its chest. Only the three nearest are swept for sight, by sight.ts
 * `clear` (the world, then smoke and every other standing blocker): a body behind smoke is not seen, and assist,
 * following and the nudge give it nothing (ARMS-REQ-015).
 */
export function seenFor(eye: P, forward: P, range: number, targets: Iterable<Sought>, sight: (a: P, b: P) => boolean = clear): Seen | undefined {
	const reach = Math.max(FOLLOW_REACH, NUDGE.reach);
	const near: Seen[] = [];
	for (const t of targets) {
		const chest = { x: t.x, y: t.y + t.height * 0.62, z: t.z };
		const cx = chest.x - eye.x, cy = chest.y - eye.y, cz = chest.z - eye.z, d = Math.hypot(cx, cy, cz);
		if (d < 1 || d > range) continue;
		const along = (cx * forward.x + cy * forward.y + cz * forward.z) / d;
		// Cheaply past anything well outside the reach: the chest's angle less the body's own size.
		if (along <= 0 || Math.acos(Math.min(1, along)) - Math.atan2(t.height * 0.6, d) > reach) continue;
		if (t.pose) {
			const n = nearScene(eye, forward, t, t.pose, t.height);
			if (n && n.angle <= reach) near.push({ key: t.key, miss: n.angle, distance: n.distance, point: n.point, chest });
		} else {
			// A creature is an upright cylinder: its chest's angle less its radius.
			const miss = Math.max(0, Math.acos(Math.min(1, along)) - Math.atan2(t.radius, d));
			if (miss <= reach) near.push({ key: t.key, miss, distance: d, point: chest, chest });
		}
	}
	near.sort((p, q) => p.miss - q.miss);
	for (const n of near.slice(0, 3)) if (sight(eye, n.point)) return n;
	return undefined;
}
