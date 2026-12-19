/**
 * Three-level instancing. Templates stay hidden; each object owns one
 * instance per level and shows the level its camera distance selects.
 *
 * Around each threshold a band keeps an object from flickering: a coarser
 * level only past `T × (1 + band)`, a finer one only inside `T × (1 − band)`.
 */
import type { StandardMaterial } from '@babylonjs/core/Materials/standardMaterial.js';
import { Vector3 } from '@babylonjs/core/Maths/math.vector.js';
import type { AbstractMesh } from '@babylonjs/core/Meshes/abstractMesh.js';
import type { Mesh } from '@babylonjs/core/Meshes/mesh.js';
import type { TransformNode } from '@babylonjs/core/Meshes/transformNode.js';
// Side effect: Mesh.prototype.createInstance.
import '@babylonjs/core/Meshes/instancedMesh.js';

/** Distance (m) past which the middle, then the coarsest, level is shown. */
export const DEFAULT_LOD_AT = [18, 45] as const;
/** Fractional band around each threshold. */
export const DEFAULT_LOD_BAND = 0.05;

export type Lod = {
	node: TransformNode;
	levels: readonly AbstractMesh[];
	level: number;
};

export type LodLevelOptions = Readonly<{
	/** Distance thresholds, nearest first. Length is `count - 1`. */
	at?: readonly number[];
	band?: number;
}>;

/** Three template meshes of one shape (level 0 the finest), hidden: objects are instances of them. */
export function lodTemplates(
	name: string,
	mat: StandardMaterial,
	make: (name: string, level: 0 | 1 | 2) => Mesh
): Mesh[] {
	return ([0, 1, 2] as const).map((l) => {
		const mesh = make(`${name}-lod${l}`, l);
		mesh.material = mat;
		mesh.isPickable = false;
		mesh.setEnabled(false);
		return mesh;
	});
}

/** An object of `templates` (one instance per level under `node`; the finest shown). */
export function lodOf(node: TransformNode, templates: readonly Mesh[]): Lod {
	const levels = templates.map((t, l) => {
		const instance = t.createInstance(`${node.name}-lod${l}`);
		instance.parent = node;
		instance.isPickable = false;
		instance.setEnabled(l === 0);
		return instance;
	});
	return { node, levels, level: 0 };
}

/** The level for distance `d` (m) from `level`, with the band round each threshold. */
export function lodLevel(level: number, d: number, count: number, options: LodLevelOptions = {}): number {
	const at = options.at ?? DEFAULT_LOD_AT;
	const band = options.band ?? DEFAULT_LOD_BAND;
	let l = level;
	while (l < count - 1 && d > (at[l] ?? Number.POSITIVE_INFINITY) * (1 + band)) l += 1;
	while (l > 0 && d < (at[l - 1] ?? 0) * (1 - band)) l -= 1;
	return l;
}

/**
 * Show the level `eye` selects. `enabled: false` keeps the finest level.
 * Returns the level now shown.
 */
export function applyLod(lod: Lod, eye: Vector3, options: LodLevelOptions & { enabled?: boolean } = {}): number {
	const enabled = options.enabled !== false;
	const want = enabled
		? lodLevel(lod.level, Vector3.Distance(eye, lod.node.getAbsolutePosition()), lod.levels.length, options)
		: 0;
	if (want === lod.level) return want;
	lod.levels[lod.level]!.setEnabled(false);
	lod.levels[want]!.setEnabled(true);
	lod.level = want;
	return want;
}
