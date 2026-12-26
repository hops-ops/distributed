// Smoke as this client places it (ARMS-REQ-015). The room owns every cloud:
// it says when a canister burst and where (PitEvent::Smoke, start), and when
// the cloud is gone (end), on the same tick to every client; a traveller who
// arrives while one hangs is told it with its age. The shape is the room's
// own (server/sim/src/smoke.rs), from the cloud's row of grenades.json, and
// client/tests/smoke-cases.json holds the room's answers this module must
// give (smoke.test.mjs). No Babylon or DOM, so node:test can load it.
//
// A sphere centred `lift` above the burst. The drawn radius grows from nothing,
// easing out, to 2.5 m in 1.5 s, holds 12 s and is gone at once. The sphere
// that blocks sight is `margin` smaller and is drawn opaque at every setting
// (smoke-view.ts), so whatever it blocks is hidden on screen too. A segment
// with both ends outside is blocked when it passes through; with an end inside
// when it leaves the sphere or runs inside it farther than `inside`.
//
// Frame: the room's, x east, y north, z up, unless a name says scene.
import TABLE from './grenades.json' with { type: 'json' };
import type { V3 } from './flight.ts';
import { block, type Blocker, type Point } from './sight.ts';

const row = TABLE.find((r) => r[0] === 101)!;
export const CLOUD = {
	growMs: row[1],
	holdMs: row[2],
	/** The drawn radius once grown (m). */
	radius: row[3] / 200,
	/** The centre stands this far above the burst (m). */
	lift: row[4] / 100,
	/** The blocking sphere is this much smaller than the drawn one (m). */
	margin: row[5] / 100,
	/** From inside the blocking sphere one sees no farther than this (m). */
	inside: row[6] / 100,
	perFighter: row[7],
	perRoom: row[8]
} as const;
export const LIFE_MS = CLOUD.growMs + CLOUD.holdMs;

/** The drawn radius `ageMs` after the burst (the room's `Cloud::drawn`). */
export function drawn(ageMs: number): number {
	if (!(ageMs >= 0) || ageMs >= LIFE_MS) return 0;
	const k = Math.min(1, ageMs / CLOUD.growMs);
	return CLOUD.radius * (1 - (1 - k) * (1 - k));
}

/** The radius that blocks sight then: the drawn one less the margin. */
export const blocking = (ageMs: number) => Math.max(0, drawn(ageMs) - CLOUD.margin);

/** The centre of a cloud whose canister burst at `burst`. */
export const centreOf = (burst: V3): V3 => [burst[0], burst[1], burst[2] + CLOUD.lift];

/** Whether a cloud centred at `centre`, `ageMs` old, hides `to` from `from` (both ways alike): the room's `Cloud::blocks`. */
export function blocks(centre: V3, ageMs: number, from: V3, to: V3): boolean {
	const r = blocking(ageMs);
	if (!(r > 0)) return false;
	const r2 = r * r;
	const a: V3 = [from[0] - centre[0], from[1] - centre[1], from[2] - centre[2]];
	const b: V3 = [to[0] - centre[0], to[1] - centre[1], to[2] - centre[2]];
	const d: V3 = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
	const dot = (u: V3, v: V3) => u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
	const aIn = dot(a, a) < r2, bIn = dot(b, b) < r2;
	if (aIn && bIn) return dot(d, d) > CLOUD.inside * CLOUD.inside;
	if (aIn || bIn) return true;
	const n = dot(d, d);
	const k = n > 1e-12 ? Math.max(0, Math.min(1, -dot(a, d) / n)) : 0;
	const near: V3 = [a[0] + d[0] * k, a[1] + d[1] * k, a[2] + d[2] * k];
	return dot(near, near) < r2;
}

/** Whether a point is inside the blocking sphere: a camera there draws the veil (smoke-view.ts). */
export function within(centre: V3, ageMs: number, p: V3): boolean {
	const r = blocking(ageMs);
	return r > 0 && Math.hypot(p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]) < r;
}

/** What PitEvent::Smoke says: 0 a cloud starts (or, to a newcomer, hangs `age` ms old), 1 it is gone. */
export const START = 0, END = 1;
export type SmokeReport = { by: number; cloud: number; what: number; x: number; y: number; z: number; age: number };

/** One cloud heard of. `centre` in its room's frame; `born` on this client's clock (s); `base` its room's corner (m east, north). */
export type Live = { key: string; by: number; cloud: number; burst: V3; centre: V3; born: number; base: [number, number]; ended?: number; remove?: () => void };

/**
 * Every cloud this client has heard of. Each live one stands in sight.ts as a blocker (`block`), so everything that
 * asks `clear` (the Warden, assist, the lunge, teammate markers) is blinded by it; nothing else does. `toRoom(cloud,
 * scene point)` turns a scene point into the cloud's room frame: the page's origin moves as the traveller does.
 */
export class Clouds {
	readonly live = new Map<string, Live>();
	/** Clouds ended, newest last, for checks: key, when (this client's clock, s) and whether the room said so or its time ran out. */
	readonly ended: { key: string; at: number; told: boolean }[] = [];
	readonly #toRoom: (cloud: Live, p: Point) => V3;
	readonly #standing: boolean;
	readonly #now: () => number;

	/** `now`: this client's clock in seconds, which the standing blockers read when asked; `standing` false keeps them out of sight.ts (tests). */
	constructor(toRoom: (cloud: Live, p: Point) => V3, { standing = true, now = () => performance.now() / 1000 }: { standing?: boolean; now?: () => number } = {}) {
		this.#toRoom = toRoom;
		this.#standing = standing;
		this.#now = now;
	}

	/** Seconds since the burst, by this client's clock. */
	ageMs(c: Live, clock: number) {
		return (clock - c.born) * 1000;
	}

	/** Take a report heard at `clock` (s) from a room whose corner is `base`. Returns the cloud it is about. */
	heard(r: SmokeReport, base: [number, number], clock: number): Live | undefined {
		const key = base.join(',') + ':' + r.by + ':' + r.cloud;
		if (r.what === END) {
			const c = this.live.get(key);
			// It stopped hiding anything at its life's end if that came first (its blocker asks its age).
			if (c) this.#end(c, Math.min(clock, c.born + LIFE_MS / 1000), true);
			return c;
		}
		if (r.what !== START || this.live.has(key)) return this.live.get(key);
		const burst: V3 = [r.x, r.y, r.z];
		const c: Live = { key, by: r.by, cloud: r.cloud, burst, centre: centreOf(burst), born: clock - Math.max(0, r.age) / 1000, base };
		if (this.ageMs(c, clock) >= LIFE_MS) return;
		this.live.set(key, c);
		if (this.#standing) {
			const blocker: Blocker = (from, to) => blocks(c.centre, this.ageMs(c, this.#now()), this.#toRoom(c, from), this.#toRoom(c, to));
			c.remove = block(blocker);
		}
		return c;
	}

	/**
	 * End the clouds whose time ran out by `clock`: the same instant the room ends them, give or take the delivery. Each
	 * is recorded as ending when its life ran out, which is when it stopped hiding anything (its blocker asks its age).
	 */
	step(clock: number) {
		for (const c of this.live.values()) if (this.ageMs(c, clock) >= LIFE_MS) this.#end(c, c.born + LIFE_MS / 1000, false);
	}

	#end(c: Live, clock: number, told: boolean) {
		c.ended = clock;
		c.remove?.();
		this.live.delete(c.key);
		this.ended.push({ key: c.key, at: clock, told });
		if (this.ended.length > 32) this.ended.shift();
	}

	/** Whether any live cloud hides `to` from `from` (scene points), at `clock`. */
	hides(from: Point, to: Point, clock: number): boolean {
		for (const c of this.live.values()) if (blocks(c.centre, this.ageMs(c, clock), this.#toRoom(c, from), this.#toRoom(c, to))) return true;
		return false;
	}

	/** Whether a scene point stands inside any live cloud's blocking sphere. */
	inside(p: Point, clock: number): boolean {
		for (const c of this.live.values()) if (within(c.centre, this.ageMs(c, clock), this.#toRoom(c, p))) return true;
		return false;
	}

	clear() {
		for (const c of [...this.live.values()]) {
			c.remove?.();
			this.live.delete(c.key);
		}
	}
}
