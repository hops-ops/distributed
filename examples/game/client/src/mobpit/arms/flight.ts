// Rounds in flight, as the room steps them (server/sim/src/mobpit/arms/ballistics.rs). A round leaves at
// its weapon's muzzle speed along the line it was sent and falls from there: no drag, 9.81 m/s², stepped
// at the room's tick of 1/30 s by semi-implicit Euler (velocity first, then position). Each step is a
// straight chord, swept whole against what it may meet, never sampled at its ends.
//
// The step is the room's own: client/tests/flight-cases.json holds paths the room traced, and this
// module must trace them within 5 cm (mobpit-armory.test.mjs). Frame-free: vectors are [x, y, z] and `up`
// names the axis gravity pulls against (2 in the room's frame, 1 in the scene's).

export type V3 = [number, number, number];

/** Seconds a round flies between two looks at it: the room's tick. */
export const STEP = 1 / 30;
/** Metres a second squared. */
export const GRAVITY = 9.81;
/** The most surfaces and bodies a round passes through: a third always stops it. */
export const PASSES = 2;
/** What passing through a body costs, in a weapon's penetration (mm of timber). */
export const BODY = 150;

export class Flight {
	at: V3;
	velocity: V3;
	readonly up: number;
	constructor(from: V3, dir: V3, speed: number, up = 2) {
		this.up = up;
		this.at = [from[0], from[1], from[2]];
		this.velocity = [dir[0] * speed, dir[1] * speed, dir[2] * speed];
	}
	/** One step: the velocity takes gravity, then the round moves by it. The chord flown. */
	step(): [V3, V3] {
		const from = this.at;
		this.velocity[this.up] -= GRAVITY * STEP;
		this.at = [from[0] + this.velocity[0] * STEP, from[1] + this.velocity[1] * STEP, from[2] + this.velocity[2] * STEP];
		return [from, this.at];
	}
}

export const distance = (a: V3, b: V3) => Math.hypot(b[0] - a[0], b[1] - a[1], b[2] - a[2]);
const lerp = (a: V3, b: V3, k: number): V3 => [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];

/** The path a round traces over its `range` (metres along it): the launch point, each step's end, the last cut where the range runs out. */
export function path(from: V3, dir: V3, speed: number, range: number, up = 2): V3[] {
	const points: V3[] = [from];
	if (!(speed > 0)) return points;
	const flight = new Flight(from, dir, speed, up);
	let flown = 0;
	while (flown < range) {
		const [a, b] = flight.step();
		const length = distance(a, b);
		if (flown + length >= range) {
			points.push(lerp(a, b, (range - flown) / length));
			break;
		}
		flown += length;
		points.push(b);
	}
	return points;
}

/** How far below the launch line a level round has fallen after `across` metres over the ground. */
export function dropAt(speed: number, across: number) {
	const flight = new Flight([0, 0, 0], [1, 0, 0], speed);
	for (;;) {
		const [a, b] = flight.step();
		if (b[0] >= across) return -lerp(a, b, (across - a[0]) / (b[0] - a[0]))[2];
	}
}

/** What passing through a surface costs (mm of timber), or undefined when it cannot be passed (ballistics.rs `cost`). */
export function cost(material: string | undefined, thickness: number | undefined): number | undefined {
	if (!thickness) return;
	if (material === 'wood' || material === 'flesh') return thickness;
	if (material === 'metal') return thickness * 30;
}

/** What a round has left to pass through things with. */
export class Pierce {
	readonly full: number;
	left: number;
	passed = 0;
	constructor(full: number) {
		this.full = full;
		this.left = full;
	}
	/** Pass through something costing `cost` (undefined: it cannot be passed). True when the round goes on. */
	through(cost: number | undefined) {
		if (cost === undefined || this.passed >= PASSES || !(cost < this.left)) return false;
		this.left -= cost;
		this.passed++;
		return true;
	}
	/** The share of its damage a round still carries. */
	share() {
		return this.full <= 0 ? 1 : Math.min(1, Math.max(0, this.left / this.full));
	}
}

/** What a chord met first: `t` metres along it. A surface a round may pass says where it leaves (`exit`, metres along the
 * chord's line) and what passing costs; `who` names a body, never met again once passed. */
export type Met<D> = { t: number; exit?: number; cost?: number; who?: unknown; data: D };
/** A point where a round met something: entering it, or leaving what it passed (`exit`). */
export type Mark<D> = { at: V3; dir: V3; time: number; flown: number; exit: boolean; share: number; data: D };
export type Flown<D> = {
	/** The round's path to where it ended, and the time each point is reached (s from the muzzle). */
	path: V3[];
	times: number[];
	marks: Mark<D>[];
	/** It met nothing that stopped it: its range ran out. */
	spent: boolean;
};

/**
 * Fly a round from `from` along the unit `dir` at `speed` until something stops it or its `range` runs out, every chord
 * swept by `meet` (the first thing met within `length` of `from` along `dir`, skipping bodies in `skip`). Up to `PASSES`
 * things are passed while `penetration` lasts, as the room does (arms.rs `fly`). Zero speed is a beam: not flown here.
 */
export function fly<D>(from: V3, dir: V3, speed: number, range: number, penetration: number, meet: (from: V3, dir: V3, length: number, skip: ReadonlySet<unknown>) => Met<D> | undefined, up = 2): Flown<D> {
	const flight = new Flight(from, dir, speed, up);
	const pierce = new Pierce(penetration);
	const skip = new Set<unknown>();
	const out: Flown<D> = { path: [from], times: [0], marks: [], spent: false };
	let flown = 0;
	for (let k = 0; flown < range && k < 10000; k++) {
		const [a, b] = flight.step();
		const full = distance(a, b);
		if (!(full > 1e-6)) break;
		const d: V3 = [(b[0] - a[0]) / full, (b[1] - a[1]) / full, (b[2] - a[2]) / full];
		const length = Math.min(full, range - flown);
		let o = a, used = 0;
		const along = (t: number): V3 => [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
		const time = (u: number) => (k + u / full) * STEP;
		for (;;) {
			const m = meet(o, d, length - used, skip);
			if (!m) break;
			const at = along(m.t), share = pierce.share();
			out.marks.push({ at, dir: d, time: time(used + m.t), flown: flown + used + m.t, exit: false, share, data: m.data });
			if (!pierce.through(m.cost)) {
				out.path.push(at);
				out.times.push(time(used + m.t));
				return out;
			}
			if (m.who !== undefined) skip.add(m.who);
			const leave = m.exit ?? m.t;
			out.marks.push({ at: along(leave), dir: d, time: time(used + leave), flown: flown + used + leave, exit: true, share: pierce.share(), data: m.data });
			o = along(leave + 0.002);
			used += leave + 0.002;
			if (used >= length) break;
		}
		// A round that left something past the end of its step goes on from the far face, as the room's does.
		const beyond = used > length;
		flown += beyond ? used : length;
		out.path.push(beyond ? o : length < full ? lerp(a, b, length / full) : b);
		out.times.push(time(beyond ? used : length));
		if (beyond) flight.at = o;
	}
	out.spent = true;
	return out;
}

/** Where along a path a round is at `time` seconds, and the index of the chord it is on. */
export function at(path: readonly V3[], times: readonly number[], time: number): V3 {
	if (time <= 0) return path[0];
	for (let i = 1; i < path.length; i++) {
		if (time <= times[i]) {
			const span = times[i] - times[i - 1];
			return lerp(path[i - 1], path[i], span > 0 ? (time - times[i - 1]) / span : 1);
		}
	}
	return path[path.length - 1];
}

/** The time a round on a path reaches the point of it nearest `p`. */
export function timeAt(path: readonly V3[], times: readonly number[], p: V3) {
	let best = Infinity, when = 0;
	for (let i = 1; i < path.length; i++) {
		const a = path[i - 1], b = path[i];
		const ab: V3 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
		const n = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
		const k = n > 0 ? Math.min(1, Math.max(0, ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1] + (p[2] - a[2]) * ab[2]) / n)) : 0;
		const d = distance(lerp(a, b, k), p);
		if (d < best) {
			best = d;
			when = times[i - 1] + (times[i] - times[i - 1]) * k;
		}
	}
	return when;
}

/** A direction from the request's two sixteen-bit words (yaw in half circles, elevation in quarter circles), room frame. */
export function aimOf(yaw: number, elevation: number): V3 {
	const y = (yaw / 32768) * Math.PI, e = (elevation / 32768) * (Math.PI / 2);
	return [Math.cos(e) * Math.cos(y), Math.cos(e) * Math.sin(y), Math.sin(e)];
}
