// The room sends ArmsHit.material on each contact. feedback.ts maps it to
// a particle and a cue. The guest renders that cue in arms/cues.rs.

/** The reported byte's order: 0 stone, 1 metal, 2 wood, 3 earth, 4 water, 5 flesh. */
export const MATERIALS = ['stone', 'metal', 'wood', 'earth', 'water', 'flesh'] as const;
export type Material = (typeof MATERIALS)[number];

/** The room's byte as a name. Anything outside the six reads as stone, as the room treats anything untagged. */
export function materialOf(byte: number | undefined): Material {
	return MATERIALS[byte as number] ?? 'stone';
}

/** The byte the room sends for a name. */
export const materialByte = (m: Material) => MATERIALS.indexOf(m);

/** RGBA, 0..1. */
type Rgba = readonly [number, number, number, number];

/** One bounded draw carries sparks and chips. Sizes are metres, power
 * is initial speed in metres per second, and life is in seconds. */
export type ImpactLook = {
	sparks: { count: number; colour: Rgba; power: [number, number]; life: [number, number] };
	chips: { count: number; colour: Rgba; colour2: Rgba; size: [number, number]; power: [number, number]; gravity: number; life: [number, number] };
	mark?: { size: number; tint: readonly [number, number, number]; spreads?: boolean };
};

export const IMPACT: Record<Material, ImpactLook> = {
	// Concrete and rock: a few hot sparks, a grey puff that hangs, a chipped crater.
	stone: {
		sparks: { count: 5, colour: [1, 0.8, 0.5, 1], power: [2, 5], life: [0.08, 0.22] },
		chips: { count: 9, colour: [0.62, 0.6, 0.56, 0.6], colour2: [0.48, 0.46, 0.43, 0.5], size: [0.05, 0.16], power: [0.4, 1.3], gravity: -0.5, life: [0.6, 1.2] },
		mark: { size: 0.055, tint: [0.55, 0.53, 0.5] }
	},
	// Steel: a shower of bright sparks and nothing dusty; a small bright dent.
	metal: {
		sparks: { count: 22, colour: [1, 0.95, 0.78, 1], power: [3.5, 8], life: [0.12, 0.38] },
		chips: { count: 0, colour: [0, 0, 0, 0], colour2: [0, 0, 0, 0], size: [0.02, 0.04], power: [0.5, 1], gravity: -9, life: [0.2, 0.3] },
		mark: { size: 0.032, tint: [0.95, 0.93, 0.88] }
	},
	// Timber: pale splinters thrown out and falling, no sparks; a torn, lighter hole.
	wood: {
		sparks: { count: 0, colour: [0, 0, 0, 0], power: [1, 2], life: [0.1, 0.2] },
		chips: { count: 14, colour: [0.78, 0.6, 0.38, 1], colour2: [0.6, 0.43, 0.24, 1], size: [0.015, 0.05], power: [1.8, 4], gravity: -9, life: [0.4, 0.8] },
		mark: { size: 0.08, tint: [0.85, 0.66, 0.42] }
	},
	// The ground: a brown spout of dirt thrown up and falling back; a wide dark scuff.
	earth: {
		sparks: { count: 0, colour: [0, 0, 0, 0], power: [1, 2], life: [0.1, 0.2] },
		chips: { count: 18, colour: [0.42, 0.32, 0.22, 0.85], colour2: [0.3, 0.23, 0.16, 0.75], size: [0.04, 0.12], power: [1.6, 3.4], gravity: -7, life: [0.5, 0.9] },
		mark: { size: 0.11, tint: [0.32, 0.26, 0.2] }
	},
	// Water: a white column of spray that falls back; a ring that spreads and goes.
	water: {
		sparks: { count: 0, colour: [0, 0, 0, 0], power: [1, 2], life: [0.1, 0.2] },
		chips: { count: 24, colour: [0.9, 0.95, 1, 0.8], colour2: [0.75, 0.85, 0.92, 0.6], size: [0.03, 0.09], power: [2.5, 4.5], gravity: -9.8, life: [0.35, 0.7] },
		mark: { size: 0.5, tint: [0.85, 0.92, 1], spreads: true }
	},
	// A body: a short, dull, dark mist and a soft sound, in the yard's sporting tone. No sparks, no decal.
	flesh: {
		sparks: { count: 0, colour: [0, 0, 0, 0], power: [1, 2], life: [0.1, 0.2] },
		chips: { count: 8, colour: [0.36, 0.12, 0.1, 0.55], colour2: [0.24, 0.1, 0.09, 0.4], size: [0.04, 0.1], power: [0.3, 0.9], gravity: -1.5, life: [0.25, 0.45] }
	}
};

// Ballistic debris clears the short fireball before falling back.
export const BLAST: ImpactLook = {
	sparks: { count: 14, colour: [1, 0.65, 0.19, 1], power: [10, 21], life: [0.14, 0.31] },
	chips: {
		count: 10, colour: [0.39, 0.32, 0.27, 1], colour2: [0.17, 0.14, 0.13, 1],
		size: [0.035, 0.104], power: [3.7, 8.3], gravity: -9.8, life: [0.38, 0.71]
	}
};

/** The cue each stuff plays where it was struck (renderer/audio/src/arms.rs `impact`), placed `kind: 'impact'`. */
export const IMPACT_CUE = 'impact';
