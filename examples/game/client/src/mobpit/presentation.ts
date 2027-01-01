import { PIT_WORLD, type Hole, type RoomTerrain } from '#mobpit';
import { weatherPhases } from './sky-settings.ts';

/** An optional one-time camera heading from the actual spawn to a gate.
 * Coordinates are local to the spawn room, even at distant world addresses. */
export function arrivalBearing(toward: string | null) {
	const half = PIT_WORLD.half;
	const gates: Record<string, [number, number]> = {
		east: [half, 0], north: [0, half], west: [-half, 0], south: [0, -half]
	};
	if (!toward || !Object.hasOwn(gates, toward)) return undefined;
	const [gx, gy] = gates[toward];
	return (x: number, y: number) => Math.atan2(y - gy, x - gx);
}

/** The failed renderer passes only its orbit and optional first-person
 * aim in the fragment. Treat it like any other user-editable URL. */
export function recoveryCamera(hash: string) {
	if (!hash.startsWith('#camera=') || hash.length > 160) return;
	const parts = hash.slice(8).split(',');
	if ((parts.length !== 3 && parts.length !== 5) || parts.some(v => !v.trim())) return;
	const values = parts.map(Number);
	if (!values.every(Number.isFinite)) return;
	return {
		alpha: values[0]! % (2 * Math.PI),
		beta: Math.max(0.01, Math.min(1.45, values[1]!)),
		radius: Math.max(6, Math.min(60, values[2]!)),
		aim: values.length === 5 ? { yaw: values[3]! % (2 * Math.PI), pitch: values[4]! } : undefined
	};
}

export const SKY: Record<string, { clear: string; clearM: number; fadeM: number; light: number }> = {
	storm: { clear: '#1c2230', clearM: 12, fadeM: 34, light: 0.7 },
	rain: { clear: '#2e3a4a', clearM: 16, fadeM: 40, light: 0.8 },
	clearing: { clear: '#56708c', clearM: 24, fadeM: 50, light: 0.95 },
	clear: { clear: '#8fc3f0', clearM: 36, fadeM: 70, light: 1.1 },
	snow: { clear: '#bec9d5', clearM: 14, fadeM: 42, light: 0.92 },
	fog: { clear: '#acb8c2', clearM: 5, fadeM: 24, light: 0.85 },
	cloudy: { clear: '#889cae', clearM: 24, fadeM: 52, light: 0.9 },
	drizzle: { clear: '#748596', clearM: 20, fadeM: 46, light: 0.86 },
	fair: { clear: '#98bad5', clearM: 32, fadeM: 64, light: 1.04 }
};

/** Light tint per biome (highlands, steppe, forest, meadow). */
export const BIOME_LIGHT = ['#d6dcea', '#ffe1b3', '#b9dfb4', '#eaf6cf'];

/** Fog and darkness of the current room, from its borough and boss proximity. */
export function roomSkyAt(weather: number, bossDistance: number) {
	const sky = SKY[weatherPhases[weather] ?? 'storm'] ?? SKY.storm!;
	const near = Math.max(0, 1 - bossDistance / 6);
	const close = 1 - 0.5 * near;
	return { clear: sky.clear, clearM: sky.clearM * close, fadeM: sky.fadeM * close, light: sky.light * (1 - 0.2 * near), near };
}

type ActorView = {
	visible?(x: number, up: number, y: number, radius: number): boolean;
	project(x: number, up: number, y: number): Float64Array;
};

type Actor = {
	kind: string; dead: boolean; drive?: number;
	rx: number; ry: number; x: number; y: number; z: number; teleRadius?: number;
};

/** Camera culling for replicated actors. Smoke and game rules still apply. */
export function needsActor(view: ActorView, body: Actor): boolean {
	// Rust groups occupants into vehicles before clipping their headlights.
	// A passenger can be the first one replicated across a room boundary.
	const vehicle = (body.drive ?? 0) & 255;
	if (vehicle && !body.dead && (body.kind === 'player' || body.kind === 'resident')) return true;
	const x = body.rx * PIT_WORLD.roomSize + body.x;
	const y = body.ry * PIT_WORLD.roomSize + body.y;
	const up = body.z + 1;
	const radius = body.kind === 'mob' ? (body.teleRadius ?? 3) : 3;
	if (view.visible) return view.visible(x, up, y, radius);
	// A cached renderer can predate the combined test. Stay on WebGPU while
	// the static files roll over and use its point projection instead.
	const projects = (a: number, b: number) => view.project(a, up, b).length === 2;
	return projects(x, y) || projects(x + radius, y) || projects(x - radius, y) || projects(x, y + radius) || projects(x, y - radius);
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
	// Translate between the cropped mesh and the full simulation grid.
	// The latter includes the terrain behind adjoining doorways.
	const post = (vertex: number) => x0 + vertex % width + (y0 + Math.floor(vertex / width)) * t.nx;
	const vertex = (post: number) => post % t.nx - x0 + (Math.floor(post / t.nx) - y0) * width;
	return { positions, uvs, indices, post, vertex };
}

/** Open trench interiors. Every lip vertex matches a raw terrain sample,
 * including at room boundaries where interpolating the neighboring triangle
 * could encounter the hole sentinel. Scene axes are x, up, y. */
export function trenchShafts(t: RoomTerrain, holes: readonly Hole[]) {
	const positions: number[] = [];
	const indices: number[] = [];
	const colors: number[] = [];
	const bottom = -4; // Below the simulation's fatal fall floor (-3.9 m).
	const shadow = [0.018, 0.021, 0.034, 1];
	for (const h of holes) {
		const x0 = Math.round((h.x0 - t.minX) / t.cell);
		const x1 = Math.round((h.x1 - t.minX) / t.cell);
		const y0 = Math.round((h.y0 - t.minY) / t.cell);
		const y1 = Math.round((h.y1 - t.minY) / t.cell);
		const corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
		// Duplicate the four corners so each sheer rock face has its own normal.
		for (let side = 0; side < 4; side++) {
			const [ax, ay] = corners[side]!;
			const [bx, by] = corners[(side + 1) % 4]!;
			const steps = Math.abs(bx - ax) + Math.abs(by - ay);
			const base = positions.length / 3;
			for (let i = 0; i <= steps; i++) {
				const gx = ax + Math.sign(bx - ax) * i;
				const gy = ay + Math.sign(by - ay) * i;
				const x = t.minX + gx * t.cell;
				const y = t.minY + gy * t.cell;
				const up = t.heights[gy * t.nx + gx]!;
				// A little color variation along the lip and through the exposed rock,
				// fading into cool shadow with no surface across the opening.
				const rock = 1 + 0.12 * Math.sin(gx * 1.3 + gy * 2.1);
				positions.push(x, up, y, x, up + (bottom - up) * 0.35, y, x, bottom, y);
				colors.push(0.46 * rock, 0.40 * rock, 0.32 * rock, 1,
					0.19 * rock, 0.17 * rock, 0.16 * rock, 1, ...shadow);
				if (i === 0) continue;
				for (let band = 0; band < 2; band++) {
					const a = base + (i - 1) * 3 + band;
					const b = a + 3;
					// Babylon's left-handed front faces point into the trench.
					indices.push(a, b, b + 1, a, b + 1, a + 1);
				}
			}
		}
		const base = positions.length / 3;
		for (const [gx, gy] of corners) {
			positions.push(t.minX + gx * t.cell, bottom, t.minY + gy * t.cell);
			colors.push(...shadow);
		}
		indices.push(base, base + 1, base + 2, base, base + 2, base + 3);
	}
	return { positions, indices, colors };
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
