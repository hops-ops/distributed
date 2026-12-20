/**
 * Standard-material helpers and a floor ring. Games pick colours; this
 * module only builds the Babylon objects.
 */
import { StandardMaterial } from '@babylonjs/core/Materials/standardMaterial.js';
import { Color3 } from '@babylonjs/core/Maths/math.color.js';
import { Vector3 } from '@babylonjs/core/Maths/math.vector.js';
import type { LinesMesh } from '@babylonjs/core/Meshes/linesMesh.js';
import { MeshBuilder } from '@babylonjs/core/Meshes/meshBuilder.js';
import type { Scene } from '@babylonjs/core/scene.js';

/** Matte StandardMaterial from an sRGB hex colour. */
export function material(scene: Scene, name: string, color: string, alpha = 1): StandardMaterial {
	const m = new StandardMaterial(name, scene);
	m.diffuseColor = Color3.FromHexString(color);
	m.specularColor = new Color3(0.1, 0.1, 0.1);
	m.alpha = alpha;
	return m;
}

/** A flat ring (e.g. an interest radius) on the floor; move it with `.position`. */
export function createRing(scene: Scene, radius: number, color: string): LinesMesh {
	const points: Vector3[] = [];
	for (let i = 0; i <= 96; i += 1) {
		const a = (i / 96) * Math.PI * 2;
		points.push(new Vector3(Math.cos(a) * radius, 0.03, Math.sin(a) * radius));
	}
	const ring = MeshBuilder.CreateLines('ring', { points }, scene);
	ring.color = Color3.FromHexString(color);
	return ring;
}
