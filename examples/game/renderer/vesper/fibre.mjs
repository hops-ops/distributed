// Groom layers share a longitudinal UV. The bitangent follows the hair from
// its pinned root (v=0) to the free end (v=1), including on the silhouette.
import * as T from 'three';
import { beardLine } from '/src/groom.js';
import { random, clamp, texture, relief, lattice } from '/complexion.mjs';

export function hairDensity(ctx, face) {
	const values = [];
	for (const id of ctx.faceSources) {
		const [x, y, z] = ctx.template.subarray(id * 3, id * 3 + 3);
		const distance = beardLine({ x: 1000 * x, y: 1000 * y - 1600, z: 1000 * z });
		// Two signed distances in millimetres. Interpolating through the
		// skin keeps the follicles in place during jaw and brow poses.
		const temple = clamp((z - 0.063) / 0.056);
		const ear = Math.exp(-(((z - 0.035) / 0.021) ** 2));
		const hairline =
			1.58 +
			0.069 * temple +
			0.011 * clamp(Math.abs(x) / 0.04) +
			0.015 * ear -
			0.048 * clamp((0.02 - z) / 0.058);
		values.push(Math.max(-9, Math.min(16, distance)), (y - hairline) * 1000);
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
			pixels[i + 3] = 255 * clamp((taper - v) * 29 + 0.53) * clamp(v * 26 + 0.56 + fibres);
			heights[i / 4] = fibres * 0.55 + strand * 0.8 + clump;
			// White dilation into transparent areas prevents dark fringes.
			ends.set([189, 189, 189, 0], i);
		}
	}
	// Cards group hairs with different lengths, widths and curl phases.
	// Leave a few isolated fibers outside each dense center.
	for (let j = 0; j < 15; j++) {
		const u = 0.085 + rand() * 0.83,
			h = 0.61 + 0.39 * Math.sqrt(rand());
		const phase = tau * rand(),
			width = 0.005 + 0.014 * rand();
		const light = 164 + 91 * rand();
		for (let y = 0; y < h * n; y++) {
			const t = y / (h * n);
			const center = n * (u + 0.045 * sin(t * 5 + phase) + 0.024 * cos(t * 9 + phase * 0.7));
			const thick = n * width * (1 - t ** 5) * (0.52 + 0.48 * clamp(t * 8));
			for (let x = Math.ceil(center - thick); x < center + thick; x++) {
				const i = 4 * (x + n * y),
					alpha = 255 * clamp(thick - Math.abs(center - x));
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
	const head = new T.Vector3().fromBufferAttribute(
		ctx.group.getObjectByName('Eyes').geometry.attributes.position,
		0
	);
	head.set(0, head.y + 0.021, 0.036);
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

// Convert some of the original masked strips to sub-millimetre geometry,
// lifting them off the volume along the scalp normal. The thin strand uses
// the solid edge of the atlas for stable coverage as the camera pulls back.
export function loosen(cards, face) {
	const { position, uv, normal } = cards.attributes;
	const rand = random(7083);
	const eye = face.attributes.position.getY(0);
	const center = V(0, eye + 0.02, 0.032);
	let width, phase, off, single, bend;
	for (let i = 0; i + 1 < position.count; i++) {
		if (uv.getX(i) !== 0 || uv.getX(i + 1) !== 1) continue;
		const t = uv.getY(i);
		if (t === 0) {
			single = rand() < 0.36;
			width = 0.00009 + 0.00014 * rand();
			phase = rand() * 6.28;
			off = 0.0012 + rand() ** 2 * (single ? 0.011 : 0.0055);
			bend = (rand() - 0.5) * 0.013;
		}
		const a = V().fromBufferAttribute(position, i),
			b = V().fromBufferAttribute(position, i + 1);
		const mid = a.clone().lerp(b, 0.5);
		const radial = mid.clone().sub(center);
		radial.y *= 0.5;
		radial.normalize();
		const lateral = b.sub(a).multiplyScalar(0.5);
		const dir = lateral.clone().normalize();
		mid
			.addScaledVector(radial, off * sin(2.69 * t) + t * t * 0.0023)
			.addScaledVector(dir, t * t * bend + 0.0008 * sin(t * 14 + phase));
		if (single) lateral.copy(dir).multiplyScalar(width * (1.12 - 0.7 * t * t));
		else lateral.multiplyScalar(1.64);
		for (let j = 0; j <= 1; j++) {
			const p = mid.clone().addScaledVector(lateral, 2 * j - 1);
			position.setXYZ(i + j, p.x, p.y, p.z);
			normal.setXYZ(i + j, radial.x, radial.y, radial.z);
			if (single) uv.setX(i + j, 0.009 + j * 0.009);
		}
		i++;
	}
}

// The studio emits single triangles along the cheeks and five-point
// curved hairs on the chin. Trim alternate hairs to one tapered triangle,
// keeping the root and tip's original skin weights and expression IDs.
export function trimBeard(source) {
	const { position } = source.attributes;
	const out = [];
	const v = source.index.array;
	const root = V(),
		point = V();
	let strip = 0;
	for (let i = 0; i < v.length; ) {
		const start = v[i];
		const curved = v[i + 2] === start + 3;
		const tip = start + (curved ? 4 : 2);
		if (v[i + 1] !== start + 1 || v[i + (curved ? 8 : 2)] !== tip)
			throw Error('Unexpected beard strand topology');
		if (strip++ % 2 === 0) {
			root.fromBufferAttribute(position, start);
			for (const j of [start + 1, tip]) {
				point.fromBufferAttribute(position, j);
				point.lerp(root, j === tip && curved ? 0.45 : 0.26);
				position.setXYZ(j, point.x, point.y, point.z);
			}
			out.push(start, start + 1, tip);
		}
		i += curved ? 9 : 3;
	}
	return out;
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
	tuft(guide, steps, sides, radius, offset, light, single = false) {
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
				const u = sides > 2 ? offset + s * 0.62 : single ? 0.009 + 0.009 * s : s;
				const id = this.add(p, n, shade, u, arc ?? t);
				if (j && (sides > 2 || !k)) this.join(id, id + (k === sides - 1 ? 1 - sides : 1), sides);
			}
		}
	}

	emit(ctx, name, like) {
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
		const mesh = new T.Mesh(g, like.material);
		mesh.name = name;
		ctx.bind(mesh, 'head');
	}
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
		main = new Strips(),
		fine = new Strips();
	for (let i = 0; i < 162; i++) {
		const card = i >= 46,
			single = i >= 100;
		const r = card ? 0.83 + rand() * 0.39 : Math.sqrt((i + 0.35) / 46);
		const angle = 2.39996 * i,
			phase = tau * rand(),
			freq = 8 + rand() * 8;
		const length = 0.77 + 0.23 * Math.sqrt(rand());
		const width = card
			? single
				? 0.00014 + rand() * 0.00032
				: 0.002 + rand() * 0.005
			: 0.0069 + rand() * 0.0041;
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
		(card ? fine : main).tuft(guide, 18, card ? 2 : 5, width, rand(), value, single);
	}
	main.emit(ctx, 'Ponytail', ctx.group.getObjectByName('Windswept'));
	fine.emit(ctx, 'Flyaways_4', ctx.group.getObjectByName('Flyaways_0'));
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
		main = new Strips(),
		fine = new Strips();
	for (let i = 0; i < 250; i++) {
		const card = i >= 94,
			single = i >= 169;
		const t = ((i % 31) + rand()) / 31;
		const angle = 0.43 + t * 3.52;
		const radial = V(0, sin(angle), cos(angle));
		const section = 0.014 + 0.012 * sin(Math.PI * t);
		const x =
			section *
			(card
				? (i % 2 ? 1 : -1) * (0.63 + 0.47 * rand())
				: ((Math.floor(i / 31) % 3) - 1) * 0.66 + rand() * 0.34 - 0.17);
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
		const width = card ? (single ? 0.00022 + rand() * 0.00022 : 0.006) : 0.0075 + 0.004 * rand();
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
		(card ? fine : main).tuft(guide, 8, card ? 2 : 5, width, rand(), 0.135 + 0.12 * rand(), single);
	}
	skull.material.dispose();
	main.emit(ctx, 'Mohawk', ctx.group.getObjectByName('Windswept'));
	fine.emit(ctx, 'Flyaways_5', ctx.group.getObjectByName('Flyaways_0'));
}

export function styles(ctx, name) {
	const crown = name === 'Kael' ? 1.82 : 1.7;
	ponytail(ctx, crown);
	mohawk(ctx, crown);
}
