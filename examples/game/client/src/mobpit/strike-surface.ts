/** The circular floor sample is independent of the rendered swing direction. */
export const STRIKE_RINGS = 6;
export const STRIKE_SAMPLES = 64;
export const STRIKE_SEGMENTS = 16;
export const STRIKE_VERTICES = 1 + STRIKE_RINGS * (STRIKE_SEGMENTS + 1);
export const STRIKE_INDEX_COUNT = STRIKE_SEGMENTS * (3 + 6 * (STRIKE_RINGS - 1));

export const SLAM_RINGS = 6;
export const SLAM_SEGMENTS = 32;
export const SLAM_VERTICES = 1 + SLAM_RINGS * SLAM_SEGMENTS;
export const SLAM_INDEX_COUNT = SLAM_SEGMENTS * (3 + 6 * (SLAM_RINGS - 1));

const valid = (height: number) => Number.isFinite(height) && height >= -100;

/** Like warning::clip_faces, reject walls as well as missing samples.
 * Collapse invalid triangles in place to keep the GPU buffers reusable. */
function polarFaces(positions: Float32Array, indices: number[], drawn: Uint8Array,
	rings: number, segments: number, closed: boolean) {
	let offset = 0;
	const triangle = (a: number, b: number, c: number) => {
		const i = 3 * a, j = 3 * b, k = 3 * c;
		const x = positions[j]! - positions[i]!, y = positions[j + 1]! - positions[i + 1]!, z = positions[j + 2]! - positions[i + 2]!;
		const u = positions[k]! - positions[i]!, v = positions[k + 1]! - positions[i + 1]!, w = positions[k + 2]! - positions[i + 2]!;
		const show = drawn[a] && drawn[b] && drawn[c] &&
			(y * w - z * v) ** 2 + (x * v - y * u) ** 2 <= 1.15 * (z * u - x * w) ** 2;
		indices[offset++] = a;
		indices[offset++] = show ? b : a;
		indices[offset++] = show ? c : a;
	};
	const stride = closed ? segments : segments + 1;
	const index = (r: number, k: number) => 1 + (r - 1) * stride + k % stride;
	for (let k = 0; k < segments; k++) {
		triangle(0, index(1, k + 1), index(1, k));
		for (let r = 1; r < rings; r++) {
			triangle(index(r, k), index(r, k + 1), index(r + 1, k + 1));
			triangle(index(r, k), index(r + 1, k + 1), index(r + 1, k));
		}
	}
}

/** The growing fill and full-size outline share the same polar sample.
 * Never interpolate through the missing-height sentinel behind cover. */
export function slamSurface(positions: Float32Array, indices: number[],
	heights: readonly number[], radius: number, scale: number) {
	const drawn = new Uint8Array(SLAM_VERTICES);
	const index = (r: number, k: number) => r === 0 ? 0 : 1 + (r - 1) * SLAM_SEGMENTS + k;
	drawn[0] = Number(valid(heights[0]!));
	positions[1] = drawn[0] ? heights[0]! + 0.05 : 0;
	for (let r = 1; r <= SLAM_RINGS; r++) {
		const f = r * scale, lo = Math.floor(f), t = f - lo;
		const d = radius * f / SLAM_RINGS;
		for (let k = 0; k < SLAM_SEGMENTS; k++) {
			const angle = (Math.PI * 2 * k) / SLAM_SEGMENTS;
			const a = heights[index(lo, k)]!;
			const b = t === 0 ? a : heights[index(lo + 1, k)]!;
			const i = index(r, k);
			drawn[i] = Number(valid(a) && valid(b));
			positions[3 * i] = d * Math.cos(angle);
			positions[3 * i + 1] = drawn[i] ? a + (b - a) * t + 0.05 : 0;
			positions[3 * i + 2] = d * Math.sin(angle);
		}
	}
	polarFaces(positions, indices, drawn, SLAM_RINGS, SLAM_SEGMENTS, true);
}

/** Fill a reusable sector mesh using Babylon gameplay axes (x, height, y). */
export function strikeSurface(
	positions: Float32Array,
	indices: number[],
	heights: readonly number[],
	radius: number,
	face: number,
	halfAngle: number,
	playerHeight: number,
	waterLevel = -Infinity
): void {
	const surface = (height: number) => Math.max(height, waterLevel + 0.025) + 0.05;
	const hole = playerHeight - 3;
	const index = (r: number, k: number) => r === 0 ? 0 : 1 + (r - 1) * (STRIKE_SEGMENTS + 1) + k;
	const drawn = new Uint8Array(STRIKE_VERTICES);
	positions[1] = valid(heights[0]!) ? surface(heights[0]!) : hole;
	drawn[0] = Number(valid(heights[0]!));
	for (let k = 0; k <= STRIKE_SEGMENTS; k++) {
		const angle = face - halfAngle + 2 * halfAngle * k / STRIKE_SEGMENTS;
		const sample = ((angle / (Math.PI * 2) * STRIKE_SAMPLES) % STRIKE_SAMPLES + STRIKE_SAMPLES) % STRIKE_SAMPLES;
		const lo = Math.floor(sample);
		const t = sample - lo;
		for (let r = 1; r <= STRIKE_RINGS; r++) {
			const base = 1 + (r - 1) * STRIKE_SAMPLES;
			const a = heights[base + lo]!;
			const b = heights[base + (lo + 1) % STRIKE_SAMPLES]!;
			const exists = valid(a) && (t === 0 || valid(b));
			const i = index(r, k);
			const d = radius * r / STRIKE_RINGS;
			positions[3 * i] = d * Math.cos(angle);
			positions[3 * i + 1] = exists ? surface(t === 0 ? a : a + (b - a) * t) : hole;
			positions[3 * i + 2] = d * Math.sin(angle);
			drawn[i] = Number(exists);
		}
	}
	polarFaces(positions, indices, drawn, STRIKE_RINGS, STRIKE_SEGMENTS, false);
}
