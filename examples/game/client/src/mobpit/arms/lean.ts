// Leaning out of cover (ARMS-REQ-017): the arithmetic of it, shared by the
// view, the shot and the checks. Q and E (or the D-pad's left and right behind
// the sights) lean while a firearm is drawn. The eye and the round's origin
// move sideways as the room's capsules carry the head (regions.ts `leanOffset`,
// at most `LEAN_REACH`, 0.45 m); that is gameplay and ignores the view-motion
// setting. The view rolls with it by up to `ROLL` degrees, which is view
// motion: halved at reduced, none at off. No Babylon or DOM import, so
// node:test can load it.

import type { ViewMotion as ViewMode } from './arms-settings.ts';
import { LEAN_REACH, leanOffset, type Pose } from './regions.ts';
import type { Point } from './sight.ts';

export { LEAN_REACH };
/** Degrees the view rolls at a full lean, toward it. */
export const ROLL = 12;
/** Seconds from upright to a full lean, and back. The room follows a lean no faster than a full one in 0.2 s (arms.rs `LEAN_RATE`), so this is never held back. */
export const LEAN_TIME = 0.25;
/** The room refuses a lean with something solid along it or this much past it (arms.rs `LEAN_MARGIN`)... */
export const ROOM_MARGIN = 0.12;
/** ...and a lean is kept this much further short of it here, so the room never has to. */
export const KEEP_CLEAR = 0.08;

/** The lean asked for, -1 full left to 1 full right: none while the body cannot lean. */
export function leanWanted(keys: { left: boolean; right: boolean }, body: { sprinting?: boolean; air?: boolean; prone?: boolean; sliding?: boolean } | undefined): number {
	if (!body || body.sprinting || body.air || body.prone || body.sliding) return 0;
	return (keys.right ? 1 : 0) - (keys.left ? 1 : 0);
}

/** Toward `target` by the share of a full lean `dt` allows, arriving exactly: the same at any frame rate. */
export function leanToward(lean: number, target: number, dt: number) {
	const step = Math.max(0, dt) / LEAN_TIME;
	return lean < target ? Math.min(target, lean + step) : Math.max(target, lean - step);
}

/** Where a lean carries the eye, in scene space (x east, y up, z north): the room's offset (x east, y north, z up) turned over. */
export function leanEye(pose: Pose): Point {
	const [x, y, z] = leanOffset(pose);
	return { x, y: z, z: y };
}

/**
 * The most of `lean` that keeps clear of what `reach` finds along the way it carries the eye from `eye`
 * (sight.ts `reach`: Infinity when open), so the room, sweeping the same line, never refuses it.
 * Its sign is kept; a wall at the shoulder gives none.
 */
export function leanFit(pose: Pose, eye: Point, reach: (from: Point, dir: Point, length: number) => number): number {
	const lean = pose.lean ?? 0;
	if (lean === 0) return 0;
	const full = leanEye({ ...pose, lean: Math.sign(lean) }), n = Math.hypot(full.x, full.y, full.z);
	if (n < 1e-6) return 0;
	const dir = { x: full.x / n, y: full.y / n, z: full.z / n };
	const room = reach(eye, dir, LEAN_REACH + ROOM_MARGIN + KEEP_CLEAR);
	const most = Math.max(0, Math.min(1, (room - ROOM_MARGIN - KEEP_CLEAR) / LEAN_REACH));
	return Math.sign(lean) * Math.min(Math.abs(lean), most);
}

/**
 * Whether the room takes a lean as it stands, sweeping from the upright eye along the offset and a head's
 * breadth past it (arms.rs `lean_clear`): the shot then leaves from the leaned eye, else the upright one.
 */
export function leanClear(eye: Point, offset: Point, reach: (from: Point, dir: Point, length: number) => number): boolean {
	const n = Math.hypot(offset.x, offset.y, offset.z);
	return n < 1e-4 || reach(eye, { x: offset.x / n, y: offset.y / n, z: offset.z / n }, n + ROOM_MARGIN) === Infinity;
}

/** The view's roll for a lean, degrees clockwise as seen (right positive), by the view-motion setting. */
export function leanRoll(lean: number, mode: ViewMode) {
	return Math.max(-1, Math.min(1, lean)) * ROLL * (mode === 'full' ? 1 : mode === 'reduced' ? 0.5 : 0);
}
