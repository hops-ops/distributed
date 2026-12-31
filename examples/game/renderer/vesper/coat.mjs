// Jackets that hang. Each is cut in flat pieces as a tailor cuts one, with the ease a jacket of its
// kind has over the body, sewn, pulled over the shirt and left to hang from the shoulders (drape.mjs,
// hang.mjs). What is sewn on it is laid on that cloth afterwards (trucker.mjs, jackets.mjs).
import * as T from 'three';
import { cloth } from '/drape.mjs';
import { passes, seeded, lengthOf, bow, draw, full, uneven, pattern, figure, stand, posed, pose, STAND, carried, cleared, held, woven, ironed, opened, evened, normals, moved } from '/hang.mjs';
import { subset, smooth, mix } from '/patterns.mjs';
import { MeshoptSimplifier } from 'three/addons/libs/meshopt_simplifier.module.js';

const { cos, sin, abs, min, max, round, PI } = Math;
const V = (...v) => new T.Vector3(...v);

// Lengths of a cut in metres on the pattern, from the point where the shoulder meets the neck: x to
// the side, y up. Widths of a piece are from its middle.
export const cuts = {
	Kael: {
		1: { front: 0.272, back: 0.274, neck: 0.088, drop: 0.085, nape: 0.022, tip: [0.224, -0.036], pit: -0.268, scoop: 0.012, blade: 0.004, length: 0.79, waist: 0.205, skirt: [-0.53, 0.285], band: 0, lap: 0, closed: 0, slit: -0.57, placket: 0.026, stand: 0.014, rib: 0.026, sleeve: 0.235, biceps: 0.196, elbow: 0.19, wrist: 0.184, cuff: 0.182, deep: 0.03 },
		4: { front: 0.262, back: 0.266, neck: 0.088, drop: 0.095, nape: 0.022, tip: [0.224, -0.036], pit: -0.262, scoop: 0.012, blade: 0.004, length: 0.622, waist: 0.228, band: 0.049, lap: 0.012, open: [0.12, 0.095], take: [0.024, 0, -0.31, -0.42], zip: [0.158, 0.03, 0.183, 0.16], sleeve: 0.612, biceps: 0.2, elbow: 0.155, wrist: 0.114, cuff: 0.108, deep: 0.056, yoke: [-0.125, -0.105], collar: [0.031, 0.02], point: [0.068, -0.124] },
		5: { front: 0.288, back: 0.292, neck: 0.088, drop: 0.075, nape: 0.02, tip: [0.232, -0.04], pit: -0.278, scoop: 0.012, blade: 0.004, length: 0.656, waist: 0.23, band: 0.06, lap: 0, closed: 0, placket: 0, sleeve: 0.626, biceps: 0.206, elbow: 0.167, wrist: 0.132, cuff: 0.092, deep: 0.065, stand: 0.014 },
		3: { front: 0.285, back: 0.289, neck: 0.088, drop: 0.085, nape: 0.02, tip: [0.23, -0.038], pit: -0.275, scoop: 0.012, blade: 0.004, length: 0.656, waist: 0.227, band: 0.062, lap: 0, closed: -0.36, placket: 0.02, stand: 0.014, rib: 0.032, sleeve: 0.618, biceps: 0.203, elbow: 0.165, wrist: 0.13, cuff: 0.09, deep: 0.06, zip: [0.12, 0.045, 0.185, 0.165] },
		2: { front: 0.276, back: 0.278, neck: 0.088, drop: 0.27, vee: true, nape: 0.02, tip: [0.224, -0.036], pit: -0.265, scoop: 0.012, blade: 0.004, length: 0.644, waist: 0.236, band: 0.045, lap: 0, closed: 0, placket: 0.03, stand: 0.014, sleeve: 0.612, biceps: 0.196, elbow: 0.157, wrist: 0.118, cuff: 0.111, deep: 0.03, zip: [0.115, 0.045, 0.175, 0.165] },
		6: { front: 0.257, back: 0.26, neck: 0.088, drop: 0.24, vee: true, nape: 0.02, tip: [0.2, -0.032], pit: -0.282, scoop: 0.02, blade: 0.012, length: 0.612, waist: 0.222, band: 0.045, lap: 0, placket: 0.03, stand: 0.014, open: [0.13, 0.13], zip: [0.096, 0.04, 0.163, 0.125] }
	},
	Lyra: {
		1: { front: 0.257, back: 0.25, neck: 0.08, drop: 0.075, nape: 0.02, tip: [0.19, -0.032], pit: -0.246, scoop: 0.012, blade: 0.004, length: 0.735, waist: 0.19, skirt: [-0.44, 0.285], band: 0, lap: 0, closed: 0, slit: -0.5, placket: 0.026, stand: 0.014, rib: 0.024, sleeve: 0.218, biceps: 0.172, elbow: 0.167, wrist: 0.162, cuff: 0.16, deep: 0.03 },
		4: { front: 0.25, back: 0.244, neck: 0.08, drop: 0.085, nape: 0.02, tip: [0.19, -0.032], pit: -0.238, scoop: 0.012, blade: 0.004, length: 0.572, waist: 0.22, band: 0.046, lap: 0.012, open: [0.11, 0.078], take: [0.044, 0, -0.29, -0.39], zip: [0.151, 0.03, 0.175, 0.16], sleeve: 0.566, biceps: 0.175, elbow: 0.139, wrist: 0.103, cuff: 0.098, deep: 0.053, yoke: [-0.115, -0.095], collar: [0.029, 0.019], point: [0.062, -0.112] },
		5: { front: 0.27, back: 0.268, neck: 0.08, drop: 0.068, nape: 0.018, tip: [0.198, -0.036], pit: -0.255, scoop: 0.012, blade: 0.004, length: 0.612, waist: 0.217, band: 0.055, lap: 0, closed: 0, placket: 0, sleeve: 0.578, biceps: 0.181, elbow: 0.15, wrist: 0.119, cuff: 0.083, deep: 0.06, stand: 0.014 },
		3: { front: 0.268, back: 0.265, neck: 0.08, drop: 0.077, nape: 0.018, tip: [0.196, -0.034], pit: -0.252, scoop: 0.012, blade: 0.004, length: 0.625, waist: 0.213, band: 0.057, lap: 0, closed: -0.33, placket: 0.02, stand: 0.014, rib: 0.03, sleeve: 0.572, biceps: 0.178, elbow: 0.148, wrist: 0.117, cuff: 0.082, deep: 0.055, zip: [0.113, 0.045, 0.174, 0.165] },
		2: { front: 0.262, back: 0.257, neck: 0.08, drop: 0.25, vee: true, nape: 0.018, tip: [0.19, -0.032], pit: -0.242, scoop: 0.012, blade: 0.004, length: 0.595, waist: 0.222, band: 0.042, lap: 0, closed: 0, placket: 0.03, stand: 0.014, sleeve: 0.566, biceps: 0.172, elbow: 0.141, wrist: 0.107, cuff: 0.1, deep: 0.028, zip: [0.109, 0.045, 0.166, 0.165] },
		6: { front: 0.247, back: 0.24, neck: 0.08, drop: 0.22, vee: true, nape: 0.018, tip: [0.172, -0.028], pit: -0.256, scoop: 0.02, blade: 0.012, length: 0.575, waist: 0.218, band: 0.042, lap: 0, placket: 0.03, stand: 0.014, open: [0.125, 0.115], take: [0.05, 0, -0.29, -0.39], zip: [0.092, 0.04, 0.157, 0.125] }
	}
};

// A sleeve that fits an armhole `around` metres long. x runs round the arm from the seam behind
// it, y down from the shoulder.
function sleeve(c, around) {
	const cap = (high) => draw((t) => [(2 * t - 1) * c.biceps, -high * (1 - (0.5 + 0.5 * cos(PI * (2 * t - 1))) ** (t < 0.5 ? 0.86 : 0.98))]);
	let high = 0.02;
	for (let d = 0.1; d > 1e-5; d /= 2) if (lengthOf(cap(high + d)) < around * 1.012) high += d;
	const end = -c.sleeve,
		gathered = end + c.deep;
	const elbow = mix(-high, gathered, 0.42);
	const wide = widths(c, high, gathered, elbow);
	const inner = draw((t) => {
		const y = mix(-high, end, t);
		return [-wide(y), y];
	}, 400);
	return { cap: cap(high).reverse(), inner, cuff: full([-c.cuff, end], [c.cuff, end]), high, gathered, elbow, wide };
}
// How wide half a sleeve is at a height.
export const widths = (c, high, gathered, elbow) => (y) => {
	const upper = y > elbow ? mix(c.elbow, c.biceps, ((y - elbow) / (-high - elbow)) ** 1.15) : mix(c.wrist, c.elbow, ((y - gathered) / (elbow - gathered)) ** 0.8 || 0);
	return mix(c.cuff, upper, smooth((y - gathered + 0.004) / 0.022));
};

// Below a bust cloth falls straight, wide of the waist, unless the cut takes it in: each front by
// take[0] along its two seams, and every side by take[1], all of it from the height take[3] down
// and nothing above take[2].
const taken = ({ take }, y) => (take ? smooth((take[2] - y) / (take[2] - take[3])) : 0);
const waisted = (c, y) => (c.take ? c.take[1] * taken(c, y) * smooth((y + c.length - c.band) / 0.06) : 0);
const darted = (c, x, y) => (c.take ? (taken(c, y) * c.take[0] * bell((x - 0.092) / 0.03)) / 0.0752 : 0);
const bell = (t) => Math.exp(-t * t / 2);

// A jacket's pieces, sewn: two fronts, a back, two sleeves and the strip its collar stands on.
export function cut(c, place, random, step) {
	const { points, pieces, ties, seams, piece, at, sewn } = pattern(step, random);
	const mirror = (line) => line.map(([x, y]) => [-x, y]).reverse();
	const low = -c.length;
	// The waistband takes the cloth in, or the cut does, and a skirt widens from there.
	const [narrow, hem] = c.skirt ?? [low + c.band];
	const flank = (y) => (c.skirt ? mix(c.waist, hem, max(0, (narrow - y) / (narrow - low)) ** 0.6) : c.waist + 0.012 * smooth((y - narrow + 0.004) / 0.025));
	const side = (wide) => draw((t) => {
		const y = mix(low, c.pit, t);
		return [mix(flank(y), wide, smooth((y - narrow) / (c.pit - narrow))) - waisted(c, y), y];
	});
	const shoulder = full(c.tip, [c.neck, 0]);
	const hole = (wide, scoop) => bow([wide, c.pit], [wide - 0.045, c.pit + 0.002], [c.tip[0] - scoop, c.pit * 0.6], c.tip);
	const neckline = (drop, end) => bow([c.neck, 0], [c.neck - 0.006, -0.62 * drop], [0.62 * c.neck, -drop], [end, -drop]);
	// A lapel turns over along a line from the neck to where the fronts meet.
	const vee = (drop, end) => bow([c.neck, 0], [c.neck - 0.012, -0.3 * drop], [0.5 * c.neck + 0.5 * end, -0.72 * drop], [end, -drop]);
	// The fronts are open all the way down, or closed below some height, or above a slit.
	const shut = c.closed === undefined ? low : max(low, min(c.closed, -c.drop)),
		slit = c.slit ?? low;
	const front = {
		hem: full([-c.lap, low], [flank(low), low]),
		side: side(c.front),
		hole: hole(c.front, c.scoop),
		shoulder,
		neck: (c.vee ? vee : neckline)(c.drop, -c.lap),
		...(shut < -c.drop && { edge: full([-c.lap, -c.drop], [-c.lap, shut]) }),
		...(shut > low && { middle: full([-c.lap, shut], [-c.lap, slit]) }),
		...(c.slit && { slit: full([-c.lap, slit], [-c.lap, low]) })
	};
	const half = neckline(c.nape, 0);
	const back = { hem: full([-flank(low), low], [flank(low), low]), side: side(c.back), hole: hole(c.back, c.blade), shoulder, neck: [...half, ...mirror(half).slice(1)] };
	const arm = c.sleeve && sleeve(c, lengthOf(front.hole) + lengthOf(back.hole));
	const count = (line) => max(2, round(lengthOf(line) / step));
	const lines = (shape, s, tag, names) => {
		const out = names.map((key) => {
			const name = key === 'side' || key === 'shoulder' ? `${key} ${s}` : key === 'middle' ? key : `${tag} ${key} ${s}`;
			return { name, line: s > 0 ? shape[key] : mirror(shape[key]), n: count((key === 'side' ? front : shape)[key]), back: key === 'middle' && s < 0 };
		});
		return s > 0 ? out : out.reverse();
	};
	for (const s of [1, -1]) piece('front ' + s, lines(front, s, 'front', Object.keys(front)), place.trunk(1), false);
	const [right, left] = [-1, 1].map((s) => lines(back, s, 'back', ['side', 'hole', 'shoulder']));
	// The two pieces of a seam need as many points: a side of the back is as long as the front's.
	piece('back', [{ name: 'back hem 1', line: back.hem, n: count(back.hem) }, ...left, { name: 'back neck', line: back.neck, n: count(back.neck) }, ...right], place.trunk(-1), true);
	for (const s of c.sleeve ? [1, -1] : []) {
		const up = (tag) => (s > 0 ? seams.get(`${tag} hole 1`) : [...seams.get(`${tag} hole -1`)].reverse());
		const ring = [...up('front'), ...up('back').reverse().slice(1)];
		seams.set('cap ' + s, ring);
		const n = count(arm.inner);
		seams.set('inner ' + s, Array(n + 1).fill(-1));
		seams.get('inner ' + s)[0] = ring[0];
		// The front of the sleeve is on the side of the front.
		const flipped = s > 0;
		piece('sleeve ' + s, [
			{ name: 'cap ' + s, line: arm.cap, n: ring.length - 1 },
			{ name: 'inner ' + s, line: arm.inner, n },
			{ name: 'cuff ' + s, line: arm.cuff, n: count(arm.cuff) },
			{ name: 'inner ' + s, line: mirror(arm.inner), n, back: true }
		], place.sleeve(s, arm), flipped);
	}
	// The strip that the collar stands on goes from front edge to front edge round the neck.
	const run = (key) => seams.get(key);
	const ring = [...[...run('front neck 1')].reverse(), ...run('back neck').slice(1), ...[...run('front neck -1')].reverse().slice(1)];
	return { pieces, points, at, ties, seams, ring, sewn, neckline: 2 * lengthOf(front.neck) + lengthOf(back.neck), front, back, arm };
}

// Where the pieces wait round the resting body before the seams draw them in.
export function arrange(ctx, c) {
	const { joints, positions: p } = ctx;
	let summit = 0;
	for (let i = 0; i < p.length; i += 3) if (abs(p[i] - c.neck) < 0.012 && p[i + 1] < joints.neck.y + 0.09) summit = max(summit, p[i + 1]);
	const size = c.back / 0.272;
	const trunk = (way) => (x, y) => {
		const a = ((x / c.back) * PI) / 2,
			t = max(0, (y - c.pit) / (-0.05 - c.pit + 0.045 * smooth((c.neck + 0.02 - abs(x)) / 0.02)));
		const round = V(0.212 * size * sin(a), 0, 0.145 * size * cos(a));
		const deep = 0.175 * size * max(0, cos(a)) ** 0.55 * Math.sqrt(max(0, 1 - min(1, t) ** 2.4));
		const w = smooth(t / 0.35);
		return V(mix(round.x, x, w), summit + 0.024 + y, mix(0.02, -0.005, w) + way * mix(round.z, deep, w));
	};
	const sleeve = (s, { wide, high }) => {
		const [o, e, h] = ['arm', 'elbow', 'hand'].map((k) => joints[(s > 0 ? 'left_' : 'right_') + k]);
		const [upper, lower] = [e.clone().sub(o), h.clone().sub(e)];
		const long = upper.length();
		return (x, y) => {
			const far = -y - 0.03,
				q = smooth((far - long + 0.05) / 0.1);
			const d = upper.clone().normalize().lerp(lower.clone().normalize(), q).normalize();
			const middle = far < long ? o.clone().addScaledVector(upper, far / long) : e.clone().addScaledVector(lower, (far - long) / lower.length());
			const up = V(s, 1, 0).addScaledVector(d, -V(s, 1, 0).dot(d)).normalize(),
				ahead = d.clone().cross(up).multiplyScalar(s);
			if (ahead.z < 0) ahead.negate();
			const a = (x / wide(min(y, -high))) * PI,
				r = max(0.068, 1.3 * wide(min(y, -high)) / PI) * (y > -high ? 1.1 : 1);
			return middle.addScaledVector(up, r * cos(a)).addScaledVector(ahead, r * sin(a));
		};
	};
	return { trunk, sleeve };
}

// The cloth of a jacket in the numbers of the solver: kilograms on a square metre, newtons
// to a metre, newton metres.
export const DENIM = { density: 0.45, stretch: 1500, squash: 1, bend: 1.2e-5, sewn: 4 };
export const LEATHER = { density: 0.7, stretch: 2500, squash: 1, bend: 3.5e-5, sewn: 3 };
export const FLEECE = { density: 0.33, stretch: 700, squash: 1, bend: 1.2e-5, sewn: 4 };
// Lined, so it slides on what is under it.
export const WOOL = { density: 0.45, stretch: 1200, squash: 1, bend: 2e-5, sewn: 3, grip: 0 };
export const MELTON = { density: 0.5, stretch: 1200, squash: 1, bend: 2e-5, sewn: 3 };

// The strip a collar stands on. It is as long as the neckline below and shorter above, so it
// leans to the neck.
function collared({ pieces, points, ring, neckline }, spots, along, { stand: high = 0.03, lean = 0.07 }, step) {
	const rows = max(2, round(high / step)),
		strip = { id: 'stand', flat: [], faces: [], ids: [] };
	for (let j = 0; j <= rows; j++)
		for (let i = 0; i < ring.length; i++) {
			strip.flat.push([pieces.length + neckline * (along[i] - 0.5) * (1 - (lean * j) / rows), (high * j) / rows]);
			if (j) {
				const p = spots[i];
				strip.ids.push(points.length);
				points.push([V(p.x * (1 - (0.1 * j) / rows), p.y + (high * j) / rows, mix(p.z, 0, (0.1 * j) / rows))]);
			} else strip.ids.push(ring[i]);
			if (!i || !j) continue;
			const e = j * ring.length + i;
			strip.faces.push([e, e - 1, e - ring.length - 1], [e, e - ring.length - 1, e - ring.length]);
		}
	return strip;
}

export function hang(ctx, c, { garments, layers, step, fabric: made = DENIM }) {
	const random = seeded(11);
	const coat = cut(c, arrange(ctx, c), random, step);
	const { pieces, points, at, seams, ring, arm } = coat;
	// The arms would push an open front off the chest on their way up and down, and it
	// would hang wide of a narrow waist. So its edges are held together, neck to hem.
	const [left, right] = [1, -1].map((s) => seams.get('front edge ' + s));
	const chain = c.open ? left.map((i, k) => [i, right.at(-1 - k), mix(...c.open, k / (left.length - 1))]) : [];
	const spots = ring.map(at);
	const far = [0];
	for (let i = 1; i < ring.length; i++) far.push(far[i - 1] + spots[i].distanceTo(spots[i - 1]));
	const along = far.map((l) => l / far.at(-1));
	const strip = collared(coat, spots, along, c, step);
	const last = pieces.push(strip) - 1;
	const faces = pieces.flatMap((p) => p.faces.map((t) => t.map((i) => p.ids[i])));
	const flat = pieces.flatMap((p) => p.faces.flatMap((t) => t.map((i) => p.flat[i])));
	const broad = uneven(random, 0.07);
	// How far a point is from the zip of a pocket.
	const zipped = (x, y) => {
		const [a, b, u, v] = c.zip;
		const t = max(0, min(1, ((x - a) * (u - a) + (y - b) * (v - b)) / ((u - a) ** 2 + (v - b) ** 2)));
		return Math.hypot(x - mix(a, u, t), y - mix(b, v, t));
	};
	const low = -c.length;
	const fabric = cloth({
		position: points.flatMap((_, i) => at(i).toArray()),
		faces,
		flat: flat.flat(),
		seams: coat.sewn({ hole: 0.985, side: 0.99, inner: 0.985 }),
		ties: [...coat.ties, ...chain],
		ease: (x, y, u) => (1 + 0.012 * broad(x, y)) * (1 - (round(x) < 2 ? u * u * darted(c, abs(x - round(x)), y) : 0)),
		// Two layers and an interlining in the waistband, the cuffs, down the front edges and in the collar.
		stiff: (x, y) => {
			const piece = round(x),
				off = abs(x - piece);
			if (piece === last) return 10;
			if (piece > 2) return y < arm.gathered ? 4 : 1;
			if (y < low + c.band) return 4;
			if (piece < 2 && c.zip && zipped(off, y - low - c.band) < 0.013) return 15;
			return piece < 2 && off < (c.placket ?? 0.045) ? 4 : y > -0.12 ? 1.5 : 1;
		},
		random,
		...made
	});
	const body = figure(ctx, garments, layers, ctx.joints.left_hand.x + 0.04);
	let flesh;
	const move = (frames, way, options) => {
		for (let f = 1; f <= frames; f++) {
			const turns = way && way(smooth(f / frames));
			if (turns) flesh = posed(body, stand(ctx, pose(ctx, turns)), flesh);
			else if (flesh.last !== flesh.position) flesh = { ...flesh, last: flesh.position };
			fabric.frame(flesh, options);
		}
	};
	const margin = 0.0055;
	flesh = posed(body, stand(ctx, {}));
	move(60, null, { gravity: 0, drag: 20, fastest: 1.2, thick: 0, reach: 0.02, friction: 0, margin });
	move(25, null, { drag: 6, friction: 0.1, margin });
	// A sleeve goes with the arm in it and the body of the jacket with the trunk; the seam between
	// them goes with both.
	const limbs = new Set(ctx.skeleton.bones.flatMap((b, k) => (/_(arm|elbow|hand)/.test(b.name) ? [k] : [])));
	const parts = Array(points.length).fill('');
	for (const { id, ids } of pieces) for (const i of ids) parts[i] += id.startsWith('sleeve') ? 'arm' : 'trunk';
	const kind = Array.from({ length: body.at.length / 3 }, (_, j) => {
		let arm = 0;
		for (let k = 4 * j; k < 4 * j + 4; k++) if (limbs.has(body.bone[k])) arm += body.weight[k];
		return arm > 0.5 ? 'arm' : 'trunk';
	});
	const near = (i, j) => parts[i].includes(kind[j]);
	const grip = held(fabric.x, faces, body, near, passes(0.035, step));
	const { grip: rub = 1 } = made;
	const worn = { friction: 0.45 * rub, margin, steps: 14, thick: 0.007, reach: 0.02 };
	const LIFT = { down: -0.5, up: 0.2, back: 0.12, bend: 1.3 };
	move(30, (t) => ({ down: LIFT.down * t, up: LIFT.up * t, back: LIFT.back * t, bend: LIFT.bend * t }), worn);
	move(60, (t) => ({ down: mix(LIFT.down, STAND.down, t), twist: STAND.twist * t, up: LIFT.up * (1 - t), back: LIFT.back * (1 - t), bend: LIFT.bend * (1 - t) }), worn);
	const settled = { ...worn, friction: 0.25 * rub };
	// The arms lift a skirt onto the seat, and there it stays until it is pulled down.
	if (c.skirt) move(50, null, { ...settled, gravity: 35 });
	move(60, null, settled);
	move(40, null, { ...settled, drag: 10 });

	const links = woven(faces, flat);
	const looped = (line) => [line.at(-1), ...line, line[0]];
	const line = (key) => seams.get(key);
	const hem = [...line('front hem 1'), ...[...line('back hem 1')].reverse().slice(1), ...line('front hem -1').slice(1)];
	const edges = [
		hem,
		strip.ids.slice(-ring.length),
		ring,
		...['front edge', 'front slit', 'side', 'shoulder', 'inner'].flatMap((key) => [line(key + ' 1'), line(key + ' -1')]),
		line('middle'),
		...['cuff', 'cap'].flatMap((key) => [1, -1].flatMap((s) => (arm ? [looped(line(`${key} ${s}`).slice(1))] : [])))
	].filter(Boolean);
	const even = (bumps) => evened(opened(ironed(fabric.x, links, passes(bumps, step)), faces, links), edges, [], links, passes(0.02, step));
	const raised = (share) => {
		const bones = stand(ctx, pose(ctx, { ...STAND, ahead: share }));
		return { share, bones, flesh: posed(body, bones) };
	};
	const [down, up] = [{ ...raised(0), share: 1 }, raised(1)];
	const home = (x, { bones }) => carried(x, grip, bones, true);
	const room = () => margin - 0.001;
	const still = home(even(0.012), down);
	const rest = cleared(still, still, links, grip, near, [down], room);
	// An arm that rises slides through an armhole that no sleeve holds on it.
	const slid = c.sleeve ? worn : { ...worn, friction: 0.05 };
	move(60, (t) => ({ ...STAND, ahead: t }), slid);
	move(40, null, slid);
	move(20, null, { ...slid, drag: 10 });
	const ahead = cleared(rest, home(even(0.014), up), links, grip, near, [...[0.2, 0.35, 0.5, 0.65, 0.8].map(raised), up], room);
	const shapes = [
		[rest, down.bones],
		[ahead, up.bones]
	].map(([x, bones]) => {
		const at = carried(x, grip, bones);
		return { x: at, n: normals(at, faces), bones };
	});
	return { ...coat, cut: c, step, faces, grip, shapes, strip, along, turn: (2 * seams.get('front neck 1').length) / ring.length, strain: fabric.strain() };
}

// A jacket as the parts sewn on it see it: `on(piece, x, y)` is the place on its cloth where a point
// of the pattern hangs, with the way the cloth faces there, in both shapes, and `from`, the threads
// it lies between. Past the edge of a piece the cloth runs straight on.
export function laid({ pieces, shapes, step }) {
	const wide = 2 * step;
	const index = new Map(
		pieces.map((p, k) => {
			const cells = new Map();
			p.faces.forEach((t, f) => {
				const [xs, ys] = [0, 1].map((e) => t.map((i) => p.flat[i][e] - (e ? 0 : k)));
				for (let a = Math.floor(min(...xs) / wide); a <= Math.floor(max(...xs) / wide); a++)
					for (let b = Math.floor(min(...ys) / wide); b <= Math.floor(max(...ys) / wide); b++) {
						const key = a + ',' + b;
						(cells.get(key) ?? cells.set(key, []).get(key)).push(f);
					}
			});
			return [p.id, { p, k, cells }];
		})
	);
	return (piece, x, y) => {
		const { p, k, cells } = index.get(piece);
		const [a, b] = [Math.floor(x / wide), Math.floor(y / wide)];
		let best,
			least = -Infinity;
		for (let reach = 0; reach < 6 && least < -1e-6 && !(best && reach > 2); reach++)
			for (let i = a - reach; i <= a + reach; i++)
				for (let j = b - reach; j <= b + reach; j++) {
					if (max(abs(i - a), abs(j - b)) !== reach) continue;
					for (const f of cells.get(i + ',' + j) ?? []) {
						const [q, r, s] = p.faces[f].map((i) => p.flat[i]);
						const area = (r[0] - q[0]) * (s[1] - q[1]) - (s[0] - q[0]) * (r[1] - q[1]);
						const u = ((x + k - q[0]) * (s[1] - q[1]) - (s[0] - q[0]) * (y - q[1])) / area,
							v = ((r[0] - q[0]) * (y - q[1]) - (x + k - q[0]) * (r[1] - q[1])) / area;
						const inside = min(u, v, 1 - u - v);
						if (inside > least) [best, least] = [p.faces[f].map((i, e) => [p.ids[i], [1 - u - v, u, v][e]]), inside];
					}
				}
		if (!best) throw Error(`${piece} has no cloth at ${x}, ${y}`);
		const [q, n, m, off] = [V(), V(), V(), V()];
		return {
			from: best,
			shapes: shapes.map(({ x, n: facing }) => {
				q.set(0, 0, 0);
				n.set(0, 0, 0);
				for (const [i, w] of best) {
					q.addScaledVector(m.fromArray(x, 3 * i), w);
					n.addScaledVector(m.fromArray(facing, 3 * i), w);
				}
				// Round the flat triangle as its normals ask: Phong tessellation.
				const at = q.clone();
				for (const [i, w] of best) {
					const depth = off.fromArray(x, 3 * i).sub(q).dot(m.fromArray(facing, 3 * i));
					at.addScaledVector(m, 0.6 * w * depth);
				}
				return { at, out: n.clone().normalize() };
			})
		};
	};
}

// The neckline that a collar is sewn to, `w` of the way round from the left edge.
export const necked = ({ shapes, along, ring }) => (w) => {
	let i = 1;
	while (i < along.length - 1 && along[i] < w) i++;
	const t = (w - along[i - 1]) / (along[i] - along[i - 1]);
	const from = [
		[ring[i - 1], 1 - t],
		[ring[i], t]
	];
	const mean = (x) => from.reduce((sum, [k, share]) => sum.addScaledVector(V().fromArray(x, 3 * k), share), V());
	return { from, shapes: shapes.map(({ x, n }) => ({ at: mean(x), out: mean(n).normalize() })) };
};

// How much of a point at x the shape key of one arm moves: the two keys share the middle.
const sided = (x, side) => smooth(0.5 + (side * x) / 0.12);

// A part of the jacket for the game, made of `spots`: points of both shapes and the threads they
// go with. Its shape is that of the standing figure carried back to the rest pose; two shape
// keys lift the left arm and the right.
export function bound(ctx, coat, { name, material, spots, index, trim = [], color, extra = {}, triangles }) {
	const g = new T.BufferGeometry();
	g.setIndex([...index, ...trim]);
	const float = (key, size, values) => g.setAttribute(key, new T.Float32BufferAttribute(values, size));
	const grips = spots.map(({ from }) => {
		const all = new Map();
		for (const [i, w] of from) for (const [k, share] of coat.grip[i]) all.set(k, (all.get(k) ?? 0) + w * share);
		const four = [...all].filter(([, w]) => w > 0).sort((a, b) => b[1] - a[1]).slice(0, 4);
		// In steps of a byte, for the download. The shapes below are made with these.
		const sum = four.reduce((s, [, w]) => s + w, 0);
		const bytes = four.map(([, w]) => round((255 * w) / sum));
		bytes[0] += 255 - bytes.reduce((a, b) => a + b);
		return four.map(([k], i) => [k, bytes[i] / 255]).filter(([, w]) => w);
	});
	const back = new T.Matrix4();
	const [hung, lifted] = coat.shapes.map(({ bones }, k) => {
		float('position', 3, spots.flatMap(({ shapes }) => shapes[k].toArray()));
		g.computeVertexNormals();
		return spots.map(({ shapes }, i) => {
			moved(grips[i], bones, back).invert();
			return { at: shapes[k].clone().applyMatrix4(back), normal: V().fromBufferAttribute(g.attributes.normal, i).transformDirection(back) };
		});
	});
	float('position', 3, hung.flatMap(({ at }) => at.toArray()));
	float('normal', 3, hung.flatMap(({ normal }) => normal.toArray()));
	float('color', 3, color.flatMap((c) => c.toArray()));
	for (const [key, value] of Object.entries(extra)) g.setAttribute(key, value);
	g.setAttribute('skinIndex', new T.Uint16BufferAttribute(grips.flatMap((four) => [0, 1, 2, 3].map((k) => four[k]?.[0] ?? 0)), 4));
	float('skinWeight', 4, grips.flatMap((four) => [0, 1, 2, 3].map((k) => four[k]?.[1] ?? 0)));
	// Neither arm pulls at the other half of the jacket.
	g.morphTargetsRelative = true;
	for (const key of ['at', 'normal'])
		g.morphAttributes[key === 'at' ? 'position' : 'normal'] = [1, -1].map((s) => {
			const moves = spots.flatMap((_, i) => {
				const share = sided(hung[i].at.x, s);
				return lifted[i][key].clone().sub(hung[i][key]).multiplyScalar(share).toArray();
			});
			return Object.assign(new T.Float32BufferAttribute(moves, 3), { name: s > 0 ? 'Left arm' : 'Right arm' });
		});
	const part = new T.Mesh(triangles ? thin(g, triangles, trim) : g, material);
	part.name = name;
	// It lies on the figure that fitRest makes, not on the one it starts from.
	part.userData.fitted = true;
	ctx.bind(part);
	return part;
}

// Drop the triangles that a flat piece of cloth does not need. Folds, laps
// and the distance to a seam have to survive it, in both shapes. The last of them, the
// `trim`, stay as they are: a cord is too thin to lose any.
export function thin(g, triangles, trim = []) {
	const { position, normal, seam, uv } = g.attributes;
	const lifted = g.morphAttributes.normal;
	const features = new Float32Array(9 * position.count);
	for (let i = 0; i < position.count; i++)
		features.set([normal.getX(i), normal.getY(i), normal.getZ(i), seam.getX(i), uv.getX(i), uv.getY(i), ...[0, 1, 2].map((k) => normal.getComponent(i, k) + lifted[0].getComponent(i, k) + lifted[1].getComponent(i, k))], 9 * i);
	const panels = g.index.array.slice(0, g.index.count - trim.length);
	const [indices] = MeshoptSimplifier.simplifyWithAttributes(panels, position.array, 3, features, 9, [0.014, 0.014, 0.014, 1.5, 0.008, 0.008, 0.006, 0.006, 0.006], null, min(panels.length, 3 * triangles - trim.length), 0.02, ['LockBorder', 'RegularizeLight']);
	return creased(subset(g, [...indices, ...trim]));
}

// Where cloth turns round an edge the thinned triangles of its outside end at points that face the
// other way, and would be black. Such a triangle gets points of its own that face as it does.
function creased(g) {
	const { index, morphAttributes } = g,
		{ position, normal } = g.attributes;
	const moves = morphAttributes.position;
	const at = (i, lifted) => moves.reduce((p, move) => (lifted ? p.add(V().fromBufferAttribute(move, i)) : p), V().fromBufferAttribute(position, i));
	const own = new Map();
	for (let i = 0; i < index.count; i += 3) {
		const t = [0, 1, 2].map((k) => index.getX(i + k));
		const [rest, lifted] = [false, true].map((up) => {
			const [a, b, c] = t.map((j) => at(j, up));
			return b.sub(a).cross(c.sub(a));
		});
		if (rest.length() < 1.6e-5) continue;
		for (const [k, j] of t.entries()) {
			if (V().fromBufferAttribute(normal, j).dot(rest) > 0.2 * rest.length()) continue;
			if (!own.has(j)) own.set(j, { corners: [], rest: V(), lifted: V() });
			const point = own.get(j);
			point.corners.push(i + k);
			point.rest.add(rest);
			point.lifted.add(lifted);
		}
	}
	const added = [...own];
	const more = (attribute) => {
		const { array, itemSize, normalized, count } = attribute;
		const out = new array.constructor(array.length + itemSize * added.length);
		out.set(array);
		added.forEach(([j], n) => out.set(array.slice(itemSize * j, itemSize * (j + 1)), itemSize * (count + n)));
		return Object.assign(new T.BufferAttribute(out, itemSize, normalized), { name: attribute.name });
	};
	const first = position.count;
	for (const [key, attribute] of Object.entries(g.attributes)) g.setAttribute(key, more(attribute));
	for (const key of ['position', 'normal']) morphAttributes[key] = morphAttributes[key].map(more);
	added.forEach(([j, { corners, rest, lifted }], n) => {
		for (const corner of corners) index.setX(corner, first + n);
		rest.normalize();
		g.attributes.normal.setXYZ(first + n, ...rest);
		lifted.normalize().sub(rest);
		morphAttributes.normal.forEach((turn, k) => turn.setXYZ(first + n, ...lifted.clone().multiplyScalar(sided(position.getX(j), k ? -1 : 1))));
	});
	return g;
}
