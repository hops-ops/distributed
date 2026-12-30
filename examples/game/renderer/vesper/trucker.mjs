// The denim trucker jacket, cut the way a tailor cuts one. Every piece is a
// panel: a map from the unit square onto the jacket's surface. Panels meet at
// seams, where the upper layer laps over the lower, and end in edges with the
// thickness of turned cloth. Large folds are part of the surface, so whatever
// is sewn on it follows them. Fine folds belong to the shader and the photograph.
//
// All of it is one mesh in the jacket's own denim. Beside the usual
// attributes it carries `seam`, the distance to the nearest seam in metres,
// from which cloth.wgsl draws the topstitching and the wear.
import * as T from 'three';
import { MeshoptSimplifier } from 'three/addons/libs/meshopt_simplifier.module.js';
import { V, tau, clamp, smooth, bell, mix, sides, neutral, subset } from '/patterns.mjs';

const { sin, cos, abs, min, max, hypot, sqrt, PI } = Math;
// Heights of the cut, on the neutral figure the drafting functions use.
const HEM = 0.923,
	BAND = 0.972,
	PIT = 1.243,
	YOKE = 1.337,
	THROAT = 1.395;

// How a side of a panel is finished: columns of vertices from the side
// inward, as [distance, lift]. A lap ends in a wall onto the layer below and
// is raised as far as the seam allowance under it. A free edge turns around
// and shows its inside. A side under another panel runs on beneath it.
const FAR = 0.03;
// Texture tiles in a metre. A tile of twill has 64 threads, 0.4 mm apart.
const TILES = 37.5;
const finish = {
	lap: [[0, -0.0012], [0.0004, 0.0013], [0.0019, 0.0021], [0.0093, 0.002], [0.0128, 0.0003]],
	free: [[0.03, -0.0034], [0.0012, -0.0036], [-0.0009, -0.0012], [0.0006, 0.0011], [0.0024, 0.0017], [0.011, 0.0012]],
	under: [[-0.006, -0.0007]],
	none: [[0, 0]]
};
// The seam coordinate: 0 at the edge of a lap and FAR away from any seam, so
// its two rows of stitches lie at fixed values. Edges have one row, which is
// the outer of the two. From FAR it runs up to 2 FAR at a side that goes
// under a lap. Nothing crosses a row of stitches on the way between them.
const single = 0.0053,
	TWIN = 0.0085;
const coordinate = {
	lap: (d) => min(FAR, max(0, d)),
	edge: (d) => min(FAR, max(0, d) + single),
	free: (d) => min(FAR, max(0, d) + single),
	under: (d) => 2 * FAR - min(FAR, max(0, d)),
	none: () => FAR
};

// Spread n columns over a length between two finished sides.
function columns(length, n, first, last) {
	const a = finish[first === 'edge' ? 'lap' : first],
		b = finish[last === 'edge' ? 'lap' : last];
	const start = a.at(-1)[0],
		stop = length - b.at(-1)[0];
	const within = (d) => min(d, 0.45 * length);
	const out = a.map(([d, lift]) => ({ d: within(d), lift, from: within(d), to: length - within(d) }));
	for (let i = 1; i < n; i++) {
		const d = mix(start, stop, i / n);
		out.push({ d, lift: 0, from: d, to: length - d });
	}
	for (const [d, lift] of [...b].reverse())
		out.push({ d: length - within(d), lift, from: length - within(d), to: within(d) });
	return out;
}

// A curve through points of the pattern, by the length it has on the body.
function rope(place, ...pieces) {
	const points = pieces.flatMap((piece, j) =>
		Array.from({ length: 33 - (j > 0) }, (_, i) => piece((i + (j > 0)) / 32))
	);
	const length = [0];
	for (let i = 1; i < points.length; i++)
		length.push(length[i - 1] + place(...points[i]).distanceTo(place(...points[i - 1])));
	return (t) => {
		const s = t * length.at(-1);
		let i = 1;
		while (i < points.length - 1 && length[i] < s) i++;
		const w = (s - length[i - 1]) / max(1e-6, length[i] - length[i - 1]);
		return points[i].map((x, k) => mix(points[i - 1][k], x, w));
	};
}

// Fill the inside of four curves that meet at the corners.
function patch(bottom, top, left, right) {
	const [p, q, r, s] = [bottom(0), bottom(1), top(0), top(1)];
	return (u, v) => {
		const [b, t, l, e] = [bottom(u), top(u), left(v), right(v)];
		return b.map(
			(_, k) =>
				mix(b[k], t[k], v) +
				mix(l[k], e[k], u) -
				mix(mix(p[k], q[k], u), mix(r[k], s[k], u), v)
		);
	};
}

// Smooth interpolation through [x, y] knots.
const through = (knots) => (x) => {
	let i = 1;
	while (i < knots.length - 1 && knots[i][0] < x) i++;
	const [a, b] = [knots[i - 1], knots[i]];
	return mix(a[1], b[1], smooth((x - a[0]) / (b[0] - a[0])));
};

// A crease between two points: a crest with a shallow trough at either side,
// steeper on one of them, that fades out toward its ends.
function crease([x0, y0], [x1, y1], width, depth) {
	const length = hypot(x1 - x0, y1 - y0),
		[dx, dy] = [(x1 - x0) / length, (y1 - y0) / length];
	return (x, y) => {
		const t = ((x - x0) * dx + (y - y0) * dy) / length;
		if (t < 0 || t > 1) return 0;
		const across = (y - y0) * dx - (x - x0) * dy + 0.16 * length * sin(PI * t);
		const q = (across / width) * (across > 0 ? 1 : 0.7);
		return depth * (1 - 0.9 * q * q) * Math.exp(-q * q) * smooth(t / 0.3) * smooth((1 - t) / 0.45);
	};
}

export function trucker(k) {
	const { ctx, joints, Y } = k;
	const mesh = { position: [], uv: [], seam: [], pull: [], index: [] };
	// The bottom of an armhole stays with the ribs when the arm moves. Only
	// toward the shoulder does an arm take the body of the jacket with it.
	const held = ({ y }) => smooth((y - Y(1.235)) / (Y(1.4) - Y(1.235)));

	// Sew one panel. surface maps the unit square to metres. The sides are
	// named as in finish, with edge for a lap that has one row of stitches.
	// A side can also change along its length: sewn(v) is 1 where it laps.
	function panel(surface, nu, nv, { left = 'none', right = 'none', bottom = 'none', top = 'none', lift = 0, flip = false, sewn, stitched = false, pull = (u, v, p) => held(p) } = {}) {
		const measure = (line) => {
			const n = 40,
				at = [0];
			let last = line(0);
			for (let i = 1; i <= n; i++) {
				const next = line(i / n);
				at.push(at[i - 1] + next.distanceTo(last));
				last = next;
			}
			const length = at[n];
			// Metres along the line to its parameter. Run on past both ends.
			const find = (d) => {
				if (d <= 0) return d / max(1e-6, at[1] * n);
				if (d >= length) return 1 + (d - length) / max(1e-6, (length - at[n - 1]) * n);
				let i = 1;
				while (at[i] < d) i++;
				return (i - (at[i] - d) / (at[i] - at[i - 1])) / n;
			};
			return { length, find };
		};
		const cols = columns(1, nu, left, right).length,
			rows = columns(1, nv, bottom, top).length;
		const across = Array.from({ length: rows }, (_, j) => measure((t) => surface(t, clamp((j - 1) / max(1, rows - 3)))));
		const along = Array.from({ length: cols }, (_, i) => measure((t) => surface(clamp((i - 1) / max(1, cols - 3)), t)));
		const wide = across.map(({ length }) => columns(length, nu, left, right)),
			high = along.map(({ length }) => columns(length, nv, bottom, top));
		const origin = mesh.position.length;
		const h = 0.004;
		for (let j = 0; j < rows; j++)
			for (let i = 0; i < cols; i++) {
				const a = wide[j][i],
					b = high[i][j];
				const u = across[j].find(a.d),
					v = along[i].find(b.d);
				const p = surface(u, v);
				const n = surface(u + h, v).sub(surface(u - h, v)).cross(surface(u, v + h).sub(surface(u, v - h)));
				n.normalize().multiplyScalar(flip ? -1 : 1);
				const lap = sewn ? sewn(v) : 1;
				const relief = a.lift < 0 || b.lift < 0 ? min(a.lift, b.lift) : max(a.lift * lap, b.lift);
				mesh.position.push(p.addScaledVector(n, lift + relief));
				mesh.pull.push(pull(u, v, p));
				mesh.uv.push(TILES * (a.d - wide[j].at(-1).d / 2), TILES * b.d);
				const near = [
					sewn && lap < 0.5 ? 2 * FAR - min(FAR, max(0, a.to)) : coordinate[right](a.to),
					coordinate[left](a.from),
					coordinate[bottom](b.from),
					coordinate[top](b.to)
				];
				const over = min(...near),
					under = max(...near);
				mesh.seam.push(stitched ? TWIN : over < FAR / 2 || FAR - over >= under - FAR ? min(over, FAR) : under);
				if (i && j) {
					const c = origin + j * cols + i;
					const [q, r, s] = [c - cols - 1, c - cols, c - 1];
					mesh.index.push(...(flip ? [q, s, r, r, s, c] : [q, r, s, r, c, s]));
				}
			}
	}

	// An aged shank button: a domed rim around a sunken middle.
	const metal = { position: [], index: [], weightAt: [], pull: [] };
	function button(center, lift, axis) {
		const x = V(0, 1, 0).cross(axis).normalize(),
			y = axis.clone().cross(x);
		const profile = [[0.0088, -0.004], [0.0088, 0.0006], [0.0074, 0.0021], [0.0058, 0.0012], [0, 0.0014]];
		const n = 14,
			origin = metal.position.length;
		for (const [j, [r, z]] of profile.entries())
			for (let i = 0; i < n; i++) {
				const a = (tau * i) / n;
				metal.position.push(center.clone().addScaledVector(axis, lift + z - 0.004).addScaledVector(x, r * cos(a)).addScaledVector(y, r * sin(a)));
				metal.weightAt.push(center);
				metal.pull.push(center.y < Y(HEM) || abs(center.x) > 1.6 * joints.left_arm.x ? 1 : held(center));
				if (!j) continue;
				const c = origin + j * n + i,
					d = origin + j * n + ((i + 1) % n);
				metal.index.push(c - n, d - n, c, ...(j < profile.length - 1 ? [d - n, d, c] : []));
			}
	}

	// The body of the jacket hangs from the chest and the shoulder blades to
	// its waistband, which holds it in. Between them the cloth spans the
	// waist and the hollow of the back.
	const body = k.figure();
	const step = 0.01,
		levels = Array.from({ length: 58 }, (_, j) => 0.9 + j * step),
		rays = 72;
	const hung = Array.from({ length: rays }, (_, i) => {
		const a = (tau * i) / rays;
		const ease = 0.02 + 0.008 * smooth(1.6 * cos(a));
		const snug = max(...levels.filter((h) => h < BAND).map((h) => body(a, h))) + ease;
		const lying = levels.map((h) => body(a, h) + 0.011 + 0.007 * smooth((1.42 - h) / 0.1));
		const low = levels.findIndex((h) => h > BAND + 0.015),
			high = levels.findIndex((h) => h > 1.3);
		lying[low] = max(lying[low], snug + 0.005);
		return levels.map((h, j) => {
			if (j < low) return mix(snug + 0.002, lying[low], smooth((h - BAND + 0.004) / 0.018));
			let r = lying[j];
			for (let p = low; p < j; p++)
				for (let q = j + 1; q <= high; q++) r = max(r, mix(lying[p], lying[q], (j - p) / (q - p)));
			return r;
		});
	});
	const hang = levels.map((_, j) => hung.map((ray) => ray[j]));
	const radius = (a, h) => {
		const row = min(levels.length - 1.001, max(0, (h - 0.9) / step)),
			ray = ((((a / tau) % 1) + 1) % 1) * rays;
		const j = Math.floor(row),
			i = Math.floor(ray);
		const on = (n) => mix(hang[j][n % rays], hang[j + 1][n % rays], row - j);
		return mix(on(i), on(i + 1), ray - i);
	};
	const flat = (a, h) => {
		const r = radius(a, h);
		return V(r * sin(a), Y(h), r * cos(a));
	};

	// Folds of the trunk, placed by angle times 0.17 and height, both metres.
	const pulls = sides.flatMap((side) => {
		const at = (a, h) => [side * a * 0.17, h];
		const j = side > 0 ? 0 : 0.012;
		return [
			// From the armpit across the chest, and round to the shoulder blade.
			crease(at(1.44, 1.29 - j), at(0.8, 1.2 - j), 0.015, 0.006),
			crease(at(1.54, 1.24), at(0.78, 1.115 + j), 0.017, 0.0075),
			crease(at(1.5, 1.17 + j), at(0.95, 1.035), 0.017, 0.006),
			crease(at(1.72, 1.3 - j), at(2.5, 1.235), 0.016, 0.006),
			crease(at(1.62, 1.23), at(2.55, 1.115 - j), 0.018, 0.0075),
			crease(at(1.75, 1.15), at(2.6, 1.04 + j), 0.017, 0.006),
			// Slack that settles above the waistband.
			crease(at(0.7, 1.018 + j / 2), at(1.66, 1.036), 0.015, 0.006),
			crease(at(1.4, 1.004), at(2.55, 1.022 - j / 2), 0.015, 0.0075),
			crease(at(2.1, 1.056), at(3.1, 1.03 + j), 0.016, 0.005),
			crease(at(2.7, 1.1 + j), at(1.95, 1.075), 0.015, 0.004),
			// The front hangs from the yoke in soft vertical folds.
			crease(at(0.6, 1.2), at(0.66, 0.985), 0.015, 0.004 + j / 8),
			crease(at(1.0, 1.14), at(0.9, 0.985), 0.015, 0.0045)
		];
	});
	const fold = (a, h) => {
		const x = (a > PI ? a - tau : a) * 0.17;
		let d = 0;
		for (const f of pulls) d += f(x, h);
		// Gathers where the waistband is sewn on.
		const gather = bell((h - BAND - 0.012) / 0.017);
		d += gather * 0.0021 * sin(x * 165 + 2.2 * sin(x * 41)) * (0.5 + 0.5 * sin(x * 23 + 1));
		return d + 0.0012 * sin(31 * x + 9 * h) * smooth((1.3 - h) / 0.1);
	};
	const facing = (a, h) => {
		const e = 0.012;
		const n = flat(a + e, h).sub(flat(a - e, h)).cross(flat(a, h + e / 2).sub(flat(a, h - e / 2)));
		return n.normalize();
	};
	const on = (a, h) => flat(a, h).addScaledVector(facing(a, h), fold(((a % tau) + tau) % tau, h));

	// Angles where the surface is x metres from the middle, front and back.
	const across = (h, x, back = 0) => {
		let lo = 0,
			hi = PI / 2;
		for (let i = 0; i < 24; i++) {
			const a = (lo + hi) / 2;
			if (radius(back ? PI - a : a, h) * sin(a) < x) lo = a;
			else hi = a;
		}
		return back ? PI - lo : lo;
	};
	const level = (a, r, lo, hi) => {
		for (let i = 0; i < 24; i++) {
			const h = (lo + hi) / 2;
			if (radius(a, h) > r) lo = h;
			else hi = h;
		}
		return lo;
	};
	const wide = joints.left_arm.x / 0.198;

	// Front edges hang apart, a little wider at the hem.
	const parted = through([[HEM, 0.071], [1.1, 0.062], [1.3, 0.056], [THROAT, 0.06]]);
	const edge = (h) => across(h, parted(h));
	// Above the throat the seams beside the placket run straight up to the
	// neckline, so the corners of the panels there meet.
	const upTo = (f) => (h) => f(min(h, THROAT));
	const placket = upTo((h) => edge(h) + 0.043 / radius(edge(h), h));
	// The rest of the front divides what is left beside the placket.
	const share = (h, t) => across(h, mix(parted(h) + 0.043, wide * 0.2, t));
	const inner = (h) => share(h, 0.16);
	const outer = (h) => share(h, mix(0.5, 0.7, smooth((h - BAND) / (YOKE - BAND))));
	const rear = (h) => across(h, wide * mix(0.086, 0.112, smooth((h - BAND) / (YOKE - BAND))), 1);
	const flank = PI / 2 + 0.05;

	// The armhole: up from the armpit, narrow across the chest and the back,
	// to the dropped shoulder.
	const drop = joints.left_arm.x + 0.02;
	const tip = level(PI / 2, drop, 1.38, 1.46);
	const root = radius(flank, PIT) * sin(flank);
	const armhole = (back) => (v) => {
		const h = mix(PIT, tip, v);
		const x = mix(root, drop, v) - (back ? 0.006 : 0.017) * sin(PI * clamp(v));
		// Round the bottom under the arm and the top over the shoulder.
		const turn = (w) => sqrt(1 - (1 - clamp(w)) ** 2);
		const a = mix(flank, across(h, min(x, 0.995 * radius(PI / 2, h)), back), turn(v / 0.3));
		return [mix(PI / 2, a, turn((1 - v) / 0.34)), h];
	};
	const cross = (YOKE - PIT) / (tip - PIT);

	// The neckline is an ellipse around the root of the neck. In front it
	// drops to the placket.
	const around = (a) => 1.05 * body(a, 1.465) + 0.013;
	const ahead = around(0.6),
		behind = around(PI),
		beside = around(1.25);
	const neckline = (a) => {
		const c = (ahead - behind) / 2,
			d = (ahead + behind) / 2;
		const [sx, cz] = [sin(a) / beside, cos(a) / d];
		const m = sx * sx + cz * cz,
			n = (cz * c) / d;
		const r = (n + sqrt(n * n + m * (1 - (c / d) ** 2))) / m;
		return mix(level(a, r, 1.36, 1.468), THROAT, smooth((1.35 - a) / 0.75));
	};

	const line = (f, h0, h1) => (t) => [f(mix(h0, h1, t)), mix(h0, h1, t)];
	const flatLine = (a0, a1, h) => (t) => [mix(a0, a1, t), h];
	const collarSeam = (a0, a1) => (t) => [mix(a0, a1, t), neckline(mix(a0, a1, t))];
	const cut = (...curves) => patch(...curves.map((c) => rope(flat, ...[c].flat())));
	const neckside = PI / 2;
	const shoulder = (t) => [mix(neckside, PI / 2, t), mix(neckline(neckside), tip, t)];
	const throat = placket(THROAT);
	// The neckline climbs too steeply for the yoke to run on beneath the
	// placket by itself, so cut it wider there.
	const tucked = upTo((h) => placket(h) - 0.008 / radius(placket(h), h));

	for (const side of sides) {
		const flip = side < 0;
		const sewnOn = (pattern) => (u, v) => {
			const [a, h] = pattern(u, v);
			return on(side * a, h);
		};
		const sides4 = (l, r, h0, h1) => cut(flatLine(l(h0), r(h0), h0), flatLine(l(h1), r(h1), h1), line(l, h0, h1), line(r, h0, h1));
		// Front panels, from the placket to the side seam.
		panel(sewnOn(sides4(placket, inner, BAND, YOKE)), 5, 34, { left: 'under', right: 'lap', bottom: 'under', top: 'under', flip });
		const pocketed = sides4(inner, outer, BAND, YOKE);
		panel(sewnOn(pocketed), 5, 34, { left: 'under', right: 'lap', bottom: 'under', top: 'under', flip });
		const seam = [(t) => [flank, mix(BAND, PIT, t)], (t) => armhole(0)(t * cross)];
		const low = (PIT - BAND) / (YOKE - BAND);
		panel(
			sewnOn(cut(flatLine(outer(BAND), flank, BAND), flatLine(outer(YOKE), armhole(0)(cross)[0], YOKE), line(outer, BAND, YOKE), seam)),
			15,
			44,
			{ left: 'under', right: 'lap', bottom: 'under', top: 'under', flip }
		);
		// Back panel beside the shoulder blade. Below the armpit the front
		// laps over it, above it laps over the sleeve.
		panel(
			sewnOn(
				cut(
					flatLine(rear(BAND), flank, BAND),
					flatLine(rear(YOKE), armhole(1)(cross)[0], YOKE),
					line(rear, BAND, YOKE),
					[seam[0], (t) => armhole(1)(t * cross)]
				)
			),
			16,
			44,
			{ left: 'under', right: 'lap', bottom: 'under', top: 'under', flip: !flip, sewn: (v) => smooth((v - low + 0.02) / 0.03) }
		);
		// Front yoke, over the panels and the sleeve.
		panel(
			sewnOn(
				cut(
					flatLine(tucked(YOKE), armhole(0)(cross)[0], YOKE),
					[collarSeam(tucked(THROAT), neckside), shoulder],
					line(tucked, YOKE, neckline(tucked(THROAT))),
					(t) => armhole(0)(mix(cross, 1, t))
				)
			),
			18,
			14,
			{ right: 'lap', bottom: 'lap', top: 'under', flip }
		);
		// The placket: a band of two layers from the waistband to the collar.
		panel(
			sewnOn(cut(flatLine(edge(BAND), placket(BAND), BAND), collarSeam(edge(THROAT), throat), line(edge, BAND, neckline(edge(THROAT))), line(placket, BAND, neckline(throat)))),
			3,
			40,
			{ left: 'free', right: 'edge', bottom: 'under', top: 'under', lift: 0.0018, flip }
		);
		// The pocket bag shows as a pointed line of stitches below its flap.
		panel(
			sewnOn((u, v) => {
				const h = mix(1.226 - 0.02 * (1 - abs(2 * u - 1)), YOKE - 0.016, v);
				return [mix(inner(h), outer(h), u), h];
			}),
			6,
			5,
			{ bottom: 'lap', lift: 0.0009, flip }
		);
		const flap = (u, v) => {
			const reach = 0.033 + 0.02 * clamp(1 - abs(2 * u - 1)) ** 1.35;
			const h = YOKE - 0.008 - (1 - v) * reach;
			return [share(h, mix(0.01, 0.96, u)), h];
		};
		panel(sewnOn(flap), 10, 5, { left: 'free', right: 'free', bottom: 'free', top: 'edge', lift: 0.0046, flip });
		// A welt for the hand, pitched toward it.
		const welt = (u, v) => [mix(1.13, 1.235, v) + mix(-0.05, 0.05, u), mix(1.0, 1.125, v)];
		panel(sewnOn(welt), 2, 8, { left: 'free', right: 'free', bottom: 'free', top: 'free', lift: 0.0038, flip });
	}
	// The back, in one piece between its two seams, below one wide yoke.
	const mirrored = (f) => (t) => {
		const [a, h] = f(t);
		return [tau - a, h];
	};
	const onto = (pattern) => (u, v) => on(...pattern(u, v));
	panel(
		onto(
			cut(
				flatLine(rear(BAND), tau - rear(BAND), BAND),
				flatLine(rear(YOKE), tau - rear(YOKE), YOKE),
				line(rear, BAND, YOKE),
				mirrored(line(rear, BAND, YOKE))
			)
		),
		16,
		34,
		{ left: 'lap', right: 'lap', bottom: 'under', top: 'under' }
	);
	const nape = armhole(1)(cross)[0];
	panel(
		onto(
			cut(
				flatLine(nape, tau - nape, YOKE),
				[(t) => shoulder(1 - t), collarSeam(neckside, tau - neckside), mirrored(shoulder)],
				(t) => armhole(1)(mix(cross, 1, t)),
				mirrored((t) => armhole(1)(mix(cross, 1, t)))
			)
		),
		44,
		14,
		{ left: 'lap', right: 'lap', bottom: 'lap', top: 'lap' }
	);
	panel(
		(u, v) => {
			const h = mix(HEM, BAND + 0.004, v);
			return on(mix(edge(BAND), tau - edge(BAND), u), h);
		},
		72,
		3,
		{ left: 'free', right: 'free', bottom: 'free', top: 'edge', lift: 0.0034 }
	);

	// Tabs that take in the waistband at each side.
	for (const side of sides) {
		const tab = (u, v) => {
			const point = 0.006 * clamp((u - 0.82) / 0.18);
			return on(side * mix(1.5, 1.95, u), mix(HEM + 0.013 + point, BAND - 0.013 - point, v));
		};
		panel(tab, 8, 2, { left: 'free', right: 'free', bottom: 'free', top: 'free', lift: 0.0074, flip: side < 0 });
		button(on(side * 1.9, (HEM + BAND) / 2), 0.0145, facing(side * 1.9, (HEM + BAND) / 2));
	}

	for (const side of sides) {
		// Both arms measure their angle the same way round, front to outside.
		const limb = k.arm(side);
		const arm = (a, t, pad) => limb.cut(side * a, t, pad);
		// Creases of a sleeve, by angle times 0.06 and length, both metres. The
		// inside of the elbow gathers and the forearm stacks on the cuff.
		const creases = [
			// The upper arm hangs from the shoulder in long slack folds.
			crease([0.14, 0.07], [0.03, 0.2], 0.0145, 0.0065),
			crease([0.075, 0.07], [-0.03, 0.15], 0.0125, 0.0055),
			crease([0.16, 0.1], [0.21, 0.23], 0.0145, 0.006),
			crease([0.115, 0.14], [0.0, 0.225], 0.0125, 0.006),
			crease([-0.09, 0.105], [0.03, 0.165], 0.0125, 0.0055),
			crease([0.05, 0.21], [-0.08, 0.26], 0.0105, 0.007),
			crease([0.095, 0.258], [-0.08, 0.284], 0.0105, 0.0085),
			crease([-0.075, 0.314], [0.075, 0.3], 0.0105, 0.0075),
			crease([0.2, 0.3], [0.09, 0.25], 0.012, 0.005),
			crease([0.1, 0.338], [-0.04, 0.35], 0.0105, 0.006),
			crease([0.03, 0.33], [0.15, 0.375], 0.0115, 0.0055),
			crease([0.115, 0.385], [-0.07, 0.402], 0.0105, 0.0065),
			crease([-0.12, 0.42], [0.06, 0.432], 0.0095, 0.007),
			crease([0.15, 0.448], [-0.02, 0.442], 0.009, 0.006),
			crease([0.24, 0.42], [0.1, 0.41], 0.0095, 0.005)
		];
		const gather = (a, t) => {
			const y = 0.272 * t + (side > 0 ? 0 : 0.006);
			let d = 0;
			for (const x of [a, a - tau, a + tau]) for (const f of creases) d += f(0.06 * x, y);
			return d * smooth((t - 0.18) / 0.2);
		};
		const start = PI + 0.25,
			cuffed = 1.735,
			end = 1.94;
		const loose = (a, t) => arm(a, t, 0.0165 - 0.0025 * smooth((t - 1.2) / 0.5) + gather(a, t));
		const axis = loose(0, 0.9).sub(loose(0, 0.5)).normalize();
		// The top of the sleeve is the armhole, by the angle around the arm:
		// front at 0, over the shoulder at PI / 2, the armpit opposite.
		const front = rope(flat, (v) => armhole(0)(v)),
			back = rope(flat, (v) => armhole(1)(v));
		const hole = (a) => {
			const q = (((a + PI / 2) % tau) + tau) % tau;
			const [x, h] = q < PI ? front(q / PI) : back(2 - q / PI);
			return on(side * x, h);
		};
		// Leave the armhole along the shoulder's own slope, then join the arm.
		const sleeve = (a, t) => {
			const join = mix(0.5, 0.72, (1 - sin(a)) / 2);
			if (t >= join) return loose(a, t);
			const p = hole(a),
				q = loose(a, join),
				chord = 0.8 * q.distanceTo(p),
				w = t / join;
			const leave = axis.clone().add(V(side * 0.35 * max(0, sin(a)), 0, 0)).normalize().multiplyScalar(chord);
			const arrive = loose(a, join + 0.02).sub(q).normalize().multiplyScalar(chord);
			const w2 = w * w,
				w3 = w2 * w;
			return p
				.multiplyScalar(2 * w3 - 3 * w2 + 1)
				.addScaledVector(leave, w3 - 2 * w2 + w)
				.addScaledVector(q, 3 * w2 - 2 * w3)
				.addScaledVector(arrive, w3 - w2);
		};
		const flip = side > 0;
		panel((u, v) => sleeve(start + tau * u, cuffed * v), 36, 74, { left: 'under', right: 'lap', bottom: 'under', top: 'under', flip, pull: (u, v, p) => mix(held(p), 1, smooth(v * 2.6)) });
		// The cuff closes over itself behind the wrist, below a short placket.
		const lapped = 0.42;
		panel(
			(u, v) => arm(start - lapped + (tau + lapped) * u, mix(cuffed - 0.015, end, v), 0.0125 + 0.0035 * smooth((u - 0.88) / 0.08)),
			26,
			4,
			{ left: 'free', right: 'free', bottom: 'edge', top: 'free', lift: 0.0034, flip, pull: () => 1 }
		);
		panel((u, v) => sleeve(start + mix(-0.16, 0.12, u), mix(1.5, cuffed, v)), 2, 5, { left: 'free', right: 'free', bottom: 'free', top: 'under', lift: 0.004, flip, pull: () => 1 });
		const link = arm(start - 0.2, (cuffed + end) / 2 - 0.005, 0.0155);
		button(link, 0.0125, link.clone().sub(arm(start - 0.2 + PI, (cuffed + end) / 2, 0.0155)).normalize());
	}

	// The collar stands around the neck, rolls over and lies on the yoke. It
	// is one piece of cloth from the seam to the points.
	const from = edge(THROAT);
	const roll = (q) => 0.036 - 0.027 * (1 - q) ** 3;
	// Over a flat shoulder a little height is a long way, so go by distance.
	const beyond = (a, d) => [a, level(a, radius(a, neckline(a)) + d, 1.36, neckline(a))];
	const half = [
		[across(THROAT - 0.006, 0.142 * wide), THROAT - 0.006],
		beyond(1.2, 0.028),
		beyond(1.6, 0.025),
		[2.25, neckline(2.25) - 0.017],
		[PI, neckline(PI) - 0.017]
	];
	const fallLine = new T.CatmullRomCurve3(
		[...half, ...half.slice(0, -1).reverse().map(([a, h]) => [tau - a, h])].map(([a, h]) => V(a, h, 0))
	);
	const section = (w) => {
		const q = 1 - abs(2 * w - 1);
		const a = mix(from, PI, q);
		const s = on(w > 0.5 ? tau - a : a, neckline(a));
		const rise = roll(q);
		const inward = V(-s.x, 0, -s.z - 0.012).normalize();
		const top = s.clone().addScaledVector(inward, 0.32 * rise).add(V(0, rise, 0));
		const f = fallLine.getPoint(w);
		const e = on(f.x, f.y);
		const outward = inward.clone().negate();
		e.addScaledVector(outward, 0.006).add(V(0, 0.005, 0));
		return new T.CatmullRomCurve3(
			[
				s,
				s.clone().lerp(top, 0.6).addScaledVector(inward, 0.05 * rise),
				top,
				top.clone().addScaledVector(outward, 0.21 * rise).add(V(0, -0.1 * rise, 0)),
				top.clone().lerp(e, 0.55).addScaledVector(outward, 0.006 * smooth(q / 0.2)).add(V(0, 0.003, 0)),
				e
			],
			false,
			'centripetal'
		);
	};
	panel((u, v) => section(clamp(u)).getPoint(clamp(v)), 56, 14, { left: 'free', right: 'free', bottom: 'under', top: 'free', flip: true });

	// Shank buttons on the wearer's right, buttonholes on the left.
	for (let j = 0; j < 6; j++) {
		const h = (HEM + BAND) / 2 + 0.0866 * j;
		const a = edge(h) + 0.0225 / radius(edge(h), h);
		button(on(-a, h), 0.0085, facing(-a, h));
		const wideHole = 0.0085 / radius(a, h);
		panel((u, v) => on(a + mix(-wideHole, wideHole, u), h + 0.005 + mix(-0.002, 0.002, v)), 2, 1, { lift: 0.0046, stitched: true });
	}
	for (const side of sides) {
		const h = YOKE - 0.042;
		const a = share(h, 0.5);
		button(on(side * a, h), 0.0126, facing(side * a, h));
	}

	const skin = weigh(ctx);
	const finished = (name) => ctx.group.getObjectByName(name).material;
	const float = (values, n) => new T.Float32BufferAttribute(values, n);
	const sew = (name, material, { position, index, pull, weightAt = position }, color, extra = {}) => {
		const g = new T.BufferGeometry();
		g.setIndex(index);
		g.setAttribute('position', float(position.flatMap((p) => p.toArray()), 3));
		g.setAttribute('color', float(color, 3));
		for (const [key, value] of Object.entries(extra)) g.setAttribute(key, value);
		const weights = weightAt.map((p, i) => skin(p, pull[i]));
		g.setAttribute('skinIndex', new T.Uint16BufferAttribute(weights.flatMap(([ids]) => ids), 4));
		g.setAttribute('skinWeight', float(weights.flatMap(([, w]) => w), 4));
		g.computeVertexNormals();
		const part = new T.Mesh(extra.seam ? thin(g) : g, material);
		part.name = name;
		ctx.bind(part);
	};
	// Light hardly reaches the armpits, where a lowered arm folds the seam.
	const pits = sides.map((side) => on(side * flank, PIT));
	const dye = new T.Color(neutral).r;
	const shaded = mesh.position.flatMap((p) => {
		const c = dye * (1 - 0.65 * bell(min(...pits.map((pit) => pit.distanceTo(p))) / 0.045));
		return [c, c, c];
	});
	sew('coat_4_Shell_Textile', finished('coat_5_Shell_Textile'), mesh, shaded, {
		uv: float(mesh.uv, 2),
		seam: float(mesh.seam, 1)
	});
	// The buttons are too small to show the scratches mapped onto a buckle.
	const pewter = new T.Color(0x8d8a84).toArray(),
		plain = finished('coat_2_Steel').clone();
	plain.map = plain.normalMap = plain.roughnessMap = plain.metalnessMap = null;
	sew('coat_4_Steel', plain, metal, metal.position.flatMap(() => pewter));
}

// Drop the triangles that a flat piece of cloth does not need. Folds, laps
// and the distance to a seam have to survive it.
function thin(g) {
	const { position, normal, seam, uv } = g.attributes;
	const features = new Float32Array(6 * position.count);
	for (let i = 0; i < position.count; i++)
		features.set([normal.getX(i), normal.getY(i), normal.getZ(i), seam.getX(i), uv.getX(i), uv.getY(i)], 6 * i);
	const [indices] = MeshoptSimplifier.simplifyWithAttributes(
		g.index.array,
		position.array,
		3,
		features,
		6,
		[0.014, 0.014, 0.014, 1.5, 0.3 / TILES, 0.3 / TILES],
		null,
		3 * 21000,
		0.02,
		['LockBorder', 'RegularizeLight']
	);
	return subset(g, indices);
}

// Cloth moves as the body under it does, but more evenly: average the weights
// of the skin within a few centimetres. The collar stays with the shoulders
// when the head turns, and the hem with the pelvis when a leg swings.
function weigh(ctx) {
	const { positions: p, skinIndex, skinWeight, boneIndex } = ctx;
	const names = Object.fromEntries(Object.entries(boneIndex).map(([name, id]) => [id, name]));
	const joint = (id) => {
		const name = names[id];
		if (/^(head|neck|(left|right)_eye)$/.test(name)) return boneIndex.spine_3;
		if (/_(leg|knee|foot|toe)/.test(name)) return boneIndex.hips;
		if (/_hand_/.test(name)) return boneIndex[name.split('_hand')[0] + '_hand'];
		return id;
	};
	const reach = 0.09;
	const cells = new Map();
	const cell = (x, y, z) => [x, y, z].map((v) => Math.floor(v / reach));
	for (let i = 0; i < p.length / 3; i += 2) {
		const key = cell(p[3 * i], p[3 * i + 1], p[3 * i + 2]).join();
		if (!cells.has(key)) cells.set(key, []);
		cells.get(key).push(i);
	}
	const arms = new Set(Object.keys(boneIndex).filter((n) => /_(arm|elbow|hand)/.test(n)).map((n) => boneIndex[n]));
	return ({ x, y, z }, pull) => {
		const [cx, cy, cz] = cell(x, y, z);
		const around = [-1, 0, 1];
		const near = around
			.flatMap((i) => around.flatMap((j) => around.flatMap((l) => cells.get([cx + i, cy + j, cz + l].join()) ?? [])))
			.map((v) => [v, hypot(p[3 * v] - x, p[3 * v + 1] - y, p[3 * v + 2] - z)]);
		const closest = near.reduce((least, [, d]) => min(least, d), reach);
		const sums = new Map();
		for (const [v, d] of near) {
			const share = bell((d - closest) / 0.022);
			if (share < 0.01) continue;
			for (let n = 0; n < 4; n++) {
				const id = joint(skinIndex[4 * v + n]);
				const w = share * skinWeight[4 * v + n],
					arm = arms.has(id) ? w * pull : w;
				sums.set(id, (sums.get(id) ?? 0) + arm);
				if (arm < w) sums.set(boneIndex.spine_3, (sums.get(boneIndex.spine_3) ?? 0) + w - arm);
			}
		}
		const top = [...sums].sort((a, b) => b[1] - a[1]).slice(0, 4);
		if (!top.length) throw Error('the jacket left the body at ' + [x, y, z]);
		const total = top.reduce((sum, [, w]) => sum + w, 0);
		return [
			[0, 1, 2, 3].map((n) => top[n]?.[0] ?? 0),
			[0, 1, 2, 3].map((n) => (top[n]?.[1] ?? 0) / total)
		];
	};
}
