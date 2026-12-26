// Focus the eye behind the sights (ARMS-REQ-019): what decides whether the
// depth-of-field pass exists and how strongly it softens, as plain arithmetic.
// No Babylon or DOM import, so node:test can load it; the pass itself is
// focus-pass.ts.
//
// Where the blur applies, and why. The weapon in the hands is drawn in its own
// rendering group after the world's depth is cleared, four times its size and
// squeezed along the view axis so it projects through a narrower lens
// (viewmodel.ts `VIEW_FOV`, field-arms.ts `VIEW_SCALE`). A depth of field run
// over the scene's depth would therefore see the weapon at no true distance at
// all, and one run over the world would soften the very thing being aimed at.
// So the pass is confined by a depth map of the weapon layer alone: a pixel the
// weapon covers softens by how much nearer the eye it is than the sight
// (`nearness`), so the rear of the receiver, the stock and the hands soften and
// the sight and what lies beyond it do not; a pixel of the world is copied
// untouched, unless a reload has drawn the eye to the hands, when the distance
// softens slightly and the weapon stays sharp. The target at the reticle is
// therefore the same pixels with the effect on as off.

/** What the player and the system have asked to be calmer. */
export type Reduced = {
	/** The world option "Reduce impact flashes". */
	flashes: boolean;
	/** The system's reduced-motion preference. */
	motion: boolean;
};

/**
 * Whether the pass may exist at all: the `depthOfField` option is on and no
 * reduced effects are asked for. Reduced effects are what the rest of the
 * world calms for (main.ts `calmCamera`, the flight wake): "Reduce impact
 * flashes" or the system's reduced motion. Either removes the pass, even when
 * the option was chosen on. False means no render target, post-process or
 * shader is in the pipeline, not a pass at zero strength.
 */
export function focusWanted(options: { readonly depthOfField: boolean }, reduced: Reduced): boolean {
	return options.depthOfField === true && !reduced.flashes && !reduced.motion;
}

/** The lens, in fractions of the viewport's height and of the sight's depth. */
export const FOCUS = {
	/** Behind the sights, the blur's radius on the nearest parts of the weapon. 5.4 px at 1080p. */
	sights: 0.005,
	/** In a reload, the radius on the distance: slight. 1.3 px at 1080p. */
	reload: 0.0012,
	/** A part of the weapon nearer than this share of the sight's depth is fully soft... */
	soft: 0.45,
	/** ...and one at or beyond this share is sharp. */
	sharp: 0.8,
	/** Seconds for the reload's softening to come in and go. */
	reloadEase: 0.3,
	/** Below this radius, in pixels, a pixel is copied as it is. */
	still: 0.5,
	/** A scope's picture is never softened: the reload's share goes as the eye reaches the scope. */
	scope: [0.5, 0.82] as const
};

const clamp = (v: number, lo = 0, hi = 1) => Math.max(lo, Math.min(hi, v));
const smooth = (a: number, b: number, v: number) => {
	const t = clamp((v - a) / (b - a));
	return t * t * (3 - 2 * t);
};

/** How soft a part of the weapon is, 0 to 1, from its depth over the sight's (both in the same units). */
export function nearness(depth: number, sight: number): number {
	if (!(depth > 0) || !(sight > 0)) return 0;
	return 1 - smooth(FOCUS.soft, FOCUS.sharp, depth / sight);
}

/** This frame's strengths: 0 to 1 each, and the radii they give at a viewport height. */
export type FocusWeights = { sights: number; reload: number };

/**
 * The strengths, eased so the effect never pops. The sights' share is the
 * sights' own eased rise (`aimed`, 0 at the hip), so it comes in as they come
 * up and goes as they drop; the weapon hidden behind a scope has nothing near
 * to soften. The reload's share eases in and out over `FOCUS.reloadEase`, and
 * is held at zero through a scope.
 */
export class Focus {
	sights = 0;
	reload = 0;
	/** The reload's share before a scope takes it away. */
	#reloading = 0;
	/** `aimed` 0 hip to 1 sighted, eased; `scope` how far the eye is into a scope (0 without one). */
	step({ dt, aimed, reloading, scope }: { dt: number; aimed: number; reloading: boolean; scope: number }): FocusWeights {
		const through = smooth(FOCUS.scope[0], FOCUS.scope[1], scope);
		this.sights = scope >= FOCUS.scope[1] ? 0 : clamp(aimed);
		const rate = Math.max(0, dt) / FOCUS.reloadEase;
		this.#reloading = clamp(this.#reloading + (reloading ? rate : -rate));
		this.reload = this.#reloading * (1 - through);
		return { sights: this.sights, reload: this.reload };
	}
	reset() {
		this.sights = this.reload = this.#reloading = 0;
	}
	/** Whether anything would soften: off, the pass need not be drawn. */
	get needed() {
		return this.sights > 0 || this.reload > 0;
	}
}

/** The radii in pixels for a viewport `height` pixels tall. */
export function radii(w: FocusWeights, height: number): { sights: number; reload: number } {
	return { sights: FOCUS.sights * height * w.sights, reload: FOCUS.reload * height * w.reload };
}
