import { PIT_WORLD, WEATHER, type RoomTerrain } from '../generated/mobpit/index.ts';

export const SKY: Record<string, { clear: string; clearM: number; fadeM: number; light: number }> = {
	storm: { clear: '#1c2230', clearM: 12, fadeM: 34, light: 0.7 },
	rain: { clear: '#2e3a4a', clearM: 16, fadeM: 40, light: 0.8 },
	clearing: { clear: '#56708c', clearM: 24, fadeM: 50, light: 0.95 },
	clear: { clear: '#8fc3f0', clearM: 36, fadeM: 70, light: 1.1 }
};

/** Light tint per biome (highlands, steppe, forest, meadow). */
export const BIOME_LIGHT = ['#d6dcea', '#ffe1b3', '#b9dfb4', '#eaf6cf'];

/** Fog and darkness of the current room, from its borough and boss proximity. */
export function roomSkyAt(weather: number, bossDistance: number) {
	const sky = SKY[WEATHER[weather] ?? 'storm'] ?? SKY.storm!;
	const near = Math.max(0, 1 - bossDistance / 6);
	const close = 1 - 0.5 * near;
	return { clear: sky.clear, clearM: sky.clearM * close, fadeM: sky.fadeM * close, light: sky.light * (1 - 0.2 * near), near };
}

/** Crop the drawn terrain to the room boundary. The simulation still uses the
 * two-metre passage samples on each side for continuous doorway movement. */
export function visibleTerrain(t: RoomTerrain) {
	const half = PIT_WORLD.half;
	const bounds = (min: number, count: number) => {
		const at = (x: number) => Math.min(count - 1, Math.max(0, Math.round((x - min) / t.cell)));
		return [at(-half), at(half)] as const;
	};
	const [x0, x1] = bounds(t.minX, t.nx);
	const [y0, y1] = bounds(t.minY, t.ny);
	const width = x1 - x0 + 1;
	const positions: number[] = [];
	const uvs: number[] = [];
	const indices: number[] = [];
	for (let j = y0; j <= y1; j++) {
		for (let i = x0; i <= x1; i++) {
			const x = t.minX + i * t.cell;
			const y = t.minY + j * t.cell;
			const h = t.heights[j * t.nx + i]!;
			positions.push(x, h < -100 ? 0 : h, y);
			uvs.push(x / (half * 2) + 0.5, y / (half * 2) + 0.5);
			if (i === x1 || j === y1) continue;
			const original = j * t.nx + i;
			if ([original, original + 1, original + t.nx, original + t.nx + 1].some((k) => t.heights[k]! < -100)) continue;
			const a = (j - y0) * width + i - x0;
			// Babylon uses left-handed front faces.
			indices.push(a, a + 1, a + width + 1, a, a + width + 1, a + width);
		}
	}
	return { positions, uvs, indices };
}

/** Wall and corner post footprints. At a four-room junction each quadrant
 * already has a post from the diagonal room, so walls stop at its edge. */
export function roomWallPieces(open: number) {
	const half = PIT_WORLD.half;
	const t = PIT_WORLD.wallThickness;
	const segment = half - PIT_WORLD.doorHalf - t;
	const off = PIT_WORLD.doorHalf + segment / 2;
	const out = half + t / 2;
	const pieces: { name: string; x: number; y: number; width: number; depth: number }[] = [];
	for (const side of [-1, 1]) {
		const openH = (open & (side > 0 ? 4 : 8)) !== 0;
		const openV = (open & (side > 0 ? 1 : 2)) !== 0;
		for (const along of [-1, 1]) {
			if (!openH) pieces.push({ name: `wall-h${side}${along}`, x: along * off, y: side * out, width: segment, depth: t });
			if (!openV) pieces.push({ name: `wall-v${side}${along}`, x: side * out, y: along * off, width: t, depth: segment });
			pieces.push({ name: `post-${side}${along}`, x: side * out, y: along * out, width: t, depth: t });
		}
	}
	return pieces;
}
