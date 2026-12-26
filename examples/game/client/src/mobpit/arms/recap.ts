// The card after a fall (ARMS-REQ-008): who brought the traveller down, with
// what, from where and how far, and the damage each way in that life. Tallied
// here from the room's own gunfire events (PitEvent::Gunfire), so it asks the
// room nothing new; a practice round against the Warden feeds his volleys in
// the same form, since that fight is this client's own. No rendering or DOM.
// The scoreboard and the end-of-match summary are the match's (yard.ts).
import { SLOT_IDS, isGun, gun } from './loadouts.ts';

/** A body struck, as `ArmsHit` reports it (wire.ts `WireHit`): only these fields are read. */
export type FireHit = { kind: number; target: number; damage: number; down: boolean; zone: number };
/** One volley as the room reports it: shooter entity, weapon slot, where it left from (room metres: x east, y north, z up) and what it did. */
export type Fire = { by: number; slot: number; x: number; y: number; z: number; hits: readonly FireHit[]; weapon?: string };

/** `ArmsHit::kind` for another player (wire.ts `PLAYER`). */
const PLAYER = 5;

export type Card = {
	/** The entity that landed the fall, and its name as this client knows it. */
	by: number;
	name: string;
	/** The weapon's name and its loadout id. */
	weapon: string;
	id: string;
	/** Where the round left from, room metres, and where the fallen stood. */
	from: { x: number; y: number; z: number };
	/** Compass bearing from the fallen to the shooter (degrees clockwise from north, 0..360) and the distance (m, level and climb). */
	bearing: number;
	distance: number;
	/** Damage the fallen dealt to that shooter in this life, and took from them (the fatal round included). */
	dealt: number;
	taken: number;
	/** Rounds from them that struck, and whether the last was to the head. */
	hits: number;
	head: boolean;
};

/** A compass bearing in degrees, 0 north, clockwise, from room-plane offsets. */
export const bearingOf = (east: number, north: number) => ((Math.atan2(east, north) * 180) / Math.PI + 360) % 360;

/** One life's tally for one traveller, and the card once they fall. */
export class Recap {
	/** Damage by shooter to this traveller, and by this traveller to each other, in this life. */
	readonly #taken = new Map<number, { damage: number; hits: number }>();
	readonly #dealt = new Map<number, number>();
	/** The card of the last fall, until the next life begins. */
	card?: Card;
	/** When it was made (performance.now()), for checks. */
	shown = NaN;

	/** A new life: a round starts, or the traveller is back up. The card goes. */
	life() {
		this.#taken.clear();
		this.#dealt.clear();
		this.card = undefined;
		this.shown = NaN;
	}

	/**
	 * A volley the room reported. `me` is this traveller's entity, `at` where they stand (room metres),
	 * `name` how this client names an entity. Returns the card when this volley brought them down.
	 */
	heard(
		fire: Fire,
		me: number,
		at: { x: number; y: number; z: number },
		name: (entity: number) => string | undefined = () => undefined,
		now = 0
	): Card | undefined {
		let fell: FireHit | undefined;
		for (const h of fire.hits) {
			if (h.kind !== PLAYER || !(h.damage > 0)) continue;
			if (h.target === me && fire.by !== me) {
				const t = this.#taken.get(fire.by) ?? { damage: 0, hits: 0 };
				t.damage += h.damage;
				t.hits++;
				this.#taken.set(fire.by, t);
				if (h.down) fell = h;
			} else if (fire.by === me && h.target !== me) this.#dealt.set(h.target, (this.#dealt.get(h.target) ?? 0) + h.damage);
		}
		if (!fell || this.card) return;
		const id = SLOT_IDS[fire.slot] ?? '';
		const dx = fire.x - at.x,
			dy = fire.y - at.y,
			dz = fire.z - at.z;
		const t = this.#taken.get(fire.by)!;
		this.card = {
			// A grenade's burst names the grenade (ARMS-REQ-014), from where it burst; a blast has no head.
			by: fire.by,
			name: name(fire.by) ?? 'Someone',
			id,
			weapon: fire.weapon ?? (isGun(id) ? gun(id).name : id),
			from: { x: fire.x, y: fire.y, z: fire.z },
			bearing: bearingOf(dx, dy),
			distance: Math.hypot(dx, dy, dz),
			dealt: Math.round(this.#dealt.get(fire.by) ?? 0),
			taken: Math.round(t.damage),
			hits: t.hits,
			head: !fire.weapon && fell.zone === 1
		};
		this.shown = now;
		return this.card;
	}
}

/** The card's words, as the HUD shows them. Names come from other people, so they are only ever text. */
export function recapLines(c: Card): { who: string; how: string; where: string; damage: string } {
	const points = ['N', 'NE', 'E', 'SE', 'S', 'SW', 'W', 'NW'];
	return {
		who: c.name,
		how: c.weapon + (c.head ? ' · to the head' : ''),
		where: `${Math.round(c.distance)} m ${points[Math.round(c.bearing / 45) % 8]} (${Math.round(c.bearing)}°)`,
		damage: `You dealt ${c.dealt} · took ${c.taken} in ${c.hits} ${c.hits === 1 ? 'hit' : 'hits'}`
	};
}
