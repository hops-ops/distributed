// Eyes that can be looked into. The studio leaves GNM's cornea off and paints a
// flat iris below the middle of the ball. Here the cornea is put back, the iris
// lies behind it, and every vertex knows how far away the lids are.
// ../src/render/avatar/eye.wgsl looks through the cornea with the same numbers.
import * as T from 'three';
import { clamp, sq, random, lattice, texture } from '/complexion.mjs';

// Millimetres, from the middle of a ball that looks along +z. The cornea is
// flatter than GNM's 7.3 mm sphere, or it comes through Lyra's lids in a blink.
const BALL = 14.6,
	CORNEA = { middle: 6.5, radius: 9 },
	IRIS = 6.3,
	PUPIL = 1.65,
	// Of the map: it lies flat on the front of the eye.
	WIDTH = 29;
// In the light of day. The creator's lamps get less of it back (eye.wgsl).
const WHITE = [0.62, 0.59, 0.55];
// How much of the light on the white beside it an iris gives back, by the distance from
// the middle. With these numbers ours is in the fitting room's Portrait light what the one
// in the person's portraits is: olive around a brown pupil, and greyer at the edge. The
// fourth colour in the menu stands for both (../src/wardrobe.rs).
const TONES = {
	at: [0.41, 0.52, 0.64, 0.76, 0.87],
	Kael: [[0.2, 0.157, 0.062], [0.28, 0.216, 0.088], [0.227, 0.193, 0.103], [0.19, 0.156, 0.11], [0.165, 0.133, 0.1]],
	Lyra: [[0.28, 0.235, 0.108], [0.354, 0.307, 0.155], [0.309, 0.267, 0.175], [0.228, 0.182, 0.15], [0.126, 0.092, 0.08]]
};
// In the portraits the eyes look this much further up between the lids than GNM's.
const UP = (2.5 * Math.PI) / 180;

const smooth = (x) => clamp(x) ** 2 * (3 - 2 * clamp(x));
const step = (a, b, x) => smooth((x - a) / (b - a));
const mix = (a, b, t) => a + (b - a) * t;
const linear = (v) => (v / 255) ** 2.2;
const TAU = 2 * Math.PI;

// Noise around the pupil, without a seam: `n` waves around, `m` from the pupil out.
function around(rand, n, m) {
	const field = Float32Array.from({ length: n * (m + 2) }, () => rand() * 2 - 1);
	return (turn, out) => {
		const x = (((turn / TAU) % 1) + 1) * n,
			y = clamp(out) * m;
		const i = Math.floor(x),
			j = Math.floor(y),
			u = smooth(x - i),
			v = smooth(y - j);
		const at = (a, b) => field[b * n + (a % n)];
		return mix(mix(at(i, j), at(i + 1, j), u), mix(at(i, j + 1), at(i + 1, j + 1), u), v);
	};
}

// The iris unrolled: columns around the pupil, rows from the pupil to the edge.
// A dark layer under three of fibres, which sway and go around the pits
// (crypts), a frill (collarette) a third of the way out, and shade wherever a
// place lies deeper than its neighbours. The colours are the person's.
function iris(rand, tones, W = 1024, H = 128) {
	const base = [122, 113, 74].map(linear),
		pale = base.map((v) => mix(v, 0.19, 0.2));
	const color = new Float32Array(W * H * 3),
		height = new Float32Array(W * H);
	const waves = [around(rand, 11, 1), around(rand, 46, 1), around(rand, 46, 3), around(rand, 18, 2)];
	const frill = (t) => 0.3 + 0.055 * waves[0](t, 0) + 0.018 * waves[1](t, 0);
	const deep = IRIS - PUPIL,
		radius = (out) => PUPIL + out * deep;
	const pits = [];
	const pit = (turn, out, long, wide) => pits.push({ turn, out, long, wide });
	for (let i = 0, n = 11; i < n; i++) {
		const t = ((i + 0.7 * rand()) / n) * TAU;
		pit(t, frill(t) + 0.06 + 0.12 * rand(), 0.2 + 0.32 * rand(), 0.1 + 0.12 * rand());
	}
	for (let i = 0; i < 16; i++)
		pit(rand() * TAU, 0.8 + 0.12 * rand(), 0.08 + 0.13 * rand(), 0.06 + 0.07 * rand());
	const apart = (a, b) => a - b - TAU * Math.round((a - b) / TAU);
	const flow = (t, out) => {
		let q = t + 0.055 * waves[2](t, out) + 0.05 * waves[3](t, out);
		for (const p of pits) {
			const y = ((out - p.out) * deep) / p.long;
			const x = (apart(q, p.turn) * radius(out)) / p.wide;
			if (Math.abs(y) < 1.6 && Math.abs(x) < 3)
				q += ((Math.sign(x || 1) * p.wide) / radius(out)) * Math.exp(-1.2 * y * y - 0.9 * Math.abs(x));
		}
		return q;
	};

	const cloud = around(rand, 30, 6),
		fine = around(rand, 120, 18);
	for (let j = 0, k = 0; j < H; j++)
		for (let i = 0; i < W; i++, k++) {
			const t = (i / W) * TAU,
				out = (j + 0.5) / H;
			const value = 0.62 + 0.25 * cloud(t, out) + 0.16 * fine(t, out);
			for (let c = 0; c < 3; c++) color[3 * k + c] = base[c] * [0.3, 0.33, 0.42][c] * value;
			height[k] = -0.07 + 0.012 * fine(t, out);
		}
	const fibre = (t, from, to, wide, high, light, cover) => {
		const wave = around(rand, 9, 1),
			phase = rand() * TAU,
			tint = light * (0.75 + 0.6 * rand());
		for (let j = Math.max(0, Math.floor(from * H)); j < Math.min(H, to * H); j++) {
			const out = (j + 0.5) / H,
				mm = (radius(out) * TAU) / W;
			const ends = step(from, from + 0.07, out) * (1 - step(to - 0.12, to, out));
			const middle = (flow(t + 0.022 * wave(phase + 3 * out, 0), out) / TAU) * W;
			const real = (0.5 * wide * (0.35 + 0.65 * ends)) / mm,
				half = Math.max(real, 0.75);
			const shine = 1 + 0.35 * wave(phase + 7 * out, 0);
			for (let i = Math.ceil(middle - half - 1); i <= middle + half + 1; i++) {
				const u = (i - middle) / half;
				const a = cover * ends * Math.min(1, real / half) * clamp((1 - Math.abs(u)) * half + 0.5);
				if (!a) continue;
				const k = j * W + (((i % W) + W) % W),
					round = Math.sqrt(Math.max(0, 1 - u * u));
				for (let c = 0; c < 3; c++)
					color[3 * k + c] = mix(color[3 * k + c], (light > 1 ? pale : base)[c] * tint * shine * (0.62 + 0.38 * round), a);
				height[k] = Math.max(height[k], mix(height[k], 0.45 * height[k] + high * round, a));
			}
		}
	};
	for (const [count, wide, high, light, cover] of [
		[150, 0.095, 0.01, 0.95, 0.7],
		[210, 0.06, 0.035, 1.35, 0.72],
		[240, 0.034, 0.055, 1.8, 0.7]
	])
		for (let i = 0; i < count; i++) {
			const t = ((i + rand()) / count) * TAU,
				short = rand() < 0.35;
			const from = frill(t) + (short ? 0.5 : -0.02) * rand();
			const to = short ? from + 0.25 + 0.45 * rand() : 0.97 + 0.12 * rand();
			fibre(t, from, to, wide * (0.6 + 0.9 * rand()), high, light, cover);
		}
	// Straight ones from the pupil to the frill.
	for (let i = 0; i < 200; i++) {
		const t = ((i + rand()) / 200) * TAU;
		fibre(t, 0.005, frill(t) + 0.02 + 0.06 * rand(), 0.03 + 0.05 * rand(), 0.02, 0.8 + 0.4 * rand(), 0.5);
	}
	const shape = around(rand, 40, 6);
	for (const p of pits)
		for (let j = 0; j < H; j++) {
			const v = (((j + 0.5) / H - p.out) * deep) / p.long;
			if (Math.abs(v) > 1.5) continue;
			const column = W / TAU,
				reach = (1.5 * p.wide * column) / radius(p.out);
			for (let i = Math.floor(p.turn * column - reach); i < p.turn * column + reach; i++) {
				const u = (1.5 * (i - p.turn * column)) / reach;
				const edge = Math.abs(u) ** 1.3 + Math.abs(v) ** 1.5 + 0.22 * shape(i / column, j / H);
				const a = 1 - step(0.2, 1.1, edge),
					k = j * W + (((i % W) + W) % W);
				for (let c = 0; c < 3; c++) color[3 * k + c] *= 1 - 0.35 * a;
				height[k] = mix(height[k], -0.07, a);
			}
		}
	const near = blur(height, W, H, 3, 2),
		far = blur(height, W, H, 9, 6);
	const luma = (k) => 0.3 * color[k] + 0.6 * color[k + 1] + 0.1 * color[k + 2];
	const wide = around(rand, 7, 1),
		narrow = around(rand, 38, 3),
		rays = around(rand, 26, 2);
	for (let j = 0, k = 0; j < H; j++) {
		const light = Float32Array.from({ length: W }, (_, i) => {
			const open = 1 - 7 * Math.max(0, near[k + i] - height[k + i]) - 5 * Math.max(0, far[k + i] - height[k + i]);
			return luma(3 * (k + i)) * Math.max(0.25, open);
		});
		const mean = light.reduce((a, b) => a + b) / W;
		for (let i = 0; i < W; i++, k++) {
			const t = (i / W) * TAU,
				out = (j + 0.5) / H;
			// The colours do not change along a circle.
			const at = radius(out + 0.09 * wide(t, 0) + 0.05 * narrow(t, out)) / IRIS;
			const m = Math.max(0, TONES.at.findLastIndex((v) => v <= at)),
				next = Math.min(m + 1, TONES.at.length - 1);
			const part = next > m ? clamp((at - TONES.at[m]) / (TONES.at[next] - TONES.at[m])) : 0;
			// What is left of it from half a metre away are the wide ones: every seventh of a turn
			// or so a lighter ray. A cornea and a wet front leave half of the contrast of the rest.
			const value = (light[i] / mean) ** 0.6 * (1 + 0.22 * rays(t + 0.05 * narrow(t, out), out));
			for (let c = 0; c < 3; c++) color[3 * k + c] = WHITE[c] * mix(tones[m][c], tones[next][c], part) * value;
		}
	}
	return (turn, out, c) => {
		const x = (((turn / TAU) % 1) + 1) * W,
			y = clamp(out) * H - 0.5;
		const i = Math.floor(x),
			j = Math.max(0, Math.min(H - 2, Math.floor(y)));
		const at = (a, b) => color[3 * (b * W + (a % W)) + c];
		const u = x - i,
			v = clamp(y - j);
		return mix(mix(at(i, j), at(i + 1, j), u), mix(at(i, j + 1), at(i + 1, j + 1), u), v);
	};
}

function blur(from, W, H, rx, ry) {
	const mean = (get, r) => {
		let sum = 0;
		for (let i = -r; i <= r; i++) sum += get(i);
		return sum / (2 * r + 1);
	};
	const rows = from.map((_, k) => mean((i) => from[k - (k % W) + (((k % W) + i + W) % W)], rx));
	return rows.map((_, k) => {
		const j = Math.floor(k / W);
		return mean((i) => rows[Math.max(0, Math.min(H - 1, j + i)) * W + (k % W)], ry);
	});
}

// Veins run from both corners to the iris, turn aside before it and part on the
// way. What flows into a fork flows out of it: the cubes of the widths add up.
function veins(rand, n) {
	const map = new Float32Array(n * n),
		scale = n / WIDTH;
	const draw = (x, y, wide, dark) => {
		const r = Math.max(0.6, 0.5 * wide * scale),
			u = (x / WIDTH + 0.5) * n - 0.5,
			v = (y / WIDTH + 0.5) * n - 0.5;
		dark *= Math.min(1, (0.5 * wide * scale) / r);
		for (let j = Math.max(0, Math.ceil(v - r - 1)); j <= Math.min(n - 1, v + r + 1); j++)
			for (let i = Math.max(0, Math.ceil(u - r - 1)); i <= Math.min(n - 1, u + r + 1); i++) {
				const k = j * n + i;
				map[k] = Math.max(map[k], dark * clamp(r + 0.5 - Math.hypot(i - u, j - v)));
			}
	};
	const grow = (x, y, wide, dark, forks) => {
		const side = rand() < 0.5 ? 1 : -1;
		let lean = 0.7 * (rand() - 0.5),
			turn = 0,
			phase = rand() * 50;
		for (let i = 0; i < 260 && wide > 0.02; i++) {
			const far = Math.hypot(x, y) - IRIS;
			if (far < 0.4) return;
			const close = 1 - step(0.4, 2.6, far);
			turn = 0.82 * turn + 0.12 * (rand() - rand());
			lean = 0.975 * (lean + turn);
			phase += 0.42;
			const a = Math.atan2(-y, -x) + clamp(0.5 + lean / 3) * 3 - 1.5 + 0.4 * Math.sin(phase) + 0.9 * side * close;
			x += 0.09 * Math.cos(a);
			y += 0.09 * Math.sin(a);
			draw(x, y, wide, dark * (0.35 + 0.65 * step(0.3, 3.6, far)));
			wide *= 0.997 - 0.012 * close;
			if (forks && rand() < 0.028) {
				const share = 0.25 + 0.45 * rand();
				grow(x, y, wide * Math.cbrt(share), 0.9 * dark, forks - 1);
				wide *= Math.cbrt(1 - share);
			}
		}
	};
	for (let i = 0; i < 38; i++) {
		// Two thirds come from the side of the nose, where u is 0.
		const a = (rand() < 0.62 ? Math.PI : 0) + 0.75 * (rand() - rand());
		const wide = i < 14 ? 0.12 : 0.055;
		grow(13.8 * Math.cos(a), 13.8 * Math.sin(a), wide * (0.7 + 0.6 * rand()), 0.55 + 0.45 * rand(), 3);
	}
	return map;
}

/** The iris over the white, seen from the front, as sRGB. The nose is at u = 0. */
export function eyePixels(tones, n = 512) {
	const rand = random(7098),
		noise = lattice(rand),
		fibres = iris(rand, tones),
		vessels = veins(rand, n);
	const data = new Uint8ClampedArray(n * n * 4);
	for (let j = 0, k = 0; j < n; j++)
		for (let i = 0; i < n; i++, k++) {
			const x = ((i + 0.5) / n - 0.5) * WIDTH,
				y = ((j + 0.5) / n - 0.5) * WIDTH,
				r = Math.hypot(x, y),
				turn = Math.atan2(y, x);
			const pupil = step(PUPIL - 0.05, PUPIL + 0.07, r + 0.03 * noise(turn * 9 + 40, 3)),
				white = step(-0.5, 0.4, r - IRIS);
			const age = 0.55 + 0.35 * noise(x * 0.8 + 32, y * 0.8 + 32) + 0.8 * Math.exp(-sq((x + 9.4) / 1.4) - sq((y + 0.6) / 0.9));
			const corner = step(7.5, 13, Math.abs(x)) * (x < 0 ? 1 : 0.6),
				red = 0.32 * vessels[k] + 0.2 * corner + 0.05 * noise(x * 0.5 + 9, y * 0.5 + 9);
			for (let c = 0; c < 3; c++) {
				const inside = mix(0.0025, fibres(turn, (r - PUPIL) / (IRIS - PUPIL), c), pupil);
				const outside =
					WHITE[c] *
					Math.exp(-[0.3, 1.5, 1.35][c] * red - [0.02, 0.05, 0.16][c] * age) *
					mix(0.62, 1, step(IRIS - 0.3, IRIS + 1.3, r));
				data[4 * k + c] = 255 * mix(inside, outside, white) ** (1 / 2.2);
			}
			data[4 * k + 3] = 255;
		}
	return data;
}

// The opening of the lids: for every millimetre from side to side the height of
// the upper and of the lower one. Their edges are thick and round, so the skin is
// cut by spheres just outside the ball, and the narrowest cut is what one sees.
function lids(face, middle, outward) {
	const { position } = face.attributes,
		index = face.index.array,
		half = 17;
	const triangles = [];
	for (let t = 0; t < index.length; t += 3) {
		const corners = [0, 1, 2].map((k) => {
			const p = new T.Vector3().fromBufferAttribute(position, index[t + k]);
			return p.sub(middle).multiplyScalar(1000);
		});
		if (corners.every((p) => p.z > 0 && p.length() < 26)) triangles.push(corners);
	}
	const open = [];
	for (const over of [0.2, 0.5, 0.8, 1.1, 1.4]) {
		const crossings = Array.from({ length: 2 * half + 1 }, () => []);
		for (const corners of triangles) {
			const cut = [];
			for (let k = 0; k < 3; k++) {
				const p = corners[k],
					q = corners[(k + 1) % 3],
					a = p.length() - BALL - over,
					b = q.length() - BALL - over;
				if (a > 0 !== b > 0) cut.push(p.clone().lerp(q, a / (a - b)));
			}
			if (cut.length < 2) continue;
			const [p, q] = cut.sort((a, b) => a.x - b.x);
			for (let x = Math.max(-half, Math.ceil(p.x)); x <= Math.min(half, q.x); x++)
				crossings[x + half].push(mix(p.y, q.y, (x - p.x) / Math.max(q.x - p.x, 1e-6)));
		}
		// The eye is open in the widest gap of a column.
		crossings.forEach((ys, i) => {
			ys.sort((a, b) => a - b);
			let gap = [0, 0];
			for (let k = 1; k < ys.length; k++) if (ys[k] - ys[k - 1] > gap[1] - gap[0]) gap = [ys[k - 1], ys[k]];
			const [low, high] = open[i] ?? gap;
			if (gap[0] < gap[1]) open[i] = [Math.max(low, gap[0]), Math.min(high, gap[1])];
		});
	}
	// Less than 2 mm is a fold of the corner.
	const wide = (gap) => gap && gap[1] - gap[0] > 2,
		first = open.findIndex(wide),
		last = open.findLastIndex(wide);
	if (!open[half]) throw Error('An eye is shut');
	// Beside the corners their arcs run on, below zero: an eye that looks aside turns
	// these places into the opening.
	const line = Array.from({ length: 2 * half + 1 }, (_, i) => {
		const [low, high] = open[Math.max(first, Math.min(last, i))],
			past = 0.7 * Math.max(first - i, i - last, 0);
		return [low + past, high - past];
	});
	return (x) => {
		const at = Math.max(1, Math.min(2 * half - 2, outward * x + half)),
			i = Math.floor(at);
		// The mesh of the lids is coarse: a column is the mean of three.
		const soft = (j, k) => (line[j - 1][k] + line[j][k] + line[j + 1][k]) / 3;
		return [0, 1].map((k) => mix(soft(i, k), soft(i + 1, k), at - i));
	};
}

// The studio has darkened the skin by how little of the sky it sees, and the lids to a
// tenth. But a ball that is nearly white lies against them, and light goes through them:
// what shades a lid is the brow, and the renderer knows that. This is for the lamps of the
// creator, and in alpha: the sun of the pit makes orange bands of lids without their shade.
// Under the eye there is no brow. There the pit has no need of that shade either: on top of
// what the sun and the sky do it is a dark ring.
function lighten({ position, color }, middle, outward, deep) {
	const p = new T.Vector3(),
		near = [];
	for (let i = 0; i < position.count; i++) {
		p.fromBufferAttribute(position, i).sub(middle).multiplyScalar(1000);
		if (p.z > -12 && p.length() < BALL + 24) near.push([i, p.length() - BALL, p.x * outward, p.y]);
	}
	const open = Math.max(...near.map(([i]) => color.getW(i)));
	for (const [i, away, x, y] of near) {
		// Two hollows get light from the skin around them, which no lamp of ours gives: beside
		// the outer corner, and between the nose and the brow, the deeper the more.
		const spot = (at, up, wide, high) => Math.exp(-sq((x - at) / wide) - sq((y - up) / high));
		const share = 0.85 * (1 - step(10, 24, away));
		const more = mix(1, open / color.getW(i), share) * (1 + 0.6 * spot(20, -1, 10, 10) + deep * spot(-17, 9, 11, 8));
		const under = mix(1, open / color.getX(i), share * (1 - step(0, 6, y)));
		color.setXYZW(i, color.getX(i) * under, color.getY(i) * under, color.getZ(i) * under, color.getW(i) * more);
	}
}

// The studio has no floor, shirt or lips to throw light up, and makes a black bar of the
// underside of the nose. Only the holes in it are dark, and these are the darkest there.
// Into Lyra's one looks from the side as well: they are holes from the rim up, with the wall
// between them, and turn softly into skin below it. Flesh lets light into them, so none is
// black. `sill` is where, in metres below the eyes.
function underNose({ position, color }, { y }, sill) {
	const near = [];
	for (let i = 0; i < position.count; i++) {
		const far = 1000 * Math.hypot(position.getX(i), 2 * (position.getY(i) - y + 0.042));
		if (far < 34 && position.getZ(i) > 0.1) near.push([i, far]);
	}
	const open = Math.max(...near.map(([i]) => color.getW(i)));
	for (const [i, far] of near) {
		const lit = color.getW(i) / open,
			hole = sill ? step(-sill, 0.003 - sill, position.getY(i) - y) : 1,
			skin = step(mix(0.1, 0.4, hole), mix(0.8, 0.65, hole), lit),
			wall = sill ? 0.4 * hole * (1 - step(0.4, 0.6, lit)) : 0;
		color.setW(i, open * Math.max(mix(lit, 1, 0.9 * skin * (1 - step(22, 34, far))) * (1 - wall), sill ? 0.1 * hole : 0));
	}
}

export function eyes(ctx, name) {
	const mesh = ctx.group.getObjectByName('Eyes'),
		face = ctx.group.getObjectByName('Face').geometry,
		g = mesh.geometry,
		{ position, normal, uv } = g.attributes,
		n = position.count;
	const tangent = new T.Float32BufferAttribute(new Float32Array(4 * n), 4),
		uv1 = new T.Float32BufferAttribute(new Float32Array(2 * n), 2);
	const sides = ['right_eye', 'left_eye'].map((joint, i) => {
		// The nose is at u = 0 in both, so one map serves two eyes.
		const outward = i ? 1 : -1,
			middle = ctx.joints[joint];
		return { outward, middle, lid: lids(face, middle, outward) };
	});
	const { color } = face.attributes;
	const tone = new T.Float32BufferAttribute(new Float32Array(4 * color.count), 4);
	for (let i = 0; i < color.count; i++) tone.setXYZW(i, color.getX(i), color.getY(i), color.getZ(i), color.getX(i));
	face.setAttribute('color', tone);
	const lyra = ctx.options.frame === 'female';
	for (const { middle, outward } of sides) lighten(face.attributes, middle, outward, lyra ? 0.2 : 0.7);
	underNose(face.attributes, sides[0].middle, lyra && 0.041);
	const up = new T.Quaternion().setFromAxisAngle(new T.Vector3(1, 0, 0), -UP);
	for (const { tracks } of ctx.clips)
		for (const { name, values } of tracks)
			if (/^(left|right)_eye\.quaternion$/.test(name))
				for (let i = 0; i < values.length; i += 4)
					new T.Quaternion().fromArray(values, i).multiply(up).toArray(values, i);
	for (let i = 0; i < n; i++) {
		const { outward, middle, lid } = sides[Number(position.getX(i) > 0)];
		const x = 1000 * (position.getX(i) - middle.x) * outward,
			y = 1000 * (position.getY(i) - middle.y),
			r2 = sq(x) + sq(y);
		let z = 1000 * (position.getZ(i) - middle.z);
		if (z > 0) {
			z = Math.sqrt(Math.max(sq(BALL) - r2, 0));
			// The normals and tangents stay those of the ball: the light on the white
			// and the iris goes by them, and the frame of the eye is read off them.
			// The shader works out the bend of the wet cornea for each pixel.
			const dome = CORNEA.middle + Math.sqrt(Math.max(sq(CORNEA.radius) - r2, 0));
			position.setZ(i, middle.z + Math.max(z, dome) / 1000);
		}
		const k = 1 / Math.hypot(x, y, z),
			flat = 1 / Math.hypot(x, z);
		normal.setXYZ(i, x * k * outward, y * k, z * k);
		tangent.setXYZW(i, z * flat * outward, 0, -x * flat, outward);
		uv.setXY(i, x / WIDTH + 0.5, y / WIDTH + 0.5);
		const [low, high] = lid(x);
		uv1.setXY(i, high - y, y - low);
		// The skin beside the outer corner lies as close as the ball is round: under the
		// lids the ball gives way, or it comes through there.
		const place = new T.Vector3().fromBufferAttribute(position, i).sub(middle);
		place.setLength(place.length() - 0.0007 * step(0.2, 1.2, Math.max(y - high, low - y)));
		position.setXYZ(i, ...place.add(middle));
	}
	g.setAttribute('tangent', tangent);
	g.setAttribute('uv1', uv1);
	mesh.material.map = texture('Iris fibers and limbus', 512, 512, eyePixels(TONES[name]), { srgb: true, jpeg: true });
	mesh.material.roughness = 0.18;
}
