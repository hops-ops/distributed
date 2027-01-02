// Hair drawn one by one: brows, lashes and stubble. All of it is in the meshes
// that Outfit::visible shows only to a camera close enough to see a single hair.
// The hair on the head grows in the renderer (src/hair.rs).
//
// A hair is a flat ribbon with u from -0.02 to 0, about three times as wide as
// the hair itself. shade.wgsl draws the hair down the middle, and works out how
// much of each pixel it covers. The ribbon narrows towards the tip.
import * as T from 'three';
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js';
import { hairline, lids } from '/src/groom.js';
import { beardLine, Strips } from '/fibre.mjs';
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
		// Where the brows are, in the head's quarter of the atlas. The face mesh has no
		// record of its vertices in the template, but they lie at the same places.
		const { index, attributes } = ctx.group.getObjectByName('Face').geometry;
		const key = (p) => p.toArray().map(Math.fround).join();
		const ids = new Map();
		this.p.forEach((p, i) => ids.set(key(p), i));
		const id = (i) => ids.get(key(V().fromBufferAttribute(attributes.position, i)));
		const at = (i) => [2 * attributes.uv.getX(i), 2 * attributes.uv.getY(i) - 1];
		this.brow = [];
		for (let k = 0; k < index.count; k += 3) {
			const corners = [0, 1, 2].map((c) => index.getX(k + c));
			const places = corners.map(at);
			if (places.every(([x, y]) => abs(x - 0.5) < 0.2 && y > 0.6 && y < 0.74))
				this.brow.push([places, corners.map(id)]);
		}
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
			id: face[w.indexOf(max(...w))],
			corners: face
		};
	}

	atlas(x, y) {
		for (const [[a, b, c], face] of this.brow) {
			const det = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
			const u = ((x - a[0]) * (c[1] - a[1]) - (y - a[1]) * (c[0] - a[0])) / det;
			const v = ((y - a[1]) * (b[0] - a[0]) - (x - a[0]) * (b[1] - a[1])) / det;
			if (u >= 0 && v >= 0 && u + v <= 1) return this.place(face, [1 - u - v, u, v]);
		}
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
			// Facing out: the back of a face looks for the lamps from inside the head.
			if (j) this.join(base + 2 * j + 1, base + 2 * j, 2);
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

// The brows grow where the photographed ones lie (footage/grow.py), which are the hair
// between these. Each hair turns from nearly upright at the nose to lying along the ridge
// at the temple. Those above the ridge point down to it, those below up.
function brows(ctx, skin) {
	const refined = ctx.options.frame === 'female';
	const out = new Hairs(),
		rand = random(96);
	// The studio's strip under the hairs, all that is left of a brow at a distance. A tail as
	// thin as the photographed one is a row of dots 3 m away.
	const strip = ctx.group.getObjectByName('Brows').geometry.attributes.position;
	let corner = 0;
	for (const side of [1, -1]) {
		const line = ctx.data.photographedBrow[side > 0 ? 'left' : 'right'].slice();
		// The front of a head loses sight of its tail, which runs down to the temple.
		for (let [x, y, half] = line.at(-1); x < (refined ? 0.14 : 0.13); ) line.push([(x += 0.005), (y -= 0.0016), half]);
		const last = line.length - 1;
		const ridge = (f) => {
			const i = max(0, min(last - 1, Math.floor(f * last)));
			return line[i].map((v, k) => mix(v, line[i + 1][k], f * last - i));
		};
		const [start, end] = [0.2, 0.8].map((f) => skin.atlas(0.5 + side * ridge(f)[0], ridge(f)[1]).p);
		// Of the atlas to a millimetre of this face.
		const unit = hypot(ridge(0.8)[0] - ridge(0.2)[0], ridge(0.8)[1] - ridge(0.2)[1]) / (end.distanceTo(start) / mm);
		const widest = max(...line.map(([, , half]) => half));
		for (let i = 0; i <= 24; i++) {
			const [x, y, half] = ridge(i / 24);
			const [low, middle, high] = [-1, 0, 1].map((k) => skin.atlas(0.5 + side * x, y + 0.85 * k * max(half, 0.55 * widest) * smooth(0, 3, min(i, 24 - i))));
			// The ridge is round, and the strip is flat from edge to edge.
			const round = middle.p.clone().addScaledVector(low.p, -0.5).addScaledVector(high.p, -0.5).dot(middle.n);
			for (const { p } of [low, high]) strip.setXYZ(corner++, ...p.addScaledVector(middle.n, max(0, round) + 0.4 * mm));
		}
		for (let i = 0; i < (refined ? 640 : 680); ) {
			// Its head begins with a few hairs before the line, and its tail ends in a few.
			const f = mix(-0.1, 1.05, rand());
			const [x, y, wide] = ridge(f);
			// The line holds what is thick with hair. Around that some stand on bare skin.
			// His tail thins out. Hers stays wide, and both her ends fade: fine hairs, and lighter.
			const tail = smooth(refined ? 0.8 : 0.65, 1.05, f);
			const half = (refined ? 1.85 : 1.6) * max(wide, (refined ? 0.7 : 0.5) * widest) * (refined ? mix(1, 0.75, tail) : 1);
			if (rand() > (half / widest) * mix(0.1, 1, smooth(-0.1, refined ? 0.4 : 0.2, f)) * (refined ? 1 : mix(1, 0.3, tail))) continue;
			i++;
			const across = rand() + rand() - 1;
			const length = (refined ? 6.8 : 8) * (0.55 + 0.65 * rand()) * mix(1, 0.8, smooth(0.6, 1, f)) * mix(1, 0.6, abs(across));
			const [before, after] = [ridge(max(0, f - 0.1)), ridge(min(1, f + 0.1))];
			// Degrees above the horizontal, towards the temple.
			const turn =
				(Math.atan2(after[1] - before[1], after[0] - before[0]) * 180) / PI +
				mix(62, 8, smooth(0, 0.3, f)) -
				across * mix(8, 24, smooth(0.1, 0.35, f)) +
				(rand() - 0.5) * 24;
			const curl = -(8 + 16 * rand());
			const points = [];
			let at = [x, y + across * half],
				root;
			for (let j = 0; j <= 3; j++) {
				const here = skin.atlas(0.5 + side * at[0], at[1]);
				if (!here) break;
				root ??= here;
				points.push(here.p.addScaledVector(root.n, [0.1, 0.75, 1, 0.8][j] * mm));
				const a = ((turn + curl * j) * PI) / 180;
				at = [at[0] + (cos(a) * length * unit) / 3, at[1] + (sin(a) * length * unit) / 3];
			}
			if (points.length < 4) continue;
			const fade = refined ? max(tail, 1 - smooth(-0.1, 0.25, f)) : 0;
			const width = (0.14 + 0.1 * rand()) * mix(1, 0.7, fade) * mm;
			const light = (refined ? 0.16 : 0.12) + 0.2 * fade + 0.45 * rand() ** 1.5;
			out.hair(points, root.n, width, light, { id: root.id });
		}
	}
	out.replace(ctx, 'Brow_strands');
}

// Lashes leave the lid forwards, then curl. Two to five at a time meet at their tips.
function lashes(ctx, skin) {
	const refined = ctx.options.frame === 'female';
	const out = new Hairs(),
		rand = random(411);
	// Below there is a fringe of short fine ones from corner to corner, and tufts over it. Tufts
	// alone, with gaps between them, were a few dots and read as no lashes at all.
	const fringe = { count: 150, tuft: 1, lean: 0.3, long: [0.42, 0.2], length: [0.75, 0.5], wide: 0.14 };
	const tufts = { count: 80, tuft: 3, lean: 0.8, long: [0.62, 0.55], length: [0.6, 0.6], wide: 0.2 };
	for (const [rows, kind] of [
		[lids, { upper: true, count: 130, tuft: 4, lean: 0.4, long: [0.75, 0.3], length: [0.72, 0.35], wide: 0.4 }],
		[rims, fringe],
		[rims, tufts]
	])
		for (const [eye, ids] of rows.entries()) {
			const { upper, count } = kind;
			const outward = eye ? -1 : 1;
			const edge = new T.CatmullRomCurve3(ids.map((id) => skin.p[id]));
			const wide = edge.getLength();
			let tuft = { left: 0 };
			for (let i = 0; i < count; i++) {
				if (!tuft.left--) {
					const size = 2 + Math.floor(rand() * kind.tuft);
					tuft = { left: size - 1, middle: (i + 0.5 * size) / count, lean: (rand() - 0.5) * kind.lean, long: kind.long[0] + kind.long[1] * rand() };
				}
				const f = clamp(kind === tufts ? mix(tuft.middle, (i + rand()) / count, 0.5) : (i + rand() * 0.8) / count);
				// None in the corners, and few tufts near the nose.
				if (f < 0.1 || f > 0.95 || (kind === tufts && rand() > smooth(0, 0.5, f))) continue;
				const id = ids[Math.round(f * (ids.length - 1))];
				const row = rand();
				const root = edge.getPoint(f);
				// The lower ones stand at the outer rim of the edge. Further down they are specks on a cheek.
				root.add(V(0, upper ? -0.25 + 0.6 * row : -0.1 - 0.25 * row, upper ? 0.15 + 0.35 * row : 0.1).multiplyScalar(mm));
				// Longest just outside the middle, and hardly any at the nose.
				const reach = mix(0.45, 1, smooth(0, 0.6, f)) * mix(1, 0.6, smooth(0.7, 1, f));
				const length = (upper ? (refined ? 10 : 8.6) : 5) * reach * tuft.long * (kind.length[0] + kind.length[1] * rand()) * mm;
				const meet = ((upper ? 0.95 : 2) * (tuft.middle - f) * wide) / length;
				const fan = outward * (mix(-0.38, 0.95, f) + tuft.lean + meet + (rand() - 0.5) * 0.12);
				const out0 = V(fan, 0, 1).normalize();
				// Those below hang, or whoever stands before them sees only their tips: dots.
				const from = upper ? -0.3 : -0.7,
					to = upper ? (refined ? 1.25 : 0.95) : -1.3;
				const points = [root];
				for (let k = 1; k <= 4; k++) {
					const a = mix(from, to, (k - 0.5) / 4) + (rand() - 0.5) * 0.08;
					points.push(
						points[k - 1]
							.clone()
							.addScaledVector(out0, (cos(a) * length) / 4)
							.add(V(0, (sin(a) * length) / 4, 0))
					);
				}
				out.hair(points, V(0, upper ? 1 : -1, 0.6).normalize(), kind.wide * mm, 0.2 + 0.15 * rand(), { id, blunt: 0.08 });
			}
		}
	out.replace(ctx, 'Lash');
}

// Stubble: one triangle to a hair, as short hair hardly bends.
function beard(ctx, skin) {
	const out = new Hairs(),
		rand = random(357),
		face = new Set(ctx.faceSources);
	const grows = (q) => beardLine(q) > -9;
	for (const { p, q, n, corners } of skin.scatter(rand, 0.48, grows)) {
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
		// The skin goes on behind the lips, and is no part of the face there.
		if (!corners.every((i) => face.has(i))) continue;
		const k = out.add(p.clone().sub(side), n, light, -0.02, 0);
		out.add(p.clone().add(side), n, light, 0, 0);
		out.add(tip, n, light, -0.01, 1);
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

// How far out the skin is in every direction, on the six sides of a cube.
const size = 224;
class Shell {
	r = new Float32Array(6 * size * size);

	constructor(center, { index, attributes: { position } }) {
		this.center = center;
		const p = [];
		for (let i = 0; i < position.count; i++) p.push(V().fromBufferAttribute(position, i).sub(center));
		const xy = new Float32Array(2 * p.length);
		for (let side = 0; side < 6; side++) {
			const axis = side >> 1,
				sign = side & 1 ? -1 : 1;
			const deep = p.map((v) => sign * v.getComponent(axis));
			p.forEach((v, i) => {
				xy[2 * i] = (v.getComponent((axis + 1) % 3) / deep[i] + 1) * 0.5 * size - 0.5;
				xy[2 * i + 1] = (v.getComponent((axis + 2) % 3) / deep[i] + 1) * 0.5 * size - 0.5;
			});
			const faces = [];
			for (let i = 0; i < index.count; i += 3) {
				const face = index.array.subarray(i, i + 3);
				if (face.every((v) => deep[v] > 0.008)) faces.push(...face);
			}
			raster(faces, xy, size, (pixel, i, j, k, ...w) => {
				// Straight on the screen is not straight in space.
				const near = [i, j, k].map((v, n) => w[n] / deep[v]);
				const at = V()
					.addScaledVector(p[i], near[0])
					.addScaledVector(p[j], near[1])
					.addScaledVector(p[k], near[2])
					.divideScalar(near[0] + near[1] + near[2]);
				const cell = side * size * size + pixel;
				this.r[cell] = max(this.r[cell], at.length());
			});
		}
	}

	at(d) {
		const m = [abs(d.x), abs(d.y), abs(d.z)];
		const a = m.indexOf(max(...m));
		const cell = (k) => min(size - 1, Math.floor((d.getComponent(k % 3) / m[a] + 1) * 0.5 * size));
		return this.r[((2 * a + (d.getComponent(a) < 0 ? 1 : 0)) * size + cell(a + 2)) * size + cell(a + 1)];
	}
}

// Locks are tubes that begin inside the head, and come out of it like pegs. The
// texture is frayed where v is small: let that be at the skin, not at the end of
// the tube. Locks that begin in the air, behind a tie, are whole.
export function plant(ctx, center, names) {
	const scalp = new Shell(center, ctx.group.getObjectByName('Face').geometry);
	for (const name of names) root(ctx.group.getObjectByName(name).geometry.attributes, scalp);
}

function root({ position, uv }, scalp) {
	const p = V();
	for (let i = 0; i < position.count; i++) {
		const v = uv.getY(i);
		if (v >= 0.3) continue;
		p.fromBufferAttribute(position, i).sub(scalp.center);
		const height = p.length() - scalp.at(p);
		// Always rising along the lock, as the shader reads its direction from v.
		const low = v * mix(clamp(height / 0.006), 1, smooth(0.15, 0.3, v));
		uv.setY(i, low + (0.17 - 0.57 * v) * smooth(0.011, 0.018, height));
		p.setLength(p.length() - 0.003 * clamp(1 - v / 0.14) ** 2).add(scalp.center);
		position.setXYZ(i, p.x, p.y, p.z);
	}
}
