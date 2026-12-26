// Feeling incoming fire (ARMS-REQ-023). A round that passes close, or strikes
// close, builds suppression on the screen of the one it nearly hit: the edges
// of the view darken, the firearm mix dulls and a scope sways more, all gone
// within 1.5 seconds of the last round. Presentation on this client only: it is
// never sent to the room, never changes where a round goes outside a scope, and
// never changes how a round is judged. No Babylon and no DOM, so node tests run it.
import type { ViewMotion as ViewMotionMode } from './arms-settings.ts';

type Point = { x: number; y: number; z: number };

/**
 * Distances in metres from the ears, levels from 0 to 1, times in seconds.
 * - `pass`: a round flying by within `full` raises it by a whole `rise`, less linearly out to `none`, nothing beyond.
 * - `strike`: a round striking something within `full` likewise (cover, the ground, a body beside you, you).
 * - `rise`: what one round at full weight adds; a level never exceeds `most`, so sustained fire saturates.
 * - `hold` then `fade`: the level stands for `hold` after the last round, then eases to nothing by `fade` after it.
 * - `darken`: the edges' darkest at full suppression (0 to 1, the opacity of the edge layer); halved at reduced view motion, none at off.
 * - `shelf`: the firearm mix's high shelf at full suppression, dB (gun-audio.ts: added to the wounded shelf, never below its floor).
 * - `sway`: a scope's sway at full suppression is `1 + sway` times its own (gunplay.ts `Intent.suppressed`).
 */
export const SUPPRESSION = {
	pass: { full: 1.5, none: 3 },
	strike: { full: 2, none: 3 },
	rise: 0.4,
	most: 1,
	hold: 0.25,
	fade: 1.5,
	darken: 0.6,
	shelf: -6,
	sway: 0.8
} as const;

/** How far a round's flight came to the ears: `along` its line from where it left (metres), and how far off it passed (`miss`). Undefined when the ears are not alongside the flight (behind the muzzle or past where it stopped). */
export type Pass = { along: number; miss: number };

/**
 * One measurement of a round going by, used twice (held.ts): for the crack of a near miss and for suppression.
 * `from` the muzzle, `aim` the unit direction it left on, `end` where its first leg stopped, `ear` the listener.
 */
export function passBy(from: Point, aim: Point, end: Point, ear: Point): Pass | undefined {
	const ex = ear.x - from.x, ey = ear.y - from.y, ez = ear.z - from.z;
	const along = ex * aim.x + ey * aim.y + ez * aim.z;
	if (along < 0 || along > Math.hypot(end.x - from.x, end.y - from.y, end.z - from.z)) return undefined;
	return { along, miss: Math.hypot(ex - aim.x * along, ey - aim.y * along, ez - aim.z * along) };
}

/**
 * The same measurement along a round's flown path (ARMS-REQ-016): its nearest pass by the ears over every step of it,
 * how far along the path that is and the time the round gets there. `path` and `times` as flight.ts traces them.
 */
export function passAlong(path: readonly (readonly number[])[], times: readonly number[], ear: Point): (Pass & { time: number }) | undefined {
	let best: (Pass & { time: number }) | undefined, before = 0;
	for (let i = 1; i < path.length; i++) {
		const a = path[i - 1], b = path[i];
		const from = { x: a[0], y: a[1], z: a[2] }, length = Math.hypot(b[0] - a[0], b[1] - a[1], b[2] - a[2]);
		if (length > 1e-6) {
			const aim = { x: (b[0] - a[0]) / length, y: (b[1] - a[1]) / length, z: (b[2] - a[2]) / length };
			const p = passBy(from, aim, { x: b[0], y: b[1], z: b[2] }, ear);
			if (p && (!best || p.miss < best.miss)) best = { along: before + p.along, miss: p.miss, time: times[i - 1] + ((times[i] - times[i - 1]) * p.along) / length };
		}
		before += length;
	}
	return best;
}

/** How much of a whole rise a round at `distance` gives, by the reach `{ full, none }`: 1 within `full`, falling linearly to 0 at `none`. */
export function weight(distance: number | undefined, reach: { full: number; none: number }) {
	if (distance === undefined || !(distance >= 0) || distance >= reach.none) return 0;
	return distance <= reach.full ? 1 : (reach.none - distance) / (reach.none - reach.full);
}

/** The edges' darkness for a level by the view-motion setting: full as is, reduced half, off none (the sound stays). */
export function darkening(level: number, mode: ViewMotionMode) {
	return mode === 'off' ? 0 : SUPPRESSION.darken * level * (mode === 'reduced' ? 0.5 : 1);
}

/** What one incoming round did near the ears: how far off it passed and how near it struck, metres (either may be missing), and whether it was this traveller's own. */
export type Incoming = { pass?: number; strike?: number; own?: boolean };

/** The level of suppression on this client, stepped with time. */
export class Suppression {
	/** Seconds on this suppression's own clock. */
	time = 0;
	/** The level when the last round arrived, and when it did. */
	#peak = 0;
	#at = -Infinity;
	/** Rounds that raised it, for checks. */
	count = 0;

	/** 0 to 1 now: the peak at the last round, held, then eased to nothing by `fade` after it. */
	get level() {
		const since = this.time - this.#at;
		if (since >= SUPPRESSION.fade || this.#peak <= 0) return 0;
		if (since <= SUPPRESSION.hold) return this.#peak;
		const s = (since - SUPPRESSION.hold) / (SUPPRESSION.fade - SUPPRESSION.hold);
		return this.#peak * (1 - s * s * (3 - 2 * s));
	}

	/** A round arrived near the ears: it raises the level at once, on this frame. The traveller's own rounds never do. Returns what it added. */
	round({ pass, strike, own = false }: Incoming) {
		if (own) return 0;
		const w = Math.max(weight(pass, SUPPRESSION.pass), weight(strike, SUPPRESSION.strike));
		if (w <= 0) return 0;
		const before = this.level, after = Math.min(SUPPRESSION.most, before + SUPPRESSION.rise * w);
		this.#peak = after;
		this.#at = this.time;
		this.count++;
		return after - before;
	}

	/** Advance by `dt` seconds of real time. */
	step(dt: number) {
		if (dt > 0) this.time += dt;
		return this.level;
	}

	/** Gone at once: a fall, a new round's count, the weapon put away. */
	clear() {
		this.#peak = 0;
		this.#at = -Infinity;
	}
}
