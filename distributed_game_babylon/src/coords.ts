/**
 * Game floor coordinates versus Babylon Y-up.
 *
 * The server's 2D plane `(x, y)` maps to Babylon `(x, height, z = y)`.
 */
import { Vector3 } from '@babylonjs/core/Maths/math.vector.js';

/** Game `(x, y)` on the floor with height `up` → Babylon `(x, up, y)`. */
export function toWorld(x: number, y: number, height = 0): Vector3 {
	return new Vector3(x, height, y);
}

/** Inverse of `toWorld`: `(babylon.x, babylon.z, babylon.y)`. */
export function fromWorld(v: Vector3): { x: number; y: number; height: number } {
	return { x: v.x, y: v.z, height: v.y };
}
