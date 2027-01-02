import { PIT_WORLD } from '#mobpit';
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

/** The initial Exploration orbit may turn once behind the actual avatar.
 * The capture's first eight values are the orbit, its pending input and the
 * first-person aim. Leave any changed controls or zoom mode to the player. */
export function arrivalShoulderBearing(
	body: { face: number; dead: boolean; airborne?: boolean; drive?: number; travel?: number },
	initial: Float64Array, current: Float64Array
): number | undefined {
	// Match the travel byte in mobpit::living. Ice still supports a standing player.
	const MODE = 7, FOOT = 0, ICE = 4, FLYING = 32;
	const travel = body.travel ?? 0, mode = travel & MODE;
	if (body.dead || body.airborne || body.drive || (travel & FLYING) ||
		(mode !== FOOT && mode !== ICE) || !Number.isFinite(body.face)) return;
	if (!initial.subarray(0, 8).every((value, index) => value === current[index]) ||
		initial[15] !== current[15]) return;
	// The orbit bearing points from the player to the camera.
	return Math.atan2(-Math.sin(body.face), -Math.cos(body.face));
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
	visible(x: number, up: number, y: number, radius: number): boolean;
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
	return view.visible(x, up, y, radius);
}
