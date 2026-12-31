// Precompute the amount of sky blocked by each hairstyle at each face
// vertex. Orthographic depth maps give a predictable cost even with many
// layers of overlapping locks. Vertex normals supply the cosine weights.
import { texture } from '/complexion.mjs';

export function raster(indices, xy, size, visit) {
	for (let i = 0; i < indices.length; i += 3) {
		const a = indices[i],
			b = indices[i + 1],
			c = indices[i + 2];
		const x0 = xy[2 * a],
			x1 = xy[2 * b],
			x2 = xy[2 * c];
		const y0 = xy[2 * a + 1],
			y1 = xy[2 * b + 1],
			y2 = xy[2 * c + 1];
		const det = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
		if (Math.abs(det) < 1e-7) continue;
		const left = Math.max(0, Math.ceil(Math.min(x0, x1, x2)));
		const right = Math.min(size - 1, Math.floor(Math.max(x0, x1, x2)));
		const top = Math.max(0, Math.ceil(Math.min(y0, y1, y2)));
		const bottom = Math.min(size - 1, Math.floor(Math.max(y0, y1, y2)));
		for (let y = top; y <= bottom; y++)
			for (let x = left; x <= right; x++) {
				const u = ((x - x0) * (y2 - y0) - (y - y0) * (x2 - x0)) / det;
				const v = ((y - y0) * (x1 - x0) - (x - x0) * (y1 - y0)) / det;
				if (u >= 0 && v >= 0 && u + v <= 1) visit(y * size + x, a, b, c, 1 - u - v, u, v);
			}
	}
}

const res = 224;
function projection(mesh) {
	const points = mesh.attributes.position;
	return {
		xys: new Float32Array(points.count * 2),
		zs: new Float32Array(points.count),
		indices: mesh.index.array,
		points
	};
}

function sample(view, center, phi, h) {
	const sin = Math.sin(phi),
		cos = Math.cos(phi);
	const length = Math.sqrt(1 - h * h);
	const nx = length * sin,
		nz = length * cos;
	const { points, xys, zs } = view;
	for (let i = 0; i < points.count; i++) {
		const x = points.getX(i),
			y = points.getY(i) - center,
			z = points.getZ(i) - 0.03;
		xys[2 * i] = res * (0.5 + (cos * x - sin * z) * 2.19);
		xys[2 * i + 1] = res * (0.5 + (length * y - h * (sin * x + cos * z)) * 2.19);
		zs[i] = nx * x + h * y + nz * z;
	}
	return [nx, h, nz];
}

function exposure(ctx, face, center, crowns) {
	const meshes = crowns.map((name) => name && projection(ctx.group.getObjectByName(name).geometry));
	const head = projection(face);
	const n = face.attributes.normal;
	const depth = new Float32Array(res * res);
	const weights = new Float32Array(n.count);
	const blocked = new Float32Array(n.count * 4);
	const rays = 72;
	for (let r = 0; r < rays; r++) {
		const h = (2 * (r + 0.5)) / rays - 1;
		const phi = r * Math.PI * (3 - Math.sqrt(5));
		const [dx, dy, dz] = sample(head, center, phi, h);
		for (const [channel, mesh] of meshes.entries()) {
			if (!mesh) continue;
			depth.fill(-Infinity);
			sample(mesh, center, phi, h);
			const { indices, xys, zs } = mesh;
			raster(indices, xys, res, (p, a, b, c, u, v, w) => {
				depth[p] = Math.max(depth[p], u * zs[a] + v * zs[b] + w * zs[c]);
			});
			for (let i = 0; i < n.count; i++) {
				const angle = n.getX(i) * dx + n.getY(i) * dy + n.getZ(i) * dz;
				if (angle <= 0) continue;
				const energy = angle * (0.83 + 0.7 * h);
				if (channel === 0) weights[i] += energy;
				const x = Math.round(head.xys[i * 2]),
					y = Math.round(head.xys[i * 2 + 1]);
				if (x < 0 || y < 0 || x >= res || y >= res) continue;
				const gap = depth[x + res * y] - head.zs[i];
				if (gap > 0.00085) blocked[4 * i + channel] += energy / (1 + gap * gap * 42);
			}
		}
	}
	return blocked.map((value, i) => 255 * (1 - (0.83 * value) / Math.max(0.001, weights[i >> 2])));
}

function tile(mesh, values, size) {
	const xy = Float32Array.from(mesh.attributes.uv.array, (x) => x * size - 0.5);
	const pixels = new Uint8ClampedArray(4 * size * size).fill(255);
	const mask = new Uint8Array(size * size);
	raster(mesh.index.array, xy, size, (p, a, b, c, u, v, w) => {
		mask[p] = 1;
		for (let ch = 0; ch < 4; ch++)
			pixels[4 * p + ch] = u * values[4 * a + ch] + v * values[4 * b + ch] + w * values[4 * c + ch];
	});
	// Give island borders a small gutter to keep filtering continuous.
	for (let k = 1; k <= 4; k++) {
		for (let p = size + 1; p < mask.length - size - 1; p++) {
			if (mask[p]) continue;
			for (const i of [p - 1, p + 1, p - size, p + size]) {
				if (mask[i] !== k) continue;
				mask[p] = k + 1;
				pixels.copyWithin(4 * p, 4 * i, 4 * i + 4);
				break;
			}
		}
	}
	return pixels;
}

// A 2x2 atlas with four channels per tile. Each silhouette bakes its
// own face shadow. Keep portable viewers neutral by setting strength to zero.
export function hairOcclusion(ctx, name) {
	const head = ctx.group.getObjectByName('Face');
	const mesh = head.geometry;
	const size = 512;
	const pixels = new Uint8ClampedArray(16 * size * size);
	const crowns = [
		'Windswept',
		'Braided_knot',
		'Side_part',
		null,
		'Braided_knot',
		'Mohawk',
		...Array.from({ length: 10 }, (_, i) => 'Groom_' + (i + 6))
	];
	for (let group = 0; group < 4; group++) {
		const values = exposure(
			ctx,
			mesh,
			name === 'Kael' ? 1.71 : 1.59,
			crowns.slice(4 * group, 4 * group + 4)
		);
		const map = tile(mesh, values, size);
		for (let y = 0; y < size; y++) {
			const row = (group >> 1) * size + y;
			pixels.set(map.subarray(4 * y * size, 4 * (y + 1) * size), 4 * size * (2 * row + (group & 1)));
		}
	}
	head.material.aoMap = texture('Scalp visibility', size * 2, size * 2, pixels);
	head.material.aoMapIntensity = 0;
}
