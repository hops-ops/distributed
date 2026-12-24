/**
 * View-frustum tests for skipping off-screen work.
 *
 * Babylon skips drawing what is off screen, but still computes the world
 * matrix and bounds of every enabled mesh. Callers disable a whole entity
 * when its bounding sphere is outside the view.
 */
import { Frustum } from '@babylonjs/core/Maths/math.frustum.js';
import type { Plane } from '@babylonjs/core/Maths/math.plane.js';
import { Matrix, type Vector3 } from '@babylonjs/core/Maths/math.vector.js';
import type { Scene } from '@babylonjs/core/scene.js';

/** Extra metres around a sphere so a one-frame camera lag does not pop. */
export const DEFAULT_CULL_MARGIN = 1;

/** This frame's camera frustum, reused across entities. */
export class ViewFrustum {
	readonly #viewProjection = new Matrix();
	readonly #planes: Plane[] = Frustum.GetPlanes(Matrix.IdentityReadOnly);

	/**
	 * Capture the active camera. The eye's rotation is already this frame's;
	 * its position lags a frame, which [`DEFAULT_CULL_MARGIN`] covers.
	 */
	update(scene: Scene): void {
		const camera = scene.activeCamera;
		if (camera === null) return;
		camera.getViewMatrix(true).multiplyToRef(camera.getProjectionMatrix(true), this.#viewProjection);
		Frustum.GetPlanesToRef(this.#viewProjection, this.#planes);
	}

	/** Whether a sphere at `centre` with `radius` intersects the view. */
	onScreen(centre: Vector3, radius: number, margin = DEFAULT_CULL_MARGIN): boolean {
		return sphereOnScreen(this.#planes, centre, radius, margin);
	}

	planes(): readonly Plane[] {
		return this.#planes;
	}
}

/** Whether a sphere intersects every plane of a frustum (`GetPlanes` order). */
export function sphereOnScreen(
	planes: readonly Plane[],
	centre: Vector3,
	radius: number,
	margin = DEFAULT_CULL_MARGIN
): boolean {
	const r = radius + margin;
	return planes.every((plane) => plane.dotCoordinate(centre) > -r);
}
