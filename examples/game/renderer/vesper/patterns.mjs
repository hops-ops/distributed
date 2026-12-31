// Shared blocks for fitted clothing. Work in Vesper rest-pose metres.
// The torso, inseam, limb axes and shoe last come from the studio fitters.
import * as T from 'three';
import { draft, tailor } from '/src/wardrobe.js';
import { sections } from '/src/denim.js';

const { sin, cos, abs, PI, exp } = Math;
export const V = (...v) => new T.Vector3(...v);
export const tau = 2 * PI;
export const clamp = (x) => Math.min(1, Math.max(0, x));
export const smooth = (x) => clamp(x) ** 2 * (3 - 2 * clamp(x));
export const bell = (x) => exp(-x * x);
export const mix = (a, b, t) => a + t * (b - a);
export const power = (x, n) => Math.sign(x) * abs(x) ** n;
export const sides = [-1, 1];
export const prefix = (side) => (side > 0 ? 'left_' : 'right_');
export const ink = 0x1c1c22,
	ivory = 0xe1dfd3,
	steel = 0xa3acb0,
	gold = 0xc58d4e,
	hide = 0x693622,
	welt = 0x3e2921;
export const neutral = 0x888888;

// The part of a geometry some of its triangles use.
export function subset(g, indices) {
	const used = [...new Set(indices)];
	const remap = new Map(used.map((id, j) => [id, j]));
	const out = new g.constructor();
	out.setIndex(Array.from(indices, (id) => remap.get(id)));
	const gather = (src) => {
		const n = src.itemSize;
		const values = new src.array.constructor(used.length * n);
		used.forEach((id, j) => values.set(src.array.subarray(id * n, id * n + n), j * n));
		const attr = new src.constructor(values, n, src.normalized);
		attr.name = src.name;
		return attr;
	};
	for (const [key, src] of Object.entries(g.attributes)) out.setAttribute(key, gather(src));
	out.morphTargetsRelative = g.morphTargetsRelative;
	for (const [key, attrs] of Object.entries(g.morphAttributes))
		out.morphAttributes[key] = attrs.map(gather);
	return out;
}

// How far a slice of the body reaches from its axis, along evenly spaced
// rays. Cloth spans a hollow: only the convex outline counts. A ray that
// misses the slice is Infinity.
function reach(points, rays) {
	const turn = (a, b, c) => (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
	const half = (list) => {
		const hull = [];
		for (const q of list) {
			while (hull.length > 1 && turn(hull.at(-2), hull.at(-1), q) <= 0) hull.pop();
			hull.push(q);
		}
		return hull.slice(0, -1);
	};
	points.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
	const hull = [...half(points), ...half(points.reverse())];
	return Array.from({ length: rays }, (_, j) => {
		const a = (tau * j) / rays;
		// Follow a ray from the axis to where it leaves the slice. Above the
		// shoulder an arm's axis can lie outside it.
		let enter = 0,
			leave = Infinity;
		for (const [i, [u, w]] of hull.entries()) {
			const [nu, nw] = hull[(i + 1) % hull.length];
			const out = (nw - w) * sin(a) - (nu - u) * cos(a),
				far = (nw - w) * u - (nu - u) * w;
			if (out > 1e-9) leave = Math.min(leave, far / out);
			else if (out < -1e-9) enter = Math.max(enter, far / out);
			else if (far < 0) return Infinity;
		}
		return enter < leave ? leave : Infinity;
	});
}

export function patternBook(ctx) {
	const kit = tailor(ctx),
		body = draft(ctx),
		joints = ctx.joints,
		measure = sections(ctx);
	const { grid, piping, section } = kit;
	const { trunk, torsoWeights } = body;
	const strip = (mat, color, n, m, f) => grid(mat, color, n, m, (u, v) => f(u * tau, v), true);
	const seam = (mat, color, r, n, f) => piping(mat, color, r, n, f, 4);
	const ring = (mat, color, r, n, f) => seam(mat, color, r, n, (t) => f(t * tau));
	const line = (mat, color, r, p, q) => seam(mat, color, r, 1, (t) => p.clone().lerp(q, t));
	const chest = (name) => section(name, torsoWeights);

	// A sleeve takes its section from the arm inside it. Slice the arm
	// across a limb's axis and keep the convex outline of each slice. Cloth
	// spans a hollow such as the inside of the elbow. It never follows one.
	function outline(limb, side, first, last, joined = -Infinity) {
		const { positions: p, template } = ctx;
		const o = limb.surface(0, 0, 0, 0),
			d = limb.surface(0, 1, 0, 0).sub(o),
			x = limb.surface(PI / 2, 0, 1, 0).sub(o),
			z = limb.surface(0, 0, 0, 1).sub(o);
		const length = d.lengthSq();
		const flesh = [];
		for (let i = 0; i < p.length; i += 3) {
			if (template[i] * side < 0.17) continue;
			const q = V(p[i], p[i + 1], p[i + 2]).sub(o);
			// The rest pose holds the arm away from the flank, out of reach.
			if (Math.hypot(q.dot(x), q.dot(z)) < 0.09) flesh.push([q.dot(d) / length, q.dot(x), q.dot(z)]);
		}
		const step = 0.05,
			rays = 48;
		const slice = (t) =>
			reach(
				flesh.filter((q) => abs(q[0] - t) <= 1.2 * step).map(([, u, w]) => [u, w]),
				rays
			);
		// Work up the limb. Where it joins the body a slice is open on the
		// inside and takes in the chest and the back. There a ray never
		// narrows, and widens no faster than a deltoid does.
		const rows = [];
		for (let t = last; t > first - step / 2; t -= step) {
			const row = slice(t);
			for (const [j, r] of row.entries()) {
				if (t < joined) row[j] = Math.min(Math.max(r < Infinity ? r : 0, rows[0][j]), 1.04 * rows[0][j]);
				if (!(row[j] > 0.01 && row[j] < 0.11)) throw Error('the arm axis left the arm at ' + t);
			}
			rows.unshift(row);
		}
		return (a, t) => {
			const row = Math.min(rows.length - 1.001, Math.max(0, (t - first) / step));
			const ray = ((((a / tau) % 1) + 1) % 1) * rays;
			const i = Math.floor(row),
				j = Math.floor(ray);
			const along = (k) => mix(rows[i][k % rays], rows[i + 1][k % rays], row - i);
			return mix(along(j), along(j + 1), ray - j);
		};
	}

	function arm(side) {
		const upper = body.limb(side, 'arm', 'elbow'),
			lower = body.limb(side, 'elbow', 'hand');
		const shoulder = joints[upper.id],
			elbow = joints[lower.id],
			wrist = joints[prefix(side) + 'hand'];
		const axis = wrist.clone().sub(shoulder).normalize();
		const bind = (p) => {
			const t = p.clone().sub(elbow).dot(axis);
			if (t < -0.13) return ['spine_3', upper.id, smooth((t + elbow.distanceTo(shoulder) + 0.085) / 0.114)];
			return [upper.id, lower.id, smooth(0.49 + t / 0.165)];
		};
		// Past the elbow each axis leaves the other limb. Its last slice
		// carries on through the blend.
		const above = outline(upper, side, -0.25, 1, 0.35),
			below = outline(lower, side, 0, 0.9);
		// Use one continuous surface across the elbow. A blend between axes
		// avoids a kink where the hand rotates inward in the neutral pose.
		// The pad is the whole clearance between the arm and the cloth.
		const cut = (a, t, pad = 0) => {
			const q = smooth((t - 0.79) / 0.4);
			const on = (limb, radius, t) => {
				const r = radius(a, t) + pad;
				return limb.surface(a, t, r, r);
			};
			if (q === 0) return on(upper, above, t);
			if (q === 1) return on(lower, below, t - 1);
			return on(upper, above, t).lerp(on(lower, below, t - 1), q);
		};
		const at = (a, t, pad = 0) => {
			const bend = bell((t - 1) / 0.29),
				roll = bell((t - 1.74) / 0.18);
			const wave =
				(0.0013 + 0.0028 * bend + 0.0029 * roll) * sin(36 * t + 1.6 * sin(4 * a + 9 * t)) +
				0.0018 * cos(6 * a + t * 4);
			return cut(a, t, wave + pad);
		};
		return { bind, at, cut, upper, lower };
	}

	// The trunk as the body has it: how far each level slice reaches from the
	// spine's axis, up to the root of the neck. Slices leave out the arms and
	// close over the armholes, then blend with their neighbors as cloth does.
	function figure() {
		const { positions: p, template, triangles } = ctx;
		const low = 0.86,
			step = 0.01,
			rays = 72;
		const levels = Array.from({ length: 62 }, (_, j) => low + j * step);
		const slices = levels.map(() => []);
		const height = levels.map(body.Y);
		for (let i = 0; i < triangles.length; i += 3) {
			const [a, b, c] = [0, 1, 2].map((j) => 3 * triangles[i + j]);
			const inside = (v) => {
				const y = template[v + 1];
				return y > 0.75 && abs(template[v]) < 0.172 + 0.035 * smooth((y - 1.27) / 0.05);
			};
			if (!inside(a) || !inside(b) || !inside(c)) continue;
			for (const [v, w] of [[a, b], [b, c], [c, a]]) {
				const [lo, hi] = p[v + 1] < p[w + 1] ? [v, w] : [w, v];
				for (let j = height.findIndex((y) => y > p[lo + 1]); j >= 0 && height[j] <= p[hi + 1]; j++) {
					const t = (height[j] - p[lo + 1]) / (p[hi + 1] - p[lo + 1]);
					slices[j].push([mix(p[lo], p[hi], t), mix(p[lo + 2], p[hi + 2], t)]);
				}
			}
		}
		let rows = slices.map((points) => reach(points, rays));
		const kernel = [1, 4, 6, 4, 1].map((w) => w / 16);
		const blur = (at) =>
			rows.map((row, j) => row.map((_, i) => kernel.reduce((sum, w, k) => sum + w * at(i, j, k - 2), 0)));
		rows = blur((i, j, k) => rows[j][(i + k + rays) % rays]);
		rows = blur((i, j, k) => rows[Math.min(rows.length - 1, Math.max(0, j + k))][i]);
		if (rows.flat().some((r) => !(r > 0.03 && r < 0.3))) throw Error('a slice of the trunk is open');
		return (a, h) => {
			const row = Math.min(rows.length - 1.001, Math.max(0, (h - low) / step));
			const ray = ((((a / tau) % 1) + 1) % 1) * rays;
			const j = Math.floor(row),
				i = Math.floor(ray);
			const along = (k) => mix(rows[j][k % rays], rows[j + 1][k % rays], row - j);
			return mix(along(i), along(i + 1), ray - i);
		};
	}

	const legBind = (p) => {
		const side = prefix(p.x),
			k = joints[side + 'knee'].y,
			h = joints[side + 'leg'].y;
		if (p.y > h) return ['hips', 'spine_1', 0.31 * smooth((p.y - joints.hips.y) / 0.115)];
		if (p.y > (k + h) / 2)
			return [
				'hips',
				side + 'leg',
				smooth((h - p.y) / 0.175) * smooth(abs(p.x) / 0.064 + Math.max(0, (h - p.y) / (h - k) - 0.402) * 11)
			];
		return [side + 'leg', side + 'knee', smooth(0.5 + (k - p.y) / 0.17)];
	};
	// Front at zero, outside seam at pi/2, back at pi, on both legs.
	function thigh(side) {
		return (a, h, pad = 0) => {
			const [lo, hi, cz, rz, y] = measure(h);
			const x = (hi + lo) / 2 + ((hi - lo) / 2 + pad) * sin(a);
			return V(side * x, y, cz + (rz + pad) * cos(a));
		};
	}
	return {
		...kit,
		...body,
		ctx,
		joints,
		arm,
		figure,
		thigh,
		legBind,
		measure,
		chest,
		trunk,
		strip,
		seam,
		ring,
		line
	};
}
