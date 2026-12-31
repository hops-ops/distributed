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
	IRIS = 5.9,
	PUPIL = 1.65,
	// Of the map: it lies flat on the front of the eye.
	WIDTH = 29;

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
// (crypts), a frill (collarette) a third of the way out, another colour around
// the pupil, and shade wherever a place lies deeper than its neighbours.
function iris(rand, W = 1024, H = 128) {
	const base = [105, 135, 90].map(linear),
		pale = base.map((v) => mix(v, 0.19, 0.2)),
		// The game multiplies the iris by a pigment, and the ring with it.
		ring = base.map((v, c) => v * [1.55, 1, 0.48][c]);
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
	const wide = around(rand, 7, 1),
		narrow = around(rand, 38, 3);
	const luma = (c, k) => 0.3 * c[k] + 0.6 * c[k + 1] + 0.1 * c[k + 2];
	for (let j = 0, k = 0; j < H; j++)
		for (let i = 0; i < W; i++, k++) {
			const t = (i / W) * TAU,
				out = (j + 0.5) / H;
			const light = luma(color, 3 * k) / luma(base, 0);
			const inner = 0.72 * (1 - step(0.14, 0.5, out + 0.13 * wide(t, 0) + 0.06 * narrow(t, out)));
			const open = Math.max(0.25, 1 - 7 * Math.max(0, near[k] - height[k]) - 5 * Math.max(0, far[k] - height[k]));
			for (let c = 0; c < 3; c++) color[3 * k + c] = mix(color[3 * k + c], ring[c] * light, inner) * open;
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
export function eyePixels(n = 512) {
	const rand = random(7098),
		noise = lattice(rand),
		fibres = iris(rand),
		vessels = veins(rand, n);
	const data = new Uint8ClampedArray(n * n * 4);
	for (let j = 0, k = 0; j < n; j++)
		for (let i = 0; i < n; i++, k++) {
			const x = ((i + 0.5) / n - 0.5) * WIDTH,
				y = ((j + 0.5) / n - 0.5) * WIDTH,
				r = Math.hypot(x, y),
				turn = Math.atan2(y, x);
			const pupil = step(PUPIL - 0.05, PUPIL + 0.07, r + 0.03 * noise(turn * 9 + 40, 3)),
				white = step(-0.25, 0.25, r - IRIS),
				limbus = 1 - 0.8 * step(4.3, 5.7, r + 0.12 * noise(turn * 6 + 80, 9));
			const age = 0.55 + 0.35 * noise(x * 0.8 + 32, y * 0.8 + 32) + 0.8 * Math.exp(-sq((x + 9.4) / 1.4) - sq((y + 0.6) / 0.9));
			const corner = step(7.5, 13, Math.abs(x)) * (x < 0 ? 1 : 0.6),
				red = 0.32 * vessels[k] + 0.2 * corner + 0.05 * noise(x * 0.5 + 9, y * 0.5 + 9);
			const fibre = [0, 1, 2].map((c) => limbus * fibres(turn, (r - PUPIL) / (IRIS - PUPIL), c));
			// A dark pigment leaves little of the difference between fibres and pits.
			const deep = 0.18 + 3.6 * (0.21 * fibre[0] + 0.72 * fibre[1] + 0.07 * fibre[2]);
			for (let c = 0; c < 3; c++) {
				const inside = mix(0.0025, deep * fibre[c], pupil);
				const outside =
					[0.62, 0.59, 0.55][c] *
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

export function eyes(ctx) {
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
	mesh.material.map = texture('Iris fibers and limbus', 512, 512, eyePixels(), { srgb: true, jpeg: true });
	mesh.material.roughness = 0.18;
}
