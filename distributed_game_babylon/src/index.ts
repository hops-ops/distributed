/**
 * Babylon.js client renderer for `distributed_game` titles.
 *
 * The zone runtime and `@hops-ops/distributed/game` stay renderer-agnostic.
 * A game mounts [`createStage`], draws its entities, and may use the LOD
 * and frustum helpers. Mob Pit's `/mobpit/` page is the reference consumer.
 */
export { fromWorld, toWorld } from './coords.ts';
export {
	DEFAULT_CULL_MARGIN,
	sphereOnScreen,
	ViewFrustum
} from './cull.ts';
export { LabelLayer } from './labels.ts';
export {
	applyLod,
	DEFAULT_LOD_AT,
	DEFAULT_LOD_BAND,
	lodLevel,
	lodOf,
	lodTemplates,
	type Lod,
	type LodLevelOptions
} from './lod.ts';
export { createRing, material } from './material.ts';
export {
	createStage,
	type CameraView,
	type LookStick,
	type Shake,
	type Stage,
	type StageOptions
} from './stage.ts';
