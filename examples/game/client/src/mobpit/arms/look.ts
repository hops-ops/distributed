// How the mouse turns the view behind a firearm (ARMS-REQ-005): counts to
// radians, the field of view the player chose, and hold or toggle for aim,
// crouch and sprint. Plain arithmetic with no Babylon or DOM import at load,
// so node:test can load it. Every option is read from ArmsSettings; nothing
// here holds a default.
import type { Hold } from './arms-settings.ts';

/** Radians of turn per mouse count at sensitivity 1 from the hip: the rate the world has always used. */
export const COUNT = 0.0024;

const D = Math.PI / 180;

/** The vertical field of view (radians), which the camera takes, for a horizontal one in degrees at an aspect ratio (width / height). */
export function verticalFov(horizontalDeg: number, aspect: number): number {
	return 2 * Math.atan(Math.tan((horizontalDeg * D) / 2) / (aspect > 0 && Number.isFinite(aspect) ? aspect : 16 / 9));
}

/** The horizontal field of view in degrees for a vertical one in radians. */
export function horizontalFov(vertical: number, aspect: number): number {
	return (2 * Math.atan(Math.tan(vertical / 2) * aspect)) / D;
}

/** A sight's field of view (radians) for its magnification over the hip's. */
export function zoomedFov(hip: number, zoom: number): number {
	return 2 * Math.atan(Math.tan(hip / 2) / zoom);
}

/**
 * Focal-length ratio of the view against the hip: 1 at the hip, 1/zoom fully
 * behind the sights. Scaling the turn by it keeps a target moving across the
 * screen by the same pixels per count at every zoom.
 */
export function focalRatio(fov: number, hip: number): number {
	return Math.tan(fov / 2) / Math.tan(hip / 2);
}

export type MouseOptions = { readonly sensitivity: number; readonly sightsMultiplier: number; readonly invertY: boolean };

/**
 * Radians of yaw (left positive, as the game's yaw grows) and pitch (down
 * positive) for one pointer movement. Linear in the counts and taken per
 * event, never per frame: no smoothing, no acceleration and no clamp on a
 * single movement, so the same counts turn the view by the same angle at any
 * speed and frame rate. `aimed` (0 at the hip, 1 behind the sights) brings in
 * the sights multiplier; `focal` is `focalRatio` of the current view.
 */
export function mouseTurn(dx: number, dy: number, o: MouseOptions, aimed = 0, focal = 1): { yaw: number; pitch: number } {
	const k = COUNT * o.sensitivity * (1 + (o.sightsMultiplier - 1) * aimed) * focal;
	return { yaw: -dx * k, pitch: dy * k * (o.invertY ? -1 : 1) };
}

/** What `lockPointer` needs of an element. Current Chromium returns a promise; older browsers return nothing and report a refusal by event. */
export type Lockable = { requestPointerLock?(options?: { unadjustedMovement?: boolean }): Promise<void> | void };
/** What was asked for and not refused: raw counts, the system's adjusted ones, or nothing. */
export type Lock = 'raw' | 'adjusted' | 'refused';

/**
 * Ask for pointer lock. With `raw`, ask for unadjusted movement (no system
 * acceleration) and, where the browser answers NotSupportedError, ask again
 * without it. Never throws or rejects, and never tells the player: a refused
 * lock leaves the pointer free, as a refused click always has.
 */
export function lockPointer(el: Lockable, raw: boolean): Promise<Lock> {
	const ask = (options?: { unadjustedMovement: boolean }) => {
		try {
			return Promise.resolve(options ? el.requestPointerLock?.(options) : el.requestPointerLock?.());
		} catch (error) {
			return Promise.reject(error);
		}
	};
	const plain = () => ask().then((): Lock => 'adjusted', (): Lock => 'refused');
	if (!el.requestPointerLock) return Promise.resolve('refused');
	if (!raw) return plain();
	return ask({ unadjustedMovement: true }).then(
		(): Lock => 'raw',
		(error: unknown): Promise<Lock> | Lock => ((error as { name?: string } | null)?.name === 'NotSupportedError' ? plain() : 'refused')
	);
}

/**
 * One action held or toggled. Report every press and release of its input:
 * held, it is on while the input is down; toggled, each press flips it and a
 * release does nothing. A press reported again before its release is the same
 * press.
 */
export class Latch {
	on = false;
	#down = false;
	press(down: boolean, mode: Hold): boolean {
		if (mode === 'hold') this.on = down;
		else if (down && !this.#down) this.on = !this.on;
		this.#down = down;
		return this.on;
	}
	/** Let go: off, and the next press is a new one. */
	clear() {
		this.on = this.#down = false;
	}
}
