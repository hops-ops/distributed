/** The circular floor sample is independent of the rendered swing direction. */
export const STRIKE_RINGS = 6;
export const STRIKE_SAMPLES = 64;
export const STRIKE_SEGMENTS = 16;
export const STRIKE_VERTICES = 1 + STRIKE_RINGS * (STRIKE_SEGMENTS + 1);
export const STRIKE_INDEX_COUNT = STRIKE_SEGMENTS * (3 + 6 * (STRIKE_RINGS - 1));

/** Fill a reusable sector mesh using Babylon gameplay axes (x, height, y). */
export function strikeSurface(
	positions: Float32Array,
	indices: number[],
	heights: readonly number[],
	radius: number,
	face: number,
	halfAngle: number,
	playerHeight: number,
	waterLevel: number
): void {
	const valid = (height: number) => Number.isFinite(height) && height >= -100;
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
	let offset = 0;
	const triangle = (a: number, b: number, c: number) => {
		indices[offset++] = a;
		indices[offset++] = drawn[a] && drawn[b] && drawn[c] ? b : a;
		indices[offset++] = drawn[a] && drawn[b] && drawn[c] ? c : a;
	};
	for (let k = 0; k < STRIKE_SEGMENTS; k++) {
		triangle(0, index(1, k + 1), index(1, k));
		for (let r = 1; r < STRIKE_RINGS; r++) {
			triangle(index(r, k), index(r, k + 1), index(r + 1, k + 1));
			triangle(index(r, k), index(r + 1, k + 1), index(r + 1, k));
		}
	}
}
