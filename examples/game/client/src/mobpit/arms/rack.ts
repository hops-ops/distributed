// What hangs on the weapon wheel, and which of it is pointed at.
import type { Charge } from '../charges.ts';
import type { Carried } from './shapes.ts';

export type Item = {
	id: Carried;
	name: string;
	/** What is left of it, in a few words. */
	stock?: string;
	/** How it is used: shown while it is in hand, for what has no other readout. */
	use?: { keys: string; pad: string };
};
export type Sector = { name: string; items: readonly Item[] };

/** Which sector it points at, clockwise from the top (-1 for none), and the item looked at in each. */
export type Wheel = { open: boolean; sector: number; at: readonly number[] };
/** The button that holds it open, where the stick or the mouse points (up is +y), and a step through the sector's items. */
export type Turn = { held: boolean; x: number; y: number; step: number };

export const TAB_HOLD_MS = 200;

/** A shared Tab press taps street focus or holds the wheel open. Once
 * the hold matures the same physical press cannot also focus. */
export class WheelTab {
	tab = false;
	#tap?: { until: number; focus: () => void };

	pressTab(now: number, focus?: () => void) {
		if (this.tab) return;
		this.tab = true;
		this.#tap = focus && { until: now + TAB_HOLD_MS, focus };
	}

	heldTab(now: number) {
		if (this.#tap && now >= this.#tap.until) this.#tap = undefined;
		return this.tab && !this.#tap;
	}

	releaseTab(now: number) {
		const tap = this.#tap;
		this.cancelTab();
		return tap && now < tap.until ? tap.focus : undefined;
	}

	cancelTab() {
		this.tab = false;
		this.#tap = undefined;
	}
}

/** How far a stick has to lean to point. In the middle the sector stays as it is. */
const LEAN = 0.5;

/** A fresh wheel points at what is in hand, or nowhere when it does not offer that.
 * So a tap changes nothing. */
export function facing(sectors: readonly Sector[], hand: Carried): Wheel {
	const index = (s: Sector) => s.items.findIndex((item) => item.id === hand);
	return {
		open: true,
		sector: sectors.findIndex((s) => index(s) >= 0),
		at: sectors.map((s) => Math.max(0, index(s)))
	};
}

/** One look at the controls. `sizes` has the number of items of each sector; an empty one is passed over. */
export function turn(wheel: Wheel, { held, x, y, step }: Turn, sizes: readonly number[]): Wheel {
	if (!held) return { ...wheel, open: false };
	const count = sizes.length;
	let { sector } = wheel;
	if (Math.hypot(x, y) > LEAN) {
		const to = (Math.round((Math.atan2(x, y) / (2 * Math.PI)) * count) + count) % count;
		if (sizes[to]) sector = to;
	}
	const size = sizes[sector] || 1;
	const at = wheel.at.map((i, s) => (s === sector ? (i + step + size) % size : i));
	return { open: true, sector, at };
}

/** Clockwise from the top. */
const RACK: readonly (readonly [name: string, items: readonly Carried[]])[] = [
	['Rifle', ['assault']],
	['Precision', ['rifle']],
	['Shotgun', ['shotgun']],
	['Heavy', ['launcher']],
	['Unarmed', ['hands']],
	['Sidearm', ['pistol']],
	['Beam', ['laser']],
	['Charges and thrown', ['blast', 'bomb', 'bore', 'grenade', 'smoke']]
];

const CHARGES: Record<Charge, string> = { blast: 'Small charge', bomb: 'Demolition charge', bore: 'Tunnel charge' };

export const isCharge = (id: Carried): id is Charge => id in CHARGES;
export const HANDS: Item = { id: 'hands', name: 'Hands and blade' };
/** Charges never run out. They only take their time. */
export const charge = (id: Charge): Item => ({ id, name: CHARGES[id], use: { keys: 'Click', pad: 'RT' } });

/** The sectors, each with what may be taken now. */
export const rack = (item: (id: Carried) => Item | undefined): Sector[] =>
	RACK.map(([name, ids]) => ({ name, items: ids.map(item).filter((i) => i !== undefined) }));
