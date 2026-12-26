// Crouch and prone with a firearm drawn (ARMS-REQ-022, ARMS-REQ-005's hold or toggle), one machine for C and a pad's B.
//
// Toggle (the default): a tap switches standing and crouched (from prone, to crouched); held `MOVES.proneHold` it goes
// prone (from prone, stands). The press is decided on release or at the hold, so a hold never passes through a crouch.
// Hold: crouched while held; a second press within `MOVES.doubleTap` of letting go goes prone and stays there; a press
// from prone crouches while held. A change comes no sooner than `MOVES.stanceRestS` after the last (the room holds a
// stance five inputs before the next): one asked sooner waits, and a later ask replaces it.
import { MOVES } from './moves.ts';
import type { Hold } from './arms-settings.ts';

/** As `Controls.stance`: standing (undefined), crouched or prone. */
export type Stand = undefined | 'sneak' | 'crawl';

export class StanceKeys {
	/** When the key went down, while it is down, and whether that press has been decided. */
	#down?: number;
	#decided = false;
	/** Hold mode: when a short press was last let go, and whether the present prone was latched by a double press. */
	#up = -Infinity;
	#latched = false;
	/** When the stance last changed, and a change waiting for the rest. */
	#changed = -Infinity;
	#pending?: { stance: Stand };

	get held() {
		return this.#down !== undefined;
	}

	/** The key went down at `now` (seconds). Returns the stance now asked for. */
	press(now: number, mode: Hold, stance: Stand): Stand {
		this.#down = now;
		this.#decided = false;
		if (mode === 'hold') {
			this.#decided = true;
			if (now - this.#up <= MOVES.doubleTap) {
				this.#latched = true;
				return this.#ask(now, 'crawl', stance);
			}
			this.#latched = false;
			return this.#ask(now, 'sneak', stance);
		}
		return stance;
	}

	/** The key came up. */
	release(now: number, mode: Hold, stance: Stand): Stand {
		const down = this.#down;
		this.#down = undefined;
		if (down === undefined) return stance;
		if (mode === 'hold') {
			if (this.#latched) return stance;
			this.#up = now;
			return this.#ask(now, undefined, stance);
		}
		if (this.#decided) return stance;
		this.#decided = true;
		return this.#ask(now, stance === 'sneak' ? undefined : 'sneak', stance);
	}

	/** Each frame: a held toggle press that reached the hold, and a change that waited for its rest. */
	frame(now: number, mode: Hold, stance: Stand): Stand {
		if (mode === 'toggle' && this.#down !== undefined && !this.#decided && now - this.#down >= MOVES.proneHold) {
			this.#decided = true;
			return this.#ask(now, stance === 'crawl' ? undefined : 'crawl', stance);
		}
		const p = this.#pending;
		if (p && now - this.#changed >= MOVES.stanceRestS) {
			this.#pending = undefined;
			return this.#set(now, p.stance, stance);
		}
		return stance;
	}

	/** The stance changed by something else (a jump, a slide's end): the rest runs from now. */
	moved(now: number) {
		this.#changed = now;
	}

	/** Let go of everything: the key is up and nothing waits. */
	reset() {
		this.#down = undefined;
		this.#pending = undefined;
		this.#latched = false;
	}

	#ask(now: number, want: Stand, stance: Stand): Stand {
		if (now - this.#changed < MOVES.stanceRestS) {
			this.#pending = { stance: want };
			return stance;
		}
		this.#pending = undefined;
		return this.#set(now, want, stance);
	}

	#set(now: number, want: Stand, stance: Stand): Stand {
		if (want !== stance) this.#changed = now;
		return want;
	}
}
