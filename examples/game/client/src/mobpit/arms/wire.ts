export type WireHit = {
	/** `zone`: 0 torso · 1 head · 2 limb of a creature · 3 left arm · 4 right arm · 5 left leg · 6 right leg (regions.ts `PART_ZONE`).
	 * `material`: 0 stone · 1 metal · 2 wood · 3 earth · 4 water · 5 flesh (materials.ts; server/sim/src/surface.rs). Any other byte is stone. */
	round: number; kind: number; zone: number; material: number; damage: number; down: boolean; target: number;
	x: number; y: number; z: number; nx: number; ny: number; nz: number;
};
