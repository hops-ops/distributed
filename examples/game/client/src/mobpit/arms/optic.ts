// The rendered optic (ARMS-REQ-021): what a scope's lens shows and where it
// sits, in plain arithmetic with no Babylon or DOM import, so node:test can
// load it (viewmodel.test.mjs). optic-view.ts draws it.
//
// A weapon with an optic carries it as data (loadouts.ts `Gun.optic`): the
// eyepiece's centre and radius on the model, and how much the view around
// the scope is magnified while it is up. The lens itself magnifies by the
// weapon's `zoom`. Its picture comes from a second camera at the eye, looking
// along the line the rounds are judged on, and is laid into the lens's disc
// on screen so that the picture's centre is the aim, wherever the eyepiece
// lands. The magnification is held against the hip's view, not the view
// around the scope: a target appears `zoom` times the size it does from the
// hip, as the flat overlay showed it.

/** An optic on a weapon's model. */
export type Optic = {
	/** The eyepiece lens's centre in weapon space (s right, h up, f forward, metres, as grasp.ts and `weaponPoint` take it) and its radius (m). */
	readonly lens: readonly [s: number, h: number, f: number];
	readonly radius: number;
	/** Magnification of the view around the scope over the hip's, fully up. Less than the lens's own: the eye outside the tube is not magnified much. */
	readonly surround: number;
};

/**
 * The lens's working figures. `from`, `full`: the sights' share (0..1) at which the picture starts to show
 * in the lens and is fully shown; before `from` the glass is dark and nothing is rendered. `share`: the lens's
 * diameter over the canvas's height, about, fully up (the rifle's 21.6 mm eyepiece 10 cm from the eye, drawn
 * through the view model's 48° lens: 0.0216 / (0.10 × tan 24°) = 0.485); the render target is sized to it. `texture`: its smallest and largest side and the step it is rounded up to.
 * `rim`: the share of the radius from which the eye's shadow darkens the picture's edge.
 */
export const OPTIC = { from: 0.5, full: 0.82, share: 0.485, texture: { min: 256, max: 1024, step: 64 }, rim: 0.88 } as const;

const clamp = (v: number, lo = 0, hi = 1) => Math.max(lo, Math.min(hi, v));

/** Whether the optic is drawn at all: the option on, a weapon with an optic, seen through one's own eyes. Off, nothing of it is made. */
export function opticWanted(on: boolean, optic: Optic | undefined, firstPerson: boolean): optic is Optic {
	return on && !!optic && firstPerson;
}

/** How much of the picture the lens shows at a share of the sights: 0 (dark glass, nothing rendered) to 1. */
export function lensShown(ads: number): number {
	const t = clamp((ads - OPTIC.from) / (OPTIC.full - OPTIC.from));
	return t * t * (3 - 2 * t);
}

/**
 * The lens camera's vertical field of view (radians) for a lens drawn `radius` from its centre on screen, in
 * halves of the canvas's height (1 reaches from the middle to the top). Its picture is square and fills the
 * lens's diameter, so a target in it is `zoom` times the size it is from the hip: the hip shows tan(hip/2) per
 * half-height, the lens tan(fov/2) per `radius`.
 */
export function lensFov(hip: number, zoom: number, radius: number): number {
	return 2 * Math.atan((Math.max(radius, 1e-4) * Math.tan(hip / 2)) / Math.max(zoom, 1e-4));
}

/** The magnification a lens of `fov` drawn at `radius` half-heights gives over the hip: the inverse of `lensFov`, for checks. */
export function lensMagnification(fov: number, radius: number, hip: number): number {
	return (radius * Math.tan(hip / 2)) / Math.tan(fov / 2);
}

/** The camera's field of view (vertical, radians) around the scope, at a share of the sights: from the hip's to the optic's `surround`. */
export function surroundFov(hip: number, aimed: number, optic: Optic): number {
	const full = 2 * Math.atan(Math.tan(hip / 2) / Math.max(optic.surround, 1e-4));
	return hip + (full - hip) * clamp(aimed);
}

/**
 * The side of the lens's square render target in pixels for a canvas `height` pixels tall: the lens's diameter
 * on screen, rounded up to the step and held between the smallest and largest. A picture as fine as the screen
 * where it is shown, never resampled up, and no larger: every texel it renders is seen.
 */
export function lensTexture(height: number, share: number = OPTIC.share): number {
	const t = OPTIC.texture, want = Math.ceil((Math.max(0, height) * share) / t.step) * t.step;
	return Math.max(t.min, Math.min(t.max, want));
}

/** A point in normalised device coordinates (x right, y up, -1..1). */
export type Ndc = { x: number; y: number };

/**
 * Where the lens is drawn this frame. `centre` is the aim's point on screen and `rim` a point on the lens's
 * edge, with the lens's centre `middle`, all in device coordinates; `aspect` is width over height. Returns the
 * picture's centre (the aim), the lens's radius in half-heights, and the same in CSS-like pixels from the
 * canvas's middle for a canvas `height` pixels tall (right and down positive), as the HUD places things.
 */
export function lensPlace(centre: Ndc, middle: Ndc, rim: Ndc, aspect: number, height: number) {
	const radius = Math.hypot((rim.x - middle.x) * aspect, rim.y - middle.y);
	const half = height / 2;
	return {
		centre: { x: centre.x, y: centre.y },
		radius,
		px: { x: centre.x * aspect * half, y: -centre.y * half, radius: radius * half }
	};
}
