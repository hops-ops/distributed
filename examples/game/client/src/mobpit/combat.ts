import { BUTTON, PIT_WORLD, type PlayerFields } from '#mobpit';
import type { Sample } from '../shared/input.ts';

// The low three bits are the travel mode. Flags like USING can share this byte.
const MODE = 7;
/** Without a weapon in hand the bit of its sights says run (`PitInput::sprint`). */
export const SPRINT = BUTTON.seedOne * 16;
type Motion = Pick<PlayerFields, 'travel' | 'air' | 'dash' | 'cd' | 'dead'>;
type Travel = { pull?: boolean; occupied?: boolean; interact: boolean; dive: boolean; dash: boolean; sowing: number };

/** Keep the camera's facing through a sidestep, including after E is released. */
export function pitButtons(sample: Sample, body: Motion, first: boolean, explore: boolean, travel?: Travel): number {
	const base = (first ? BUTTON.aim : 0) | (explore ? BUTTON.explore : 0);
	// The room reserves bed one *without* a seed for guard. Planting always
	// has a seed and owns the entire action frame, even with Shift held.
	if (travel?.sowing) return base | travel.sowing;
	const foot = (body.travel & MODE) === 0 && !body.dead;
	const interact = travel && (travel.interact || sample.interact);
	// Grabbing an occupied seat requires an explicit chord. F alone joins the ride.
	if (interact && travel?.occupied && (travel.pull || sample.guard) && foot) return base | BUTTON.interact | BUTTON.seedOne;
	const dash = (sample.alt || travel?.dash) && !interact;
	const dodge = body.dash > 0 || (dash && body.cd <= 1);
	// Preserve a held button in flight. The room ignores it but must see
	// continuous pressure so landing cannot grant another timed parry.
	const guard = foot && sample.guard && !interact && !travel?.dive;
	const faceCamera = foot && !body.air && (guard || dodge);
	const sprint = foot && sample.sprint && !guard && !interact && !sample.action && !travel?.dive;
	return base | (sample.action ? BUTTON.attack : 0) | (sample.jump ? BUTTON.jump : 0) |
		(dash ? BUTTON.dash : 0) | (faceCamera ? BUTTON.aim : 0) | (guard ? BUTTON.bedOne : 0) |
		(interact ? BUTTON.interact : 0) | (travel?.dive ? BUTTON.dive : 0) | (sprint ? SPRINT : 0);
}

type Strike = Pick<PlayerFields, 'x' | 'y' | 'z' | 'face' | 'dead' | 'swing'>;

/** The entire six-tick swing can fit between two draws. Remember only
 * the onset of a confirmed local strike until it gets a frame. Never
 * carry a missed arc across a room change, a fall or a long pause. */
export class SwingCue {
	#previous = 0;
	#pending?: { at: number; strike: Strike };

	reset() {
		this.#previous = 0;
		this.#pending = undefined;
	}

	observe(strike: Strike, now: number) {
		if (strike.dead) return this.reset();
		if (strike.swing > this.#previous) this.#pending = { at: now, strike };
		this.#previous = strike.swing;
	}

	missedFace(body: Strike, now: number): number | undefined {
		const last = this.#pending;
		this.#pending = undefined;
		if (!last || body.dead || body.swing || now - last.at > 1000) return undefined;
		const { x, y, z, face } = last.strike;
		if (Math.hypot(body.x - x, body.y - y, body.z - z) <= PIT_WORLD.playerRadius / 2) return face;
	}
}

const cuts = ['', 'Rising cut', 'Return slash', 'Overhead finish'];
const punches = ['', 'Jab', 'Cross', 'Uppercut'];
const defenses = ['', 'Guard', 'Guard', 'Blocked', 'Parried', 'Evaded'];

/** Only server-confirmed moves light the indicator. A parry window shows
 * a ready guard until an actual hit has been turned aside. */
export function combatIndicator(parent: HTMLElement) {
	const cue = document.createElement('div');
	cue.className = 'pit-combat';
	cue.hidden = true;
	cue.setAttribute('role', 'status');
	cue.innerHTML = '<i aria-hidden="true"></i><i aria-hidden="true"></i><i aria-hidden="true"></i><span></span>';
	const label = cue.querySelector('span')!;
	parent.append(cue);
	let lastCombo = 0, lastDefense = 0, lastSword = false;
	return (me: { combo?: number; defense?: number; dead: boolean } | undefined, sword: boolean) => {
		const defense = me?.dead ? 0 : me?.defense ?? 0;
		const combo = me?.dead || defense ? 0 : me?.combo ?? 0;
		if (lastCombo === combo && lastDefense === defense && lastSword === sword) return;
		lastSword = sword;
		lastCombo = combo;
		lastDefense = defense;
		cue.hidden = !combo && !defense;
		cue.dataset.combo = String(combo);
		cue.dataset.defense = String(defense);
		label.textContent = defenses[defense] || (sword ? cuts : punches)[combo] || '';
	};
}
