// Armed movement (ARMS-REQ-022): the numbers the room and this client share,
// from the same table (moves.json) as server/sim/src/arms_moves.rs, which
// says what each is. Starting values the owner may change by amending the spec.
import TABLE from './moves.json' with { type: 'json' };

const T = TABLE as number[];
const DEG = Math.PI / 180;

export const MOVES = {
	/** Crouch held this long goes prone (s). */
	proneHold: T[0] / 1000,
	/** In hold mode a second press this soon after letting go goes prone (s). */
	doubleTap: T[1] / 1000,
	/** A stance is held at least this long before the next (s): the room takes one no sooner than `stanceRest` inputs. */
	stanceRestS: T[2] / 1000,
	/** A slide's inputs (30 a second). */
	slideTicks: T[3],
	/** A slide starts from no slower than this (m/s). */
	slideFrom: T[4] / 100,
	/** A slide's stick starts at this share of full and gives up `slideFade` of itself by its end. */
	slideStick: T[5] / 1000,
	slideFade: T[6] / 1000,
	/** Room ticks between two slides' starts. */
	slideRest: T[7],
	stanceRest: T[8],
	/** The mount: cover this near (m), and the turn it allows either side and up or down (radians). */
	mountReach: T[9] / 100,
	mountYaw: T[10] * DEG,
	mountPitch: T[11] * DEG,
	/** A lunge closes on a body this near (m), carrying the attacker no further than `lungeCarry` (m). */
	lungeFind: T[12] / 100,
	lungeCarry: T[13] / 100,
	/** The strike reaches this far from the chest (m), for `strikePoints`, no sooner than `strikeRest` after the last (s), within `strikeArc` of the facing (radians). */
	strikeReach: T[14] / 100,
	strikePoints: T[15],
	strikeRest: T[16] / 1000,
	strikeArc: T[17] * DEG,
	/** Landing from a jump widens the cone for this long (s). */
	landing: T[18] / 1000
} as const;

const ease = (x: number) => {
	const v = Math.max(0, Math.min(1, x));
	return v * v * (3 - 2 * v);
};

/** The share of a full stick a slide asks for on its `tick`th input (0 the first). As `arms_moves::slide_stick`. */
export function slideStick(tick: number) {
	return MOVES.slideStick * (1 - MOVES.slideFade * ease(tick / MOVES.slideTicks));
}
