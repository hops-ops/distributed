// Original surfaces authored in millimetres on the neutral GNM face chart.
// Pigment, micro-relief and oil are independent. Changing a player's skin
// tone multiplies the diffuse color without tinting reflected light.
import * as T from 'three';

export function random(seed) {
	return () => {
		seed = (Math.imul(1664525, seed) + 1013904223) >>> 0;
		return seed / 4294967296;
	};
}

export const clamp = (x) => Math.max(0, Math.min(1, x));
export const sq = (x) => x * x;
const bell = (x) => Math.exp(-x * x);
const smooth = (x) => clamp(x) ** 2 * (3 - 2 * clamp(x));

export function lattice(rand) {
	const field = Float32Array.from({ length: 256 * 256 }, () => rand() * 2 - 1);
	return (x, y) => {
		const u = Math.floor(x),
			v = Math.floor(y);
		const a = (v & 255) * 256,
			b = ((v + 1) & 255) * 256;
		const i = u & 255,
			j = (u + 1) & 255;
		const p = smooth(x - u),
			q = smooth(y - v);
		return (
			(field[a + i] * (1 - p) + field[a + j] * p) * (1 - q) +
			(field[b + i] * (1 - p) + field[b + j] * p) * q
		);
	};
}

export function texture(
	name,
	width,
	height,
	pixels,
	{ repeat = 0, uv = 0, srgb = false, jpeg = false } = {}
) {
	const canvas = document.createElement('canvas');
	canvas.width = width;
	canvas.height = height;
	canvas.getContext('2d').putImageData(new ImageData(pixels, width, height), 0, 0);
	const map = new T.CanvasTexture(canvas);
	map.name = name;
	map.anisotropy = 4;
	map.channel = uv;
	map.flipY = false;
	if (srgb) map.colorSpace = T.SRGBColorSpace;
	if (jpeg) map.userData.mimeType = 'image/jpeg';
	if (repeat) {
		map.wrapS = map.wrapT = T.RepeatWrapping;
		map.repeat.setScalar(repeat);
	}
	return map;
}

export function relief(name, n, heights, slope, repeat) {
	const out = new Uint8ClampedArray(n * n * 4);
	const at = (x, y) => heights[(y & (n - 1)) * n + (x & (n - 1))];
	for (let y = 0, a = 0; y < n; ++y)
		for (let x = 0; x < n; ++x) {
			const dx = (at(x - 1, y) - at(x + 1, y)) * slope;
			const dy = (at(x, y - 1) - at(x, y + 1)) * slope;
			const k = 127 / Math.sqrt(1 + dx * dx + dy * dy);
			out[a++] = 128 + dx * k;
			out[a++] = 128 + dy * k;
			out[a++] = 128 + k;
			out[a++] = 255;
		}
	return texture(name, n, n, out, { repeat });
}

// A pore is a depression with a slightly raised rim, and shallow lines
// run between pores. This map repeats on the original, unwrapped UV set.
function pores() {
	const rand = random(101),
		n = 512;
	const h = new Float32Array(n * n);
	for (let i = 0; i < 4400; i++) {
		const u = rand() * n,
			v = rand() * n,
			r = 0.62 + rand() ** 2 * 1.46;
		const depth = 0.22 + 0.62 * rand(),
			squash = 0.8 + rand() * 0.7;
		for (let y = Math.floor(v) - 7; y <= v + 7; ++y)
			for (let x = Math.floor(u) - 7; x <= u + 7; ++x) {
				const d = (sq((x - u) * squash) + sq(y - v)) / (r * r);
				h[(y & 511) * n + (x & 511)] += depth * (0.27 * Math.exp(-d * 0.36) - 1.24 * Math.exp(-d));
			}
	}
	for (let i = 0; i < 8800; i++) {
		const x = rand() * n,
			y = rand() * n,
			len = 6 + rand() * 18,
			angle = rand() * Math.PI;
		const bend = rand() - 0.5,
			dx = Math.cos(angle),
			dy = Math.sin(angle);
		for (let j = 0; j < len; j += 0.65) {
			const t = j / len,
				shift = bend * Math.sin(3 * t) * 2;
			const a = Math.round(x + j * dx + shift * dy),
				b = Math.round(y + j * dy - shift * dx);
			h[(b & 511) * n + (a & 511)] -= 0.067 * Math.sin(Math.PI * t);
		}
	}
	return relief('Pores and fine skin lines', n, h, 0.59, 14);
}

// RGB is close to neutral so it works over the eight selectable skin
// tones. The second map packs transmission, roughness and wrinkle relief.
// Metalness stays zero. Green is also regular portable glTF roughness.
function portrait(kael) {
	const rand = random(kael ? 9349 : 27137),
		noise = lattice(rand);
	const n = 2048,
		m = n / 2;
	const color = new Uint8ClampedArray(n * n * 4),
		gloss = new Uint8ClampedArray(m * m * 4);
	const foldScale = kael ? 1.04 : 0.63;
	const spots = new Float32Array(m * m);
	for (let i = 0; i < (kael ? 480 : 890); i++) {
		const x = (rand() - 0.5) * 135,
			y = 1580 + (rand() - 0.5) * 54 - 4 * Math.cos(x * 0.083);
		const u = (x / 180 + 0.5) * m,
			v = ((y - 1470) / 240) * m,
			r = 0.55 + rand() ** 3 * 3.25;
		const density = (kael ? 12 : 17) * (0.48 + rand()) * bell((y - 1579) / 25);
		for (let a = Math.floor(u) - 8; a < u + 9; a++)
			for (let b = Math.floor(v) - 8; b < v + 9; b++) {
				spots[a + b * m] += density * Math.exp(-(sq(a - u) + sq((b - v) * 1.33)) / (r * r));
			}
	}
	for (let j = 0; j < m; j++)
		for (let i = 0; i < m; i++) {
			const a = ((i + 0.5) / m - 0.5) * 180,
				x = Math.abs(a),
				y = ((j + 0.5) / m) * 240 + 1470;
			const k = (j * m + i) * 4;
			const edge = smooth((79 - x) / 18) * smooth((y - 1485) / 18) * smooth((1706 - y) / 22);
			const ellipse = (cx, cy, sx, sy) => Math.exp(-sq((cx - x) / sx) - sq((cy - y) / sy));
			const patch = noise(a * 0.052, y * 0.048),
				undertone = noise(a * 0.19, y * 0.22);
			const grain = noise(a * 0.7, y * 0.7),
				blood = noise(a * 0.36 + patch, y * 0.27 + grain * 0.36);
			const cheeks = ellipse(40, 1577, 22, 16),
				socket = ellipse(32, 1603, 18, 11);
			const bridge = ellipse(0, 1586, 8, 28),
				nose = ellipse(0, 1568, 13, 8);
			const lips = ellipse(0, 1533, 19, 6),
				cupid = ellipse(5, 1539, 4, 1.1);
			const duct = ellipse(18, 1601, 2.7, 1.65);
			const blush = ellipticFlush(x, y, cheeks, nose, duct);
			const dx = (x - 31) / 16;
			const crease = ellipse(31, 1610.7 - 4.6 * dx * dx + 0.26 * blood, 14, 1.03);
			const bag = ellipse(32, 1594 + 5.6 * dx * dx + 0.43 * undertone, 14, 1.33);
			const lid = ellipse(31, 1597.55 + 4.9 * dx * dx, 13, 0.87);
			const fold = ellipse(18 + (1556 - y) * 0.41 + patch, 1545, 1.28, 12);
			const brow = ellipse(8 - 0.12 * (y - 1614) + 0.34 * blood, 1617, 1.1, 9);
			const crow =
				ellipse(51, 1601 - 0.29 * (x - 45) + 0.23 * grain, 6, 0.5) +
				ellipse(51, 1602 + 0.21 * (x - 45) + 0.26 * grain, 6, 0.5);
			const forehead =
				ellipse(0, 1639 + 1.8 * patch - 0.003 * x * x, 32, 0.54) +
				ellipse(0, 1646 + 1.3 * patch - 0.004 * x * x, 27, 0.45);
			const lines =
				foldScale * (0.42 * forehead + 0.78 * fold + 0.54 * brow + 0.49 * crow) + crease + 0.65 * bag;
			const grooves =
				lips * (Math.sin(5.7 * a + 0.23 * y + undertone) + 0.4 * Math.cos(10.4 * a - 0.59 * y));
			const pigment =
				7 * patch +
				5 * undertone +
				3 * grain -
				7 * socket -
				12 * lines -
				13 * lid +
				4 * cupid +
				grooves * 6;
			const vessel = (cheeks + nose) * bell((blood + 0.32 * patch) / 0.093) * smooth(undertone + 0.28);
			const red = 4.8 * patch + 4.1 * blood + 3.7 * undertone + blush + 5.5 * vessel + 4 * lid;
			const freckle = spots[k >> 2];
			const oil =
				48 * ellipse(0, 1633, 24, 18) +
				65 * bridge +
				38 * nose +
				30 * cheeks +
				76 * lips +
				88 * duct +
				65 * lid;
			const thin = ellipse(74, 1581, 13, 28) + 0.22 * nose + 0.36 * lips + 0.18 * socket;
			gloss[k] = edge * (43 + 165 * thin);
			gloss[k + 1] = 218 + edge * (-oil + 10 * undertone + 6 * grain + 6 * lines + 9 * grooves);
			gloss[k + 2] = 128 + edge * (-65 * lines + 32 * lid + 14 * grooves + 7 * grain + 16 * cupid);
			gloss[k + 3] = 255;
			for (let v = 0; v < 2; v++)
				for (let u = 0; u < 2; u++) {
					const index = 4 * ((2 * j + v) * n + 2 * i + u);
					const fleck = noise(i * 0.86 + 0.43 * u, j * 0.86 + 0.43 * v);
					const shade = pigment + 3.2 * fleck + 1.9 * (rand() - 0.5);
					const spot = freckle * (1 + fleck * 0.23);
					color[index] = 243 + edge * (shade + 0.2 * red - 0.72 * spot);
					color[index + 1] = 243 + edge * (shade - 0.82 * red - 1.25 * spot);
					color[index + 2] = 243 + edge * (shade - 0.49 * red - 1.42 * spot + 2 * socket);
					color[index + 3] = 255;
				}
		}
	return {
		map: texture('Complexion', n, n, color, { uv: 1, srgb: true, jpeg: true }),
		roughnessMap: texture('Tissue, oil and creases', m, m, gloss, { uv: 1 }),
		normalMap: pores()
	};
}
function ellipticFlush(x, y, cheeks, nose, duct) {
	return 9 * cheeks + 9 * nose + 36 * duct + 3 * bell((x - 60) / 19) * bell((y - 1600) / 28);
}

// The corneal reflections are evaluated at render time. Only the iris,
// pupil and sclera are baked here.
function eyeMap() {
	const n = 512,
		data = new Uint8ClampedArray(n * n * 4);
	const rand = random(7098),
		noise = lattice(rand);
	for (let j = 0, index = 0; j < n; j++)
		for (let i = 0; i < n; i++) {
			const x = (i + 0.5 - n / 2) / (n * 0.203),
				y = (j + 0.5 - n / 2) / (n * 0.203);
			const r = Math.hypot(x, y),
				a = Math.atan2(y, x);
			const spokes = 3 * noise(a * 52, 1.2 * r) + noise(a * 112, r * 6) + 0.75 * noise(a * 201, 2 * r);
			const web = noise(a * 15, 12 * r + spokes * 0.18);
			const crypt = bell((r - 0.61 - 0.04 * spokes - 0.05 * web) / 0.105);
			const ring = bell((r - 0.94 - 0.009 * spokes) / 0.074);
			const value = 0.92 + 0.133 * spokes + 0.18 * web + 0.12 * (rand() - 0.5) - 0.57 * ring - 0.25 * y;
			const pupil = smooth((r - 0.315 - 0.005 * spokes) / 0.043),
				margin = smooth((r - 0.967) / 0.064);
			const vein =
				bell(Math.sin(y * 12 + noise(y * 8, x * 6) * 1.5 + a * 0.61) * 7) *
				smooth((Math.abs(x) - 1.14) / 0.82);
			const edge = smooth((Math.abs(x) - 1.15) / 1.12);
			const shade =
				1 -
				0.26 * edge -
				0.57 * smooth((y + 0.18 * x * x) / 0.89) -
				0.27 * smooth((-y + 0.15 * x * x - 0.35) / 0.62);
			for (let k = 0; k < 3; k++) {
				const iris = ([105, 135, 90][k] + crypt * [32, 12, -15][k]) * value;
				const sclera = [222, 214, 202][k] - [4, 24, 22][k] * edge - [0, 28, 26][k] * vein;
				data[index++] = shade * ((1 - margin) * (9 + pupil * (iris - 9)) + margin * sclera);
			}
			data[index++] = 255;
		}
	return texture('Iris fibers and limbus', n, n, data, { srgb: true, jpeg: true });
}

export function complexion(ctx, name) {
	const face = ctx.group.getObjectByName('Face').material;
	const eye = ctx.group.getObjectByName('Eyes').material;
	const maps = portrait(name === 'Kael');
	Object.assign(face, maps, { metalnessMap: maps.roughnessMap, roughness: 0.695 });
	face.normalScale.setScalar(0.43);
	eye.map = eyeMap();
	eye.roughness = 0.18;
	for (const obj of ctx.group.children) {
		if (!obj.name.startsWith('Body_') || !obj.geometry.attributes.uv) continue;
		obj.material.normalMap = maps.normalMap;
		obj.material.normalScale.setScalar(0.35);
	}
}
