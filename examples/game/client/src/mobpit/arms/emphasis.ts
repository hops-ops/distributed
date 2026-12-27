// A 120 ms ease on the winning player's camera and local effects.
// Movement, aim, input, sound and weapon timers stay on their original clocks.
import type { ViewMotion as Mode } from './arms-settings.ts';

/** The slowing: how long (s, never more than 0.15) and the slowest share of real time at full and reduced. */
export const EMPHASIS = { seconds: 0.12, full: 0.35, reduced: 0.65, most: 0.15 } as const;

/** How fast the presentation runs `age` seconds into the emphasis, 0..1 of real time: down at once, eased back up. */
export function rateAt(age: number, floor: number, seconds: number = EMPHASIS.seconds): number {
	if (!(age >= 0) || age >= seconds) return 1;
	const u = age / seconds;
	return floor + (1 - floor) * u * u;
}

export class Emphasis {
	#age = Infinity;
	#floor = 1;
	/** How many have run, for checks. */
	count = 0;
	/** The average rate given over the last step's real time (1 when none). */
	rate = 1;

	/**
	 * The winning hit landed. `mode` is the view-motion setting; `reduced` is true when reduced effects
	 * (the "Reduce impact flashes" option or the system's reduced motion) are asked for. Returns whether it runs.
	 */
	start(mode: Mode, reduced: boolean): boolean {
		if (mode === 'off' || reduced) return false;
		this.#floor = mode === 'reduced' ? EMPHASIS.reduced : EMPHASIS.full;
		this.#age = 0;
		this.count++;
		return true;
	}

	/**
	 * Advance by a real frame of `dt` seconds; returns the presentation's `dt` for this frame (never more than `dt`):
	 * the rate integrated over the frame, so the slowing ends `EMPHASIS.seconds` after the hit in real time
	 * however long the frames are.
	 */
	step(dt: number): number {
		const S = EMPHASIS.seconds,
			a = this.#age;
		if (!(a < S) || !(dt > 0)) return ((this.rate = 1), Math.max(0, dt));
		const b = Math.min(S, a + dt),
			floor = this.#floor;
		const slowed = (b - a) * floor + ((1 - floor) * (b ** 3 - a ** 3)) / (3 * S * S);
		this.#age = a + dt;
		this.rate = slowed / (b - a);
		return slowed + (a + dt - b);
	}

	/** Under way now. */
	get on() {
		return this.#age < EMPHASIS.seconds;
	}

	/** Stop at once (holstered, a new round). */
	reset() {
		this.#age = Infinity;
		this.rate = 1;
	}
}
