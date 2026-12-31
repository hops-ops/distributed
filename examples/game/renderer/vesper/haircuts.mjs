// Hair is authored in head space, in metres. First sample the shaped skull,
// then lay guides from a shared short undergrowth into the final silhouette.
import * as T from 'three';
import { Strips, guides, far } from '/fibre.mjs';
import { plant } from '/strands.mjs';
import { random, clamp } from '/complexion.mjs';

const { sin, cos, abs, PI, sqrt, exp, max } = Math;
const tau = PI * 2,
	V = (...v) => new T.Vector3(...v);
const axis = (a, t = 0) => V(sin(a) * cos(t), sin(t), cos(a) * cos(t));
const smooth = (t) => clamp(t) ** 2 * (3 - 2 * clamp(t));
const scale = (p, x, y, z) => p.clone().multiply(V(x, y, z));

function base(ctx, crown) {
	const center = V(0, crown - 0.104, 0.036);
	const face = new T.Mesh(
		ctx.group.getObjectByName('Face').geometry,
		new T.MeshBasicMaterial({ side: T.DoubleSide })
	);
	// Near the ears always use the cranium, not the outside of the ear.
	const rings = 16,
		width = 48,
		dome = [];
	for (let j = 0; j <= rings; j++) {
		const row = [];
		for (let i = 0; i < width; i++) {
			const a = (tau * i) / width;
			const bottom =
				1.49 - 0.49 * cos(a) - 0.09 * exp(-(((cos(a) - 0.24) * 6) ** 2)) + 0.15 * Math.max(0, -cos(a));
			const t = 0.006 + ((bottom - 0.006) * j) / rings;
			const dir = scale(axis(a, PI / 2 - t), 0.079, 0.109, 0.095);
			const ray = new T.Raycaster(center.clone().addScaledVector(dir, 2), dir.clone().normalize().negate());
			const hit = ray.intersectObject(face)[0];
			const fit =
				hit && hit.point.distanceTo(center) < dir.length() + 0.009 ? hit.point : center.clone().add(dir);
			row.push(fit);
		}
		dome.push(row);
	}
	face.material.dispose();
	const at = (a, t, h = 0) => {
		const u = ((((a / tau) % 1) + 1) % 1) * width,
			v = clamp(t) * rings;
		const i = Math.floor(u) % width,
			j = Math.min(rings - 1, Math.floor(v));
		const pt = (row) => row[i].clone().lerp(row[(i + 1) % width], u - Math.floor(u));
		const p = pt(dome[j]).lerp(pt(dome[j + 1]), v - j);
		return p.addScaledVector(p.clone().sub(center).normalize(), h);
	};
	const roots = new Strips();
	for (let j = 0; j <= rings; j++)
		for (let i = 0; i <= width; i++) {
			const u = i / width,
				v = j / rings;
			const a = tau * u,
				d = 0.0036 + 0.0011 * cos(a * 15 + v * 4) - 0.0065 * smooth((v - 0.79) * 5);
			const p = at(a, v, d);
			const k = roots.add(
				p,
				p.clone().sub(center).normalize(),
				0.05 + 0.055 * (1 - v),
				far + u * 4,
				// The roots thin out where the cap goes into the skin.
				0.2 * clamp(d / 0.0025)
			);
			if (i && j) roots.join(k - 1, k, width + 1);
		}
	roots.emit(ctx, 'Roots', ctx.group.getObjectByName('Windswept'));
	return { center, at };
}

function brush(ctx, id, center) {
	const main = new Strips(),
		rand = random(8191 * id);
	const noise = () => rand() - 0.5;
	// Transport a perpendicular frame along each guide to keep ribbons
	// continuous at bends and let the fragment stage read strand direction.
	function lock(path, radius, opts = {}, strips = main) {
		const {
			steps = 8,
			light = 0.14 + 0.13 * rand(),
			sides = 5,
			length = 1,
			ring = (t) => 0.055 + 0.99 * (1 - t ** 2),
			normal,
			roll = 0,
			u = rand()
		} = opts;

		let up = normal?.clone() ?? path(0.42).sub(center).normalize();
		const frame = (t) => {
			const tan = path(Math.min(1, t + 0.006))
				.sub(path(Math.max(0, t - 0.006)))
				.normalize();
			if (abs(up.dot(tan)) > 0.985) up = abs(tan.y) > 0.8 ? V(1, 0, 0) : V(0, 1, 0);
			const side = up.clone().cross(tan).normalize();
			up = tan.clone().cross(side).normalize();
			return { tan, side };
		};
		// Out is certain halfway, and not where a lock leaves the crown.
		for (let t = 0.42; t > 0; t -= 0.06) frame(t);
		const guide = (t) => {
			const p = path(t);
			const { tan, side } = frame(t);
			if (roll) up.applyAxisAngle(tan, roll / steps);
			return { center: p, up, side, ring: ring(t), arc: t * length };
		};
		strips.tuft(guide, steps, sides, radius, u, light);
	}
	return {
		lock,
		rand,
		noise,
		add(strips) {
			const offset = main.p.length / 3;
			for (const k of ['p', 'normal', 'color', 'uv']) main[k].push(...strips[k]);
			main.index.push(...strips.index.map((i) => i + offset));
		},
		// Hair grows along the locks, or along `inside` where they are only a shape.
		finish(growth, inside = main) {
			main.emit(ctx, 'Groom_' + id, ctx.group.getObjectByName('Windswept'));
			const like = ctx.group.getObjectByName('Flyaways_0');
			guides(ctx, 'Flyaways_' + id, inside.geometry().attributes, like, growth);
		}
	};
}

// Clippers at the temples, longer brushed-back ridge at the hairline.
function crop(b, cap, id) {
	const { at, center } = cap,
		{ rand, noise, lock } = b;
	const spikes = id === 15,
		quiff = id === 8;
	for (let i = 0; i < 89; i++) {
		const a = i * 2.399963,
			t = sqrt((i + 0.36) / 89) * 0.86;
		const front = smooth(0.14 + cos(a) * t * 1.36);
		const dir = at(a, t).sub(center).normalize();
		const phase = rand() * tau;
		const h =
			(0.8 + rand() * 0.29) *
			(spikes
				? 0.026 + 0.049 * (1 - t * 0.69) + 0.013 * front
				: quiff
					? 0.008 + 0.037 * front
					: 0.005 + 0.014 * front);
		const p = (u) => {
			const flow = quiff ? 0.48 : 0.23;
			const t1 = t - (spikes ? 0 : flow * u * (front * 0.87 + 0.25) * cos(a));
			const a1 = a + (spikes ? 0 : u * (0.16 + 0.19 * sin(a) + 0.086 * sin(phase)));
			const r = at(a1, abs(t1), -0.003 + h * (1 - (u - 1) ** 2));
			if (spikes) {
				r.z -= u * (0.014 + 0.026 * u) * (0.53 + front);
				r.x += u * u * 0.018 * sin(phase) + 0.009 * u;
				r.y += 0.017 * u * u;
			} else {
				const k = sin(PI * u);
				r.z -= (quiff ? 0.055 : 0.032) * u * (0.39 + 0.62 * front);
				r.x += 0.012 * sin(phase) * u + (quiff ? 0.041 : 0.009) * front * u;
				r.y += front * (quiff ? 0.027 : 0.006) * k - h * 0.49 * u * u;
				r.addScaledVector(dir, -h * (1 - front) * u * u - 0.013 * clamp(-cos(a) * t * 2) * u);
			}
			return r;
		};
		lock(p, (spikes ? 0.0135 : 0.013) + 0.003 * noise(), {
			steps: 7,
			normal: dir,
			length: spikes ? 1 : 0.24 + 0.19 * front,
			ring: (u) => 0.027 + (0.83 + 0.21 * sin(PI * u)) * (1 - u ** (spikes ? 1.36 : 2.9))
		});
	}
	b.finish();
}

// A raised soft contour for the Afro and a close fade beneath the curls.
function curls(b, cap, afro) {
	const { center, at } = cap,
		{ rand, noise, lock } = b;
	const o = center.clone().add(V(0, afro ? 0.048 : 0.075, afro ? -0.013 : 0.016));
	const size = afro ? V(0.142, 0.131, 0.148) : V(0.087, 0.058, 0.095);
	const direction = (a, v) => {
		const back = max(0, -cos(a)),
			front = max(0, cos(a));
		const angle = v * ((afro ? 2.275 : 1.87) + 0.202 * back - (afro ? 0.72 : 0.09) * front);
		return axis(a, PI / 2 - angle);
	};
	const puff = (a, v) => {
		const d = direction(a, v);
		const rough = 1 + 0.019 * sin(28 * a + v * 9) * sin(v * 41) + 0.014 * cos(19 * a - v * 59);
		const p = d.clone().multiply(size).multiplyScalar(rough).add(o);
		return p.lerp(at(a, afro ? 0.98 : 0.67), smooth((v - 0.868) * 7.49));
	};
	const volume = new Strips();
	for (let j = 0; j <= 19; j++)
		for (let k = 0; k <= 56; k++) {
			const a = (tau * k) / 56,
				v = (j + 0.035) / 19.05;
			const i = volume.add(puff(a, v), direction(a, v), 0.109 + rand() * 0.077, k / 6, 0.12 + v * 0.39);
			if (j && k) volume.join(i - 1, i, 57);
		}
	b.add(volume);
	const count = afro ? 322 : 97;
	for (let i = 0; i < count; i++) {
		const a = i * 2.39996,
			v = sqrt((i + 0.4) / count) * 0.964;
		const d = direction(a, v);
		const tip = puff(a, v);
		const r = (afro ? 0.0075 : 0.013) * (0.76 + 0.48 * rand());
		const x = V(cos(a), 0, -sin(a)),
			z = d.clone().cross(x).normalize(),
			phase = tau * rand();
		const coil = (t) => {
			const k = phase + t * (afro ? 7 : 8.4);
			const depth = afro ? -0.99 + 1.33 * sin(PI * t) : -1.35 + 2.12 * sin(PI * t * 0.87);
			return tip
				.clone()
				.addScaledVector(d, r * depth)
				.addScaledVector(x, cos(k) * r * 0.78)
				.addScaledVector(z, sin(k) * r * 0.85);
		};
		lock(coil, r, {
			steps: afro ? 5 : 8,
			sides: afro ? 4 : 5,
			normal: d,
			length: 0.51,
			light: 0.113 + 0.076 * rand(),
			u: far + rand(),
			ring: (t) => 0.14 + 0.86 * sin(0.41 + t * 2.47)
		});
	}
	// Ringlets come out of the volume and lie on it, any way but mostly down.
	const ringlets = new Strips();
	for (let i = 0; i < 420; i++) {
		const a = i * 2.39996,
			v = sqrt((i + 0.4) / 420) * 0.97;
		const d = direction(a, v),
			tip = puff(a, v);
		const way = V(noise(), noise() - 0.3, noise()).projectOnPlane(d).setLength(0.03);
		lock(
			(t) => tip.clone().addScaledVector(d, 0.018 * t - 0.009).addScaledVector(way, t - 0.4),
			afro ? 0.013 : 0.009,
			{ steps: 3, normal: d, length: 0.51, light: 0.19, ring: () => 1 },
			ringlets
		);
	}
	b.finish({ curl: afro ? [0.0042, 0.009] : [0.0055, 0.013] }, ringlets);
}

// Sections follow a loose centre part. Each lock has its own length,
// roll, crimp and tapered end. Five metal cuffs share the hair's free arc.
function locs(b, cap, ctx) {
	const { at } = cap,
		{ lock, rand, noise } = b;
	const cuffs = new Strips();
	const bronze = new T.MeshStandardMaterial({
		name: 'Loc cuffs',
		metalness: 0.82,
		roughness: 0.28,
		color: 0xe6ab69,
		vertexColors: true,
		side: T.DoubleSide
	});
	for (let i = 0; i < 22; i++) {
		const side = i % 2 === 0 ? -1 : 1,
			j = Math.floor(i / 2);
		const a = side * (0.797 + (2.36 * (j + 0.15 + 0.27 * noise())) / 11);
		const outward = axis(a);
		const right = V(cos(a), 0, -sin(a));
		const phase = rand() * tau,
			depth = 0.018 + 0.009 * rand();
		const length = 0.162 + 0.104 * rand() - 0.029 * cos(a) + 0.019 * (j % 3);
		const radius = 0.0104 + rand() * 0.0027;
		const start = 0.024 + 0.21 * (j % 2) + 0.07 * rand();
		const sweep = (t) => {
			const row = Math.min(1, t / 0.456);
			const h = Math.max(0, (t - 0.392) / 0.608);
			const angle = a - 0.36 * side * (1 - row) ** 2 + 0.062 * sin(phase + 3.8 * t);
			const p = at(angle, start + (0.82 - start) * row, 0.002 + depth * sin(2.52 * row));
			p.y -= length * h;
			p.addScaledVector(
				outward,
				0.016 * smooth(row) + h * (0.015 + 0.011 * sin(phase + 2 * t)) + 0.0025 * sin(19 * t + phase)
			);
			p.addScaledVector(right, 0.013 * h * sin(phase + 6 * t) + 0.004 * sin(8 * t + phase));
			p.x += side * (0.009 * smooth(row) + 0.023 * smooth((h - 0.28) * 2.35));
			p.z += 0.025 * h * h * max(0, cos(a)) - 0.054 * max(0, -cos(a)) * smooth(h * 1.37);
			return p;
		};
		const end = (t) => 1 - 0.78 * smooth((t - 0.976) * 41.7);
		lock(sweep, radius, {
			normal: outward,
			steps: 28,
			sides: 7,
			roll: 5.75,
			ring: (t) => (0.97 + 0.163 * sin(t * 78 + phase)) * end(t)
		});
		if ([0, 3, 6, 17, 20].includes(i)) {
			const t0 = 0.665 + 0.183 * rand();
			const guide = (v) => {
				const t = t0 + 0.047 * v;
				const dir = sweep(t + 0.005)
					.sub(sweep(t - 0.005))
					.normalize();
				const x = outward.clone().cross(dir).normalize();
				const up = dir.clone().cross(x).normalize();
				return { center: sweep(t), up, side: x, arc: t, ring: v === 0 || v === 1 ? 1.22 : 1.1 };
			};
			cuffs.tuft(guide, 4, 9, radius * 1.13, 0, 0.96);
		}
	}
	// A row of shorter locks sweeps back from the hairline to reveal the brow.
	for (let i = 0; i < 14; i++) {
		const side = i % 2 === 0 ? -1 : 1,
			a = side * (0.087 + 0.11 * Math.floor(i / 2));
		const phase = rand() * tau;
		const crest = (t) =>
			at(a + side * 0.57 * t, 0.97 - 0.86 * t, 0.001 + 0.034 * sin(PI * t)).add(
				V(0.006 * sin(phase + t * 7), 0.005 * t, -0.069 * t ** 2)
			);
		lock(crest, 0.0118, {
			normal: axis(a),
			steps: 10,
			roll: 3.5,
			ring: (t) => 0.16 + 0.88 * sin(0.32 + 2.51 * t),
			length: 0.36
		});
	}
	cuffs.emit(ctx, 'Groom_12_Cuffs', { material: bronze });
	b.finish({ hair: 0.05, curl: [0.0016, 0.006] });
}

function curtain(b, cap) {
	const { at } = cap,
		{ lock, rand, noise } = b;
	const n = 65;
	for (let i = 0; i < n; i++) {
		const sign = i % 2 ? 1 : -1;
		const a = sign * (0.715 + ((PI - 0.71) * ((i * 13.61803) % n)) / n);
		const radial = axis(a),
			phase = rand() * tau;
		const side = V(cos(a), 0, -sin(a));
		const crown = 0.008 + 0.016 * rand();
		const hang = 0.24 + 0.061 * rand() - 0.029 * max(0, cos(a));
		const r = 0.011 + 0.007 * rand();
		const path = (t) => {
			const h = t * 2.03;
			const y = Math.min(1, h);
			const root = at(a, 0.79 * y, 0.002 + crown * sin(PI * y * 0.85));
			const drop = max(0, h - 1);
			root.addScaledVector(radial, (0.015 + 0.008 * sin(phase)) * smooth(h * 0.88) + 0.018 * drop);
			root.addScaledVector(side, 0.006 * t * sin(t * 10 + phase) + 0.012 * drop * cos(phase));
			root.x += sign * 0.014 * smooth((drop - 0.34) * 2);
			root.y -= drop * hang;
			root.z -=
				(0.013 + 0.065 * smooth((drop - 0.08) * 1.53)) * max(0, -cos(a)) - 0.024 * drop * max(0, cos(a));
			return root;
		};
		lock(path, r, {
			steps: 14,
			normal: radial,
			sides: 5,
			ring: (t) => 0.09 + 1.09 * (1 - t ** 7)
		});
	}
	for (let i = 0; i < 29; i++) {
		const a = (i / 28 - 0.5) * 1.74;
		const h = 0.037 + noise() * 0.009 + 0.026 * abs(a);
		const p = (t) => {
			const point = at(a, Math.min(1, t * 1.49), 0.004 + 0.017 * sin(t * 2.6));
			point.y -= h * smooth((t - 0.59) * 2.42);
			point.x += 0.013 * sin(2.7 * t) + 0.003 * sin(3.14 * i * 0.75) * t;
			point.z += 0.012 * smooth((t - 0.59) * 2.42);
			return point;
		};
		lock(p, 0.0098, { steps: 10, normal: axis(a), ring: (t) => 0.08 + 0.96 * (1 - t ** 4) });
	}
	b.finish();
}

function tied(b, cap, id) {
	const { at, center } = cap,
		{ lock, noise, rand } = b;
	for (const sign of [-1, 1]) {
		const bun = id === 14,
			plait = id === 13;
		const tie = center
			.clone()
			.add(V(sign * (plait ? 0.073 : 0.071), plait ? -0.031 : 0.073, plait ? -0.043 : -0.032));
		const comb = (start, mid, height, normal, top) => {
			const p = (t) => {
				const r = start
					.clone()
					.lerp(mid, t)
					.lerp(tie, smooth(t * 0.97));
				if (plait && top) r.lerp(top, 0.32 * sin(PI * t));
				const v = r.clone().sub(center);
				const d = scale(v, 1 / 0.084, 1 / 0.11, 1 / 0.106).length();
				r.addScaledVector(
					v.normalize(),
					(0.1 * (1 - d) + height * 0.6) * smooth(Math.min(1, 6 * t, 4 * (1 - t)))
				);
				return r;
			};
			lock(p, 0.012, { normal, steps: 6, length: 0.26, ring: (t) => 0.54 + 0.48 * sin(PI * t) });
		};
		// Comb both halves towards their own tie with a narrow centre part.
		for (let i = 0; i < 27; i++) {
			const a = (sign * (i + 0.2) * PI) / 27;
			const height = 0.007 + 0.007 * rand();
			comb(at(a, 0.986, -0.001), at(a, 0.5, height), height, axis(a), at(a, 0.14, 0.007));
		}
		// And down from that part, between the forehead and the nape.
		for (let i = 0; i < 23; i++) {
			const v = -0.62 + (1.5 * i) / 22;
			const start = at(v < 0 ? sign * 0.03 : PI - sign * 0.03, abs(v), 0);
			const out = start.clone().sub(center).normalize();
			comb(start, start.clone().addScaledVector(out, 0.004), 0.007 + 0.004 * rand(), out);
		}
		if (bun) {
			const c = tie.clone().add(V(0.006 * sign, 0.014, 0));
			for (let i = 0; i < 14; i++) {
				const u = i / 14,
					phase = tau * u;
				const p = (t) => {
					const a = phase + 3.6 * t;
					const r = 0.043 * sin(PI * t) * (0.94 + 0.1 * cos(9 * t + phase));
					return c.clone().add(V(r * cos(a), -0.034 * cos(PI * t), r * sin(a)));
				};
				lock(p, 0.012, {
					steps: 10,
					normal: p(0.42).sub(c).normalize(),
					length: 0.16,
					ring: (t) => 0.65 + 0.41 * sin(PI * t)
				});
			}
		} else {
			const length = plait ? 0.285 : 0.3;
			// A plait lies on the chest, in front of the shoulder. A tail hangs behind it.
			const base = (t) =>
				tie
					.clone()
					.add(
						V(
							sign * ((plait ? 0.033 : 0.083) * (1 - exp(-6 * t)) + 0.019 * sin(7 * t) * t),
							-length * t + (plait ? 0 : 0.049) * sin(3.9 * t),
							plait ? 0.185 * t ** 1.25 : -0.07 * sin(t * 2.63) - 0.13 * t * t
						)
					);
			const count = plait ? 6 : 14;
			for (let i = 0; i < count; i++) {
				const phase = (tau * (i % 3)) / 3;
				const u = (tau * i) / count;
				const twist = noise();
				const p = (t) => {
					const r = plait ? 0.94 * (1 - 0.79 * smooth((t - 0.68) / 0.205)) : 0.93 - 0.66 * t ** 2;
					const a = u + 3 * t + twist * sin(7 * t);
					const q = phase + 22 * t;
					const x = plait ? 0.014 * sin(q) + 0.006 * sin(u) : 0.027 * cos(a) * sin(t * 2.74 + 0.1);
					const z = plait ? 0.009 * sin(2 * q) + 0.005 * cos(u) : 0.021 * sin(a) * sin(t * 2.74 + 0.1);
					return base(t * (plait ? 1 : 0.92 + 0.14 * twist)).add(V(sign * r * x, 0, r * z));
				};
				lock(p, plait ? 0.0105 : 0.011, {
					steps: plait ? 27 : 13,
					normal: V(sign, 0, 0),
					ring: (t) =>
						plait ? 0.04 + (0.93 - 0.48 * smooth((t - 0.69) * 5)) * (1 - t ** 18) : 0.03 + (1 - t ** 4)
				});
			}
		}
		// Two loose lengths by each temple.
		for (let i = 0; i < 3; i++) {
			const a = sign * (0.84 + 0.056 * i);
			const p = (t) =>
				at(a, 0.48 + 0.53 * Math.min(1, t * 1.87), 0.005 + 0.009 * sin(t * 5)).add(
					V(
						sign * (0.032 * t + 0.008 * sin(8 * t + i)),
						-(0.105 + i * 0.014) * smooth((t - 0.42) * 1.75),
						0.009 * t
					)
				);
			lock(p, 0.0044, { normal: axis(a), steps: 13 });
		}
	}
	b.finish();
}

export function haircuts(ctx, name) {
	const cap = base(ctx, name === 'Kael' ? 1.82 : 1.7);
	for (let id = 6; id < 16; id++) {
		const b = brush(ctx, id, cap.center);
		if (id === 7 || id === 9) curls(b, cap, id === 7);
		else if (id === 10) curtain(b, cap);
		else if (id === 12) locs(b, cap, ctx);
		else if (id === 11 || id === 13 || id === 14) tied(b, cap, id);
		else crop(b, cap, id);
	}
	plant(ctx, cap.center, [
		'Windswept',
		'Braided_knot',
		'Side_part',
		'Ponytail',
		'Mohawk',
		...Array.from({ length: 10 }, (_, i) => 'Groom_' + (i + 6))
	]);
}
