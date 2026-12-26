// The firearms walkthrough (ARMS-REQ-025): eight steps, look, move, aim,
// fire, reload, swap, throw and lean, each done by doing it. It runs the first
// time a traveller stands on Fathom Range or in Fathom Yard outside a match,
// once per device, and never again once finished or skipped.
//
// `Walkthrough` is pure: it is told what the traveller did this frame and
// what is possible where they stand, and answers with the card to show, or
// none. The card names each control by the glyph of the device in use, read
// from the one table of bindings the Firearms panel reads (bindings.ts), so a
// switch from keys to a pad changes the next frame's card. `WalkthroughView`
// is the thin DOM over it.
//
// **Never the impossible.** A step is asked for only where it can be done:
// the firearm steps once one is drawn (until then the card asks to draw one),
// a reload only with rounds to seat and room in the magazine, a throw only
// where grenades may be thrown. Otherwise the card asks for the next step
// that can be done, and comes back; with nothing doable here it points to
// where it can be. It hides during a match and while the hands are busy
// (a menu, swimming, a vehicle), and it never takes a key from play: Backspace
// skips it, and on a pad Menu › Firearms has a Skip button.
//
// **Kept beside the settings.** `mobpit.arms.walkthrough.v1` beside
// `mobpit.arms.settings.v1`, versioned. Anything unreadable there (another
// version, not JSON, blocked storage) reads as not done, and nothing here throws.

import type { KeyValue } from './arms-settings.ts';
import { glyph, type Device } from './bindings.ts';

export const STORAGE_KEY = 'mobpit.arms.walkthrough.v1';
const VERSION = 1;

export const STEPS = ['look', 'move', 'aim', 'fire', 'reload', 'swap', 'throw', 'lean'] as const;
export type Step = (typeof STEPS)[number];

/** How far the view must turn (radians) and the body move (metres) for those steps to be done. */
export const TURN = 0.6;
export const TRAVEL = 2;
/** How far a lean must go (of a full lean). */
export const LEANED = 0.5;

/** What is possible where the traveller stands, this frame. */
export type Where = {
	/** In a match the room runs, or in its count: the walkthrough is hidden. */
	match: boolean;
	/** Hands or view are busy: a menu, swimming, a vehicle, a climb. Hidden. */
	blocked: boolean;
	armed: boolean;
	/** A firearm (not fists or a blade) is in hand. */
	gun: boolean;
	/** Grenades may be thrown here (the yard, the range, a match's live round). */
	grenades: boolean;
	/** The weapon in hand can be reloaded now: it takes rounds, has some to seat and room for them. */
	reloadable: boolean;
};

/** What the traveller did, this frame or so far (counters). */
export type Seen = {
	/** Radians the view turned this frame. */
	turned: number;
	/** Metres the body moved this frame. */
	moved: number;
	/** The sights are up. */
	ads: boolean;
	/** Shots fired so far (a counter: any change is a shot). */
	shots: number;
	reloading: boolean;
	weapon: string;
	/** Grenades thrown so far (a counter). */
	throws: number;
	/** The lean now, -1..1. */
	lean: number;
};

export type Card = { step: Step | 'draw' | 'elsewhere'; index: number; total: number; title: string; text: string; glyphs: string[]; skip: string };

export type Flag = 'done' | 'skipped';

/** The stored flag, or undefined for anything that is not this version's: never throws. */
export function readFlag(store: KeyValue | undefined): Flag | undefined {
	try {
		const raw = store?.getItem(STORAGE_KEY);
		if (!raw) return undefined;
		const v = JSON.parse(raw) as unknown;
		if (!v || typeof v !== 'object') return undefined;
		const { v: version, state } = v as { v?: unknown; state?: unknown };
		return version === VERSION && (state === 'done' || state === 'skipped') ? state : undefined;
	} catch {
		return undefined;
	}
}

function writeFlag(store: KeyValue | undefined, state: Flag) {
	try {
		store?.setItem(STORAGE_KEY, JSON.stringify({ v: VERSION, state }));
	} catch {
		/* Storage is full or blocked: finished for this page only. */
	}
}

const TITLES: Record<Step | 'draw' | 'elsewhere', string> = {
	draw: 'Draw a firearm', look: 'Look', move: 'Move', aim: 'Aim', fire: 'Fire', reload: 'Reload', swap: 'Swap weapon', throw: 'Throw a grenade', lean: 'Lean', elsewhere: 'Grenades'
};

/** The card's words for a step, its controls named by `g` (the device's glyphs). */
function words(step: Step | 'draw' | 'elsewhere', g: (a: Parameters<typeof glyph>[0]) => string): [string, string[]] {
	switch (step) {
		case 'draw': return [`Press ${g('draw')} to bring up a firearm.`, [g('draw')]];
		case 'look': return [`Look around with ${g('look')}.`, [g('look')]];
		case 'move': return [`Walk a few steps with ${g('move')}.`, [g('move')]];
		case 'aim': return [`Hold ${g('aim')} to raise the sights.`, [g('aim')]];
		case 'fire': return [`Fire with ${g('fire')}. The targets stand at 10, 25, 50 and 100 m.`, [g('fire')]];
		case 'reload': return [`Reload with ${g('reload')}.`, [g('reload')]];
		case 'swap': return [`Change weapon with ${g('swap')}.`, [g('swap')]];
		case 'throw': return [`Hold ${g('throw')} to pull a grenade's pin, let go to throw it. You carry the kind your loadout names; ${g('kind')} changes to its smoke.`, [g('throw')]];
		case 'lean': return [`Lean with ${g('lean')}.`, [g('lean')]];
		case 'elsewhere': return ['Grenades can be practised on Fathom Range or inside Fathom Yard. The walkthrough finishes there.', []];
	}
}

export class Walkthrough {
	readonly #store: KeyValue | undefined;
	#flag: Flag | undefined;
	#running = false;
	readonly done = new Set<Step>();
	#turned = 0;
	#moved = 0;
	#last?: Seen;
	/** Called when it is finished or skipped (the Firearms panel hides its Skip button). */
	onChange?: () => void;

	constructor(store?: KeyValue) {
		this.#store = store;
		this.#flag = readFlag(store);
	}

	/** Finished or skipped, on this device: it never runs again. */
	get finished() {
		return this.#flag !== undefined;
	}
	get flag() {
		return this.#flag;
	}
	get running() {
		return this.#running;
	}

	/** Begin, unless it has been finished or skipped. */
	start() {
		this.#flag = readFlag(this.#store) ?? this.#flag;
		if (this.#flag || this.#running) return this.#running;
		this.#running = true;
		return true;
	}

	/** Leave it for good: it never returns. */
	skip() {
		if (this.#flag) return;
		this.#running = false;
		this.#flag = 'skipped';
		writeFlag(this.#store, 'skipped');
		this.onChange?.();
	}

	/** Whether `step` can be done where the traveller stands. */
	static possible(step: Step, w: Where) {
		if (w.match || w.blocked) return false;
		switch (step) {
			case 'look':
			case 'move': return true;
			case 'aim':
			case 'fire':
			case 'swap':
			case 'lean': return w.armed && w.gun;
			case 'reload': return w.armed && w.gun && w.reloadable;
			case 'throw': return w.armed && w.grenades;
		}
	}

	/** The step the card asks for now: the first not done that can be done here; `draw` when only a firearm is missing; else `elsewhere`. */
	current(w: Where): Step | 'draw' | 'elsewhere' | undefined {
		if (!this.#running) return undefined;
		const left = STEPS.filter((s) => !this.done.has(s));
		if (!left.length) return undefined;
		const doable = left.find((s) => Walkthrough.possible(s, w));
		if (doable) return doable;
		if (!w.armed || !w.gun) return left.some((s) => s !== 'look' && s !== 'move') ? 'draw' : undefined;
		return 'elsewhere';
	}

	/** What the traveller did this frame: whatever the card asks for and is done, is done. Each step is done only by doing it. */
	observe(seen: Seen, w: Where) {
		const last = this.#last;
		this.#last = { ...seen };
		if (!this.#running || !last || w.match || w.blocked) return;
		const step = this.current(w);
		if (!step || step === 'draw' || step === 'elsewhere') return;
		let did = false;
		switch (step) {
			case 'look': did = (this.#turned += Math.abs(seen.turned)) >= TURN; break;
			case 'move': did = (this.#moved += Math.abs(seen.moved)) >= TRAVEL; break;
			case 'aim': did = seen.ads; break;
			case 'fire': did = seen.shots !== last.shots; break;
			case 'reload': did = seen.reloading && !last.reloading; break;
			case 'swap': did = seen.weapon !== last.weapon && w.gun; break;
			case 'throw': did = seen.throws !== last.throws; break;
			case 'lean': did = Math.abs(seen.lean) >= LEANED; break;
		}
		if (!did) return;
		this.done.add(step);
		if (this.done.size === STEPS.length) {
			this.#running = false;
			this.#flag = 'done';
			writeFlag(this.#store, 'done');
			this.onChange?.();
		}
	}

	/** The card for this frame on `device`, or undefined when nothing is to be shown (not running, a match, busy hands). */
	card(w: Where, device: Device): Card | undefined {
		if (!this.#running || w.match || w.blocked) return undefined;
		const step = this.current(w);
		if (!step) return undefined;
		const [text, glyphs] = words(step, (a) => glyph(a, device));
		return {
			step,
			index: this.done.size + 1,
			total: STEPS.length,
			title: TITLES[step],
			text,
			glyphs,
			skip: device === 'keyboard' ? 'Backspace skips' : 'Skip in Menu › Firearms'
		};
	}
}

/** The thin view: a card low on the screen, written as text, never markup. */
export class WalkthroughView {
	readonly root: HTMLElement;
	#shown = '';

	constructor(parent: HTMLElement) {
		if (!document.getElementById('walkthrough-style')) {
			const style = document.createElement('style');
			style.id = 'walkthrough-style';
			style.textContent = `#walkthrough{position:fixed;left:50%;bottom:max(176px,22vh);transform:translateX(-50%);z-index:6;pointer-events:none;min-width:300px;max-width:min(520px,80vw);
 padding:10px 16px 11px;border-radius:6px;background:rgba(10,14,18,.7);border-top:3px solid #f2c14e;color:#f4efe2;text-shadow:0 1px 2px rgba(0,0,0,.7);font-size:14px;line-height:1.4;text-align:center}
#walkthrough[hidden]{display:none}
.hidden #walkthrough{display:none}
#walkthrough small{display:block;font-size:10px;letter-spacing:.2em;text-transform:uppercase;color:#f2c14e;margin-bottom:3px}
#walkthrough strong{display:block;font-size:17px;font-weight:600;margin-bottom:2px}
#walkthrough em{display:block;font-style:normal;font-size:10.5px;letter-spacing:.12em;text-transform:uppercase;opacity:.6;margin-top:6px}`;
			document.head.append(style);
		}
		this.root = document.createElement('div');
		this.root.id = 'walkthrough';
		this.root.setAttribute('role', 'status');
		this.root.hidden = true;
		parent.append(this.root);
	}

	show(card: Card | undefined) {
		const key = card ? [card.step, card.index, card.text, card.skip].join('|') : '';
		if (key === this.#shown) return;
		this.#shown = key;
		this.root.hidden = !card;
		this.root.replaceChildren();
		if (!card) return;
		this.root.dataset.step = card.step;
		const line = (tag: string, text: string) => {
			const el = document.createElement(tag);
			el.textContent = text;
			this.root.append(el);
		};
		line('small', card.step === 'draw' || card.step === 'elsewhere' ? 'Firearms walkthrough' : `Firearms walkthrough · ${card.index} of ${card.total}`);
		line('strong', card.title);
		line('span', card.text);
		line('em', card.skip);
	}
}
