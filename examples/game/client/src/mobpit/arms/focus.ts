// The foreground has its own depth buffer. The WGSL composite compares
// each sample with the socket's transformed depth. This keeps the lens
// sharp while the receiver and hands near the eye soften. Reloads briefly
// shift focus to the weapon using a copy of the resolved world colour.

/** What the player and the system have asked to be calmer. */
export type Reduced = {
	/** The world option "Reduce impact flashes". */
	flashes: boolean;
	/** The system's reduced-motion preference. */
	motion: boolean;
};

/**
 * Reduced flashes and motion both disable softening. A zero radius skips
 * the texture taps and avoids the extra scene copy during a reload.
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
