// Where a body can be struck: the capsules of server/sim/src/arms_regions.rs,
// from the same table (regions.json), for the bodies this client judges itself
// (the Warden and the traveller he fires at) and for what the player's own
// rounds are drawn to meet. client/tests/regions-cases.json holds rays both
// sides must answer alike. Coordinates are the room's: x east, y north, z up;
// a facing is the game yaw, radians from +x toward +y.
import TABLE from './regions.json' with { type: 'json' };

export type Stance = 'standing' | 'crouched' | 'prone';
export const STANCES: readonly Stance[] = ['standing', 'crouched', 'prone'];
/** The movement height each stance is drawn at: `traversal::body_height` of foot, sneak and crawl. */
export const REFERENCE: Record<Stance, number> = { standing: 1.74, crouched: 1.3, prone: 0.8 };

/** The parts a round names. The number is the zone byte the room reports for a person. */
export type Part = 'torso' | 'head' | 'leftArm' | 'rightArm' | 'leftLeg' | 'rightLeg';
export const PART_ZONE: Record<Part, number> = { torso: 0, head: 1, leftArm: 3, rightArm: 4, leftLeg: 5, rightLeg: 6 };
/** What each capsule of the table is. */
export const CAPSULES: readonly Part[] = ['head', 'torso', 'leftArm', 'rightArm', 'leftLeg', 'leftLeg', 'rightLeg', 'rightLeg'];

/** A reported zone byte as the class damage is scaled by. */
export function zoneClass(zone: number): 'head' | 'body' | 'limb' {
	return zone === 1 ? 'head' : zone === 0 ? 'body' : 'limb';
}
/** The part a reported zone byte names, if it names one. */
export function partOf(zone: number): Part | undefined {
	return (Object.keys(PART_ZONE) as Part[]).find((p) => PART_ZONE[p] === zone);
}
export function partClass(part: Part): 'head' | 'body' | 'limb' {
	return part === 'head' ? 'head' : part === 'torso' ? 'body' : 'limb';
}

type V = [number, number, number];
export type Capsule = { a: V; b: V; radius: number };
/** A posed body: eight capsules about the soles, their horizontal reach and the highest point. */
export type Shape = { capsules: Capsule[]; reach: number; top: number };
/**
 * How a body stands. `lean` (ARMS-REQ-017): -1 full left to 1 full right of the facing, 0 or left out upright.
 * Later poses (a slide) add optional fields; leaving them out keeps this shape.
 */
export type Pose = { stance: Stance; height: number; facing: number; lean?: number };
export type Strike = { t: number; capsule: number; part: Part; along: number };

/** How far a full lean carries the eye, metres: the straight line from where the head stood upright to where it leans. As `arms_regions::LEAN_REACH`. */
export const LEAN_REACH = 0.45;
/** The capsules a lean carries: the head, the torso and both arms. The legs stay. */
const UPPER = 4;

/** Capsules for a body at the origin (its soles), standing, crouched or prone. */
export function regions(stance: Stance, height: number, facing: number, lean = 0): Shape {
	return shapeOf({ stance, height, facing, lean });
}

/** The lean asked for, as the room takes it: clamped to -1..1, and nothing that is not a number. */
const leanOf = (lean: number | undefined) => (lean !== undefined && Number.isFinite(lean) ? Math.max(-1, Math.min(1, lean)) : 0);

/**
 * The turn a lean gives the upper body, in the body's frame scaled to the body (metres; y left, z up): the
 * pivot (the torso's lower end) and the angle, radians, positive toward the body's right. The head's centre
 * moves `LEAN_REACH` times the lean along a chord, so the angle is the one whose chord is that long. Upright
 * or prone, none. As `Pose::lean_turn` in the room.
 */
export function leanTurn(pose: Pose): { pivot: [number, number]; head: [number, number]; angle: number } | undefined {
	const lean = leanOf(pose.lean);
	if (lean === 0 || pose.stance === 'prone') return;
	const rows = (TABLE as number[][][])[STANCES.indexOf(pose.stance)];
	const k = pose.height / REFERENCE[pose.stance] / 100;
	const pivot: [number, number] = [rows[1][1] * k, rows[1][2] * k];
	const head: [number, number] = [((rows[0][1] + rows[0][4]) * k) / 2, ((rows[0][2] + rows[0][5]) * k) / 2];
	const r = Math.hypot(head[0] - pivot[0], head[1] - pivot[1]);
	const angle = 2 * Math.asin(Math.min(1, (Math.abs(lean) * LEAN_REACH) / (2 * r)));
	return { pivot, head, angle: Math.sign(lean) * angle };
}

/** A point of the body's frame (left, up) turned about `pivot` by `angle` toward the body's right. */
function leanPoint(pivot: [number, number], angle: number, y: number, z: number): [number, number] {
	const s = Math.sin(angle), c = Math.cos(angle), dy = y - pivot[0], dz = z - pivot[1];
	return [pivot[0] + dy * c - dz * s, pivot[1] + dy * s + dz * c];
}

/** Where a lean carries the eye (the head's centre) from where it stood upright, in room coordinates (x east, y north, z up): never more than `LEAN_REACH`. As `Pose::lean_offset`. */
export function leanOffset(pose: Pose): V {
	const turn = leanTurn(pose);
	if (!turn) return [0, 0, 0];
	const [y, z] = leanPoint(turn.pivot, turn.angle, turn.head[0], turn.head[1]);
	const dy = y - turn.head[0], dz = z - turn.head[1];
	return [-dy * Math.sin(pose.facing), dy * Math.cos(pose.facing), dz];
}

export function shapeOf(pose: Pose): Shape {
	const rows = (TABLE as number[][][])[STANCES.indexOf(pose.stance)];
	const k = pose.height / REFERENCE[pose.stance] / 100, s = Math.sin(pose.facing), c = Math.cos(pose.facing);
	const lean = leanTurn(pose);
	const turn = (x: number, y: number, z: number, upper: boolean): V => {
		x *= k;
		y *= k;
		z *= k;
		if (upper && lean) [y, z] = leanPoint(lean.pivot, lean.angle, y, z);
		return [x * c - y * s, x * s + y * c, z];
	};
	let reach = 0, top = 0;
	const capsules = rows.map((r, i) => {
		const cap = { a: turn(r[0], r[1], r[2], i < UPPER), b: turn(r[3], r[4], r[5], i < UPPER), radius: r[6] * k };
		reach = Math.max(reach, Math.max(Math.hypot(cap.a[0], cap.a[1]), Math.hypot(cap.b[0], cap.b[1])) + cap.radius);
		top = Math.max(top, Math.max(cap.a[2], cap.b[2]) + cap.radius);
		return cap;
	});
	return { capsules, reach, top };
}

const dot = (a: V, b: V) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const sub = (a: V, b: V): V => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];

function sphere(o: V, d: V, centre: V, r: number): number | undefined {
	const oc = sub(o, centre), b = dot(d, oc), h = b * b - (dot(oc, oc) - r * r);
	if (h < 0) return;
	const t = -b - Math.sqrt(h);
	return t >= 0 ? t : undefined;
}

/** First entry of a unit ray into a capsule, 0 from inside, and the share along its axis there. */
export function meetCapsule(cap: Capsule, o: V, d: V): [number, number] | undefined {
	const ba = sub(cap.b, cap.a), oa = sub(o, cap.a), baba = dot(ba, ba), r = cap.radius;
	const along = (p: V) => (baba > 1e-12 ? Math.min(1, Math.max(0, dot(sub(p, cap.a), ba) / baba)) : 0);
	const s = along(o), q: V = [oa[0] - ba[0] * s, oa[1] - ba[1] * s, oa[2] - ba[2] * s];
	if (dot(q, q) <= r * r) return [0, s];
	if (baba > 1e-12) {
		const bard = dot(ba, d), baoa = dot(ba, oa), a = baba - bard * bard;
		if (a > 1e-9) {
			const b = baba * dot(d, oa) - baoa * bard, c = baba * dot(oa, oa) - baoa * baoa - r * r * baba, h = b * b - a * c;
			if (h < 0) return;
			const t = (-b - Math.sqrt(h)) / a, y = baoa + t * bard;
			if (t >= 0 && y > 0 && y < baba) return [t, y / baba];
		}
	}
	const p = sphere(o, d, cap.a, r), u = sphere(o, d, cap.b, r);
	const t = p === undefined ? u : u === undefined ? p : Math.min(p, u);
	if (t === undefined) return;
	return [t, along([o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t])];
}

/** The nearest capsule a unit ray from `from` meets short of `reach`, with the soles at `feet`. Room coordinates. */
export function meetShape(shape: Shape, feet: V, from: V, dir: V, reach: number): Strike | undefined {
	const o = sub(from, feet);
	const h = dir[0] * dir[0] + dir[1] * dir[1], w = o[0] * dir[0] + o[1] * dir[1];
	const closest = h > 1e-9 ? o[0] * o[0] + o[1] * o[1] - (w * w) / h : o[0] * o[0] + o[1] * o[1];
	if (closest > shape.reach * shape.reach) return;
	let best: Strike | undefined;
	shape.capsules.forEach((cap, capsule) => {
		const m = meetCapsule(cap, o, dir);
		if (m && m[0] <= reach && (!best || m[0] < best.t)) best = { t: m[0], capsule, part: CAPSULES[capsule], along: m[1] };
	});
	return best;
}

/** The angle between two vectors, exact for small angles (no `acos` near 1). As `arms_regions::angle`. */
export function angleBetween(a: V, b: V): number {
	const x = a[1] * b[2] - a[2] * b[1], y = a[2] * b[0] - a[0] * b[2], z = a[0] * b[1] - a[1] * b[0];
	return Math.atan2(Math.hypot(x, y, z), dot(a, b));
}

/** The point of a capsule's surface nearest a unit ray from `o` (capsule frame), the share along its axis, and its angle off the ray. */
function nearCapsule(cap: Capsule, o: V, d: V): [V, number, number] | undefined {
	const ba = sub(cap.b, cap.a), ao = sub(cap.a, o);
	const baba = dot(ba, ba), bad = dot(ba, d), aod = dot(ao, d), aoba = dot(ao, ba);
	const denom = baba - bad * bad;
	let u = denom > 1e-9 && baba > 1e-12 ? Math.min(1, Math.max(0, (bad * aod - aoba) / denom)) : 0;
	let s = aod + u * bad;
	if (s < 0) {
		s = 0;
		u = baba > 1e-12 ? Math.min(1, Math.max(0, -aoba / baba)) : 0;
	}
	const axis: V = [cap.a[0] + ba[0] * u, cap.a[1] + ba[1] * u, cap.a[2] + ba[2] * u];
	const w = sub([o[0] + d[0] * s, o[1] + d[1] * s, o[2] + d[2] * s], axis), gap = Math.hypot(w[0], w[1], w[2]);
	if (gap <= cap.radius) {
		const m = meetCapsule(cap, o, d);
		return m && [[o[0] + d[0] * m[0], o[1] + d[1] * m[0], o[2] + d[2] * m[0]], m[1], 0];
	}
	const k = cap.radius / gap, point: V = [axis[0] + w[0] * k, axis[1] + w[1] * k, axis[2] + w[2] * k], v = sub(point, o);
	return dot(v, d) > 1e-6 ? [point, u, angleBetween(v, d)] : undefined;
}

/** How near a ray passes a body: the point on the nearest capsule (room coordinates), its angle off the ray (radians, 0 on the body) and the strike a round sent to it makes. */
export type Near = { angle: number; point: V; strike: Strike };

/**
 * The capsule a unit ray from `from` passes nearest by angle, with the soles at `feet` (room coordinates): the
 * nearest point of that capsule's surface to the ray and its angle off it. As `Shape::nearest` in the room, which
 * draws a thumbstick's round onto that point; the browser's slowdown, following and nudge read the same measure.
 */
export function nearShape(shape: Shape, feet: V, from: V, dir: V): Near | undefined {
	const o = sub(from, feet);
	let best: Near | undefined;
	shape.capsules.forEach((cap, capsule) => {
		const n = nearCapsule(cap, o, dir);
		if (!n) return;
		const point: V = [n[0][0] + feet[0], n[0][1] + feet[1], n[0][2] + feet[2]], v = sub(point, from), t = Math.hypot(v[0], v[1], v[2]);
		// On the body (angle 0), the capsule met first.
		if (best && (n[2] > best.angle || (n[2] === best.angle && t >= best.strike.t))) return;
		best = { angle: n[2], point, strike: { t, capsule, part: CAPSULES[capsule], along: n[1] } };
	});
	return best;
}

type P = { x: number; y: number; z: number };

/**
 * `nearShape` for a ray in scene space (x east, y up, z north) against a posed body standing on `feet`. The point
 * comes back in scene space. A facing left out turns the body to the ray's origin, as the room turns a walker.
 */
export function nearScene(o: P, d: P, feet: P, pose: { stance: Stance; facing?: number; lean?: number }, height: number): { angle: number; point: P; part: Part; distance: number } | undefined {
	const n = Math.hypot(d.x, d.y, d.z);
	const facing = pose.facing ?? Math.atan2(o.z - feet.z, o.x - feet.x);
	const near = nearShape(regions(pose.stance, height, facing, pose.lean), [feet.x, feet.z, feet.y], [o.x, o.z, o.y], [d.x / n, d.z / n, d.y / n]);
	return near && { angle: near.angle, point: { x: near.point[0], y: near.point[2], z: near.point[1] }, part: near.strike.part, distance: near.strike.t };
}
/**
 * A ray in scene space (x east, y up, z north) against a posed body standing on `feet`, short of `limit`
 * in the ray's own units. A facing left out turns the body to the ray's origin, as the room turns a walker.
 * A lean (ARMS-REQ-017) leans it as the room does.
 */
export function strikeScene(o: P, d: P, feet: P, pose: { stance: Stance; facing?: number; lean?: number }, height: number, limit: number): Strike | undefined {
	const n = Math.hypot(d.x, d.y, d.z);
	const facing = pose.facing ?? Math.atan2(o.z - feet.z, o.x - feet.x);
	const hit = meetShape(regions(pose.stance, height, facing, pose.lean), [feet.x, feet.z, feet.y], [o.x, o.z, o.y], [d.x / n, d.z / n, d.y / n], limit * n);
	return hit && { ...hit, t: hit.t / n };
}

/** The stance a traveller's mount gives, as the room reads it (`Stance::of`). */
export function stanceOf(mount: number, modes: { sneak: number; crawl: number; slide: number; roll?: number }): { stance: Stance; height: number } {
	if (mount === modes.crawl) return { stance: 'prone', height: 0.8 };
	if (mount === modes.sneak) return { stance: 'crouched', height: 1.3 };
	if (mount === modes.slide || mount === modes.roll) return { stance: 'crouched', height: 1.04 };
	return { stance: 'standing', height: 1.74 };
}
