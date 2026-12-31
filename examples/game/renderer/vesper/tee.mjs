// The T-shirt, made the way one is made: a front, a back, two sleeves and a
// ribbed band are cut flat, sewn together, pulled over the body and left to
// hang (drape.mjs). It is draped on a standing figure and carried back to the
// rest pose, so it hangs right when the game stands the figure up again.
import * as T from 'three';
import { cloth, cubes, mesh, within } from '/drape.mjs';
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
// Passes of spread() that even out bumps of some width, whatever the grain.
const passes = (wide, step) => max(1, round((wide / step) ** 2));

// A small generator, so every bake falls the same way.
const seeded = (seed) => () => {
	seed = (seed + 0x6d2b79f5) | 0;
	let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
	t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
	return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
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

const lengthOf = (line) => line.reduce((sum, p, i) => sum + (i ? hypot(p[0] - line[i - 1][0], p[1] - line[i - 1][1]) : 0), 0);
// The points that part a line into n equal lengths, its ends included.
function parted(line, n) {
	const out = [line[0]];
	const step = lengthOf(line) / n;
	let done = 0;
	for (let i = 1; i < line.length; i++) {
		const [a, b] = [line[i - 1], line[i]];
		const d = hypot(b[0] - a[0], b[1] - a[1]);
		while (out.length < n && done + d >= out.length * step) {
			const t = (out.length * step - done) / d;
			out.push([mix(a[0], b[0], t), mix(a[1], b[1], t)]);
		}
		done += d;
	}
	out.push(line.at(-1));
	return out;
}
const draw = (f, n = 160) => Array.from({ length: n + 1 }, (_, i) => f(i / n));
// A cubic between two points with a handle at each.
const bow = (p, a, b, q) =>
	draw((t) => [0, 1].map((k) => (1 - t) ** 3 * p[k] + 3 * (1 - t) ** 2 * t * a[k] + 3 * (1 - t) * t * t * b[k] + t ** 3 * q[k]));

// A side as good as straight, a millimetre full (see mesh in drape.mjs).
const full = ([a, b], [c, d]) => {
	const l = 0.001 / hypot(c - a, d - b);
	return draw((t) => {
		const out = 4 * t * (1 - t) * l;
		return [mix(a, c, t) + out * (d - b), mix(b, d, t) - out * (c - a)];
	});
};

// Smooth noise around 0 on the sheet, a bump to each `wide` metres.
const uneven = (random, wide) => {
	const grid = Float64Array.from({ length: 4096 }, () => 2 * random() - 1);
	const at = (i, j) => grid[(((i % 64) + 64) % 64) * 64 + (((j % 64) + 64) % 64)];
	return (x, y) => {
		const [i, j] = [Math.floor(x / wide), Math.floor(y / wide)];
		const [u, v] = [smooth(x / wide - i), smooth(y / wide - j)];
		return mix(mix(at(i, j), at(i + 1, j), u), mix(at(i, j + 1), at(i + 1, j + 1), u), v);
	};
};

// The four pieces and the band, sewn. Each piece keeps its own flat corners;
// points on a seam are one.
export function cut(name, place, random, step) {
	const c = cuts[name];
	const points = [],
		pieces = [],
		ties = [];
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
	const seams = new Map();
	// The outline of a piece from its lines in order. Each lies on a named seam,
	// which may know its points already, and may run it backwards.
	function piece(id, lines, where, flip) {
		const outline = [],
			spots = [];
		for (const { name, line, n, back } of lines) {
			if (!seams.has(name)) seams.set(name, Array(n + 1).fill(-1));
			const seam = seams.get(name);
			if (seam.length !== n + 1) throw Error(name + ' does not fit');
			const end = back ? 0 : n;
			parted(line, n)
				.slice(0, -1)
				.forEach((p, i) => {
					outline.push(p);
					spots.push({ seam, i: back ? n - i : i, end: i ? null : { seam, i: end } });
				});
		}
		// A corner belongs to two seams, and either may know it already.
		const corners = spots.map((s, i) => (s.end ? i : -1)).filter((i) => i >= 0);
		corners.forEach((i, k) => (spots[i].other = spots[corners[(k + corners.length - 1) % corners.length]].end));
		const { points: flat, faces } = mesh(outline, step, random);
		const ids = flat.map((p, i) => {
			const { seam, i: k, other } = spots[i] ?? {};
			let shared = seam ? seam[k] : -1;
			if (shared < 0 && other) shared = other.seam[other.i];
			if (shared < 0) shared = points.length;
			if (seam) seam[k] = shared;
			if (other) other.seam[other.i] = shared;
			(points[shared] ??= []).push(where(...p));
			return shared;
		});
		// Threads that run straight through the piece, short ones and long ones.
		const inside = within(outline);
		for (const far of [5 * step, 0.09, 0.22])
			for (let i = 0; i < flat.length; i++) {
				const [x, y] = flat[i],
					turn = 2 * PI * random();
				const [u, v] = [x + far * cos(turn), y + far * sin(turn)];
				if (![0.25, 0.5, 0.75, 1].every((t) => inside(mix(x, u, t), mix(y, v, t)))) continue;
				let best = 0,
					least = Infinity;
				for (let j = round(random() * 3); j < flat.length; j += 4) {
					const d = (flat[j][0] - u) ** 2 + (flat[j][1] - v) ** 2;
					if (d < least) [best, least] = [j, d];
				}
				ties.push([ids[i], ids[best], 1.012 * hypot(flat[best][0] - x, flat[best][1] - y)]);
			}
		const out = pieces.length;
		const laid = ([x, y]) => [x + out, y];
		pieces.push({
			id,
			flat: flat.map(laid),
			faces: flip ? faces.map(([a, b, c]) => [a, c, b]) : faces,
			ids,
			// Where it is joined to another piece, and where to the band.
			joined: lines.filter(({ name }) => !/hem|cuff|neck/.test(name)).map(({ line }) => line.map(laid)),
			collar: lines.filter(({ name }) => /neck/.test(name)).map(({ line }) => line.map(laid))
		});
	}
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
	// The band: a straight strip, shorter than the neckline it is sewn to.
	const ring = [...seams.get('front neck').slice(0, -1), ...[...seams.get('back neck')].reverse().slice(0, -1)];
	const wide = lengthOf(front.neckline) + lengthOf(back.neckline);
	const rows = 4,
		band = { id: 'band', flat: [], faces: [], ids: [] };
	const at = (id) => points[id].reduce((sum, p) => sum.add(p), V()).multiplyScalar(1 / points[id].length);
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
	const sewn = new Map();
	const tight = { hole: 0.96, shoulder: 0.965, side: 0.985, inner: 0.985, neck: 0.95 };
	for (const [key, list] of seams)
		for (const [kind, short] of Object.entries(tight))
			if (key.includes(kind)) list.forEach((b, i) => i && sewn.set(min(b, list[i - 1]) * points.length + max(b, list[i - 1]), short));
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

// What the hem hangs over: the hips in their trousers, without the button, the
// loops and the inside of the waistband, on which cloth would catch.
function belted(ctx, garments) {
	const { hips, spine_1: loin } = ctx.joints;
	const rays = 72,
		step = 0.01,
		low = hips.y - 0.15,
		rows = Math.ceil((loin.y + 0.01 - low) / step);
	const far = Array.from({ length: rows }, () => new Float64Array(rays)),
		owner = far.map(() => Array(rays));
	const body = { position: ctx.positions, skinIndex: ctx.skinIndex, skinWeight: ctx.skinWeight };
	for (const g of [body, ...garments])
		for (let i = 0; i < g.position.length / 3; i++) {
			const [x, y, z] = [0, 1, 2].map((k) => g.position[3 * i + k]);
			const j = round((y - low) / step);
			if (j < -1 || j > rows || abs(x) > 0.24) continue;
			const r = hypot(x, z - 0.01),
				a = round(((Math.atan2(x, z - 0.01) / PI + 2) * rays) / 2);
			for (const row of [j - 1, j, j + 1])
				for (const ray of [a - 1, a, a + 1].map((k) => k % rays))
					if (far[row] && r > far[row][ray]) {
						far[row][ray] = r;
						owner[row][ray] = [g, i];
					}
		}
	const position = [],
		index = [],
		skinIndex = [],
		skinWeight = [];
	for (let j = 0; j < rows; j++)
		for (let i = 0; i < rays; i++) {
			let sum = 0,
				all = 0;
			for (let m = max(0, j - 2); m <= min(rows - 1, j + 2); m++)
				for (let k = -3; k <= 3; k++) {
					const w = bell((m - j) / 1.5) * bell(k / 1.8);
					sum += w * far[m][(i + k + rays) % rays];
					all += w;
				}
			const a = (2 * PI * i) / rays,
				r = sum / all;
			position.push(r * sin(a), low + j * step, 0.01 + r * cos(a));
			const [g, v] = owner[j][i];
			for (let k = 4 * v; k < 4 * v + 4; k++) {
				skinIndex.push(g.skinIndex[k]);
				skinWeight.push(g.skinWeight[k]);
			}
			if (!j) continue;
			const e = j * rays + ((i + 1) % rays),
				c = j * rays + i;
			index.push(c - rays, e - rays, c, e - rays, e, c);
		}
	return { position, index, skinIndex, skinWeight };
}

// The body to lay it on: points every few millimetres over skin and trousers,
// with outward normals and the weights that move them.
export function figure(ctx, garments) {
	const at = [],
		out = [],
		bone = [],
		weight = [];
	const add = ({ position: p, index, skinIndex, skinWeight }, wanted) => {
		const n = p.length / 3;
		const normal = new Float64Array(3 * n);
		const [a, b, c] = [V(), V(), V()];
		// One vertex may be in several places of the list, split by its texture.
		const same = new Map();
		const key = (i) => [0, 1, 2].map((k) => round(p[3 * i + k] * 1e5)).join();
		const first = Array.from({ length: n }, (_, i) => {
			const k = key(i);
			if (!same.has(k)) same.set(k, i);
			return same.get(k);
		});
		for (let i = 0; i < index.length; i += 3) {
			a.fromArray(p, 3 * index[i]);
			b.fromArray(p, 3 * index[i + 1]).sub(a);
			c.fromArray(p, 3 * index[i + 2]).sub(a);
			b.cross(c);
			for (let k = 0; k < 3; k++) for (let m = 0; m < 3; m++) normal[3 * first[index[i + k]] + m] += b.getComponent(m);
		}
		const corner = (i) => {
			const j = first[i];
			const w = new Map();
			for (let k = 4 * i; k < 4 * i + 4; k++) if (skinWeight[k]) w.set(skinIndex[k], skinWeight[k]);
			return { p: V().fromArray(p, 3 * i), n: V().fromArray(normal, 3 * j).normalize(), w };
		};
		const corners = [];
		const seen = new Set();
		const emit = (v, id) => {
			if (seen.has(id)) return;
			seen.add(id);
			const four = [...v.w].sort((x, y) => y[1] - x[1]).slice(0, 4);
			const sum = four.reduce((s, [, w]) => s + w, 0);
			at.push(...v.p.toArray());
			out.push(...v.n.toArray());
			for (let k = 0; k < 4; k++) {
				bone.push(four[k]?.[0] ?? 0);
				weight.push((four[k]?.[1] ?? 0) / sum);
			}
		};
		for (let i = 0; i < index.length; i += 3) {
			const ids = [index[i], index[i + 1], index[i + 2]];
			const v = ids.map((id) => (corners[id] ??= corner(id)));
			if (!v.some((q) => wanted(q.p))) continue;
			const wide = max(...[0, 1, 2].map((k) => v[k].p.distanceTo(v[(k + 1) % 3].p)));
			const parts = max(1, Math.ceil(wide / 0.006));
			for (let j = 0; j <= parts; j++)
				for (let k = 0; k <= parts - j; k++) {
					const share = [j / parts, k / parts, (parts - j - k) / parts];
					const q = V(),
						m = V(),
						w = new Map();
					share.forEach((s, e) => {
						q.addScaledVector(v[e].p, s);
						m.addScaledVector(v[e].n, s);
						for (const [id, x] of v[e].w) w.set(id, (w.get(id) ?? 0) + s * x);
					});
					// Round the flat triangle as its normals ask: Phong tessellation.
					const bent = V();
					share.forEach((s, e) => bent.addScaledVector(q.clone().addScaledVector(v[e].n, -q.clone().sub(v[e].p).dot(v[e].n)), s));
					q.lerp(bent, 0.6);
					emit({ p: q, n: m.normalize(), w }, [0, 1, 2].map((e) => round(q.getComponent(e) / 0.0045)).join());
				}
		}
	};
	const { hips, neck, spine_1: loin, left_elbow: elbow } = ctx.joints;
	const { positions, triangles, skinIndex, skinWeight } = ctx;
	add({ position: positions, index: triangles, skinIndex, skinWeight }, (p) => p.y > loin.y - 0.02 && p.y < neck.y + 0.1 && abs(p.x) < elbow.x + 0.03 && (abs(p.x) < 0.24 || p.y > elbow.y - 0.06));
	add(belted(ctx, garments), () => true);
	return { at: Float64Array.from(at), out: Float64Array.from(out), bone, weight };
}
// Matrices that carry the rest pose to one with these turns of the joints.
export function stand(ctx, turns) {
	const world = new Map();
	const bones = ctx.skeleton.bones;
	const at = (b) => ctx.origin(b);
	return bones.map((b, id) => {
		const parent = b.parent && world.get(b.parent.name);
		const q = turns[b.name] ?? new T.Quaternion();
		const here = new T.Matrix4().makeRotationFromQuaternion(q);
		const o = at(b),
			from = parent ? at(b.parent) : V();
		here.setPosition(parent ? o.clone().sub(from) : o);
		if (parent) here.premultiply(parent);
		world.set(b.name, here);
		return here.clone().multiply(new T.Matrix4().makeTranslation(-o.x, -o.y, -o.z));
	});
}

// Where the body is in a pose, and where it was before.
export function posed(body, bones, last) {
	const n = body.at.length / 3,
		position = new Float64Array(3 * n),
		normal = new Float64Array(3 * n);
	const sets = bones.map((m) => m.elements);
	for (let i = 0; i < n; i++)
		for (let k = 4 * i; k < 4 * i + 4; k++) {
			const w = body.weight[k];
			if (!w) continue;
			const m = sets[body.bone[k]];
			for (let e = 0; e < 3; e++) {
				position[3 * i + e] += w * (m[e] * body.at[3 * i] + m[4 + e] * body.at[3 * i + 1] + m[8 + e] * body.at[3 * i + 2] + m[12 + e]);
				normal[3 * i + e] += w * (m[e] * body.out[3 * i] + m[4 + e] * body.out[3 * i + 1] + m[8 + e] * body.out[3 * i + 2]);
			}
		}
	for (let i = 0; i < 3 * n; i += 3) {
		const l = hypot(normal[i], normal[i + 1], normal[i + 2]) || 1;
		for (let e = i; e < i + 3; e++) normal[e] /= l;
	}
	return { position, normal, last: last?.position ?? position };
}

// How the figure stands in the fitting room, and how it lifts its arms: turns
// of the joints. `down` lowers an arm from its rest at 45 degrees, `twist` turns
// it about its axis, `up` and `back` move the shoulder, and `ahead` takes the arm
// from there to where a fighter holds it: the left one leads, the right one
// crosses the chest, and the collarbones come along.
export function pose(ctx, { down = 0, twist = 0, up = 0, back = 0, ahead = 0 }) {
	const turns = {};
	for (const [s, side, out] of [
		[1, 'left_', 0.6],
		[-1, 'right_', 0]
	]) {
		const about = (axis, angle) => new T.Quaternion().setFromAxisAngle(axis, s * angle);
		const upper = ctx.joints[side + 'elbow'].clone().sub(ctx.joints[side + 'arm']).normalize();
		// Nobody moves both shoulders alike.
		const [aft, high] = [back - 0.21 * ahead, up + 0.12 * ahead];
		turns[side + 'shoulder'] = about(V(0, 1, 0), aft * (s > 0 ? 0.85 : 1.1)).multiply(about(V(0, 0, 1), high * (s > 0 ? 1 : 0.8)));
		const hung = about(V(0, 0, 1), -down);
		const lifted = new T.Quaternion().setFromUnitVectors(upper, V(out * s, -0.2, 0.8).normalize()).multiply(about(upper, 0.2));
		turns[side + 'arm'] = hung.slerp(lifted, ahead);
		for (const k of [1, 2, 3]) turns[`${side}arm_twist_${k}`] = about(upper, (twist * (1 - ahead) * k) / 4);
	}
	return turns;
}
export const STAND = { down: 0.44, twist: 0.39 };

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
	const rest = cleared(still, still, links, grip, near, [low]);
	// Lifted, it keeps some distance: the way there must stay clear of the arm.
	const cling = { steps: 12, friction: 0.4, margin: 0.005 };
	move(60, (t) => ({ ...STAND, ahead: t }), cling);
	move(40, null, cling);
	move(20, null, { ...cling, drag: 10 });
	const up = cleared(rest, home(even(0.017), high), links, grip, near, [...[0.2, 0.35, 0.5, 0.65, 0.8].map(at), high]);
	const [hung, lifted] = [carried(rest, grip, low.bones), carried(up, grip, high.bones)];
	return { ...shirt, grain, faces, grip, hung, lifted, strain: fabric.strain() };
}

// The matrix that moves a point with these joints.
function moved(grip, bones, out = new T.Matrix4()) {
	out.elements.fill(0);
	for (const [k, w] of grip) for (let e = 0; e < 16; e++) out.elements[e] += w * bones[k].elements[e];
	return out;
}
// Cloth taken from the rest pose to another one, or home again.
function carried(x, grip, bones, home = false) {
	const [at, m] = [V(), new T.Matrix4()];
	const out = Float64Array.from(x);
	grip.forEach((four, i) => {
		moved(four, bones, m);
		at.fromArray(x, 3 * i).applyMatrix4(home ? m.invert() : m).toArray(out, 3 * i);
	});
	return out;
}

// The game blends the two shapes while the joints lift the arms, and cloth and skin
// do not follow the joints alike. Hold the second shape off the body in every pose
// on the way there. Both are given as in the rest pose; `ways` has the share of the
// second shape in a pose, the body and its bones. Where an arm is pressed to the
// chest nothing fits between them: `near` keeps a sleeve off the arm only, and the
// trunk of the shirt off the trunk.
function cleared(from, to, links, grip, near, ways) {
	const reach = 0.015;
	const steps = ways.map(({ share, flesh, bones }) => ({
		share,
		flesh,
		around: cubes(flesh.position, reach),
		frames: grip.map((four) => moved(four, bones))
	}));
	let away = new Float64Array(to.length);
	const [p, push, home] = [V(), V(), new T.Matrix4()];
	for (let round = 0; round < 12; round++) {
		for (let i = 0; i < to.length; i += 3)
			for (const { share, flesh, around, frames } of steps) {
				const frame = frames[i / 3];
				p.set(...[0, 1, 2].map((k) => mix(from[i + k], to[i + k] + away[i + k], share))).applyMatrix4(frame);
				let least = reach * reach,
					j = -1;
				around(p.x, p.y, p.z, (b) => {
					if (!near(i / 3, b)) return;
					const d = (flesh.position[3 * b] - p.x) ** 2 + (flesh.position[3 * b + 1] - p.y) ** 2 + (flesh.position[3 * b + 2] - p.z) ** 2;
					if (d < least) [least, j] = [d, b];
				});
				if (j < 0) continue;
				const out = V().fromArray(flesh.normal, 3 * j);
				// The game's arms take other ways up than this one, some millimetres off
				// it: leave them room, but not on top, where it would lift the shoulders.
				const above = out.x * Math.sign(p.x) + out.y;
				const off = 0.0025 + 0.0045 * smooth((abs(p.x) - 0.1) / 0.06) * smooth(1 - 2.5 * above);
				const depth = off - p.sub(push.fromArray(flesh.position, 3 * j)).dot(out);
				if (depth <= 0) continue;
				home.copy(frame).invert();
				push.copy(out).transformDirection(home).multiplyScalar(depth / share);
				for (let k = 0; k < 3; k++) away[i + k] += push.getComponent(k);
			}
		// The cloth around it comes along.
		away = spread(away, links, 0.5);
	}
	return to.map((v, i) => v + away[i]);
}

// What moves each point of the cloth: the joints of the body around it when it
// has just been sewn on. `near` tells whether point i of the cloth goes with point j
// of the body. A garment is stiffer than skin, so spread them.
function held(x, faces, body, near, passes) {
	const n = x.length / 3,
		joints = 1 + body.bone.reduce((a, b) => max(a, b));
	let grip = new Float64Array(n * joints);
	const wide = 0.07,
		around = cubes(body.at, wide);
	for (let i = 0; i < n; i++) {
		const [px, py, pz] = [x[3 * i], x[3 * i + 1], x[3 * i + 2]];
		const close = [];
		around(px, py, pz, (j) => near(i, j) && close.push([(body.at[3 * j] - px) ** 2 + (body.at[3 * j + 1] - py) ** 2 + (body.at[3 * j + 2] - pz) ** 2, j]));
		const least = Math.sqrt(close.reduce((d, [e]) => min(d, e), Infinity));
		if (!(least < 2 * wide)) throw Error('the shirt is not on the body');
		for (const [d, j] of close) {
			const w = bell((Math.sqrt(d) - least) / 0.012);
			if (w > 1e-3) for (let k = 4 * j; k < 4 * j + 4; k++) grip[i * joints + body.bone[k]] += w * body.weight[k];
		}
	}
	const share = (g) => {
		for (let i = 0; i < n; i++) {
			const row = g.subarray(i * joints, (i + 1) * joints);
			const sum = row.reduce((a, b) => a + b, 0);
			for (let k = 0; k < joints; k++) row[k] /= sum;
		}
		return g;
	};
	share(grip);
	for (let pass = 0; pass < passes; pass++) {
		const next = grip.slice();
		for (const t of faces) for (const a of t) for (const b of t) if (a !== b) for (let k = 0; k < joints; k++) next[a * joints + k] += 0.5 * grip[b * joints + k];
		grip = share(next);
	}
	// The game takes four.
	return Array.from({ length: n }, (_, i) => {
		const four = Array.from(grip.subarray(i * joints, (i + 1) * joints), (w, k) => [k, w])
			.sort((a, b) => b[1] - a[1])
			.slice(0, 4);
		const sum = four.reduce((s, [, w]) => s + w, 0);
		return four.map(([k, w]) => [k, w / sum]);
	});
}

// What joins two points of the cloth, and how firmly: by the angles that face it on the
// pattern. Cloth that lies as it was cut then stays so when it is evened out, and the
// columns of the knit run straight over it.
function woven(faces, flat) {
	const links = new Map();
	faces.forEach((t, f) =>
		t.forEach((a, k) => {
			const b = t[(k + 1) % 3];
			const [p, q, o] = [k, (k + 1) % 3, (k + 2) % 3].map((i) => flat[3 * f + i]);
			const [x, y, u, v] = [p[0] - o[0], p[1] - o[1], q[0] - o[0], q[1] - o[1]];
			const key = min(a, b) * 1e6 + max(a, b);
			const firm = (links.get(key)?.[2] ?? 0) + max(0.05, (x * u + y * v) / abs(x * v - y * u));
			links.set(key, [a, b, firm]);
		})
	);
	return [...links.values()];
}
// Move the value of each point so far to the mean of its neighbours'.
function spread(values, links, amount) {
	const sum = new Float64Array(values.length),
		count = new Float64Array(values.length / 3);
	for (const [a, b, firm] of links) {
		for (let e = 0; e < 3; e++) {
			sum[3 * a + e] += firm * values[3 * b + e];
			sum[3 * b + e] += firm * values[3 * a + e];
		}
		count[a] += firm;
		count[b] += firm;
	}
	return Float64Array.from(values, (v, i) => v + amount * (sum[i] / count[Math.floor(i / 3)] - v));
}
// Even out what the triangles of the drape are too coarse for. Quick arms leave more of
// it than a shirt that has come to rest.
function ironed(x, links, passes) {
	for (let k = 0; k < passes; k++) x = spread(spread(x, links, 0.5), links, -0.52);
	return x;
}
// Where an arm folds the shirt small, its layers get closer than the points of
// the drape can keep apart, and cross. A knit gives there instead of folding: even
// out what turns by more than 70 degrees from one triangle to the next.
function opened(x, faces, links) {
	const across = new Map(),
		n = x.length / 3;
	faces.forEach((t, f) =>
		t.forEach((a, k) => {
			const key = min(a, t[(k + 1) % 3]) * n + max(a, t[(k + 1) % 3]);
			across.set(key, [...(across.get(key) ?? []), f]);
		})
	);
	const hinges = [...across.values()].filter((l) => l.length === 2);
	const [a, b, c] = [V(), V(), V()];
	for (let pass = 0; pass < 150; pass++) {
		const facing = faces.map((t) => {
			a.fromArray(x, 3 * t[0]);
			b.fromArray(x, 3 * t[1]).sub(a);
			return b.cross(c.fromArray(x, 3 * t[2]).sub(a)).normalize().toArray();
		});
		let tight = new Float64Array(x.length);
		let some = false;
		for (const [f, g] of hinges) {
			if (facing[f].reduce((sum, v, k) => sum + v * facing[g][k], 0) > 0.34) continue;
			some = true;
			for (const i of [...faces[f], ...faces[g]]) tight.fill(1, 3 * i, 3 * i + 3);
		}
		if (!some) break;
		tight = spread(spread(tight, links, 0.6), links, 0.6);
		const even = spread(x, links, 0.6);
		x = x.map((v, i) => mix(v, even[i], min(1, 2 * tight[i])));
	}
	return x;
}
// A hem and a seam are several layers and a thread. They bend in long waves, not from one
// point to the next. A rib is folded over on top of that, and runs round the neck in one
// curve over every hollow. All of them take the cloth beside them along.
function evened(x, edges, rings, links, passes) {
	const out = Float64Array.from(x);
	for (let pass = 0; pass < 20; pass++)
		for (const edge of edges) {
			const old = edge.map((i) => out.slice(3 * i, 3 * i + 3));
			for (let k = 1; k < edge.length - 1; k++)
				for (let e = 0; e < 3; e++) out[3 * edge[k] + e] += (pass % 2 ? -0.53 : 0.5) * ((old[k - 1][e] + old[k + 1][e]) / 2 - old[k][e]);
		}
	for (const ring of rings)
		for (let e = 0; e < 3; e++) {
			const at = ring.map((i) => x[3 * i + e]);
			ring.forEach((i) => (out[3 * i + e] = 0));
			for (let wave = 0; wave < 8; wave++) {
				const turn = (k) => (2 * PI * wave * k) / ring.length;
				const [a, b] = [cos, sin].map((f) => (at.reduce((sum, v, k) => sum + v * f(turn(k)), 0) * (wave ? 2 : 1) * bell((wave / 4) ** 2)) / ring.length);
				ring.forEach((i, k) => (out[3 * i + e] += a * cos(turn(k)) + b * sin(turn(k))));
			}
		}
	const pull = out.map((v, i) => v - x[i]);
	const pinned = [...edges, ...rings].flat();
	let moved = pull;
	for (let pass = 0; pass < passes; pass++) {
		moved = spread(moved, links, 0.6);
		for (const i of pinned) for (let e = 3 * i; e < 3 * i + 3; e++) moved[e] = pull[e];
	}
	return moved.map((v, i) => v + x[i]);
}
function normals(x, faces) {
	const out = new Float64Array(x.length);
	const [a, b, c] = [V(), V(), V()];
	for (const t of faces) {
		a.fromArray(x, 3 * t[0]);
		b.fromArray(x, 3 * t[1]).sub(a);
		c.fromArray(x, 3 * t[2]).sub(a);
		b.cross(c);
		for (const i of t) for (let k = 0; k < 3; k++) out[3 * i + k] += b.getComponent(k);
	}
	for (let i = 0; i < out.length; i += 3) a.fromArray(out, i).normalize().toArray(out, i);
	return out;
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
// The studio's context has the rig in its own shape. Take what a drape needs.
function fit(ctx) {
	ctx.group.updateMatrixWorld(true);
	const at = new Map(ctx.skeleton.bones.map((b) => [b, b.getWorldPosition(V())]));
	return { joints: ctx.joints, triangles: ctx.triangles, skinIndex: ctx.skinIndex, skinWeight: ctx.skinWeight, skeleton: ctx.skeleton, origin: (b) => at.get(b) };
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
