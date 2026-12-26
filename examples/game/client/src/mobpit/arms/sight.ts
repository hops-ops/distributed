// The one line-of-sight test of the firearms (ARMS-REQ-006 and after): whether
// one point can be seen from another. Thumbstick assist asks it every frame for
// the few bodies near the reticle; sound occlusion and the Warden reuse it, and
// smoke stands in it (one blocker per cloud, `block`, smoke.ts). It is a thin
// wrapper over the world's own contact sweep, the same thin sweep a round takes (main.ts `armsCast`, which the playtest's aimer mirrors),
// plus whatever blockers a caller or a standing effect adds. No Babylon or DOM
// import, so node:test can load it.

/** A point in scene space: x east, y up, z north. Babylon's Vector3 is one. */
export type Point = { readonly x: number; readonly y: number; readonly z: number };
/** The first solid along a ray from `from` along unit `dir`, short of `length`: its distance, or undefined when there is none. */
export type Cast = (from: Point, dir: Point, length: number) => number | undefined;
/**
 * Something besides the world's solids that may hide `to` from `from`: a cloud of smoke, a body, a shield.
 * True when it does. Called only after the world's own sweep has found the line open.
 */
export type Blocker = (from: Point, to: Point) => boolean;

/** How far short of `to` a solid may stand and still not hide it: the far point sits on a surface (a body's skin). */
export const SLACK = 0.05;

let world: Cast | undefined;
const standing = new Set<Blocker>();

/** The world's sweep, set once by the page (main.ts). Until then every line is clear, as in node tests without a world. */
export function useWorld(cast: Cast | undefined) {
	world = cast;
}

/**
 * A blocker that stands until removed, for every caller: smoke adds one per cloud. Returns its removal.
 * Callers with a blocker of their own (the Warden's own body, say) pass it to `clear` instead.
 */
export function block(blocker: Blocker): () => void {
	standing.add(blocker);
	return () => standing.delete(blocker);
}

/**
 * How far along unit `dir` from `from` the world's first solid stands, within `length`: Infinity when there is
 * none. The same sweep as `clear`, without the blockers: the weapon's pull from a wall asks it (hands.ts).
 */
export function reach(from: Point, dir: Point, length: number): number {
	return (world && world(from, dir, length)) ?? Infinity;
}

/**
 * What a line is tried against. Sight asks both (the default). What only passes through smoke and not walls asks
 * `standing: false`: a sound's muffling, a blast's reach, the open sky above the hands (ARMS-REQ-015: rounds and
 * blasts pass through smoke unchanged). What shows over walls but not through smoke asks `world: false`: a
 * teammate's marker.
 */
export type Through = { world?: boolean; standing?: boolean };

/**
 * Whether `to` can be seen from `from`: no solid of the world on the line short of `to` (less `SLACK`), no
 * standing blocker (smoke) and none of `extra`. Cheap: one sweep of the world, then each blocker in turn.
 */
export function clear(from: Point, to: Point, extra?: Iterable<Blocker>, { world: solids = true, standing: screens = true }: Through = {}): boolean {
	const dx = to.x - from.x, dy = to.y - from.y, dz = to.z - from.z, length = Math.hypot(dx, dy, dz);
	if (solids && length > SLACK && world) {
		const hit = world(from, { x: dx / length, y: dy / length, z: dz / length }, length);
		if (hit !== undefined && hit < length - SLACK) return false;
	}
	if (screens) for (const b of standing) if (b(from, to)) return false;
	if (extra) for (const b of extra) if (b(from, to)) return false;
	return true;
}

/** The world's solids alone, as a blast or a sound meets them: smoke and other standing blockers let it through. */
export const solid = (from: Point, to: Point) => clear(from, to, undefined, { standing: false });
