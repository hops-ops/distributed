// Groom layers share a longitudinal UV. The bitangent follows the hair from
// its pinned root (v=0) to the free end (v=1), including on the silhouette.
import * as T from 'three';
import { random, clamp, texture, relief, lattice } from '/complexion.mjs';

// A lock that is this far along the texture, which repeats, only stands for hair.
// Where the hair itself grows, deform.wgsl leaves it out.
export const far = 30;

// Where hair begins on the left half of the head at rest: from the middle of the forehead
// past the temple, around the sideburn and the ear, to the middle of the nape. x, y and z in
// millimetres, with y from 1.6 m.
const line = [
	[0, 55, 130],
	[8, 55, 130],
	[16, 56, 128],
	[24, 58, 125],
	[31, 60, 121],
	[37, 60, 116],
	[42, 58, 113],
	[47, 54, 110],
	[52, 47, 108],
	[57, 39, 104],
	[62, 28, 99],
	[69, 16, 85],
	[72, 4, 78],
	[74, -8, 74],
	[74, -20, 71],
	[73, -29, 66],
	[73, -30, 55],
	[75, -15, 52],
	[76, 0, 50],
	[77, 6, 42],
	[78, 8, 32],
	[77, 4, 22],
	[75, -8, 15],
	[72, -22, 12],
	[66, -38, 9],
	[56, -51, 3],
	[44, -62, -6],
	[29, -71, -16],
	[14, -77, -24],
	[0, -79, -27]
].map((p) => new T.Vector3(...p));

// How far a point of the head is behind the hairline. In front of it that is negative.
function behindHairline(p) {
	let far = Infinity,
		inside = false;
	const near = new T.Vector3(),
		edge = new T.Line3();
	for (let i = 1; i < line.length; i++) {
		const [a, b] = [line[i - 1], line[i]];
		far = Math.min(far, edge.set(a, b).closestPointToPoint(p, true, near).distanceTo(p));
	}
	// Seen from the side, all that the line and the crown go around.
	const crown = [
		{ y: -79, z: -999 },
		{ y: 999, z: -999 },
		{ y: 999, z: 999 },
		{ y: 51, z: 999 }
	];
	const around = [...line, ...crown];
	for (const [i, b] of around.entries()) {
		const a = around.at(i - 1);
		if (a.y > p.y !== b.y > p.y && p.z < a.z + ((b.z - a.z) * (p.y - a.y)) / (b.y - a.y)) inside = !inside;
	}
	return inside ? far : -far;
}

// How far a point of the head is inside the edge of a short beard, in millimetres as above.
// It goes from the sideburns along the jaw, and from the nose around the mouth.
export function beardLine({ x, y, z }) {
	const { min, max, abs, exp } = Math;
	x = abs(x);
	if (z < 32 || y < -125) return -100;
	const smooth = (a, b, t) => T.MathUtils.smoothstep(t, a, b);
	// The edge on the cheek falls from the sideburn to the corner of the mouth.
	const edge = 24 * (1 - smooth(63, 77, z)) - 4 - 54 * clamp((z - 70) / 54) ** 0.85;
	const cheek = min(z - 47, y + 121 - 0.009 * x * x, 18 - y, edge - y, max(x - 26, -80 - y));
	const soul = min(-77 - y, 13 + 0.35 * abs(y + 69) - x, z - 122);
	const moustache = min(
		-45 - 0.012 * x * x - y - 1.8 * exp((-x * x) / 14),
		y + 58 + 0.012 * x * x,
		33 - x - 4 * smooth(-65, -52, y),
		z - 113
	);
	return max(cheek, soul, moustache);
}

export function hairDensity(ctx, face) {
	const values = [];
	for (const id of ctx.faceSources) {
		const [x, y, z] = ctx.template.subarray(id * 3, id * 3 + 3);
		const p = new T.Vector3(1000 * x, 1000 * y - 1600, 1000 * z);
		// Two signed distances in millimetres. Interpolating through the
		// skin keeps the follicles in place during jaw and brow poses.
		const beard = Math.max(-9, Math.min(16, beardLine(p)));
		values.push(beard, behindHairline(p.setX(Math.abs(p.x))));
	}
	face.setAttribute('uv2', new T.Float32BufferAttribute(values, 2));
}

const tau = Math.PI * 2;
const { sin, cos } = Math;
let materialMaps;
function filaments() {
	// Three scales of loose bundles. Sample a continuous profile around
	// each lock so a turn of the head doesn't reveal a longitudinal seam.
	const n = 512,
		rand = random(1128),
		noise = lattice(rand);
	const pixels = new Uint8ClampedArray(4 * n * n),
		heights = new Float32Array(n * n);
	const ends = new Uint8ClampedArray(4 * n * n);
	for (let y = 0; y < n; y++) {
		const v = y / (n - 1);
		for (let x = 0; x < n; x++) {
			const u = x / n,
				a = tau * u;
			const d = u + 0.014 * sin(a * 3 + v * 8) + 0.009 * cos(a * 2 - 13 * v) + 0.002 * sin(v * 22 + 7 * a);
			const fibres = noise(d * 256, v * 2);
			const strand = noise(d * 64 + sin(v * 9), v * 3);
			const clump = noise(d * 16, v * 2.7);
			const luma = 176 + 53 * fibres + 49 * strand + 33 * clump;
			const i = 4 * (x + y * n);
			pixels[i] = luma + 7 * strand;
			pixels[i + 1] = luma;
			pixels[i + 2] = luma - 8 * strand;
			const taper = 0.84 + 0.22 * noise(d * 112, 5) + 0.08 * strand;
			pixels[i + 3] = 255 * clamp((taper - v) * 29 + 0.53) * clamp(v * 14 - 0.74 + 1.12 * fibres);
			heights[i / 4] = fibres * 0.55 + strand * 0.8 + clump;
			// White dilation into transparent areas prevents dark fringes.
			ends.set([189, 189, 189, 0], i);
		}
	}
	// Each card has hairs of about a tenth of a millimetre, in a few tufts that
	// close towards the tip, with different lengths, starts and shades.
	for (let j = 0; j < 46; j++) {
		const tuft = (Math.floor(rand() * 6) + 0.5) / 6;
		const root = 0.06 + 0.88 * rand(),
			tip = 0.09 + 0.82 * tuft + 0.07 * (rand() - 0.5);
		const from = 0.12 * rand(),
			to = 0.5 + 0.49 * Math.sqrt(rand());
		const phase = tau * rand(),
			width = 0.0022 + 0.0032 * rand();
		const light = 120 + 135 * rand();
		for (let y = Math.ceil(from * n); y < to * n; y++) {
			const t = (y / n - from) / (to - from);
			const u = root + (tip - root) * t ** 1.4 + 0.012 * sin(t * 5 + phase) + 0.006 * cos(t * 11 + phase);
			const center = n * u,
				thick = n * width * (1 - t ** 3) + 0.3;
			for (let x = Math.max(0, Math.ceil(center - thick - 1)); x < Math.min(n, center + thick + 1); x++) {
				const i = 4 * (x + n * y),
					alpha = 255 * clamp(thick + 0.5 - Math.abs(center - x));
				if (ends[i + 3] < alpha) ends.set([light, light, light, alpha], i);
			}
		}
	}
	for (let y = 0; y < n; y++) for (let x = 0; x < 15; x++) ends.set([212, 212, 212, 255], 4 * (x + n * y));
	return {
		map: texture('Fiber melanin', n, n, pixels, { srgb: true, repeat: 1 }),
		normalMap: relief('Strand ridges', n, heights, 0.64, 1),
		fringe: texture('Tapered flyaways', n, n, ends, { srgb: true })
	};
}

// Inside the head, between the ears.
export function middle(ctx) {
	const eye = ctx.group.getObjectByName('Eyes').geometry.attributes.position.getY(0);
	return new T.Vector3(0, eye + 0.021, 0.036);
}

export function hairMaterials(ctx, locks, fringe) {
	const { map, normalMap, fringe: tips } = (materialMaps ??= filaments());
	Object.assign(locks.material, {
		map,
		normalMap,
		roughness: 0.63,
		anisotropy: 0.46,
		specularIntensity: 0.42,
		alphaTest: 0.38
	});
	locks.material.normalScale.set(0.61, 0.32);
	Object.assign(fringe.material, { map: tips, alphaTest: 0.28, roughness: 0.62 });
	// Narrow the gaps between generated clumps. Retain the lock profile
	// near the tips, and blend into a smooth scalp frame over the crown.
	const head = middle(ctx);
	const { position, normal, uv } = locks.geometry.attributes;
	const p = new T.Vector3(),
		n = new T.Vector3();
	for (let i = 0; i < position.count; i++) {
		p.fromBufferAttribute(position, i).sub(head);
		const weight = clamp((p.y + 0.055) / 0.083) * (0.64 - 0.26 * uv.getY(i));
		p.y *= 0.74;
		n.fromBufferAttribute(normal, i).lerp(p.normalize(), weight).normalize();
		normal.setXYZ(i, n.x, n.y, n.z);
	}
}

// A strip can be a curved lock, a mask carrying many hairs, or just one
// filament. Keep the opaque volume separate so distant players retain the
// silhouette without paying for the translucent edges.
const V = (x, y, z) => new T.Vector3(x, y, z);

export class Strips {
	p = [];
	normal = [];
	color = [];
	uv = [];
	index = [];

	add(p, n, shade, u, v) {
		const id = this.p.length / 3;
		this.p.push(...p.toArray());
		this.normal.push(...n.toArray());
		this.color.push(shade, shade, shade);
		this.uv.push(u, v);
		return id;
	}

	join(a, b, stride) {
		this.index.push(a - stride, a, b, b, b - stride, a - stride);
	}

	// The centerline and radial frame are evaluated in the rest pose.
	// Each root-to-tip coordinate survives vertex skinning on the GPU.
	tuft(guide, steps, sides, radius, offset, light) {
		for (let j = 0; j <= steps; j++) {
			const t = j / steps;
			const { center, side, up, ring, arc } = guide(t);
			for (let k = 0; k < sides; k++) {
				const s = k / (sides === 2 ? 1 : sides);
				const x = sides === 2 ? 2 * s - 1 : sin(tau * s);
				const y = sides === 2 ? 0 : cos(tau * s);
				const p = center
					.clone()
					.addScaledVector(side, x * radius * ring)
					.addScaledVector(up, y * radius * ring * 0.78);
				const n = up.clone();
				if (sides > 2)
					n.multiplyScalar(y + 0.65)
						.addScaledVector(side, x)
						.normalize();
				const shade = light * (0.63 + 0.46 * sin(t * 2.8) + 0.12 * y);
				const u = sides > 2 ? offset + s * 0.62 : s;
				const id = this.add(p, n, shade, u, arc ?? t);
				if (j && (sides > 2 || !k)) this.join(id, id + (k === sides - 1 ? 1 - sides : 1), sides);
			}
		}
	}

	geometry() {
		const g = new T.BufferGeometry();
		for (const [attr, values, dim] of [
			['position', this.p, 3],
			['color', this.color, 3],
			['normal', this.normal, 3],
			['uv', this.uv, 2]
		]) {
			g.setAttribute(attr, new T.Float32BufferAttribute(values, dim));
		}
		g.setIndex(this.index);
		return g;
	}

	emit(ctx, name, like) {
		const mesh = new T.Mesh(this.geometry(), like.material);
		mesh.name = name;
		return ctx.bind(mesh, 'head');
	}
}

// One ribbon lies on every lock. A few metres away it is a card of hair. In the
// creator the hair itself grows along it (src/hair.rs): `hair` is how long that
// gets, in metres, and `curl` the radius and the length of a turn.
export function guides(
	ctx,
	name,
	{ position, uv, color },
	like,
	{ hair = 1, curl = [0, 1], center, strands } = {}
) {
	const out = new Strips(),
		sizes = [],
		curls = [];
	const p = V();
	let above = -1,
		sign = 1;
	for (let i = 0, n; i < position.count; i += n) {
		// All points of a ring are as far along their lock.
		const v = uv.getY(i);
		for (n = 1; i + n < position.count && uv.getY(i + n) === v; ) n++;
		const at = V(),
			side = V(),
			up = V();
		let light = 0;
		for (let k = 0; k < n; k++) {
			p.fromBufferAttribute(position, i + k);
			at.addScaledVector(p, 1 / n);
			side.addScaledVector(p, (2 / n) * sin((tau * k) / n));
			up.addScaledVector(p, (2 / n) * cos((tau * k) / n));
			light += color.getX(i + k) / n;
		}
		const root = v <= above;
		above = v;
		// Our own locks begin each ring on the outside. Others may not.
		if (center && (root || !i)) sign = Math.sign(up.dot(p.copy(at).sub(center))) || 1;
		up.multiplyScalar(sign);
		const depth = up.length();
		up.normalize();
		for (let k = 0; k < 2; k++) {
			const id = out.add(
				at.clone().addScaledVector(up, depth).addScaledVector(side, 2 * k - 1),
				up,
				light,
				k,
				v
			);
			sizes.push(depth, hair);
			curls.push(...curl);
			// Along `strands` are only the points, for the creator. Their ribbons would be dots.
			if (k && !root && i && !strands?.has(i)) out.join(id - 1, id, 2);
		}
	}
	const mesh = out.emit(ctx, name, like);
	mesh.geometry.setAttribute('uv1', new T.Float32BufferAttribute(sizes, 2));
	mesh.geometry.setAttribute('uv2', new T.Float32BufferAttribute(curls, 2));
}

// The root and these six equally parameterized knots are also used by the
// simulation in src/secondary.rs. Coordinates are millimetres from the tie.
const tail = [
	[0, 0, 0],
	[0, 14, -77],
	[2, -41, -129],
	[-3, -120, -139],
	[5, -201, -135],
	[4, -282, -130],
	[-5, -362, -145]
];

function ponytail(ctx, crown) {
	const tie = V(0, crown + 0.017, -0.061);
	const curve = new T.CatmullRomCurve3(
		tail.map((p) =>
			V(...p)
				.multiplyScalar(0.001)
				.add(tie)
		)
	);
	const rand = random(817),
		main = new Strips();
	for (let i = 0; i < 46; i++) {
		const r = Math.sqrt((i + 0.35) / 46);
		const angle = 2.39996 * i,
			phase = tau * rand(),
			freq = 8 + rand() * 8;
		const length = 0.77 + 0.23 * Math.sqrt(rand());
		const width = 0.0069 + rand() * 0.0041;
		const value = 0.12 + 0.105 * rand();
		const guide = (t) => {
			const u = t * length;
			const center = curve.getPoint(u);
			const tangent = curve.getTangent(u);
			const normal = tangent
				.clone()
				.cross(V(1, 0, 0))
				.normalize();
			const a = angle + u * 1.46 + 0.24 * sin(u * freq + phase);
			const up = normal
				.clone()
				.multiplyScalar(cos(a))
				.addScaledVector(V(1, 0, 0), sin(a))
				.normalize();
			const side = up.clone().cross(tangent).normalize();
			const spread = (0.012 + 0.027 * clamp(u * 4.4)) * (1 - 0.48 * u * u);
			center.addScaledVector(up, r * (spread + u * 0.007 * sin(12 * u + phase)));
			center.x += u * 0.011 * cos(u * 14 + phase) + 0.004 * sin(16 * u);
			center.z += u * 0.006 * cos(freq * u + phase);
			const ring = 0.045 + 0.955 * clamp((1 - t) * 3.6) * (0.83 + 0.22 * sin(t * 4.7));
			return { center, side, up, ring, arc: u };
		};
		main.tuft(guide, 18, 5, width, rand(), value);
	}
	const { geometry } = main.emit(ctx, 'Ponytail', ctx.group.getObjectByName('Windswept'));
	guides(ctx, 'Flyaways_4', geometry.attributes, ctx.group.getObjectByName('Flyaways_0'));
}

function mohawk(ctx, crown) {
	// Intersect the actual skull on both frames. An ellipsoid leaves gaps
	// around the nape on one character and buries the roots on the other.
	const skull = new T.Mesh(
		ctx.group.getObjectByName('Face').geometry,
		new T.MeshBasicMaterial({ side: T.DoubleSide })
	);
	const origin = V(0, crown - 0.106, 0.027);
	const rand = random(4531),
		main = new Strips();
	for (let i = 0; i < 94; i++) {
		const t = ((i % 31) + rand()) / 31;
		const angle = 0.43 + t * 3.52;
		const radial = V(0, sin(angle), cos(angle));
		const section = 0.014 + 0.012 * sin(Math.PI * t);
		const x = section * (((Math.floor(i / 31) % 3) - 1) * 0.66 + rand() * 0.34 - 0.17);
		const ray = new T.Raycaster(
			origin
				.clone()
				.add(V(x, 0, 0))
				.addScaledVector(radial, 0.195),
			radial.clone().negate()
		);
		const hit = ray.intersectObject(skull)[0];
		if (!hit) continue;
		const root = hit.point.addScaledVector(radial, -0.002);
		const dir = V(x * 2, sin(angle * 0.79 + 0.78), cos(angle * 0.79 + 0.78) - 0.31).normalize();
		const len = (0.041 + 0.049 * Math.exp(-((t - 0.23) ** 2) / 0.115) - 0.021 * t) * (0.83 + 0.34 * rand());
		const arc = 0.36 * rand() - 0.18;
		const phase = rand() * tau;
		const width = 0.0075 + 0.004 * rand();
		const guide = (u) => {
			const center = root
				.clone()
				.addScaledVector(radial, len * u * (1 - u) * 0.6)
				.addScaledVector(dir, len * u * (0.4 + 0.63 * u));
			center.x += u * (x * (-0.8 + arc) + 0.0035 * sin(u * 5 + phase)) + 0.004 * u * u;
			center.z -= 0.011 * u * u;
			const up = V(Math.sign(x), 0, 0).addScaledVector(radial, 0.22).normalize();
			const side = up.clone().cross(dir).normalize();
			return { center, up, side, ring: 0.024 + 0.98 * (1 - u ** 1.65) };
		};
		main.tuft(guide, 8, 5, width, rand(), 0.135 + 0.12 * rand());
	}
	skull.material.dispose();
	const { geometry } = main.emit(ctx, 'Mohawk', ctx.group.getObjectByName('Windswept'));
	guides(ctx, 'Flyaways_5', geometry.attributes, ctx.group.getObjectByName('Flyaways_0'));
}

export function styles(ctx, name) {
	const crown = name === 'Kael' ? 1.82 : 1.7;
	ponytail(ctx, crown);
	mohawk(ctx, crown);
}
