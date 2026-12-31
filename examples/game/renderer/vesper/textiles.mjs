// Author the fibers in linear height. The same crossing order drives the
// dye and the tangent-space normal, so the threads still read in grazing light.
import * as T from 'three';
import { random, clamp, texture, relief } from '/complexion.mjs';

const { sin, cos, abs, exp, PI } = Math;
const tau = 2 * PI;
const smooth = (x) => clamp(x) ** 2 * (3 - 2 * clamp(x));
const bell = (t) => exp(-t * t);
const V = (x, y, z) => new T.Vector3(x, y, z);
const cache = new Map();

// A closed curve of random bumps, so many to a tile.
const wander = (rand, bumps) => {
	const at = Float32Array.from({ length: bumps }, () => rand() - 0.5);
	return (t) => {
		const s = (((t % 1) + 1) % 1) * bumps,
			i = Math.floor(s),
			w = smooth(s - i);
		return at[i] * (1 - w) + at[(i + 1) % bumps] * w;
	};
};

// Every warp thread of denim runs over three of the weft and under the fourth,
// one thread later than the warp beside it. That draws the diagonal, which
// rises to the right. The warp is dyed; the weft is white and shows where it
// comes up. A tile is 26 mm of cloth, with 62 by 44 threads to an inch as in
// a heavy jacket, and 1.3 mm from rib to rib.
const WARP = 64,
	WEFT = 44;
function denim() {
	const n = 256,
		h = new Float32Array(n * n),
		color = new Uint8ClampedArray(4 * n * n);
	const rand = random(411);
	const drift = [wander(rand, 16), wander(rand, 16)],
		dye = wander(rand, WARP),
		slub = wander(rand, 128);
	for (let j = 0; j < n; ++j)
		for (let i = 0; i < n; ++i) {
			const u = (i + 0.5) / n,
				v = (j + 0.5) / n;
			// No thread is quite straight.
			const x = u * WARP + 0.18 * sin(2 * tau * v) + 0.3 * drift[0](v),
				y = v * WEFT + 0.14 * sin(3 * tau * u) + 0.3 * drift[1](u);
			const warp = Math.floor(x),
				weft = Math.floor(y);
			const round = (t) => Math.sqrt(1 - 0.85 * (2 * t - 1) ** 2);
			const under = (((warp - weft) % 4) + 4) % 4 === 0;
			// A warp thread bulges between the two places where it dives.
			const run = (((y - warp) % 4) + 4) % 4;
			const crest = round(x - warp) * (0.45 + 0.55 * (1 - ((run - 2.5) / 1.5) ** 2));
			h[i + j * n] = under ? 0.25 + 0.25 * round(y - weft) : 0.35 + 0.65 * crest;
			// Light, linear. Indigo stays at the surface of a thread, so its
			// crest is the first to go pale.
			const light = under
				? 0.62 + 0.38 * round(y - weft)
				: 0.36 + 0.2 * crest + 0.12 * dye(warp / WARP) + 0.1 * slub(v + 0.37 * warp) + 0.05 * (rand() - 0.5);
			color.fill(255 * light ** (1 / 2.2), 4 * (i + j * n), 4 * (i + j * n) + 3);
			color[4 * (i + j * n) + 3] = 255;
		}
	const repeat = 1.04;
	return {
		map: texture('Twill threads', n, n, color, { srgb: true, jpeg: true, repeat }),
		normalMap: relief('Twill relief', n, h, 0.48, repeat)
	};
}

function weave(type) {
	if (!cache.has(type)) cache.set(type, type === 'Twill' ? denim() : knit(type));
	return cache.get(type);
}

function knit(type) {
	const wool = type === 'Wool';
	const n = wool ? 256 : 512,
		h = new Float32Array(n * n),
		color = new Uint8ClampedArray(4 * n * n);
	const rand = random(wool ? 717 : 1504);
	const fleck = Float32Array.from({ length: 256 }, () => rand() - 0.5);
	const stain = (t, scale) => {
		const s = t * scale,
			i = Math.floor(s),
			w = smooth(s - i);
		return fleck[i & (scale - 1)] * (1 - w) + fleck[(i + 1) & (scale - 1)] * w;
	};
	for (let j = 0; j < n; ++j)
		for (let i = 0; i < n; ++i) {
			const u = i / n,
				v = j / n,
				k = i + j * n;
			const x = u * (wool ? 44 : 96) + 0.16 * sin(v * 4 * PI) + 0.11 * stain(v, 16);
			const y = v * (wool ? 48 : 84) + 0.14 * sin(u * 6 * PI) + 0.19 * stain(u, 8);
			// Jersey loops create the shallow interlocking V's of a knitted
			// T-shirt.
			const warp = cos(tau * x),
				weft = cos(tau * y);
			const loop = cos(tau * (0.46 * y + 0.16 * warp)) * 0.5 + 0.5;
			const thread = wool
				? 0.41 * (warp + weft) + 0.18 * cos(PI * (x - y))
				: 0.49 * cos(tau * (x + 0.18 * cos(PI * y))) + 0.32 * weft + 0.19 * loop;
			const lint = rand() - 0.5;
			const slub = stain(u, 128) * 0.52 + stain(v, 64) * 0.21 + stain(u, 16) * 0.37 + stain(v, 16) * 0.34;
			const cloud =
				0.44 * sin(tau * (2 * u + v) + sin(tau * 3 * v)) + 0.32 * cos(tau * (u - 5 * v) + sin(tau * 3 * u));
			const yarn = thread + (wool ? 0.45 : 0.25) * lint + 0.18 * slub;
			h[k] = yarn;
			color.fill(239 + yarn * 12 + slub * 8 + cloud * (wool ? 6 : 2.4), 4 * k, 4 * k + 3);
			color[4 * k + 3] = 255;
		}
	// Threads a metre: a tile of wool holds 44, so 13 tiles lay them 1.7 mm
	// apart. Any coarser and a shirt across a room reads as sacking.
	const repeat = wool ? 13 : 8.7;
	return {
		map: texture(type + ' threads', n, n, color, { srgb: true, jpeg: true, repeat }),
		normalMap: relief(type + ' relief', n, h, wool ? 0.49 : 0.39, repeat)
	};
}

function shapeShirt(g, width, height) {
	const { position, normal, color } = g.attributes;
	const edge = [];
	for (let i = 0; i < position.count; i++) {
		const p = V().fromBufferAttribute(position, i);
		const x = p.x * width,
			y = p.y * height,
			z = p.z;
		const n = V().fromBufferAttribute(normal, i);
		const side = abs(x),
			v = color.getX(i);
		const angle = Math.atan2(x, z - 0.016);
		// Broad pinch folds at the waist and at each armhole. Keep the
		// outer edge and its binding coincident, even over the jeans.
		const waist = bell((y - 1.093) / 0.104);
		const rib = bell((y - 1.336 - 0.14 * x) / 0.088) * bell((side - 0.158) / 0.055);
		const crease =
			sin(99 * y + 3.21 * sin(2 * angle + 0.6) + 2.4 * sin(4 * angle + y * 14)) +
			0.48 * sin(168 * y + 2.7 * sin(3 * angle - 0.75));
		const pull = sin(y * 113 - side * 101 + 2.7 * sin(28 * side + 9 * y + 14 * x));
		const pleat = sin(11 * angle + 10 * y + 1.2 * sin(3 * angle + 8 * y));
		const offset = waist * (0.0035 * crease + 0.0026 * pleat) + 0.0018 * rib * pull;
		if (y < 1.43) p.addScaledVector(n, 0.0028 + offset);
		// Keep inverted triangles on the underside of the neck binding
		// from catching a false rim highlight through the outer surface.
		if (z > 0.036 && side < 0.119 && y > 1.445 && n.z < -0.22 && v > 0.665) {
			n.set(x * 5, 0.56, 0.81).normalize();
			normal.setXYZ(i, n.x, n.y, n.z);
		}
		position.setXYZ(i, p.x, p.y, p.z);
		const occlusion = clamp(1 + offset * 19);
		color.setXYZ(i, v * occlusion, v * occlusion, v * occlusion);
		if (v < 0.635) edge.push(p);
	}
	return edge;
}

function clothTail(ctx, kael) {
	// A bias-cut fall attached under the left wrap of the cowl. The two
	// selvedges have independent simulation anchors. The original glTF
	// rest pose is still a wearable scarf without any client simulation.
	const x0 = kael ? -0.115 : -0.106,
		y0 = kael ? 1.525 : 1.413,
		z0 = kael ? -0.127 : -0.115;
	const p = [],
		uv = [],
		c = [],
		indices = [],
		cols = 17,
		rows = 26;
	for (let j = 0; j < rows; j++)
		for (let i = 0; i < cols; i++) {
			const u = i / (cols - 1),
				v = j / (rows - 1);
			const ripples = sin(11 * u + 2 * v) + 0.29 * sin(20 * u - 3 * v);
			const hem = v ** 9 * (0.026 * (1 - abs(2 * u - 1)) + 0.012 * u);
			const x = x0 + (u - 0.5) * (0.083 + 0.064 * v) - 0.049 * v + 0.018 * sin(5 * v);
			const y = y0 - 0.471 * v + hem;
			const z = z0 - 0.057 * smooth(v * 3.5) - 0.038 * v + 0.007 * ripples + 0.008 * sin(v * 7 + u * 5);
			p.push(x, y, z);
			uv.push(u, v);
			const brightness = 0.82 + 0.13 * ripples + 0.09 * cos(11 * v + u * 3);
			if (i === 1 || i === cols - 2 || j === rows - 2) c.push(0.37, 0.12, 0.032);
			else c.push(0.212 * brightness, 0.012 * brightness, 0.018 * brightness);
			const a = j * cols + i;
			if (i && j) indices.push(a - cols - 1, a - cols, a, a - cols - 1, a, a - 1);
		}
	const g = new T.BufferGeometry();
	for (const [key, values, n] of [
		['position', p, 3],
		['color', c, 3],
		['uv', uv, 2]
	])
		g.setAttribute(key, new T.Float32BufferAttribute(values, n));
	g.setIndex(indices);
	g.computeVertexNormals();
	const material = ctx.group.getObjectByName('Scarf_Textile').material.clone();
	material.normalMap = null;
	const mesh = new T.Mesh(g, material);
	mesh.name = 'Scarf_Drape';
	ctx.bind(mesh, 'spine_3');
}

export function textiles(ctx, name) {
	const kael = name === 'Kael',
		width = kael ? 1 : 1.12,
		height = kael ? 1 : 1.82 / 1.7;
	clothTail(ctx, kael);
	for (const mesh of ctx.group.children) {
		if (!mesh.isSkinnedMesh) continue;
		const name = mesh.name;
		const athletic = /^(Training_shorts|Boxers|Sports_top)$/.test(name);
		const tee = name.startsWith('Crew neck T-shirt') || name.endsWith('_Knit');
		const denim = /^(Jeans|Tucked_jeans|Ankle_jeans|coat_4_Shell)/.test(name);
		const woven = !denim && /_Textile$/.test(name);
		const added =
			/^(?:shirt|legs|feet|coat|neck|waist|arms|shoulders|shield|sword|glasses)_/.test(name) ||
			name.startsWith('Trousers') ||
			name === 'Groom_12_Cuffs';
		const panel = name === 'Scarf_Drape';
		if (
			!(
				tee ||
				added ||
				athletic ||
				denim ||
				woven ||
				panel ||
				/^(Body_|Underlayer_|Sneakers|Toes|Tunic_|Shield_|Blade_|Belt_|Harness_|Vambraces_|Greaves_|Boots_|Pauldron_)/.test(
					name
				)
			)
		)
			continue;
		const g = mesh.geometry,
			{ position, normal, seam } = g.attributes;
		// A draped shirt has its folds, and its own pattern in uv (tee.mjs).
		const draped = tee && seam;
		const edge = tee && !draped ? shapeShirt(g, width, height) : [];
		const uv = [],
			chart = [],
			depth = [];
		for (let i = 0; i < position.count; i++) {
			const p = V().fromBufferAttribute(position, i);
			const x = p.x * width,
				y = p.y * height;
			const z = p.z;
			// A canonical rest chart travels through all skinning and
			// wardrobe changes. It also keeps wear off the opposite side.
			chart.push(x, y);
			// A cut garment knows how far each point is from a seam.
			let border = seam ? seam.getX(i) : 0.06;
			for (const q of edge) border = Math.min(border, p.distanceTo(q));
			depth.push(z, border);
			uv.push(x + 0.35 * z, y);
			if (normal.getX(i) === 0 && normal.getY(i) === 0 && normal.getZ(i) === 0) normal.setY(i, 1);
		}
		g.setAttribute('uv1', new T.Float32BufferAttribute(chart, 2));
		g.setAttribute('uv2', new T.Float32BufferAttribute(depth, 2));
		g.deleteAttribute('seam');
		// A jacket that hangs has its pattern in uv too (sewing.mjs).
		if (!g.attributes.uv || (tee && !draped) || (woven && !seam)) {
			g.setAttribute('uv', new T.Float32BufferAttribute(uv, 2));
			g.deleteAttribute('tangent');
		}
		// The studio lays 11 tiles on a metre of jeans, a cut jacket 37.
		if (denim && !seam) g.attributes.uv.applyMatrix3(new T.Matrix3().makeScale(3.3, 3.3));
		if (athletic || tee || woven || denim || panel) {
			const type = denim ? 'Twill' : woven || panel ? 'Wool' : 'Jersey';
			const material = (mesh.material = mesh.material.clone());
			Object.assign(material, weave(type));
			// A tile of denim is darker than one of the plain cloths the dyes were
			// chosen for, by the gaps between its white threads.
			if (denim) g.attributes.color.applyMatrix3(new T.Matrix3().multiplyScalar(1.26));
			material.normalScale.setScalar(denim ? 0.53 : tee ? 0.45 : 0.59);
			material.roughness = denim ? 0.77 : tee ? 0.805 : 0.855;
			// A shell shows its outside only. Cloth that hangs also turns its back in a fold.
			if (tee) material.side = draped ? T.DoubleSide : T.FrontSide;
			// Any tile shows as one across a whole shirt. This one has its knit from the
			// shader (vesper_jersey), where the eye is close enough to see it.
			if (draped) material.map = material.normalMap = null;
		}
		// The original tangent frame describes the old sewing pattern.
		// Rebuild after reparameterizing, including collapsed seam UVs.
		if (!g.attributes.tangent && (mesh.material.normalMap || tee)) {
			g.computeTangents();
			const t = g.attributes.tangent;
			for (let i = 0; i < t.count; i++) {
				const direction = V().fromBufferAttribute(t, i);
				if (direction.lengthSq() > 0.99) continue;
				const n = V().fromBufferAttribute(normal, i);
				const axis = abs(n.y) > 0.9 ? V(1, 0, 0) : V(0, 1, 0);
				direction.crossVectors(axis, n).normalize();
				t.setXYZW(i, direction.x, direction.y, direction.z, 1);
			}
		}
	}
}
