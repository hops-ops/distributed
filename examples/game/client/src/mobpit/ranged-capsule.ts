import type { MobpitPures, PitRoomContext } from '#mobpit';
import type { Vec3 } from './client.ts';

/** Read the authoritative collision floor at one point. The Rust pure caches
 * room ground, including ramps and platforms. A zero-radius patch samples
 * the requested site. Holes and an unavailable pure use the same datum
 * fallback as the server and the original client, respectively. */
export function mobFloor(pures: Pick<MobpitPures, 'loaded' | 'floorPatch'>, room: PitRoomContext | undefined, x: number, y: number): number {
	if (!room || !pures.loaded()) return 0;
	const base = pures.floorPatch({ seed: room.seed, roomX: room.x, roomY: room.y, x, y, radius: 0, rings: 1, segments: 4 })[0];
	return base !== undefined && base >= -100 && Number.isFinite(base) ? base : 0;
}

/** Entry distance of a ray (unit `dir`) into a vertical capsule standing at the supplied floor elevation. */
export function rayCapsule(origin: Vec3, dir: Vec3, x: number, y: number, radius: number, height: number, base = 0): number | undefined {
	// Match distributed_game::rewind::ray_capsule. The server's half-height
	// measures to the centres of the two end caps, including on slopes.
	const ox = origin[0] - x;
	const oy = origin[1] - y;
	const oz = origin[2] - base;
	const [dx, dy, dz] = dir;
	const radial = ox * ox + oy * oy - radius * radius;
	const gap = Math.max(0, -oz, oz - height);
	if (radial + gap * gap <= 0) return 0;
	let entry = Infinity;
	const a = dx * dx + dy * dy;
	const b = ox * dx + oy * dy;
	const h = b * b - a * radial;
	if (a > 1e-9 && h >= 0) {
		const distance = (-b - Math.sqrt(h)) / a;
		const z = oz + distance * dz;
		if (distance >= 0 && z > 0 && z < height) entry = distance;
	}
	// Vertical shots and shots grazing a cap can miss the straight sides.
	for (const end of [oz, oz - height]) {
		const projection = b + end * dz;
		const discriminant = projection * projection - (radial + end * end);
		if (discriminant >= 0 && projection < 0) entry = Math.min(entry, -projection - Math.sqrt(discriminant));
	}
	return entry < Infinity ? entry : undefined;
}
