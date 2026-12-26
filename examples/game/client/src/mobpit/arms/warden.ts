// The Warden, Fathom Yard's practice opponent (ARMS-REQ-011), as a machine with
// no scene: no Babylon, no DOM. He is given the yard's cover points, a sight
// test (sight.ts `clear`, so smoke that blocks it blocks him), the player's
// state, a seed and a time step. He answers with where he stands and faces,
// how he holds his weapon, what he is doing, the calls he makes and the rounds
// he fires, as directions. All chance comes from the seed and all timing from
// a fixed tick, so the same seed and the same player replay him exactly at any
// frame rate. The yard (yard.ts) draws him, sounds him and judges his rounds.
//
// Coordinates are the room's: x east, y north, z up, metres; a facing is the
// game yaw, radians from +x toward +y.
//
// Words this file uses:
// - A sighting begins when he has seen some part of the player without a break
//   for his tier's reaction time, and ends when he has seen none of them for
//   LOST seconds. A glimpse that is lost before the reaction time is not one.
// - He shoulders his weapon as a sighting begins (and again after a reload) and
//   fires nothing until it has been up for his tier's tell (at least 300 ms).
// - The first burst of each sighting deals at most FIRST_BURST in all, whatever
//   it strikes: a player at full health survives it.
// - A player keeps one position while they stay within CAMP metres of where
//   they settled; after FLANK seconds of it he flanks by a route they cannot see.
import { meetShape, partClass, shapeOf, type Part, type Stance, type Strike } from './regions.ts';
import { damageAt, gun } from './loadouts.ts';
import { fly, type V3 } from './flight.ts';

export type V = { x: number; y: number; z: number };
/** True when nothing stands between the two points (sight.ts `clear`, in room coordinates). */
export type Sight = (from: V, to: V) => boolean;
export type Player = {
	/** The soles, room coordinates. */
	x: number;
	y: number;
	z: number;
	stance: Stance;
	height: number;
	facing: number;
	/** Leaning out of cover (ARMS-REQ-017), -1 full left to 1 full right: he sees and strikes only what it shows. */
	lean?: number;
	health: number;
	reloading: boolean;
	/** A round left the player's weapon since the last step. */
	firing: boolean;
	/** Metres a second over the ground. */
	speed: number;
};
export type Tier = {
	rank: string;
	/** Seconds of unbroken sight before he notices you: he calls and shoulders. */
	react: number;
	/** Seconds the weapon is up before the first round of a sighting (ARMS-REQ-011: at least 0.3). */
	tell: number;
	/** Scales his aim error. */
	error: number;
	/** Rounds in a burst, fewest and most. */
	burst: readonly [number, number];
	/** Scales the damage his rounds do. */
	harm: number;
	/** Seconds between bursts, before up to half a second more. */
	rest: number;
	/** He presses when your health is at or below this. */
	press: number;
	/** Seconds he holds an angle on where you were before looking for another. */
	hold: number;
};
/** Lowest first. Beaten, he steps up a tier; winning, he eases off (yard.ts). Starting values for [[tasks/arms-1-review]]. */
export const TIERS: readonly Tier[] = [
	{ rank: 'I', react: 0.45, tell: 0.45, error: 2.5, burst: [2, 4], harm: 0.6, rest: 0.6, press: 40, hold: 6 },
	{ rank: 'II', react: 0.3, tell: 0.38, error: 1, burst: [3, 6], harm: 0.85, rest: 0.38, press: 60, hold: 4.5 },
	{ rank: 'III', react: 0.2, tell: 0.35, error: 0.62, burst: [4, 7], harm: 1, rest: 0.25, press: 75, hold: 3 }
];

/** His fixed step: 60 a second, whatever the frame rate. */
export const TICK = 1 / 60;
/** At most this many steps a frame; a longer frame (a hidden tab) loses the rest. */
const MOST = 30;
/** Seconds out of sight that end a sighting. */
export const LOST = 1.5;
/** The most the first burst of a sighting deals, in all. */
export const FIRST_BURST = 70;
/** His rounds pass no farther than this from the point of the body he aims at (metres). */
export const MISS = 0.7;
/** Within this many metres of where they settled, the player keeps one position. */
export const CAMP = 2.5;
/** Seconds in one position before he flanks. */
export const FLANK = 6;
/** Seconds between two of the same call. */
export const CALL_GAP = 4;
/** He hears a reload or a shot this far away. */
export const HEAR = 30;
/** His eye and muzzle above the floor. */
export const EYE = 1.5;
const WALK = 2.1, RUN = 4.6, FIT = 42;
const MEND_AFTER = 4.5, MEND_RATE = 22, KNOWN_AFTER = 5.5;
const D = Math.PI / 180;
const clamp = (v: number, lo = 0, hi = 1) => Math.max(lo, Math.min(hi, v));
const carbine = gun('assault');

export type Doing = 'wait' | 'hold' | 'fight' | 'press' | 'flank' | 'mend';
export type Call = 'sighted' | 'reload';
export type Round = {
	from: V;
	/** Unit direction. */
	dir: V;
	/** The point of the body he meant, and where his erred aim put the round. */
	meant: V;
	aimed: V;
	/** His time when it left, which sighting it belongs to and whether it is of that sighting's first burst. */
	at: number;
	sighting: number;
	first: boolean;
	/** When the weapon went up for it, and when the sight of the player began. */
	shouldered: number;
	seen: number;
	/** What is left of the first burst's damage, shared by its rounds; absent for any later burst. */
	cap?: { left: number };
};
/** What a step made: the rounds fired, and the calls made with his time for each. */
export type Out = { rounds: Round[]; calls: { call: Call; at: number }[] };

/** Seeded chance: mulberry32. */
export function chance(seed: number) {
	let s = seed >>> 0;
	return () => {
		s = (s + 0x6d2b79f5) >>> 0;
		let t = s;
		t = Math.imul(t ^ (t >>> 15), t | 1);
		t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
}

/** Points of the player's capsules worth seeing, best first: chest, head, hips. */
export function bodyPoints(p: Player): V[] {
	const shape = shapeOf({ stance: p.stance, height: p.height, facing: p.facing, lean: p.lean });
	const [head, torso] = shape.capsules;
	const [hi, lo] = torso.a[2] >= torso.b[2] ? [torso.a, torso.b] : [torso.b, torso.a];
	const at = (q: readonly number[]) => ({ x: p.x + q[0], y: p.y + q[1], z: p.z + q[2] });
	const mid = [(head.a[0] + head.b[0]) / 2, (head.a[1] + head.b[1]) / 2, (head.a[2] + head.b[2]) / 2];
	return [at(hi), at(mid), at(lo)];
}
/** The first of the player's points `eye` can see, or undefined: hidden. A crouched body behind low cover shows none. */
export function visible(eye: V, p: Player, sight: Sight): V | undefined {
	for (const q of bodyPoints(p)) if (sight(eye, q)) return q;
}
/** Where a round meets the player's capsules short of `wall` (the first solid along it), as the room judges a body. */
export function judge(round: Pick<Round, 'from' | 'dir'>, wall: number, p: Player): Strike | undefined {
	const { from: f, dir: d } = round;
	return meetShape(shapeOf({ stance: p.stance, height: p.height, facing: p.facing, lean: p.lean }), [p.x, p.y, p.z], [f.x, f.y, f.z], [d.x, d.y, d.z], wall);
}
/** What a round of his meets first along a chord: a solid `t` metres on, and if it may pass it, where it leaves and what that costs. */
export type Wall = (from: V, dir: V, length: number) => { t: number; exit?: number; cost?: number } | undefined;
/** One of his rounds flown (ARMS-REQ-016): its path, and if it struck the player, where, how far it had flown, when and with what share left. */
export type Flown = { path: V3[]; times: number[]; strike?: Strike; flown: number; time: number; share: number; wall: number };

/**
 * One of his rounds flown as the room flies a round (flight.ts): the carbine's speed and fall, every chord swept against
 * `wall` and the player's capsules as they stand, through what the carbine can pass. Room coordinates.
 */
export function flyRound(round: Pick<Round, 'from' | 'dir'>, wall: Wall, p: Player): Flown {
	const shape = shapeOf({ stance: p.stance, height: p.height, facing: p.facing, lean: p.lean }), feet: V3 = [p.x, p.y, p.z];
	const V = (a: V3): V => ({ x: a[0], y: a[1], z: a[2] });
	const f = fly<Strike | undefined>([round.from.x, round.from.y, round.from.z], [round.dir.x, round.dir.y, round.dir.z], carbine.speed, carbine.range, carbine.penetration, (o, d, length) => {
		const w = wall(V(o), V(d), length), s = meetShape(shape, feet, o, d, w?.t ?? length);
		// The player is the last thing his round meets: it ends in them.
		if (s) return { t: s.t, data: s };
		return w && { t: w.t, exit: w.exit, cost: w.cost, data: undefined };
	}, 2);
	const hit = f.marks.find((m) => m.data && !m.exit), solid = f.marks.find((m) => !m.data);
	return { path: f.path, times: f.times, strike: hit?.data, flown: hit?.flown ?? 0, time: hit?.time ?? f.times[f.times.length - 1], share: hit?.share ?? 1, wall: f.spent && !solid ? carbine.range : solid?.flown ?? carbine.range };
}

/** How near a round passes the player's upright axis, from the soles to the crown (metres): along its line, or along the `path` it flew. */
export function missBy(round: Pick<Round, 'from' | 'dir'>, p: Player, path?: readonly V3[]): number {
	// Closest points of the line and the segment, by sampling the segment finely: plain and exact enough.
	let best = Infinity;
	for (let i = 0; i <= 40; i++) {
		const q = { x: p.x, y: p.y, z: p.z + (p.height * i) / 40 };
		if (path) {
			for (let k = 1; k < path.length; k++) {
				const a = path[k - 1], b = path[k], ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]], n = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
				const u = n > 0 ? Math.max(0, Math.min(1, ((q.x - a[0]) * ab[0] + (q.y - a[1]) * ab[1] + (q.z - a[2]) * ab[2]) / n)) : 0;
				best = Math.min(best, Math.hypot(a[0] + ab[0] * u - q.x, a[1] + ab[1] * u - q.y, a[2] + ab[2] * u - q.z));
			}
			continue;
		}
		const w = { x: q.x - round.from.x, y: q.y - round.from.y, z: q.z - round.from.z };
		const t = Math.max(0, w.x * round.dir.x + w.y * round.dir.y + w.z * round.dir.z);
		best = Math.min(best, Math.hypot(w.x - round.dir.x * t, w.y - round.dir.y * t, w.z - round.dir.z * t));
	}
	return best;
}

export type WardenOptions = { nodes: readonly (readonly [number, number])[]; floor: number; sight: Sight; seed: number; tier: number };

export class Warden {
	readonly nodes: readonly (readonly [number, number])[];
	readonly floor: number;
	readonly tier: Tier;
	readonly seed: number;
	readonly #sight: Sight;
	readonly #random: () => number;
	#links: number[][] | undefined;
	#acc = 0;
	#before = { x: 0, y: 0 };
	/** Where he stands, his facing and the weapon's elevation (radians, up positive). */
	x = 0;
	y = 0;
	face = 0;
	aim = 0;
	speed = 0;
	/** Metres walked: his gait's progress. */
	stride = 0;
	hp = 100;
	mag = carbine.magazine;
	/** Seconds of reload left. */
	reload = 0;
	doing: Doing = 'wait';
	/** His clock: TICK times the steps taken. */
	time = 0;
	hurtAt = -9;
	hurtPart: Part = 'torso';
	/** The weapon is up, and since when. */
	shouldered = false;
	shoulderedAt = 0;
	/** A sighting is on (its number counts them), and whether any part of the player is in view this step. */
	sighting = false;
	sightings = 0;
	clear = false;
	/** Seconds of unbroken sight and of none. */
	seen = 0;
	unseen = 9;
	/** Rounds left in the burst, and whether it is the sighting's first. */
	burst = 0;
	first = false;
	/** Seconds the player has kept one position. */
	camped = 0;
	/** The route he walks, as node indices, and the node he last stood on. */
	path: number[] = [];
	node = 0;
	knownX: number | undefined;
	knownY: number | undefined;
	#lost = 0;
	#seenSince = 0;
	#pendingFirst = false;
	#cap: { left: number } | undefined;
	#think = 0;
	#shot = 0;
	#rest = 0.4;
	#settle = 1;
	#fought = true;
	#wasUnseen = 0;
	#anchor: { x: number; y: number } | undefined;
	#flanked = false;
	#pressing = false;
	#called: Record<Call, number> = { sighted: -99, reload: -99 };

	constructor({ nodes, floor, sight, seed, tier }: WardenOptions) {
		this.nodes = nodes;
		this.floor = floor;
		this.#sight = sight;
		this.seed = seed >>> 0;
		this.#random = chance(this.seed);
		this.tier = TIERS[clamp(Math.round(tier), 0, TIERS.length - 1)];
	}

	/** Where he is drawn this frame: between his last two steps. */
	get drawn() {
		const k = clamp(this.#acc / TICK);
		return { x: this.#before.x + (this.x - this.#before.x) * k, y: this.#before.y + (this.y - this.#before.y) * k };
	}

	#eye(x = this.x, y = this.y): V {
		return { x, y, z: this.floor + EYE };
	}

	/** Walkable lines between cover points: a body's width of clear floor at the shin and at the chest. Asked once. */
	links() {
		if (this.#links) return this.#links;
		const n = this.nodes, f = this.floor;
		this.#links = n.map(([ax, ay], i) => n.flatMap(([bx, by], j) => {
			if (i === j || Math.hypot(bx - ax, by - ay) > 15) return [];
			const nx = -(by - ay), ny = bx - ax, l = Math.hypot(nx, ny) || 1;
			for (const side of [-0.34, 0.34]) for (const h of [0.35, 1.3]) {
				const ox = (nx / l) * side, oy = (ny / l) * side;
				if (!this.#sight({ x: ax + ox, y: ay + oy, z: f + h }, { x: bx + ox, y: by + oy, z: f + h })) return [];
			}
			return [j];
		}));
		return this.#links;
	}

	/** The cheapest route between two nodes, taking only legs `allowed` (node `j` from node `i`); empty when there is none. */
	route(from: number, to: number, allowed?: (j: number, i: number) => boolean): number[] {
		const g = this.links(), n = this.nodes, cost = n.map(() => Infinity), prev = n.map(() => -1), open = new Set([from]);
		cost[from] = 0;
		while (open.size) {
			let best = -1;
			for (const i of open) if (best < 0 || cost[i] < cost[best]) best = i;
			if (best === to) break;
			open.delete(best);
			for (const j of g[best]) {
				if (allowed && !allowed(j, best)) continue;
				const c = cost[best] + Math.hypot(n[j][0] - n[best][0], n[j][1] - n[best][1]);
				if (c < cost[j]) {
					cost[j] = c;
					prev[j] = best;
					open.add(j);
				}
			}
		}
		const path: number[] = [];
		for (let i = to; i >= 0 && i !== from; i = prev[i]) path.unshift(i);
		return cost[to] < Infinity ? path : [];
	}
	nearest(x: number, y: number) {
		const n = this.nodes;
		return n.reduce((best, p, i) => (Math.hypot(p[0] - x, p[1] - y) < Math.hypot(n[best][0] - x, n[best][1] - y) ? i : best), 0);
	}

	/** A round begins: stand far from the player and out of their sight, as the two marks are in a match. */
	place(p: Player) {
		const eye = { x: p.x, y: p.y, z: p.z + EYE };
		// Where the yard allows nothing hidden that far, the farthest point.
		let far = 0, reach = 0;
		this.nodes.forEach(([x, y], i) => {
			if (Math.hypot(x - p.x, y - p.y) > Math.hypot(this.nodes[far][0] - p.x, this.nodes[far][1] - p.y)) far = i;
		});
		this.nodes.forEach(([x, y], i) => {
			const d = Math.hypot(x - p.x, y - p.y);
			if (d > Math.max(18, reach) && !this.#sight(eye, { x, y, z: this.floor + 1.2 }) && !this.#sight(eye, { x, y, z: this.floor + 1.62 })) [far, reach] = [i, d];
		});
		this.node = far;
		[this.x, this.y] = this.nodes[far];
		this.#before = { x: this.x, y: this.y };
		this.#acc = 0;
		this.face = Math.atan2(p.y - this.y, p.x - this.x);
		Object.assign(this, { aim: 0, speed: 0, hp: 100, mag: carbine.magazine, reload: 0, doing: 'wait', path: [], hurtAt: -9, shouldered: false, sighting: false, clear: false, seen: 0, unseen: 9, burst: 0, first: false, camped: 0, knownX: undefined, knownY: undefined });
		this.#lost = 0;
		this.#pendingFirst = false;
		this.#cap = undefined;
		this.#think = 0;
		this.#shot = 0;
		this.#rest = 0.4;
		this.#settle = 1;
		this.#fought = true;
		this.#wasUnseen = 0;
		this.#anchor = undefined;
		this.#flanked = false;
		this.#pressing = false;
		this.#called = { sighted: -99, reload: -99 };
	}

	/** Advance by `dt` seconds of fixed steps. `live`: the round is being fought (else he stands and faces you). */
	step(dt: number, p: Player, live: boolean): Out {
		const out: Out = { rounds: [], calls: [] };
		this.#acc += dt;
		let n = 0;
		while (this.#acc >= TICK - 1e-9) {
			this.#acc -= TICK;
			if (++n > MOST) {
				this.#acc = 0;
				break;
			}
			this.#before = { x: this.x, y: this.y };
			this.#tick(p, live, out);
		}
		return out;
	}

	/** A round of the player's struck him. True when it put him down. */
	hurt(damage: number, part: Part = 'torso') {
		if (this.hp <= 0) return false;
		this.hp = Math.max(0, this.hp - damage);
		this.hurtAt = this.time;
		this.hurtPart = part;
		this.#think = 0;
		return this.hp <= 0;
	}

	/** What one of his rounds does to the player where it struck: a first burst never deals more than FIRST_BURST in all. */
	wound(round: Round, part: Part, distance: number, share = 1) {
		// `share`: what a round that passed something (a crate) has left to wound with (ARMS-REQ-016).
		let damage = damageAt(carbine, distance, partClass(part)) * this.tier.harm * share;
		if (round.cap) {
			damage = Math.min(damage, Math.max(0, round.cap.left));
			round.cap.left -= damage;
		}
		return damage;
	}

	#call(kind: Call, out: Out) {
		if (this.time - this.#called[kind] < CALL_GAP) return;
		this.#called[kind] = this.time;
		out.calls.push({ call: kind, at: this.time });
	}

	#tick(p: Player, live: boolean, out: Out) {
		const t = this.tier;
		this.time += TICK;
		if (!live || this.hp <= 0) {
			this.speed = 0;
			this.burst = 0;
			this.shouldered = false;
			if (this.hp > 0) this.face = Math.atan2(p.y - this.y, p.x - this.x);
			return;
		}
		// Rest mends, as it does in a match the room runs.
		if (this.time - this.hurtAt > MEND_AFTER) this.hp = Math.min(100, this.hp + TICK * MEND_RATE);
		if (this.reload > 0 && (this.reload -= TICK) <= 1e-9) {
			this.reload = 0;
			this.mag = carbine.magazine;
		}
		// What he sees: some part of the player's capsules, through the one sight test.
		const eye = this.#eye(), seenAt = visible(eye, p, this.#sight), clear = !!seenAt;
		this.clear = clear;
		if (clear && !this.seen) this.#seenSince = this.time;
		this.seen = clear ? this.seen + TICK : 0;
		this.unseen = clear ? 0 : this.unseen + TICK;
		if (clear) {
			this.#lost = 0;
			if (!this.sighting && this.time - this.#seenSince >= t.react - 1e-9) {
				this.sighting = true;
				this.sightings++;
				this.#pendingFirst = true;
				this.#call('sighted', out);
			}
		} else if (this.sighting && (this.#lost += TICK) >= LOST - 1e-9) this.sighting = false;
		const up = this.sighting && this.reload <= 0 && this.mag > 0;
		if (up && !this.shouldered) this.shoulderedAt = this.time;
		this.shouldered = up;
		const distance = Math.hypot(p.x - this.x, p.y - this.y);
		// What he believes: where the player was last seen. Out of sight for long, or heard, he knows where they are.
		if (clear || this.unseen > KNOWN_AFTER || this.knownX === undefined || ((p.firing || p.reloading) && distance < HEAR)) {
			// Word of them somewhere new ends a hold on where they were.
			if (!clear && this.doing === 'hold' && Math.hypot(p.x - this.knownX!, p.y - this.knownY!) > CAMP) [this.doing, this.#think] = ['fight', 0];
			[this.knownX, this.knownY] = [p.x, p.y];
		}
		// One position: the clock runs while they stay near where they settled (he hears them settle).
		if (!this.#anchor || Math.hypot(p.x - this.#anchor.x, p.y - this.#anchor.y) > CAMP) {
			this.#anchor = { x: p.x, y: p.y };
			this.camped = 0;
			this.#flanked = false;
		} else this.camped += TICK;
		this.#decide(p, clear, distance, out);
		this.#walk(clear);
		if (clear) {
			this.face = Math.atan2(p.y - this.y, p.x - this.x);
			this.aim = Math.atan2(seenAt.z - eye.z, Math.hypot(seenAt.x - this.x, seenAt.y - this.y));
		} else {
			this.#settle = Math.min(1, this.#settle + TICK * 0.25);
			if (!this.path.length && this.doing === 'hold') this.face = Math.atan2(this.knownY! - this.y, this.knownX! - this.x);
		}
		this.#fire(p, eye, seenAt, out);
	}

	#decide(p: Player, clear: boolean, distance: number, out: Out) {
		const t = this.tier;
		const fit = this.hp > FIT && this.mag > 5 && this.reload <= 0;
		// A choice holds until he arrives, the fight turns, or he has stood there a while.
		const turned = fit !== this.#fought || (clear && this.#wasUnseen > 2);
		this.#wasUnseen = clear ? 0 : this.unseen;
		this.#fought = fit;
		this.#think -= TICK;
		const due = (this.#think <= 0 && !this.path.length) || turned;
		// Pressing: you reload where he can see or hear it, or you are hurt. Once a cause, until it passes.
		const cause = (p.reloading && (clear || distance < HEAR)) || p.health <= t.press;
		const press = cause && !this.#pressing;
		this.#pressing = cause;
		if (!fit) {
			if (due || this.doing !== 'mend') this.#mend(p, clear, out);
		} else if ((this.doing === 'flank' || this.doing === 'press') && this.path.length) {
			// Committed to the route.
		} else if (this.camped >= FLANK - 1e-9 && !this.#flanked) {
			this.#flanked = true;
			this.camped = 0;
			if (!this.#flank(p)) this.#fight(p, clear);
		} else if (press) {
			this.#press(p);
		} else if (due) this.#fight(p, clear);
	}

	/** Whether a cover point has a line to the player's chest (at height `chest`) where he believes they are. */
	#open(i: number, chest: number) {
		const [x, y] = this.nodes[i];
		return this.#sight(this.#eye(x, y), { x: this.knownX!, y: this.knownY!, z: chest });
	}

	/**
	 * Fight from a firing point about fifteen metres off. With no line on the player, hold an angle on where they
	 * were, for the tier's hold; when it runs out with nothing seen, look from somewhere else.
	 */
	#fight(p: Player, clear: boolean) {
		const r = this.#random, kx = this.knownX!, ky = this.knownY!, restless = this.doing === 'hold' && !clear;
		this.#think = clear ? 1.6 + r() * 1.6 : 0.5;
		let best = this.node, bestScore = -Infinity;
		const chest = bodyPoints(p)[0].z, lines = this.nodes.map((_, i) => this.#open(i, chest));
		this.nodes.forEach(([x, y], i) => {
			const d = Math.hypot(kx - x, ky - y);
			if (d < 5) return;
			const walk = Math.hypot(x - this.x, y - this.y);
			const s = (lines[i] ? 8 : -2) - Math.abs(d - 15) * 0.3 - walk * (clear ? 0.3 : 0.12) + r() * 1.5 + (i === this.node && lines[i] ? (this.seen > 3 || restless ? -5 : 1.5) : 0);
			if (s > bestScore) [best, bestScore] = [i, s];
		});
		this.#go(best, 'fight');
		// Already there, with a line on where they were and none to them: hold the angle.
		if (!clear && !this.path.length && lines[best] && !restless) {
			this.doing = 'hold';
			this.#think = this.tier.hold;
		}
	}

	/** Mend and reload where the player cannot see, the nearer the better. */
	#mend(p: Player, clear: boolean, out: Out) {
		const r = this.#random, kx = this.knownX!, ky = this.knownY!;
		this.#think = 1.2;
		const chest = bodyPoints(p)[0].z;
		let best = this.node, bestScore = -Infinity;
		this.nodes.forEach(([x, y], i) => {
			const d = Math.hypot(kx - x, ky - y);
			if (d < 5) return;
			const walk = Math.hypot(x - this.x, y - this.y);
			const s = (this.#open(i, chest) ? -9 : 7) - walk * 0.4 - (d < 9 ? 3 : 0) + r();
			if (s > bestScore) [best, bestScore] = [i, s];
		});
		this.#go(best, 'mend');
		if (this.mag < carbine.magazine && this.reload <= 0 && !clear) {
			this.reload = carbine.reload;
			this.#call('reload', out);
		}
	}

	/** Close in on a firing point near where they are, at a run. */
	#press(p: Player) {
		const kx = this.knownX!, ky = this.knownY!, chest = bodyPoints(p)[0].z;
		let best = -1, bestScore = Infinity;
		this.nodes.forEach(([x, y], i) => {
			const d = Math.hypot(kx - x, ky - y);
			if (d < 4) return;
			const s = d + Math.hypot(x - this.x, y - this.y) * 0.3 + (this.#open(i, chest) ? 0 : 20);
			if (s < bestScore) [best, bestScore] = [i, s];
		});
		if (best < 0) return this.#fight(p, this.clear);
		this.#think = 1;
		this.#go(best, 'press');
	}

	/**
	 * Flank: a firing point well round from where he stands, reached by a route the player cannot see from where
	 * they are: every node on it but the end, where he fights, and the middle of every leg, out of their sight.
	 * False when there is none.
	 */
	#flank(p: Player) {
		const r = this.#random, n = this.nodes, f = this.floor;
		const eye = bodyPoints(p)[1];
		const hidden = (x: number, y: number) => !this.#sight(eye, { x, y, z: f + 1.3 }) && !this.#sight(eye, { x, y, z: f + 1.7 });
		const hide = n.map(([x, y]) => hidden(x, y));
		const legs = new Map<number, boolean>();
		let end = -1;
		const allowed = (j: number, i: number) => {
			if (!hide[j] && j !== end) return false;
			const key = i * n.length + j;
			if (!legs.has(key)) legs.set(key, hidden((n[i][0] + n[j][0]) / 2, (n[i][1] + n[j][1]) / 2));
			return legs.get(key)!;
		};
		const bearing = Math.atan2(this.y - p.y, this.x - p.x), from = this.nearest(this.x, this.y);
		let best: number[] | undefined, bestScore = -Infinity;
		n.forEach(([x, y], j) => {
			const d = Math.hypot(x - p.x, y - p.y);
			if (j === from || d < 5 || d > 25) return;
			let turn = Math.abs(Math.atan2(y - p.y, x - p.x) - bearing);
			turn = Math.min(turn, 2 * Math.PI - turn);
			if (turn < 45 * D) return;
			const line = !!visible(this.#eye(x, y), p, this.#sight);
			if (!line) return;
			end = j;
			const path = this.route(from, j, allowed);
			if (!path.length) return;
			let length = Math.hypot(n[path[0]][0] - this.x, n[path[0]][1] - this.y);
			for (let k = 1; k < path.length; k++) length += Math.hypot(n[path[k]][0] - n[path[k - 1]][0], n[path[k]][1] - n[path[k - 1]][1]);
			const s = turn * 4 - length * 0.15 - Math.abs(d - 12) * 0.2 + r() * 0.5;
			if (s > bestScore) [best, bestScore] = [path, s];
		});
		if (!best) return false;
		this.path = best;
		this.doing = 'flank';
		this.#think = 1;
		return true;
	}

	#go(to: number, doing: Doing) {
		this.doing = doing;
		const [x, y] = this.nodes[to];
		if (to !== this.node || Math.hypot(x - this.x, y - this.y) > 0.6) this.path = this.route(this.nearest(this.x, this.y), to);
		else this.path = [];
		if (!this.path.length && to !== this.node) this.path = [to];
	}

	#walk(clear: boolean) {
		const next = this.path[0];
		if (next === undefined) {
			this.speed = 0;
			return;
		}
		const [tx, ty] = this.nodes[next], dx = tx - this.x, dy = ty - this.y, d = Math.hypot(dx, dy);
		// As before this module: firing or with you in sight he walks, otherwise he runs (pressing and flanking too).
		const pace = this.burst > 0 || this.seen > 0.2 ? WALK : RUN;
		if (d < 0.25) {
			this.node = next;
			this.path.shift();
			if (!this.path.length && (this.doing === 'press' || this.doing === 'flank')) {
				this.doing = 'fight';
				this.#think = 0.5;
			}
		} else {
			this.x += (dx / d) * Math.min(d, pace * TICK);
			this.y += (dy / d) * Math.min(d, pace * TICK);
			this.speed = pace;
			if (!clear) this.face = Math.atan2(dy, dx);
		}
		this.stride += this.speed * TICK;
	}

	/** Rounds leave from `eye`, where he stood when he saw `seenAt`, at the start of the step. */
	#fire(p: Player, eye: V, seenAt: V | undefined, out: Out) {
		const t = this.tier, r = this.#random;
		this.#rest -= TICK;
		// A burst stops when he loses sight: he never fires at what he cannot see.
		if (!seenAt) this.burst = 0;
		if (this.#rest <= 0 && seenAt && this.time - this.#seenSince >= t.react - 1e-9 && this.shouldered && this.time - this.shoulderedAt >= t.tell - 1e-9 && this.burst <= 0) {
			this.burst = t.burst[0] + Math.floor(r() * (t.burst[1] - t.burst[0] + 1));
			this.first = this.#pendingFirst;
			this.#pendingFirst = false;
			this.#cap = this.first ? { left: FIRST_BURST } : undefined;
		}
		if (this.mag <= 0 && this.reload <= 0) {
			this.reload = carbine.reloadEmpty;
			this.shouldered = false;
			this.burst = 0;
			this.#call('reload', out);
		}
		this.#shot -= TICK;
		const ready = this.shouldered && this.time - this.shoulderedAt >= t.tell - 1e-9;
		while (seenAt && ready && this.burst > 0 && this.#shot <= 0 && this.mag > 0) {
			this.#shot += carbine.interval;
			this.burst--;
			this.mag--;
			// Aim wanders with a moving target and his own pace, and settles over a burst.
			const error = (1.5 + 1.5 * clamp(p.speed / 4.2) + (this.speed > 3 ? 1.6 : 0)) * this.#settle * t.error * D;
			this.#settle = Math.max(0.5, this.#settle * 0.9);
			const gauss = () => (r() + r() + r() - 1.5) * 1.15;
			const from = { ...eye }, far = Math.hypot(seenAt.x - from.x, seenAt.y - from.y, seenAt.z - from.z);
			let side = Math.tan(gauss() * error) * far, rise = Math.tan(gauss() * error) * far;
			// A miss passes close: never farther than MISS from the point he meant, and never into the floor short of you.
			const off = Math.hypot(side, rise);
			if (off > MISS) [side, rise] = [(side * MISS) / off, (rise * MISS) / off];
			const h = Math.hypot(seenAt.x - from.x, seenAt.y - from.y) || 1, rx = -(seenAt.y - from.y) / h, ry = (seenAt.x - from.x) / h;
			const aimed = { x: seenAt.x + rx * side, y: seenAt.y + ry * side, z: Math.max(p.z + 0.15, seenAt.z + rise) };
			const v = { x: aimed.x - from.x, y: aimed.y - from.y, z: aimed.z - from.z }, l = Math.hypot(v.x, v.y, v.z);
			out.rounds.push({
				from, dir: { x: v.x / l, y: v.y / l, z: v.z / l }, meant: { ...seenAt }, aimed, at: this.time, sighting: this.sightings,
				first: this.first, shouldered: this.shoulderedAt, seen: this.#seenSince, cap: this.#cap
			});
			if (this.burst <= 0) this.#rest = t.rest + r() * 0.5;
		}
		if (this.burst <= 0) this.#shot = Math.max(this.#shot, 0);
	}
}

// ---- the record of practice matches (ARMS-AC-011.2), on this device only ----

/** Where the record is kept. Versioned: a new shape takes a new key. */
export const LOG_KEY = 'meridian.arms.warden.v1';
/** The most matches kept; the oldest go first. */
export const LOG_LIMIT = 500;
/** One practice match, from the player's side. No names, no place: tier, outcome, rounds, time and accuracy. */
export type Result = {
	/** The tier fought, 0 for I. */
	tier: number;
	won: boolean;
	/** Rounds taken: yours, his. */
	rounds: [number, number];
	/** Seconds from the first live round to the last round's end. */
	seconds: number;
	/** Rounds fired and rounds that struck: yours, his. */
	shots: [number, number];
	hits: [number, number];
	/** When it ended, milliseconds since 1970. */
	at: number;
};
export type Store = { getItem(key: string): string | null; setItem(key: string, value: string): void; removeItem(key: string): void };
const count = (v: unknown) => typeof v === 'number' && Number.isFinite(v) && v >= 0;
const pair = (v: unknown): v is [number, number] => Array.isArray(v) && v.length === 2 && v.every(count);
function valid(r: unknown): r is Result {
	if (!r || typeof r !== 'object') return false;
	const o = r as Record<string, unknown>;
	return Number.isInteger(o.tier) && (o.tier as number) >= 0 && (o.tier as number) < TIERS.length && typeof o.won === 'boolean'
		&& pair(o.rounds) && pair(o.shots) && pair(o.hits) && count(o.seconds) && count(o.at);
}
/** Accuracy as a share, 0 when nothing was fired. */
export const accuracy = (shots: number, hits: number) => (shots ? Math.min(1, hits / shots) : 0);

/** The record: read, add, summarise by tier, export and clear. Never throws; a malformed record reads as empty. */
export class WardenLog {
	readonly #store: Store | undefined;
	constructor(store?: Store) {
		this.#store = store;
	}
	read(): Result[] {
		try {
			const raw = this.#store?.getItem(LOG_KEY);
			if (!raw) return [];
			const data = JSON.parse(raw) as { v?: unknown; results?: unknown };
			if (!data || data.v !== 1 || !Array.isArray(data.results)) return [];
			return data.results.filter(valid);
		} catch {
			return [];
		}
	}
	record(result: Result) {
		if (!valid(result)) return false;
		const results = [...this.read(), result].slice(-LOG_LIMIT);
		try {
			this.#store?.setItem(LOG_KEY, JSON.stringify({ v: 1, results }));
			return true;
		} catch {
			return false;
		}
	}
	clear() {
		try {
			this.#store?.removeItem(LOG_KEY);
		} catch {
			/* blocked storage: nothing kept */
		}
	}
	/** Per tier: matches, won and lost, mean seconds and accuracy each way (shares, over all rounds fired). */
	byTier() {
		const all = this.read();
		return TIERS.map((tier, i) => {
			const rows = all.filter((r) => r.tier === i), sum = (f: (r: Result) => number) => rows.reduce((a, r) => a + f(r), 0);
			return {
				tier: i, rank: tier.rank, played: rows.length, won: rows.filter((r) => r.won).length, lost: rows.filter((r) => !r.won).length,
				seconds: rows.length ? sum((r) => r.seconds) / rows.length : 0,
				yours: accuracy(sum((r) => r.shots[0]), sum((r) => r.hits[0])), his: accuracy(sum((r) => r.shots[1]), sum((r) => r.hits[1]))
			};
		});
	}
	/** The whole record as JSON, for the review to gather. */
	export() {
		return JSON.stringify({ key: LOG_KEY, v: 1, results: this.read(), byTier: this.byTier() });
	}
}
