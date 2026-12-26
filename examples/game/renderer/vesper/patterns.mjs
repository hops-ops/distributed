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
		// Use one continuous surface across the elbow. A blend between axes
		// avoids a kink where the hand rotates inward in the neutral pose.
		const at = (a, t, pad = 0) => {
			const q = smooth((t - 0.79) / 0.4),
				bend = bell((t - 1) / 0.29),
				roll = bell((t - 1.74) / 0.18);
			const wave =
				(0.0013 + 0.0028 * bend + 0.0029 * roll) * sin(36 * t + 1.6 * sin(4 * a + 9 * t)) +
				0.0018 * cos(6 * a + t * 4);
			const scale = mix(upper.scale, lower.scale, q);
			const r =
				scale * (t < 1 ? 0.079 - 0.022 * t : 0.055 - 0.022 * (t - 1) + 0.005 * bell((t - 1.35) / 0.27)) +
				wave +
				pad;
			const depth = r + (0.012 - 0.005 * q);
			const x = side * 0.008 * (1 - smooth(t));
			return upper.surface(a, t, r, depth, x).lerp(lower.surface(a, t - 1, r, depth, x), q);
		};
		return { bind, at, upper, lower };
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
