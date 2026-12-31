// What every garment that hangs goes through. Its pieces are cut flat (tee.mjs, coat.mjs) and
// sewn at shared points, the figure under it takes its poses, and the cloth is carried back to
// the rest pose, so it hangs right when the game stands the figure up again.
import * as T from 'three';
import { cubes, mesh, within } from '/drape.mjs';
import { smooth, bell, mix } from '/patterns.mjs';

const { sin, cos, abs, min, max, hypot, PI, round } = Math;
const V = (...v) => new T.Vector3(...v);

// Passes of spread() that even out bumps of some width, whatever the grain.
export const passes = (wide, step) => max(1, round((wide / step) ** 2));

// A small generator, so every bake falls the same way.
export const seeded = (seed) => () => {
	seed = (seed + 0x6d2b79f5) | 0;
	let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
	t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
	return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

export const lengthOf = (line) => line.reduce((sum, p, i) => sum + (i ? hypot(p[0] - line[i - 1][0], p[1] - line[i - 1][1]) : 0), 0);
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
export const draw = (f, n = 160) => Array.from({ length: n + 1 }, (_, i) => f(i / n));
// A cubic between two points with a handle at each.
export const bow = (p, a, b, q) =>
	draw((t) => [0, 1].map((k) => (1 - t) ** 3 * p[k] + 3 * (1 - t) ** 2 * t * a[k] + 3 * (1 - t) * t * t * b[k] + t ** 3 * q[k]));

// A side as good as straight, a millimetre full (see mesh in drape.mjs).
export const full = ([a, b], [c, d]) => {
	const l = 0.001 / hypot(c - a, d - b);
	return draw((t) => {
		const out = 4 * t * (1 - t) * l;
		return [mix(a, c, t) + out * (d - b), mix(b, d, t) - out * (c - a)];
	});
};

// Smooth noise around 0 on the sheet, a bump to each `wide` metres.
export const uneven = (random, wide) => {
	const grid = Float64Array.from({ length: 4096 }, () => 2 * random() - 1);
	const at = (i, j) => grid[(((i % 64) + 64) % 64) * 64 + (((j % 64) + 64) % 64)];
	return (x, y) => {
		const [i, j] = [Math.floor(x / wide), Math.floor(y / wide)];
		const [u, v] = [smooth(x / wide - i), smooth(y / wide - j)];
		return mix(mix(at(i, j), at(i + 1, j), u), mix(at(i, j + 1), at(i + 1, j + 1), u), v);
	};
};

// The flat pieces of a garment, meshed with threads `step` apart and laid out in space by
// `where`. Each keeps its own flat corners; points on a seam are one.
export function pattern(step, random) {
	const points = [],
		pieces = [],
		ties = [],
		seams = new Map();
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
			sides: lines.map(({ name, line }) => [name, line.map(laid)])
		});
	}
	const at = (id) => points[id].reduce((sum, p) => sum.add(p), V()).multiplyScalar(1 / points[id].length);
	// The threads along the seams: how much shorter than its cloth each kind is.
	const sewn = (tight) => {
		const out = new Map();
		for (const [key, list] of seams)
			for (const [kind, short] of Object.entries(tight))
				if (key.includes(kind)) list.forEach((b, i) => i && out.set(min(b, list[i - 1]) * points.length + max(b, list[i - 1]), short));
		return out;
	};
	return { points, pieces, ties, seams, piece, at, sewn };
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
// with outward normals and the weights that move them. `layers` are worn under the
// garment and cover the body where they are; `far` is how far out an arm is needed.
export function figure(ctx, garments, layers = [], far = ctx.joints.left_elbow.x + 0.03) {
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
	add({ position: positions, index: triangles, skinIndex, skinWeight }, (p) => p.y > loin.y - 0.02 && p.y < neck.y + 0.1 && abs(p.x) < far && (abs(p.x) < 0.24 || p.y > elbow.y - 0.06 - 0.9 * max(0, far - elbow.x - 0.03)));
	for (const layer of layers) add(layer, () => true);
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
// crosses the chest, and the collarbones come along. `bend` folds the elbows.
export function pose(ctx, { down = 0, twist = 0, up = 0, back = 0, ahead = 0, bend = 0 }) {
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
		if (bend) turns[side + 'elbow'] = new T.Quaternion().setFromAxisAngle(upper.clone().cross(V(0, 0, 1)).normalize(), bend);
	}
	return turns;
}
export const STAND = { down: 0.44, twist: 0.39 };

// The matrix that moves a point with these joints.
export function moved(grip, bones, out = new T.Matrix4()) {
	out.elements.fill(0);
	for (const [k, w] of grip) for (let e = 0; e < 16; e++) out.elements[e] += w * bones[k].elements[e];
	return out;
}
// Cloth taken from the rest pose to another one, or home again.
export function carried(x, grip, bones, home = false) {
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
// trunk of the shirt off the trunk. `room` is how far off, by place and the way the skin faces.
export function cleared(from, to, links, grip, near, ways, room) {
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
				const depth = room(p, out) - p.sub(push.fromArray(flesh.position, 3 * j)).dot(out);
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
export function held(x, faces, body, near, passes) {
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
		for (const [d, j] of close) {
			const w = bell((Math.sqrt(d) - least) / 0.012);
			if (w > 1e-3) for (let k = 4 * j; k < 4 * j + 4; k++) grip[i * joints + body.bone[k]] += w * body.weight[k];
		}
	}
	const share = (g) => {
		for (let i = 0; i < n; i++) {
			const row = g.subarray(i * joints, (i + 1) * joints);
			const sum = row.reduce((a, b) => a + b, 0);
			if (sum) for (let k = 0; k < joints; k++) row[k] /= sum;
		}
		return g;
	};
	share(grip);
	// What stands further off, as a hood does, goes with the cloth beside it.
	const loose = () => Array.from({ length: n }, (_, i) => i).some((i) => !grip.subarray(i * joints, (i + 1) * joints).some((w) => w));
	for (let pass = 0; pass < passes || loose(); pass++) {
		if (pass > 200) throw Error('the cloth is not on the body');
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
export function woven(faces, flat) {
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
export function spread(values, links, amount) {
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
export function ironed(x, links, passes) {
	for (let k = 0; k < passes; k++) x = spread(spread(x, links, 0.5), links, -0.52);
	return x;
}
// Where an arm folds the shirt small, its layers get closer than the points of
// the drape can keep apart, and cross. A knit gives there instead of folding: even
// out what turns by more than 70 degrees from one triangle to the next.
export function opened(x, faces, links) {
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
export function evened(x, edges, rings, links, passes) {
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
export function normals(x, faces) {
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

// The studio's context has the rig in its own shape. Take what a drape needs.
export function fit(ctx) {
	ctx.group.updateMatrixWorld(true);
	const at = new Map(ctx.skeleton.bones.map((b) => [b, b.getWorldPosition(V())]));
	return { joints: ctx.joints, triangles: ctx.triangles, skinIndex: ctx.skinIndex, skinWeight: ctx.skinWeight, skeleton: ctx.skeleton, origin: (b) => at.get(b) };
}
