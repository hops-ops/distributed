// Hair drawn one by one: brows, lashes, stubble, and the strands that break up
// the edge and the surface of every haircut. All of it is in the meshes that
// Outfit::visible shows only to a camera close enough to see a single hair.
//
// A hair is a flat ribbon with u from -0.02 to 0, about three times as wide as
// the hair itself. shade.wgsl draws the hair down the middle, and works out how
// much of each pixel it covers. The ribbon narrows towards the tip.
import * as T from 'three';
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js';
import { beardLine, hairline, lids } from '/src/groom.js';
import { Strips } from '/fibre.mjs';
import { random, clamp } from '/complexion.mjs';
import { raster } from '/occlusion.mjs';

const { sin, cos, abs, min, max, hypot, PI } = Math;
const V = (...v) => new T.Vector3(...v);
const smooth = (a, b, x) => clamp((x - a) / (b - a)) ** 2 * (3 - 2 * clamp((x - a) / (b - a)));
const mix = (a, b, t) => a + (b - a) * t;
const mm = 0.001;

// The front edge of the lower lids, from the nose outward. `lids` has the upper.
const rims = [
	[19960, 19958, 19956, 19954, 19952, 19948, 19946, 19944, 19938, 19936, 19934, 19932, 19929],
	[26615, 26613, 26611, 26608, 26604, 26602, 26600, 26594, 26592, 26590, 26588, 26585]
];

// The skin above the collar. `q` is a place in millimetres of the template,
// where the growth is laid out once, and `p` the same place on this face.
class Skin {
	faces = [];

	constructor(ctx) {
		const { positions, template, triangles } = ctx;
		const read = (src, i) => V().fromArray(src, 3 * i);
		this.p = [];
		this.q = [];
		this.n = [];
		// The skin is the first component of the body.
		for (let i = 0; i < 31750; i++) {
			if (template[3 * i + 1] < 1.46) continue;
			this.p[i] = read(positions, i);
			this.q[i] = read(template, i).multiplyScalar(1000).sub(V(0, 1600, 0));
			this.n[i] = V();
		}
		for (let k = 0; k < triangles.length; k += 3) {
			const [i, j, h] = triangles.subarray(k, k + 3);
			if (!this.p[i] || !this.p[j] || !this.p[h]) continue;
			const normal = this.p[j].clone().sub(this.p[i]).cross(this.p[h].clone().sub(this.p[i]));
			for (const v of [i, j, h]) this.n[v].add(normal);
			this.faces.push([i, j, h]);
		}
		for (const n of this.n) n?.normalize();
		this.brow = this.faces.filter((face) =>
			face.every((i) => this.q[i].z > 80 && this.q[i].y > 0 && this.q[i].y < 48)
		);
	}

	place(face, w) {
		const blend = (src) => {
			const out = V();
			face.forEach((id, k) => out.addScaledVector(src[id], w[k]));
			return out;
		};
		return {
			p: blend(this.p),
			q: blend(this.q),
			n: blend(this.n).normalize(),
			id: face[w.indexOf(max(...w))]
		};
	}

	// The brow seen from the front, in millimetres of the template.
	front(x, y) {
		let best;
		for (const face of this.brow) {
			const [a, b, c] = face.map((i) => this.q[i]);
			const det = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
			if (abs(det) < 1e-6) continue;
			const u = ((x - a.x) * (c.y - a.y) - (y - a.y) * (c.x - a.x)) / det;
			const v = ((y - a.y) * (b.x - a.x) - (x - a.x) * (b.y - a.y)) / det;
			if (u < 0 || v < 0 || u + v > 1) continue;
			const at = this.place(face, [1 - u - v, u, v]);
			if (!best || at.q.z > best.q.z) best = at;
		}
		return best;
	}

	// `density` is the number of hairs to a square millimetre of this face.
	*scatter(rand, density, inside) {
		for (const face of this.faces) {
			if (!face.some((i) => inside(this.q[i]))) continue;
			const [a, b, c] = face.map((i) => this.p[i]);
			const area = b.clone().sub(a).cross(c.clone().sub(a)).length() * 5e5;
			for (let k = Math.floor(area * density + rand()); k > 0; k--) {
				const u = 1 - Math.sqrt(rand()),
					v = rand() * (1 - u);
				yield this.place(face, [u, v, 1 - u - v]);
			}
		}
	}
}

class Hairs extends Strips {
	ids = [];

	// `points` run from the root to the tip, and `up` is the way out of what the
	// hair lies on. `width` is of the ribbon. `arc` has the v of each point: how
	// far along its lock it is, which is how freely it swings (deform.wgsl).
	hair(points, up, width, light, { id, arc, roll = 0, blunt = 0.12 } = {}) {
		const last = points.length - 1,
			base = this.p.length / 3;
		points.forEach((p, j) => {
			const t = j / last;
			const along = points[min(last, j + 1)].clone().sub(points[max(0, j - 1)]).normalize();
			const side = along.clone().cross(up).normalize().applyAxisAngle(along, roll);
			const half = 0.5 * width * mix(1, blunt, smooth(0.45, 1, t));
			for (const s of [-1, 1]) {
				const k = this.add(p.clone().addScaledVector(side, s * half), up, light, s < 0 ? -0.02 : 0, arc?.[j] ?? t);
				if (id !== undefined) this.ids[k] = id;
			}
			if (j) this.join(base + 2 * j, base + 2 * j + 1, 2);
		});
	}

	geometry() {
		const g = super.geometry();
		// The studio moves these with the expressions of the skin at the root.
		if (this.ids.length) g.userData.source = Int32Array.from(this.ids);
		return g;
	}

	mesh(ctx, material) {
		return ctx.bind(new T.Mesh(this.geometry(), material), 'head');
	}

	// Instead of the hairs that the studio drew.
	replace(ctx, name) {
		const old = ctx.group.getObjectByName(name);
		const mesh = this.mesh(ctx, old.material);
		mesh.name = name;
		mesh.visible = true;
		ctx.morphMeshes.splice(ctx.morphMeshes.indexOf(old), 1);
		old.removeFromParent();
		old.geometry.dispose();
	}

	// Together with the masked ribbons of a haircut.
	append(ctx, name) {
		const ribbons = ctx.group.getObjectByName(name);
		const mesh = this.mesh(ctx, ribbons.material);
		ribbons.geometry = mergeGeometries([ribbons.geometry, mesh.geometry]);
		mesh.removeFromParent();
	}
}

// Each brow hair turns from nearly upright at the nose to lying along the ridge
// at the temple. Those above the ridge point down to it, those below up.
function brows(ctx, skin) {
	const refined = ctx.options.frame === 'female';
	const out = new Hairs(),
		rand = random(96);
	const ridge = (f) =>
		refined
			? 18.3 + 4.1 * sin(f * 2.37) - 4.9 * smooth(0.63, 1, f)
			: 16.4 + 5.2 * sin(f * 2.45) - 5 * smooth(0.6, 1, f);
	for (const side of [1, -1])
		for (let i = 0; i < (refined ? 400 : 320); i++) {
			// Thin out at both ends instead of stopping at a line.
			const f = clamp(mix(rand(), 0.5 + (rand() - 0.5) * 0.8, 0.3) + (rand() - 0.5) * 0.06);
			const half = (refined ? 2.4 : 3.3) * mix(0.72, 1, smooth(0, 0.2, f)) * mix(1, 0.32, smooth(0.45, 1, f));
			const across = rand() + rand() - 1;
			const x = 10.5 + 45 * f,
				y = ridge(f) + across * half;
			const length = (refined ? 5.2 : 6) * (0.62 + 0.6 * rand()) * mix(1, 0.72, smooth(0.6, 1, f));
			// Degrees above the horizontal, towards the temple.
			const turn =
				mix(82, 24, smooth(0, 0.34, f)) -
				42 * smooth(0.45, 1, f) -
				across * mix(8, 24, smooth(0.1, 0.4, f)) +
				(rand() - 0.5) * 22;
			const curl = -(8 + 16 * rand());
			const points = [];
			let at = [x, y],
				root;
			for (let j = 0; j <= 3; j++) {
				const here = skin.front(at[0] * side, at[1]);
				if (!here) break;
				root ??= here;
				points.push(here.p.addScaledVector(root.n, [0.1, 0.75, 1, 0.8][j] * mm));
				const a = ((turn + curl * j) * PI) / 180;
				at = [at[0] + (cos(a) * length) / 3, at[1] + (sin(a) * length) / 3];
			}
			if (points.length < 4) continue;
			const width = ((refined ? 0.26 : 0.23) + 0.1 * rand()) * mm;
			const light = (refined ? 0.13 : 0.2) + 0.4 * rand() ** 1.5;
			out.hair(points, root.n, width, light, { id: root.id });
		}
	out.replace(ctx, 'Brow_strands');
}

// Lashes leave the lid forwards, then curl. A few at a time lean together.
function lashes(ctx, skin) {
	const refined = ctx.options.frame === 'female';
	const out = new Hairs(),
		rand = random(411);
	for (const [upper, rows] of [
		[true, lids],
		[false, rims]
	])
		for (const [eye, ids] of rows.entries()) {
			const outward = eye ? -1 : 1;
			const count = upper ? 104 : 46;
			let lean = 0;
			for (let i = 0; i < count; i++) {
				if (i % 4 === 0) lean = (rand() - 0.5) * 0.3;
				const f = clamp((i + rand() * 0.8) / count);
				const j = min(ids.length - 2, Math.floor(f * (ids.length - 1)));
				const t = f * (ids.length - 1) - j;
				const root = skin.p[ids[j]].clone().lerp(skin.p[ids[j + 1]], t);
				const rows = rand();
				root.add(V(0, upper ? -0.25 + 0.6 * rows : 0.1 - 0.5 * rows, 0.15 + 0.35 * rows).multiplyScalar(mm));
				// Longest just outside the middle, and hardly any at the nose.
				const reach = mix(0.45, 1, smooth(0, 0.6, f)) * mix(1, 0.78, smooth(0.8, 1, f));
				const length = (upper ? (refined ? 10.4 : 8.4) : refined ? 5 : 4.2) * reach * (0.68 + 0.42 * rand());
				const fan = outward * (mix(-0.38, 0.95, f) + (upper ? lean : 1.5 * lean) - 0.35 * lean * ((i % 4) - 1.5));
				const out0 = V(fan, 0, 1).normalize();
				const from = upper ? -0.3 : -0.35,
					to = upper ? (refined ? 1.25 : 0.95) : -0.95;
				const points = [root];
				for (let k = 1; k <= 4; k++) {
					const a = mix(from, to, (k - 0.5) / 4) + (rand() - 0.5) * 0.08;
					points.push(
						points[k - 1]
							.clone()
							.addScaledVector(out0, (cos(a) * length * mm) / 4)
							.add(V(0, (sin(a) * length * mm) / 4, 0))
					);
				}
				out.hair(points, V(0, upper ? 1 : -1, 0.6).normalize(), (upper ? 0.56 : 0.32) * mm, 0.2 + 0.15 * rand(), {
					id: ids[t > 0.5 ? j + 1 : j],
					blunt: 0.08
				});
			}
		}
	out.replace(ctx, 'Lash');
}

// Stubble: one triangle to a hair, as short hair hardly bends.
function beard(ctx, skin) {
	const out = new Hairs(),
		rand = random(357);
	const grows = (q) => beardLine(q) > -9;
	for (const { p, q, n, id } of skin.scatter(rand, 0.6, grows)) {
		const line = beardLine(q);
		const lip = abs(q.x) < 34 && q.y > -72;
		// Thin out over the cheek and down the neck. Never on the lips.
		const edge = lip || abs(q.x) < 20 ? smooth(-1.5, 1.5, line) : smooth(-8, 5, line);
		if (rand() > edge * (lip ? 1 : 0.4 + 0.45 * smooth(-60, -95, q.y)) || n.y > 0.5) continue;
		const way = V((lip ? 1.1 * Math.sign(q.x) : -0.1 * Math.sign(q.x)) + (rand() - 0.5) * 0.7, -1, 0.1);
		way.addScaledVector(n, -way.dot(n)).normalize();
		const length = (0.9 + 1.3 * rand() + (lip ? 0.9 : 0.8 * smooth(-80, -105, q.y))) * mix(0.6, 1, edge) * mm;
		const tip = p
			.clone()
			.addScaledVector(way, length)
			.addScaledVector(n, 0.42 * length);
		const side = way.clone().cross(n).multiplyScalar(0.18 * mm);
		const light = 0.08 + 0.24 * rand() ** 2;
		const k = out.add(p.clone().sub(side), n, light, -0.02, 0);
		out.add(p.clone().add(side), n, light, 0, 0);
		out.add(tip, n, light, -0.01, 1);
		out.ids.push(id, id, id);
		out.index.push(k, k + 1, k + 2);
	}
	out.replace(ctx, 'Beard');
}

export function features(ctx) {
	const skin = new Skin(ctx);
	brows(ctx, skin);
	lashes(ctx, skin);
	beard(ctx, skin);
}

// What is outermost around the head in every direction, on the six sides of a
// cube: how far away it is, which way its hair runs, and how far along.
const size = 224;
class Shell {
	r = new Float32Array(6 * size * size);
	flow = new Float32Array(18 * size * size);
	v = new Float32Array(6 * size * size);
	light = new Float32Array(6 * size * size);

	constructor(center, meshes, skin) {
		this.center = center;
		for (const { geometry } of meshes) this.draw(geometry);
		// A cap that ends under the skin has no edge to be seen there.
		if (skin) this.r.forEach((r, i) => r < skin.r[i] && (this.r[i] = 0));
	}

	draw({ index, attributes: { position, uv, color } }) {
		const p = [];
		for (let i = 0; i < position.count; i++) p.push(V().fromBufferAttribute(position, i).sub(this.center));
		const xy = new Float32Array(2 * p.length);
		for (let side = 0; side < 6; side++) {
			const axis = side >> 1,
				sign = side & 1 ? -1 : 1;
			const [a, b, c] = [axis, (axis + 1) % 3, (axis + 2) % 3];
			const deep = p.map((v) => sign * v.getComponent(a));
			p.forEach((v, i) => {
				xy[2 * i] = (v.getComponent(b) / deep[i] + 1) * 0.5 * size - 0.5;
				xy[2 * i + 1] = (v.getComponent(c) / deep[i] + 1) * 0.5 * size - 0.5;
			});
			const faces = [];
			for (let i = 0; i < index.count; i += 3) {
				const face = index.array.subarray(i, i + 3);
				if (face.every((v) => deep[v] > 0.008)) faces.push(...face);
			}
			raster(faces, xy, size, (pixel, i, j, k, ...w) => {
				const ids = [i, j, k];
				// Straight on the screen is not straight in space.
				const near = ids.map((v, n) => w[n] / deep[v]);
				const sum = near[0] + near[1] + near[2];
				const blend = (read) => (near[0] * read(i) + near[1] * read(j) + near[2] * read(k)) / sum;
				const r = hypot(...[0, 1, 2].map((n) => blend((v) => p[v].getComponent(n))));
				const at = side * size * size + pixel;
				if (r <= this.r[at]) return;
				this.r[at] = r;
				if (!uv) return;
				this.v[at] = blend((v) => uv.getY(v));
				this.light[at] = blend((v) => color.getX(v));
				const e = p[j].clone().sub(p[i]),
					f = p[k].clone().sub(p[i]);
				const [du, dv] = [uv.getX(j) - uv.getX(i), uv.getY(j) - uv.getY(i)];
				const [eu, ev] = [uv.getX(k) - uv.getX(i), uv.getY(k) - uv.getY(i)];
				const det = du * ev - eu * dv;
				const way = f
					.multiplyScalar(du)
					.addScaledVector(e, -eu)
					.multiplyScalar(Math.sign(det))
					.normalize();
				way.toArray(this.flow, 3 * at);
			});
		}
	}

	index(d) {
		const m = [abs(d.x), abs(d.y), abs(d.z)];
		const a = m.indexOf(max(...m));
		const cell = (k) => min(size - 1, Math.floor((d.getComponent(k % 3) / m[a] + 1) * 0.5 * size));
		return ((2 * a + (d.getComponent(a) < 0 ? 1 : 0)) * size + cell(a + 2)) * size + cell(a + 1);
	}

	// The average around a direction, so strands do not follow every facet.
	sample(d, spread = 0.03) {
		const first = this.r[this.index(d)];
		if (!first) return;
		const x = V(d.z, 0, -d.x + 1e-6).normalize(),
			y = d.clone().cross(x);
		const out = { r: 0, v: 0, light: 0, flow: V() };
		let n = 0,
			top = 0;
		for (let k = 0; k < 13; k++) {
			const a = 2.4 * k,
				s = spread * Math.sqrt(k / 13);
			const i = this.index(d.clone().addScaledVector(x, s * cos(a)).addScaledVector(y, s * sin(a)));
			if (abs(this.r[i] - first) > 0.012) continue;
			out.r += this.r[i];
			top = max(top, this.r[i]);
			out.v += this.v[i];
			out.light += this.light[i];
			out.flow.add(V().fromArray(this.flow, 3 * i));
			n++;
		}
		for (const key of ['r', 'v', 'light']) out[key] /= n;
		// Over the locks more than between them.
		out.r = mix(out.r, top, 0.6);
		out.flow.normalize();
		return out;
	}

	// The nearest direction in which there is something, up to `reach` radians.
	nearest(d, reach) {
		const x = V(d.z, 0, -d.x + 1e-6).normalize(),
			y = d.clone().cross(x);
		for (let s = 0; s <= reach; s += 0.009)
			for (let k = 0; k < 14; k++) {
				const a = (2 * PI * k) / 14;
				const to = d.clone().addScaledVector(x, s * cos(a)).addScaledVector(y, s * sin(a)).normalize();
				if (this.r[this.index(to)]) return { d: to, away: s };
				if (!s) break;
			}
	}
}

// Locks are tubes that begin inside the head, and come out of it like pegs. The
// texture is frayed where v is small: let that be at the skin, not at the end of
// the tube. Locks that begin in the air, behind a tie, are whole.
function plant({ position, uv }, scalp) {
	const p = V();
	for (let i = 0; i < position.count; i++) {
		const v = uv.getY(i);
		if (v >= 0.3) continue;
		p.fromBufferAttribute(position, i).sub(scalp.center);
		const height = p.length() - scalp.r[scalp.index(p)];
		// Always rising along the lock, as the shader reads its direction from v.
		const low = v * mix(clamp(height / 0.006), 1, smooth(0.15, 0.3, v));
		uv.setY(i, low + (0.17 - 0.57 * v) * smooth(0.011, 0.018, height));
		p.setLength(p.length() - 0.003 * clamp(1 - v / 0.14) ** 2).add(scalp.center);
		position.setXYZ(i, p.x, p.y, p.z);
	}
}

// Follow the hair from `p`, `lift` above its surface, or above the skin where
// there is none. `drift` turns the strand off the run of the lock.
function follow(hair, scalp, p, way, length, steps, lift, drift, rand) {
	const points = [p.clone()],
		arc = [];
	const step = length / steps;
	const phase = rand() * 2 * PI;
	let v = 0,
		free = 0;
	for (let j = 0; j < points.length; j++) {
		const t = j / steps;
		const out = points[j].clone().sub(hair.center);
		const d = out.clone().normalize();
		const lock = hair.sample(d);
		if (lock) {
			way.lerp(lock.flow, 0.45).normalize();
			v = max(v, lock.v);
		}
		arc.push(v);
		if (j === steps) break;
		const turned = way.clone().applyAxisAngle(d, drift * (0.6 + sin(5 * t + phase)));
		const next = points[j].clone().addScaledVector(turned, step);
		const at = next.clone().sub(hair.center);
		const r = at.length();
		at.normalize();
		const cover = hair.sample(at)?.r;
		const ground = cover ?? max((scalp.sample(at)?.r ?? 0) + 0.0004, r - 0.4 * step);
		const goal = ground + lift((j + 1) / steps);
		next.addScaledVector(at, max(-0.7 * step, min(0.7 * step, goal - r)));
		points.push(next);
		// Nothing holds a hair up for long past the end of its lock.
		if (cover) free = 0;
		else if (v > 0) free += step;
		if (free > 0.008) break;
	}
	return { points, arc };
}

// Every haircut gets three kinds of strand. Short ones grow out of the skin in
// front of the edge and run into the hair. A veil lies on the locks and leaves
// them where they end. Flyaways stand off it.
export function strands(ctx, center, cuts) {
	const skin = new Skin(ctx);
	const scalp = new Shell(center, [ctx.group.getObjectByName('Face')]);
	for (const [id, names] of cuts.entries()) {
		if (!names) continue;
		const locks = names.map((name) => ctx.group.getObjectByName(name));
		plant(locks.at(-1).geometry.attributes, scalp);
		const hair = new Shell(center, locks, scalp);
		const out = new Hairs(),
			rand = random(6047 + 31 * id);
		const noise = () => rand() - 0.5;
		// The ponytail comes with the edge of the knot it is tied from.
		const roots = [];
		for (const root of id === 4 ? [] : skin.scatter(rand, 0.6, (q) => hairline(q) > -7)) {
			const d = root.p.clone().sub(center).normalize();
			const edge = hair.nearest(d, 0.1);
			if (!edge) continue;
			// Under the hair only close to its edge. Deeper nobody sees them.
			const x = V(d.z, 0, -d.x).normalize(),
				y = d.clone().cross(x);
			const hidden = [0, 1.3, 2.5, 3.8, 5].every((a) =>
				hair.r[hair.index(d.clone().addScaledVector(x, 0.035 * cos(a)).addScaledVector(y, 0.035 * sin(a)))]
			);
			// The face is looked at more than the neck.
			const chance =
				Math.exp(-((edge.away / 0.05) ** 2)) *
				smooth(-7, 3, hairline(root.q) + 5 * noise()) *
				mix(0.35, 1, smooth(10, 50, root.q.z));
			if (!hidden && rand() < chance) roots.push({ ...root, d, edge });
		}
		// The faces come in order. Take as many from everywhere.
		for (let i = 0; i < min(560, roots.length); i++) {
			const [{ p, q, n, d, edge }] = roots.splice(Math.floor(rand() * roots.length), 1);
			const { flow } = hair.sample(edge.d);
			// At the nape hair falls, unless it is tied up.
			if (q.z < 30 && ![1, 11, 13, 14].includes(id)) flow.y = -abs(flow.y) - 0.5;
			const way = flow.clone().addScaledVector(n, -flow.dot(n)).normalize();
			// Towards the hair, or along with it where it only passes by.
			if (edge.away) way.addScaledVector(edge.d.clone().sub(d).normalize(), 0.5).normalize();
			way.applyAxisAngle(n, noise() * 0.9).addScaledVector(n, 0.5);
			const baby = i % 3 === 0;
			const length = (baby ? 5 + 6 * rand() : 11 + 13 * rand()) * mm;
			const rise = (baby ? 0.8 : 1.5) * (1 + 0.5 * rand()) * mm;
			const { points, arc } = follow(hair, scalp, p, way, length, baby ? 2 : 4, (t) => rise * t, noise() * 0.5, rand);
			out.hair(points, n, (baby ? 0.28 : 0.35) * mm, 0.08 + 0.12 * rand(), { arc });
		}
		// Even over the surface, however far from the middle it is.
		const place = (rooted) => {
			for (let k = 0; ; k++) {
				const d = V(noise(), noise(), noise());
				if (d.length() > 0.5 || d.length() < 0.05) continue;
				d.normalize();
				const lock = hair.sample(d);
				if (lock && lock.r > rand() * 0.2 && (!rooted || lock.v < 0.16 || k > 400)) return { d, lock };
			}
		};
		for (let i = 0; i < 380; i++) {
			const loose = i % 4 === 0;
			// Every other one starts with the locks, to join them up.
			const { d, lock } = place(i % 2);
			const p = center.clone().addScaledVector(d, lock.r - 0.0006);
			const height = (loose ? 2.5 + 7 * rand() ** 2 : 0.5 + 0.9 * rand()) * mm;
			const length = (loose ? 34 + 30 * rand() : 26 + 34 * rand()) * mm;
			const rise = (t) => height * sin(PI * mix(0.05, loose ? 0.75 : 0.9, t));
			const drift = noise() * (loose ? 0.8 : 0.3);
			const { points, arc } = follow(hair, scalp, p, lock.flow, length, loose ? 9 : 7, rise, drift, rand);
			out.hair(points, d, (loose ? 0.27 : 0.32) * mm, clamp(lock.light * (0.8 + 1.1 * rand())), {
				arc,
				roll: loose ? noise() * 2.4 : noise() * 0.8
			});
		}
		out.append(ctx, 'Flyaways_' + id);
	}
}
