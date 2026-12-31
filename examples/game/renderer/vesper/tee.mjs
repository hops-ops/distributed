// The T-shirt, made the way one is made: a front, a back, two sleeves and a
// ribbed band are cut flat, sewn together, pulled over the body and left to
// hang (drape.mjs, hang.mjs).
import * as T from 'three';
import { cloth } from '/drape.mjs';
import { passes, seeded, lengthOf, bow, draw, full, uneven, pattern, figure, stand, posed, pose, STAND, moved, carried, cleared, held, woven, ironed, opened, evened, normals, fit } from '/hang.mjs';
import { restShape } from '/proportions.mjs';
import { subset, smooth, bell, mix } from '/patterns.mjs';
import { MeshoptSimplifier } from 'three/addons/libs/meshopt_simplifier.module.js';

const { sin, cos, abs, min, max, hypot, PI, round } = Math;
const V = (...v) => new T.Vector3(...v);

// The shirt is sewn and hung twice, on finer threads and on coarser ones: `step` is how far
// apart they are, in metres, and `triangles` how many are left to draw the cloth with. A fold
// needs some six threads across. The fitting room sees the narrow ones, and the pit does
// not, where two dozen people wear it at once.
export const GRAINS = {
	fine: { step: 0.006, triangles: 24000 },
	coarse: { step: 0.0125, triangles: 8600 }
};
// Lengths of the cut in metres on the pattern, from the point where the
// shoulder meets the neck: x to the side, y up. A plain T-shirt is cut flatter than
// its wearer: `tip`, where the seam of the shoulder ends, is a finger's width past the
// body's own shoulder point, and less far down than the shoulders slope. The front is
// as wide there as at the shoulder (`scoop` takes from it), and the cap of the wide
// sleeve is low. So what is too much stands in a fold from the shoulder down beside the
// armhole, and the sleeve drops from an edge. `worn` is how much wider wear has made
// the cloth (see below). With more of it folds stand on the chest like slashes.
export const cuts = {
	Kael: { chest: 0.286, neck: 0.098, drop: 0.128, nape: 0.028, tip: [0.234, -0.022], pit: -0.272, scoop: -0.02, length: 0.655, sleeve: 0.225, biceps: 0.243, hem: 0.17, worn: 0.112 },
	Lyra: { chest: 0.258, neck: 0.09, drop: 0.102, nape: 0.026, tip: [0.205, -0.02], pit: -0.245, scoop: -0.02, length: 0.61, sleeve: 0.2, biceps: 0.215, hem: 0.148, worn: 0.08 }
};
const BAND = 0.019;

// The four pieces and the band, sewn. Each piece keeps its own flat corners;
// points on a seam are one.
export function cut(name, place, random, step) {
	const c = cuts[name];
	const { points, pieces, ties, seams, piece, at, sewn: threads } = pattern(step, random);
	const mirror = (line) => line.map(([x, y]) => [-x, y]).reverse();
	const low = [c.chest - 0.004, -c.length];
	const hem = full([-low[0], low[1]], low);
	const side = full(low, [c.chest, c.pit]);
	const shoulder = full(c.tip, [c.neck, 0]);
	const body = (drop, scoop) => {
		const hole = bow([c.chest, c.pit], [c.chest - 0.045, c.pit + 0.002], [c.tip[0] - scoop, c.pit * 0.62], c.tip);
		const half = bow([c.neck, 0], [c.neck - 0.006, -0.62 * drop], [0.62 * c.neck, -drop], [0, -drop]);
		return { hem, side, hole, shoulder, neckline: [...half, ...mirror(half).slice(1)] };
	};
	const front = body(c.drop, c.scoop),
		back = body(c.nape, 0.022);
	const around = lengthOf(front.hole) + lengthOf(back.hole);
	// The cap of the sleeve is as long as the hole it goes into: that sets how high it is.
	const cap = (high) =>
		draw((t) => {
			const s = 2 * t - 1;
			return [s * c.biceps, -high * (1 - (0.5 + 0.5 * cos(PI * s)) ** (s < 0 ? 0.92 : 1.08))];
		});
	let high = 0.02;
	for (let d = 0.1; d > 1e-5; d /= 2) if (lengthOf(cap(high + d)) < around * 1.005) high += d;
	const arm = {
		cap: cap(high).reverse(),
		inner: full([-c.biceps, -high], [-c.hem, -c.sleeve]),
		cuff: full([-c.hem, -c.sleeve], [c.hem, -c.sleeve])
	};
	const count = (line) => max(2, round(lengthOf(line) / step));
	const n = {
		hem: count(hem),
		side: count(side),
		hole: count(front.hole),
		behind: count(back.hole),
		shoulder: count(shoulder),
		neck: count(front.neckline),
		nape: count(back.neckline),
		inner: count(arm.inner),
		cuff: count(arm.cuff)
	};
	const trunk = (shape, holes, neck, where, flip, tag) =>
		piece(
			tag,
			[
				{ name: tag + ' hem', line: shape.hem, n: n.hem },
				{ name: 'side 1', line: shape.side, n: n.side },
				{ name: tag + ' hole 1', line: shape.hole, n: holes },
				{ name: 'shoulder 1', line: shape.shoulder, n: n.shoulder },
				{ name: tag + ' neck', line: shape.neckline, n: neck },
				{ name: 'shoulder -1', line: mirror(shape.shoulder), n: n.shoulder },
				{ name: tag + ' hole -1', line: mirror(shape.hole), n: holes },
				{ name: 'side -1', line: mirror(shape.side), n: n.side }
			],
			where,
			flip
		);
	trunk(front, n.hole, n.neck, place.trunk(1, c), false, 'front');
	trunk(back, n.behind, n.nape, place.trunk(-1, c), true, 'back');
	// Round the hole of an arm: up the front to the shoulder, down the back.
	for (const s of [1, -1]) {
		const up = (tag) => (s > 0 ? seams.get(`${tag} hole 1`) : [...seams.get(`${tag} hole -1`)].reverse());
		const ring = [...up('front'), ...up('back').reverse().slice(1)];
		seams.set('cap ' + s, ring);
		seams.set('inner ' + s, Array(n.inner + 1).fill(-1));
		// The two ends of the cap are one point under the arm.
		seams.get('inner ' + s)[0] = ring[0];
		piece(
			'sleeve ' + s,
			[
				{ name: 'cap ' + s, line: arm.cap, n: ring.length - 1 },
				{ name: 'inner ' + s, line: arm.inner, n: n.inner },
				{ name: 'cuff ' + s, line: arm.cuff, n: n.cuff },
				{ name: 'inner ' + s, line: mirror(arm.inner), n: n.inner, back: true }
			],
			place.sleeve(s, c, high),
			s > 0
		);
	}
	// Where each is joined to another piece, and where to the band.
	const along = (p, wanted) => p.sides.filter(([name]) => wanted(name)).map(([, line]) => line);
	for (const p of pieces) Object.assign(p, { joined: along(p, (name) => !/hem|cuff|neck/.test(name)), collar: along(p, (name) => /neck/.test(name)) });
	// The band: a straight strip, shorter than the neckline it is sewn to.
	const ring = [...seams.get('front neck').slice(0, -1), ...[...seams.get('back neck')].reverse().slice(0, -1)];
	const wide = lengthOf(front.neckline) + lengthOf(back.neckline);
	const rows = 4,
		band = { id: 'band', flat: [], faces: [], ids: [] };
	for (let j = 0; j <= rows; j++)
		for (let i = 0; i <= ring.length; i++) {
			const k = i % ring.length;
			band.flat.push([4 + 0.84 * wide * (0.5 - i / ring.length), (BAND * j) / rows]);
			if (!j) band.ids.push(ring[k]);
			else if (i === ring.length) band.ids.push(band.ids.at(-ring.length));
			else {
				const p = at(ring[k]);
				band.ids.push(points.length);
				points.push([V(p.x * (1 - 0.06 * j), p.y + 0.004 * j, mix(p.z, 0.01, 0.06 * j))]);
			}
			if (i && j) {
				const e = j * (ring.length + 1) + i;
				band.faces.push([e, e - ring.length - 2, e - 1], [e, e - ring.length - 1, e - ring.length - 2]);
			}
		}
	pieces.push(band);
	const sewn = threads({ hole: 0.96, shoulder: 0.965, side: 0.985, inner: 0.985, neck: 0.95 });
	// A rib is knitted narrower than it is worn, so the band pulls itself straight
	// over the hollows beside the neck.
	const rib = (a, b) => sewn.set(min(a, b) * points.length + max(a, b), 0.92);
	for (let k = 1; k < band.ids.length; k++) if (k % (ring.length + 1)) rib(band.ids[k - 1], band.ids[k]);
	return { pieces, position: points.flatMap((_, i) => at(i).toArray()), sewn, seams, ties, high, ring };
}

// Where the pieces wait around the resting body before the seams draw them in.
export function arrange(ctx, name) {
	const { joints, positions: p } = ctx;
	const top = (x) => {
		let y = 0;
		for (let i = 0; i < p.length; i += 3) if (abs(p[i] - x) < 0.012 && p[i + 1] < joints.neck.y + 0.09) y = max(y, p[i + 1]);
		return y;
	};
	const c = cuts[name];
	const summit = top(c.neck);
	const size = c.chest / 0.272;
	const trunk = (way) => (x, y) => {
		const a = ((x / c.chest) * PI) / 2,
			t = max(0, (y - c.pit) / (-0.05 - c.pit + 0.045 * smooth((c.neck + 0.02 - abs(x)) / 0.02)));
		const round = V(0.212 * size * sin(a), 0, 0.138 * size * cos(a));
		const deep = 0.17 * size * cos(a) ** 0.55 * Math.sqrt(max(0, 1 - min(1, t) ** 2.4));
		const w = smooth(t / 0.35);
		return V(mix(round.x, x, w), summit + 0.022 + y, mix(0.02, -0.005, w) + way * mix(round.z, deep, w));
	};
	const sleeve = (s, c, high) => {
		const o = joints[s > 0 ? 'left_arm' : 'right_arm'],
			d = joints[s > 0 ? 'left_elbow' : 'right_elbow'].clone().sub(o).normalize();
		const up = V(s, 1, 0).addScaledVector(d, -V(s, 1, 0).dot(d)).normalize(),
			ahead = V(0, 0, 1).addScaledVector(d, -d.z).normalize();
		return (x, y) => {
			const a = (x / c.biceps) * PI;
			const r = 0.092 * size;
			return o.clone().addScaledVector(d, -y - 0.03).addScaledVector(up, r * cos(a)).addScaledVector(ahead, r * sin(a) * 1.1);
		};
	};
	return { trunk, sleeve, summit };
}

// Arms and shoulders stretch a worn jersey, and it stays wider there than it was
// cut: across the lines from each shoulder to the breastbone, and round the
// sleeves. The slack hangs in soft folds along those lines.
function worn(much, x, y, u, v) {
	const piece = round(x),
		at = x - piece,
		s = Math.sign(at);
	if (piece > 1) return 0.4 * much * u * u;
	return (piece ? 0.4 : 1) * much * bell((abs(at) - 0.1) / 0.08) * bell((y + 0.13) / 0.11) * (0.8 * u - 0.6 * s * v) ** 2;
}

// Sew the shirt on the figure and let it hang. A shirt has its folds from the
// movements before: the arms go up and the shoulders back, and when they come
// down again, friction leaves the slack on the chest and under the arms.
export function hang(ctx, name, garments, grain) {
	const { step } = grain;
	const random = seeded(7);
	const shirt = cut(name, arrange(ctx, name), random, step);
	const faces = shirt.pieces.flatMap((p) => p.faces.map((t) => t.map((i) => p.ids[i])));
	const [broad, fine] = [uneven(random, 0.05), uneven(random, 0.026)];
	const flat = shirt.pieces.flatMap((p) => p.faces.flatMap((t) => t.map((i) => p.flat[i])));
	const links = woven(faces, flat);
	const fabric = cloth({
		position: shirt.position,
		faces,
		flat: flat.flat(),
		seams: shirt.sewn,
		ties: shirt.ties,
		// Washing shrinks a jersey unevenly, and wear widens it.
		ease: (x, y, u, v) => 1 + 0.04 * (broad(x, y) + 0.5 * fine(x, y)) + worn(cuts[name].worn, x, y, u, v) * (1 + 1.5 * broad(x + 0.3, y)),
		random
	});
	const body = figure(ctx, garments);
	let flesh;
	const move = (frames, at, options) => {
		for (let f = 1; f <= frames; f++) {
			const turns = at && at(smooth(f / frames));
			// A body that rests is the same from frame to frame.
			if (turns) flesh = posed(body, stand(ctx, pose(ctx, turns)), flesh);
			else if (flesh.last !== flesh.position) flesh = { ...flesh, last: flesh.position };
			fabric.frame(flesh, options);
		}
	};
	flesh = posed(body, stand(ctx, {}));
	move(50, null, { gravity: 0, drag: 20, fastest: 1.2, thick: 0, reach: 0.02, friction: 0 });
	move(25, null, { drag: 6, friction: 0.1 });
	const limbs = new Set(ctx.skeleton.bones.flatMap((b, k) => (/_(arm|elbow|hand)/.test(b.name) ? [k] : [])));
	const parts = Array(shirt.position.length / 3).fill('');
	for (const { id, ids } of shirt.pieces) for (const i of ids) parts[i] += id.startsWith('sleeve') ? 'arm' : 'trunk';
	// A sleeve hangs next to the ribs but goes with the arm, and the side of the shirt
	// the other way round. The seam between them goes with both.
	const kind = Array.from({ length: body.at.length / 3 }, (_, j) => {
		let arm = 0;
		for (let k = 4 * j; k < 4 * j + 4; k++) if (limbs.has(body.bone[k])) arm += body.weight[k];
		return arm > 0.5 ? 'arm' : 'trunk';
	});
	const near = (i, j) => parts[i].includes(kind[j]);
	const grip = held(fabric.x, faces, body, near, passes(0.028, step));
	const LIFT = { down: -0.6, up: 0.22, back: 0.15 };
	move(25, (t) => ({ down: LIFT.down * t, up: LIFT.up * t, back: LIFT.back * t }), { friction: 0.7 });
	move(60, (t) => ({ down: mix(LIFT.down, STAND.down, t), twist: STAND.twist * t, up: LIFT.up * (1 - t), back: LIFT.back * (1 - t) }), { steps: 12, friction: 0.7 });
	// Let go of what else it holds: a shirt that is worn does not keep a pleat on the back.
	move(50, null, { steps: 12, friction: 0.25 });
	move(30, null, { steps: 12, friction: 0.25, drag: 10 });
	const band = shirt.pieces.at(-1).ids,
		wide = shirt.ring.length + 1;
	// Each from end to end, and one that goes round a point further.
	const looped = (line) => [line.at(-1), ...line, line[0]];
	const edges = [
		looped([...shirt.seams.get('front hem'), ...[...shirt.seams.get('back hem')].reverse().slice(1, -1)]),
		...[1, -1].flatMap((s) => ['cuff ', 'cap '].map((line) => looped(shirt.seams.get(line + s).slice(1)))),
		...[1, -1].flatMap((s) => ['shoulder ', 'side ', 'inner '].map((line) => shirt.seams.get(line + s)))
	];
	const rings = [0, 1, 2, 3, 4].map((row) => band.slice(row * wide, (row + 1) * wide - 1));
	const even = (bumps) => evened(opened(ironed(fabric.x, links, passes(bumps, step)), faces, links), edges, rings, links, passes(0.02, step));
	const at = (share) => {
		const bones = stand(ctx, pose(ctx, { ...STAND, ahead: share }));
		return { share, bones, flesh: posed(body, bones) };
	};
	const [low, high] = [{ ...at(0), share: 1 }, at(1)];
	const home = (x, { bones }) => carried(x, grip, bones, true);
	const still = home(even(0.013), low);
	// The game's arms take other ways up than this one, some millimetres off it: leave them
	// room, but not on top, where it would lift the shoulders.
	const room = (p, out) => 0.0025 + 0.0045 * smooth((abs(p.x) - 0.1) / 0.06) * smooth(1 - 2.5 * (out.x * Math.sign(p.x) + out.y));
	const rest = cleared(still, still, links, grip, near, [low], room);
	// Lifted, it keeps some distance: the way there must stay clear of the arm.
	const cling = { steps: 12, friction: 0.4, margin: 0.005 };
	move(60, (t) => ({ ...STAND, ahead: t }), cling);
	move(40, null, cling);
	move(20, null, { ...cling, drag: 10 });
	const up = cleared(rest, home(even(0.017), high), links, grip, near, [...[0.2, 0.35, 0.5, 0.65, 0.8].map(at), high], room);
	const [hung, lifted] = [carried(rest, grip, low.bones), carried(up, grip, high.bones)];
	return { ...shirt, grain, faces, grip, hung, lifted, strain: fabric.strain() };
}

// Turn the hanging cloth into what the game draws. A point of it lies among
// three points of the drape, `out` metres off the cloth, facing `tilt` radians
// from the outside of the cloth towards `along`, another place on it.
function finish(shirt, name) {
	const c = cuts[name];
	// From across the pit nobody sees how a hem turns in.
	const fine = shirt.grain.step < 0.01;
	const points = [],
		faces = [];
	const put = (from, uv, seam, { out = 0, tilt = 0, along = null } = {}) => points.push({ from, uv, seam, out, tilt, along }) - 1;
	const far = ([x, y], lines) => {
		let least = Infinity;
		for (const line of lines)
			for (let i = 1; i < line.length; i++) {
				const [[a, b], [u, v]] = [line[i - 1], line[i]];
				const t = min(1, max(0, ((x - a) * (u - a) + (y - b) * (v - b)) / ((u - a) ** 2 + (v - b) ** 2)));
				least = min(least, hypot(a + t * (u - a) - x, b + t * (v - b) - y));
			}
		return least;
	};
	// How far up from the hem or the cuff a height on the pattern is.
	const floor = (id) => (id.startsWith('sleeve') ? c.sleeve : c.length);
	// Next to a seam: how far it is to the band, or one minus how far to another
	// piece. Neither passes through the other's zero on its way.
	const beside = (p, at) => {
		const [collar, joined] = [far(at, p.collar), far(at, p.joined)];
		return collar < joined ? min(collar, 0.06) : 1 - min(joined, 0.06);
	};
	const band = shirt.pieces.at(-1);
	// Round a sleeve the ends of both pieces lie under the edge of the body, three layers
	// that hold it up. So the sleeve starts a step lower, also where the shoulder ends.
	const holes = [1, -1].map((s) => shirt.seams.get('cap ' + s));
	const high = new Set(fine ? holes.flat() : []);
	const lap = { out: 0.0008 };
	for (const p of shirt.pieces.slice(0, -1)) {
		const own = p.flat.map((at, i) => put([[p.ids[i], 1]], [at[0], at[1] + floor(p.id)], beside(p, at), !p.id.startsWith('sleeve') && high.has(p.ids[i]) ? lap : {}));
		// Next to a corner an edge may cross from one seam to another, and would be
		// seam all the way. Put a point in the middle of it.
		const sides = new Map();
		const key = (i, j) => min(i, j) * own.length + max(i, j);
		for (const t of p.faces) t.forEach((i, k) => sides.set(key(i, t[(k + 1) % 3]), (sides.get(key(i, t[(k + 1) % 3])) ?? 0) + 1));
		const middles = new Map();
		const middle = (i, j) => {
			if (!middles.has(key(i, j))) {
				const at = [0, 1].map((k) => (p.flat[i][k] + p.flat[j][k]) / 2);
				const half = [i, j].map((q) => [p.ids[q], 0.5]);
				middles.set(key(i, j), put(half, [at[0], at[1] + floor(p.id)], beside(p, at)));
			}
			return middles.get(key(i, j));
		};
		for (const t of p.faces) {
			const k = t.findIndex((i, k) => sides.get(key(i, t[(k + 1) % 3])) === 2 && [i, t[(k + 1) % 3]].every((q) => points[own[q]].seam > 0.9999));
			const [a, b, d] = [t[k < 0 ? 0 : k], t[(max(k, 0) + 1) % 3], t[(max(k, 0) + 2) % 3]];
			if (k < 0) faces.push([own[a], own[b], own[d]]);
			else faces.push([own[a], middle(a, b), own[d]], [middle(a, b), own[b], own[d]]);
		}
	}
	const cloth = faces.length;
	// Three points of a piece around a place on its pattern, or next to it.
	const among = (p, x, y) => {
		let best,
			least = -Infinity;
		for (const t of p.faces) {
			const [a, b, d] = t.map((i) => p.flat[i]);
			if (abs(a[0] - x) > 0.026 || abs(a[1] - y) > 0.026) continue;
			const area = (b[0] - a[0]) * (d[1] - a[1]) - (d[0] - a[0]) * (b[1] - a[1]);
			const u = ((x - a[0]) * (d[1] - a[1]) - (d[0] - a[0]) * (y - a[1])) / area,
				v = ((b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1])) / area;
			const inside = min(u, v, 1 - u - v);
			if (inside > least) [best, least] = [t.map((i, k) => [p.ids[i], [1 - u - v, u, v][k]]), inside];
		}
		if (least < 0) {
			best = best.map(([i, w]) => [i, max(0, w)]);
			const sum = best.reduce((s, [, w]) => s + w, 0);
			best = best.map(([i, w]) => [i, w / sum]);
		}
		return best;
	};
	const quilt = (rows, flip) => {
		for (let j = 1; j < rows.length; j++)
			for (let i = 1; i < rows[j].length; i++) {
				const [a, b, d, e] = [rows[j - 1][i - 1], rows[j - 1][i], rows[j][i - 1], rows[j][i]];
				for (const t of [
					[a, b, d],
					[b, e, d]
				])
					faces.push(flip ? t.reverse() : t);
			}
	};
	for (const [i, hole] of fine ? holes.entries() : []) {
		const p = shirt.pieces.find(({ id }) => id === 'sleeve ' + [1, -1][i]);
		const edge = hole.map((id, k) => [p.flat[k], [[id, 1]], among(p, p.flat[k][0], p.flat[k][1] - 0.006)]);
		const row = (options) => edge.map(([[x, y], from, along]) => put(from, [x, y + floor(p.id)], 1, { tilt: PI / 3, along, ...options }));
		quilt([row(lap), row({})], i > 0);
	}
	// The hems are turned inside. Where a sleeve stands off the arm the inside shows.
	for (const p of shirt.pieces.slice(0, -1)) {
		const sleeve = p.id.startsWith('sleeve');
		const bottom = -floor(p.id);
		const rim = p.flat
			.map((at, i) => [at, i])
			.filter(([at]) => at[1] < bottom + 0.0012)
			.sort((a, b) => a[0][0] - b[0][0]);
		const wide = (y) => (sleeve ? mix(c.hem, c.biceps, min(1, (y - bottom) / (c.sleeve - shirt.high))) / c.hem : 1);
		const middle = round(p.flat.reduce((s, [x]) => s + x, 0) / p.flat.length);
		const inside = (up) => rim.map(([[x]]) => among(p, middle + (x - middle) * wide(bottom + up), bottom + up));
		const lip = inside(0.006);
		const deep = min(0.06, 0.9 * (c.sleeve - shirt.high));
		const row = (from, up, options) => from.map((f, i) => put(f, [rim[i][0][0], up], 0.06, { ...options, along: options.tilt === PI ? null : lip[i] }));
		const edge = rim.map(([, i]) => [[p.ids[i], 1]]);
		const rows = [
			row(edge, 0, { out: 0, tilt: -PI / 4 }),
			...(fine ? [row(edge, 0, { out: -0.0006, tilt: -PI / 2 })] : []),
			row(edge, 0, { out: -0.0014, tilt: -0.8 * PI }),
			...(sleeve ? (fine ? [0.17, 0.4, 0.7, 1] : [0.4, 1]) : fine ? [0.2, 0.42] : [0.42]).map((t) => row(inside(t * deep), t * deep, { out: -0.0018 - 0.003 * t, tilt: PI }))
		];
		quilt(rows, p.id === 'front' || p.id === 'sleeve -1');
	}
	// The band stands on its seam, folded over at the top: how high, how far out,
	// and which way it faces there.
	const wide = shirt.ring.length + 1;
	const over = (i, high) => {
		const j = min(3, Math.floor((high / BAND) * 4)),
			t = (high / BAND) * 4 - j;
		return [
			[band.ids[j * wide + i], 1 - t],
			[band.ids[(j + 1) * wide + i], t]
		];
	};
	const profile = [
		[0, -0.0004, -0.9],
		[0.0009, 0.0006, -0.7],
		[0.0022, 0.0012, -0.15],
		[0.006, 0.0013, 0],
		[0.011, 0.0013, 0],
		[0.0158, 0.0012, 0.1],
		[0.0182, 0.0008, 0.7],
		[0.019, 0, PI / 2],
		[0.0182, -0.0008, 0.75 * PI],
		[0.014, -0.0011, PI]
	].filter((_, i) => fine || [0, 2, 4, 6, 7, 9].includes(i));
	const strip = profile.map(([high, out, tilt]) =>
		Array.from({ length: wide }, (_, i) => put(over(i, high), [band.flat[i][0], high], 0.06, { out, tilt, along: over(i, high < 0.012 ? high + 0.004 : high - 0.004) }))
	);
	strip.forEach((row, j) => row.forEach((id) => (points[id].down = profile[j][0] >= 0.012)));
	quilt(strip, true);
	return { points, faces, cloth };
}

// The shirt of a person, in place of the borrowed one. Its shape is that of the
// standing figure carried back to the rest pose; two shape keys lift the left arm
// and the right.
export function tee(ctx, name) {
	const male = name === 'Kael';
	const [p, q] = [V(), V()];
	const warped = (from) => {
		const to = Float32Array.from(from);
		for (let i = 0; i < to.length; i += 3) restShape(p.fromArray(from, i), male, false, q).toArray(to, i);
		return to;
	};
	// Fit it to the body as it will be when fitRest is done with it.
	const jeans = ctx.group.getObjectByName('Jeans · indigo').geometry;
	const trousers = { position: warped(jeans.attributes.position.array), skinIndex: jeans.attributes.skinIndex.array, skinWeight: jeans.attributes.skinWeight.array };
	const body = { ...fit(ctx), positions: warped(ctx.positions) };
	const drape = (grain) => sewn(ctx, name, hang(body, name, [trousers], grain), (at) => restShape(p.copy(at), male, true, V()));
	const mesh = ctx.group.getObjectByName('Crew neck T-shirt');
	mesh.geometry = drape(GRAINS.coarse);
	mesh.updateMorphTargets();
	const fine = new T.Mesh(drape(GRAINS.fine), mesh.material);
	fine.name = mesh.name + ' fine';
	ctx.bind(fine);
}
// What is printed or sewn on the front of the shirt goes with the cloth behind it.
export function follow(ctx, names) {
	const material = new T.MeshBasicMaterial();
	const ray = new T.Raycaster(),
		[p, q] = [V(), V()];
	for (const mesh of ctx.group.children.filter((m) => names.test(m.name))) {
		const shirt = ctx.group.getObjectByName('Crew neck T-shirt' + (mesh.name.includes('fine') ? ' fine' : '')).geometry;
		const { skinIndex, skinWeight } = shirt.attributes;
		const cloth = new T.Mesh(shirt, material);
		const g = mesh.geometry,
			at = g.attributes.position;
		const under = Array.from({ length: at.count }, (_, i) => {
			ray.set(p.fromBufferAttribute(at, i).setZ(0.43), q.set(0, 0, -1));
			const [hit] = ray.intersectObject(cloth);
			if (!hit) throw Error(mesh.name + ' is not on the shirt');
			const { a, b, c } = hit.face;
			const corners = [a, b, c].map((k) => V().fromBufferAttribute(shirt.attributes.position, k));
			return T.Triangle.getBarycoord(hit.point, ...corners, V())
				.toArray()
				.map((w, k) => [[a, b, c][k], w]);
		});
		under.forEach((three, i) => {
			const all = new Map();
			for (const [v, w] of three)
				for (let k = 0; k < 4; k++) all.set(skinIndex.getComponent(v, k), (all.get(skinIndex.getComponent(v, k)) ?? 0) + w * skinWeight.getComponent(v, k));
			const four = [...all].sort((a, b) => b[1] - a[1]).slice(0, 4);
			const sum = four.reduce((s, [, w]) => s + w, 0);
			for (let k = 0; k < 4; k++) {
				g.attributes.skinIndex.setComponent(i, k, four[k]?.[0] ?? 0);
				g.attributes.skinWeight.setComponent(i, k, (four[k]?.[1] ?? 0) / sum);
			}
		});
		g.morphTargetsRelative = true;
		for (const [key, targets] of Object.entries(shirt.morphAttributes))
			g.morphAttributes[key] = targets.map((target) => {
				const moved = under.flatMap((three) => [0, 1, 2].map((k) => three.reduce((s, [v, w]) => s + w * target.getComponent(v, k), 0)));
				return Object.assign(new T.Float32BufferAttribute(moved, 3), { name: target.name });
			});
		mesh.updateMorphTargets();
	}
	material.dispose();
}
export function sewn(ctx, name, shirt, warp) {
	const { points, faces, cloth } = finish(shirt, name);
	const rig = fit(ctx);
	const poses = [
		[shirt.hung, STAND],
		[shirt.lifted, { ...STAND, ahead: 1 }]
	].map(([x, turns]) => ({ x, n: normals(x, shirt.faces), bones: stand(rig, pose(rig, turns)) }));
	const grips = points.map(({ from }) => {
		const all = new Map();
		for (const [i, w] of from) for (const [k, g] of shirt.grip[i]) all.set(k, (all.get(k) ?? 0) + w * g);
		const four = [...all].sort((a, b) => b[1] - a[1]).slice(0, 4);
		const sum = four.reduce((s, [, w]) => s + w, 0);
		return four.map(([k, w]) => [k, w / sum]);
	});
	const taken = (from, x) => from.reduce((v, [i, w]) => v.addScaledVector(V().fromArray(x, 3 * i), w), V());
	const back = new T.Matrix4();
	// Each point and the way it faces, in the rest pose, for one of the two poses.
	const [hung, lifted] = poses.map(({ x, n, bones }) =>
		points.map(({ from, out, tilt, along, down }, i) => {
			const at = taken(from, x),
				face = taken(from, n).normalize();
			const normal = face.clone();
			if (tilt) {
				const up = along ? taken(along, x).sub(at).multiplyScalar(down ? -1 : 1) : V();
				up.addScaledVector(face, -up.dot(face)).normalize();
				normal.multiplyScalar(cos(tilt)).addScaledVector(up, sin(tilt)).normalize();
			}
			at.addScaledVector(face, out);
			moved(grips[i], bones, back).invert();
			return { at: at.applyMatrix4(back), normal: normal.transformDirection(back) };
		})
	);
	const g = new T.BufferGeometry();
	const set = (key, size, f) => g.setAttribute(key, new T.Float32BufferAttribute(points.flatMap(f), size));
	// fitRest moves it once more: undo that beforehand. The keys are what is left.
	const before = hung.map(({ at, normal }) => {
		const guess = at.clone();
		for (let k = 0; k < 12; k++) guess.sub(warp(guess)).add(at);
		// It carries a normal by the inverse transpose of its derivative.
		const here = warp(guess);
		const turned = [V(1, 0, 0), V(0, 1, 0), V(0, 0, 1)].map((axis) => warp(guess.clone().addScaledVector(axis, 0.0003)).sub(here).dot(normal));
		return { at: guess, normal: V(...turned).normalize() };
	});
	set('position', 3, (_, i) => before[i].at.toArray());
	set('normal', 3, (_, i) => before[i].normal.toArray());
	// As light as the knit of the other shirts, whose dyes it shares.
	set('color', 3, () => [0.86, 0.86, 0.86]);
	set('uv', 2, ({ uv }) => uv);
	set('seam', 1, ({ seam }) => [seam]);
	g.setAttribute('skinIndex', new T.Uint16BufferAttribute(grips.flatMap((four) => [0, 1, 2, 3].map((k) => four[k]?.[0] ?? 0)), 4));
	set('skinWeight', 4, (_, i) => [0, 1, 2, 3].map((k) => grips[i][k]?.[1] ?? 0));
	// Neither arm pulls at the other half of the shirt.
	g.morphTargetsRelative = true;
	for (const key of ['at', 'normal'])
		g.morphAttributes[key === 'at' ? 'position' : 'normal'] = [1, -1].map((s) => {
			const target = new T.Float32BufferAttribute(
				points.flatMap((_, i) => {
					const share = smooth(0.5 + (s * hung[i].at.x) / 0.12);
					return lifted[i][key].clone().sub(hung[i][key]).multiplyScalar(share).toArray();
				}),
				3
			);
			target.name = s > 0 ? 'Left arm' : 'Right arm';
			return target;
		});
	// The drape needs an even mesh. To draw it, flat cloth needs less than a fold,
	// but the shoulders are seen against the light and stay round.
	const { left_arm: tip } = rig.joints;
	const round = Uint8Array.from(points, (q, i) => q.from.length > 1 || (abs(hung[i].at.x) > 0.55 * tip.x && hung[i].at.y > tip.y - 0.15));
	const index = Uint32Array.from(faces.slice(0, cloth).flat());
	const features = new Float32Array(points.length * 9);
	points.forEach((_, i) => features.set([...hung[i].normal.toArray(), ...lifted[i].normal.toArray(), ...lifted[i].at.clone().sub(hung[i].at).toArray()], 9 * i));
	const [kept] = MeshoptSimplifier.simplifyWithAttributes(index, g.attributes.position.array, 3, features, 9, [0.1, 0.1, 0.1, 0.03, 0.03, 0.03, 0.5, 0.5, 0.5], round, 3 * shirt.grain.triangles, 0.02, ['LockBorder']);
	return subset(g, [...kept, ...faces.slice(cloth).flat()]);
}
