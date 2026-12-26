// The weapon in the hands (ARMS-REQ-021): the inspect and readying motions,
// and the share of the world's light it takes. Timing and blends only, in plain arithmetic: no Babylon or DOM import, so
// node:test can load it (viewmodel.test.mjs).
// Positions are metres in view space (right, up, forward); angles are degrees
// (yaw right, pitch muzzle up, roll right), as in viewmodel.ts.

export type Pose = { dp: [number, number, number]; dr: [number, number, number] };
/** A motion the hands play with a drawn weapon: turning it over to look at it, or readying it at a match's first draw. */
export type Flourish = { kind: 'inspect' | 'ready'; time: number; length: number };

/** Seconds each motion takes. */
export const FLOURISH = { inspect: 2.6, ready: 1.15 } as const;

const clamp = (v: number, lo = 0, hi = 1) => Math.max(lo, Math.min(hi, v));
export const smooth = (t: number) => {
	t = clamp(t);
	return t * t * (3 - 2 * t);
};
const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

/** Keyframed tracks, [[t, value...], ...] with smoothstep easing between keys: the view model's own style. */
export function track(keys: readonly (readonly number[])[], t: number): number[] {
	if (t <= keys[0][0]) return keys[0].slice(1);
	for (let i = 1; i < keys.length; i++)
		if (t <= keys[i][0]) {
			const a = keys[i - 1], b = keys[i], u = smooth((t - a[0]) / (b[0] - a[0]));
			return a.slice(1).map((v, j) => lerp(v, b[j + 1], u));
		}
	return keys[keys.length - 1].slice(1);
}

// [u, right, up, forward, yaw, pitch, roll] over the motion's fraction. Rest at both ends.
/** Turned over to show the left flank and the magwell, then the right flank and the ejection port, and back. */
const INSPECT = [
	[0, 0, 0, 0, 0, 0, 0],
	[0.14, -0.05, 0.05, -0.05, -12, 10, 58],
	[0.4, -0.06, 0.06, -0.05, -16, 14, 64],
	[0.55, 0.02, 0.04, -0.06, 26, 8, -38],
	[0.82, 0.03, 0.05, -0.06, 30, 12, -42],
	[1, 0, 0, 0, 0, 0, 0]
] as const;
/** A pistol turns about its grip: shorter swings, the slide shown to each side. */
const INSPECT_PISTOL = [
	[0, 0, 0, 0, 0, 0, 0],
	[0.14, -0.03, 0.04, -0.06, -20, 6, 70],
	[0.4, -0.04, 0.05, -0.06, -24, 10, 76],
	[0.55, 0.02, 0.04, -0.06, 30, 6, -60],
	[0.82, 0.02, 0.05, -0.07, 34, 10, -64],
	[1, 0, 0, 0, 0, 0, 0]
] as const;
/** Readying: brought up from low across the body, canted to check the chamber, a short jerk as the action is worked, then shouldered. */
const READY = [
	[0, -0.06, -0.2, -0.08, -18, -38, 30],
	[0.32, -0.04, 0.02, -0.05, -10, 6, 34],
	[0.5, -0.04, 0.035, -0.06, -10, 10, 36],
	[0.6, -0.03, 0.01, -0.03, -8, 2, 30],
	[1, 0, 0, 0, 0, 0, 0]
] as const;

/** Where a flourish has the weapon at its time: offsets added to the weapon's pose. None, or a cut one, is rest. */
export function flourishPose(f: Flourish | null | undefined, weapon: string): Pose {
	if (!f) return { dp: [0, 0, 0], dr: [0, 0, 0] };
	const keys = f.kind === 'ready' ? READY : weapon === 'pistol' ? INSPECT_PISTOL : INSPECT;
	const k = track(keys, clamp(f.time / f.length));
	return { dp: [k[0], k[1], k[2]], dr: [k[3], k[4], k[5]] };
}

/** Ease toward a target, exactly and at any frame rate. */
export function ease(now: number, target: number, dt: number, rate: number) {
	return target + (now - target) * Math.exp(-rate * dt);
}

/**
 * The weapon's share of the world's light (ARMS-REQ-021): 1 in the open, `SHADE.roof` with solid
 * overhead. It eases at `SHADE.rate` so stepping under a roof does not switch it. The sky is asked
 * every `SHADE.every` seconds along `SHADE.up` metres straight up, not each frame.
 */
export const SHADE = { roof: 0.16, ambient: 0.5, rate: 3, every: 0.25, up: 40 } as const;
export function shadeTarget(open: boolean) {
	return open ? 1 : SHADE.roof;
}

export type Light = { intensity: number; r: number; g: number; b: number };
/**
 * The sun or the moon, whichever lights the world more, is the weapon's key light: its direction and
 * colour as they are, its strength scaled by the shade.
 */
export function keyLight(sun: Light, moon: Light, shade: number) {
	const lum = (l: Light) => l.intensity * (0.2126 * l.r + 0.7152 * l.g + 0.0722 * l.b);
	const from = lum(moon) > lum(sun) ? 'moon' : 'sun';
	return { from, intensity: (from === 'sun' ? sun : moon).intensity * shade } as const;
}
/** The world's sky light on the weapon: shaded more gently than the key, since light still comes in at a door. */
export function skyShare(shade: number) {
	return SHADE.ambient + (1 - SHADE.ambient) * shade;
}

/**
 * Close to a wall the weapon is pulled back (ARMS-REQ-021): fully at `full` metres or nearer, none past
 * `reach`, smoothly between. Cosmetic: the round still leaves along the aim.
 */
export const WALL = { reach: 0.6, full: 0.3, rate: 7 } as const;
/** The pulled-back pose: drawn in toward the chest, muzzle high. */
export const PULLED: Pose = { dp: [-0.015, -0.03, -0.075], dr: [4, 14, -6] };

/**
 * How far to pull back for the nearest solid ahead: `centre` along the view, `side` along the hip-carried
 * barrel (metres, Infinity when open). Behind the sights only the centre line counts, so a wall beside
 * the sights never pulls back a weapon aimed into open space.
 */
export function wallTarget(centre: number, side: number, ads: number): number {
	const near = ads >= 0.5 ? centre : Math.min(centre, side);
	return 1 - smooth((near - WALL.full) / (WALL.reach - WALL.full));
}
