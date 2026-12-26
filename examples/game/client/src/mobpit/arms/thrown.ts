// Grenades as this client sees them (ARMS-REQ-014). The room owns every
// grenade: it says when a pin is pulled, when one is thrown, each time it
// leaves a surface, where it sticks or rests and when it bursts, with whom it
// wounded (PitEvent::Thrown, server/rooms/src/zone/arms/thrown.rs). Between
// two reports each client flies the grenade with the room's own step
// (flight.ts), from the last report, so every client draws one path: the
// room's. Drawn a little behind the room, so a bounce is known before it is
// drawn; a late report snaps the drawing onto the path.
//
// The numbers are the room's table (grenades.json) and the rules mirror
// server/sim/src/grenades.rs; client/tests/grenade-cases.json holds the
// room's answers this module must give (field-arms.test.mjs). Frame: the
// room's, x east, y north, z up, unless a name says scene.
import TABLE from './grenades.json' with { type: 'json' };
import { Flight, STEP, type V3 } from './flight.ts';
import { CAPSULES, type Part, type Shape } from './regions.ts';
import type { WireHit } from './wire.ts';

export type Kind = 0 | 1 | 2;
/** The smoke canister (ARMS-REQ-015) is thrown as a grenade is; it lays a cloud where it bursts (smoke.ts). */
export const FRAG: Kind = 0, STICKY: Kind = 1, SMOKE: Kind = 2;
export const KINDS: readonly Kind[] = [FRAG, STICKY, SMOKE];
export const KIND_NAMES: Record<Kind, string> = { 0: 'Fragmentation grenade', 1: 'Sticky grenade', 2: 'Smoke canister' };
/** A kind the room may send, or fragmentation for anything else. */
export const kindOf = (k: number): Kind => (k === STICKY || k === SMOKE ? k : FRAG);

export type Grenade = {
	kind: Kind;
	/** Seconds the fuse burns. */
	fuse: number;
	/** The fuse is lit when it stops (sticks, or comes to rest), not at the pin: it cannot be cooked. */
	litOnSticking: boolean;
	overhand: number;
	lob: number;
	restitution: number;
	keep: number;
	rest: number;
	centre: number;
	radius: number;
	sticks: boolean;
	/** Seconds it may fly before the room calls it gone. */
	flight: number;
};

const row = (kind: Kind) => TABLE.find((r) => r[0] === kind)!;
export function grenade(kind: Kind): Grenade {
	const r = row(kind);
	return {
		kind, fuse: r[1] / 1000, litOnSticking: r[2] === 1, overhand: r[3] / 100, lob: r[4] / 100, restitution: r[5] / 1000, keep: r[6] / 1000,
		rest: r[7] / 100, centre: r[8], radius: r[9] / 100, sticks: r[10] === 1, flight: r[11] / 1000
	};
}
const pouchRow = TABLE.find((r) => r[0] === 100)!;
/** Grenades a round (fragmentation and sticky together), live at once, the hold's slack (s), the marker's reach (m), smoke canisters a round. */
export const POUCH = { stock: pouchRow[1], live: pouchRow[2], slack: pouchRow[3] / 1000, marker: pouchRow[4] / 100, smoke: pouchRow[5] } as const;
/** A floor, for coming to rest: a normal at least this much up. */
export const FLOOR = 0.6;
/** A blast's centre stands this far off the surface it lies on (m). */
export const LIFT = 0.1;

/** Points a blast takes from a part `distance` metres from its centre: the room's `Grenade::harm`. */
export function harm(g: Grenade, distance: number): number {
	if (!(distance < g.radius)) return 0;
	const share = 1 - Math.max(0, distance) / g.radius;
	// Rust rounds half away from zero; points are never negative here.
	return Math.max(1, Math.min(255, Math.round(Math.fround(Math.fround(g.centre) * Math.fround(share)))));
}

const dot = (a: V3, b: V3) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const sub = (a: V3, b: V3): V3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];

/** The velocity a grenade leaves a surface with (outward normal `n`), or undefined when it comes to rest there. */
export function bounce(g: Grenade, v: V3, n: V3): V3 | undefined {
	const into = dot(v, n);
	const along: V3 = [v[0] - n[0] * into, v[1] - n[1] * into, v[2] - n[2] * into];
	const off = -Math.min(0, into) * g.restitution;
	if (n[2] >= FLOOR && off < g.rest) return;
	return [along[0] * g.keep + n[0] * off, along[1] * g.keep + n[1] * off, along[2] * g.keep + n[2] * off];
}

function axisNearest(a: V3, b: V3, p: V3): V3 {
	const ab = sub(b, a), n = dot(ab, ab);
	const k = n > 1e-12 ? Math.max(0, Math.min(1, dot(sub(p, a), ab) / n)) : 0;
	return [a[0] + ab[0] * k, a[1] + ab[1] * k, a[2] + ab[2] * k];
}

/**
 * Where a blast at `at` reaches a body standing on `feet` posed as `shape` (regions.ts): the room's `exposure`.
 * The nearest reached capsule's distance and part, or undefined when cover (`clear` false) hides every capsule.
 */
export function exposure(at: V3, feet: V3, shape: Shape, reach: number, clear: (from: V3, to: V3) => boolean): { distance: number; part: Part } | undefined {
	const local = sub(at, feet);
	let best: { distance: number; part: Part } | undefined;
	shape.capsules.forEach((c, i) => {
		for (const p of [axisNearest(c.a, c.b, local), c.a, c.b]) {
			const d = Math.max(0, Math.hypot(...sub(p, local)) - c.radius);
			if (d >= reach || (best && d >= best.distance)) continue;
			if (clear(at, [p[0] + feet[0], p[1] + feet[1], p[2] + feet[2]])) {
				best = { distance: d, part: CAPSULES[i] };
				break;
			}
		}
	});
	return best;
}

/** What a report says happened, as the room numbers it. */
export const PIN = 0, THROW = 1, BOUNCE = 2, STUCK = 3, REST = 4, BURST = 5, GONE = 6;
export type Report = {
	by: number; grenade: number; what: number; kind: number; step: number;
	x: number; y: number; z: number; vx: number; vy: number; vz: number; on: number;
	hits: readonly WireHit[];
};

/** One leg of a grenade's path: from `step` (room steps since the throw), at `at` with `velocity`; still when `held`. */
type Leg = { step: number; at: V3; velocity: V3; held: boolean; on?: number };
export type Live = {
	key: string;
	by: number;
	grenade: number;
	kind: Kind;
	/** Seconds on this track's clock when the throw was heard, less the steps it had flown by then. */
	thrown?: number;
	legs: Leg[];
	/** In the hand: not yet thrown. */
	hand: boolean;
	burst?: { step: number; at: V3; hits: Report['hits']; heard: number };
	/** Seconds on this track's clock when it was pinned. */
	pinned: number;
};

/** How far behind the room a grenade is drawn (s): two of its steps and a little, so a bounce is heard before it is drawn. */
export const BEHIND = 0.1;

/**
 * Every live grenade this client has heard of, flown from the room's reports. `clock` is seconds on any steady clock;
 * `at(key, clock)` is where a grenade is drawn then. Deterministic in the reports: two clients that heard the same
 * reports draw the same path, step for step (`sample`).
 */
export class Grenades {
	readonly live = new Map<string, Live>();
	/** Bursts heard and not yet drawn: the view takes them when their time comes (`due`). */
	readonly #bursts: Live[] = [];

	/** Take a report heard at `clock`. Returns the grenade it is about. */
	heard(r: Report, clock: number): Live | undefined {
		const key = r.by + ':' + r.grenade;
		let g = this.live.get(key);
		const at: V3 = [r.x, r.y, r.z], v: V3 = [r.vx, r.vy, r.vz];
		if (!g) {
			if (r.what === GONE) return;
			g = { key, by: r.by, grenade: r.grenade, kind: kindOf(r.kind), legs: [{ step: 0, at, velocity: [0, 0, 0], held: true }], hand: true, pinned: clock };
			this.live.set(key, g);
		}
		switch (r.what) {
			case PIN:
				g.legs = [{ step: 0, at, velocity: [0, 0, 0], held: true }];
				break;
			case THROW:
				g.hand = false;
				g.thrown = clock - r.step * STEP;
				g.legs = [{ step: r.step, at, velocity: v, held: false }];
				break;
			case BOUNCE:
				this.#leg(g, { step: r.step, at, velocity: v, held: false });
				break;
			case STUCK:
			case REST:
				this.#leg(g, { step: r.step, at, velocity: r.on ? v : [0, 0, 0], held: true, on: r.on || undefined });
				break;
			case BURST:
				g.burst = { step: r.step, at, hits: r.hits, heard: clock };
				this.#leg(g, { step: r.step, at, velocity: [0, 0, 0], held: true });
				this.#bursts.push(g);
				break;
			case GONE:
				this.live.delete(key);
				break;
		}
		return g;
	}

	#leg(g: Live, leg: Leg) {
		if (g.thrown === undefined) g.thrown = -Infinity;
		const i = g.legs.findIndex((l) => l.step > leg.step);
		if (i < 0) g.legs.push(leg);
		else g.legs.splice(i, 0, leg);
	}

	/** The step a grenade is drawn at, at `clock`: the room's, `BEHIND` back. */
	stepAt(g: Live, clock: number): number {
		return g.thrown === undefined || g.hand ? 0 : g.thrown === -Infinity ? Infinity : Math.max(0, (clock - BEHIND - g.thrown) / STEP);
	}

	/**
	 * Where a grenade is at `step` (fractional) after its throw, by its reports: from the last leg begun by then, flown
	 * by the room's step, between whole steps on the chord. `feet(entity)`: where a body a grenade holds to stands now.
	 */
	sample(g: Live, step: number, feet?: (entity: number) => V3 | undefined): V3 {
		let leg = g.legs[0];
		for (const l of g.legs) if (l.step <= step) leg = l;
		if (leg.held) {
			const f = leg.on !== undefined ? feet?.(leg.on) : undefined;
			return f ? [f[0] + leg.velocity[0], f[1] + leg.velocity[1], f[2] + leg.velocity[2]] : leg.at;
		}
		const flown = Math.max(0, step - leg.step), whole = Math.floor(flown);
		const flight = new Flight(leg.at, leg.velocity, 1);
		for (let i = 0; i < whole; i++) flight.step();
		const k = flown - whole;
		if (k <= 0) return flight.at;
		const [a, b] = flight.step();
		return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
	}

	/** Where a grenade is drawn at `clock`. */
	at(g: Live, clock: number, feet?: (entity: number) => V3 | undefined): V3 {
		return this.sample(g, this.stepAt(g, clock), feet);
	}

	/**
	 * Bursts whose time has come at `clock`: drawn when the drawing reaches the step it burst at, and never later than
	 * `BEHIND` past hearing it. Each is given once and its grenade is gone after.
	 */
	due(clock: number): Live[] {
		const out: Live[] = [];
		for (let i = this.#bursts.length - 1; i >= 0; i--) {
			const g = this.#bursts[i], b = g.burst!;
			if (this.stepAt(g, clock) < b.step && clock < b.heard + BEHIND) continue;
			this.#bursts.splice(i, 1);
			this.live.delete(g.key);
			out.push(g);
		}
		return out.reverse();
	}

	clear() {
		this.live.clear();
		this.#bursts.length = 0;
	}
}

/** Which way, and how far, a live grenade lies from where the traveller stands (scene yaw from north toward east): the marker's. */
export function bearingTo(from: { x: number; z: number }, at: { x: number; z: number }) {
	return { bearing: Math.atan2(at.x - from.x, at.z - from.z), distance: Math.hypot(at.x - from.x, at.z - from.z) };
}
