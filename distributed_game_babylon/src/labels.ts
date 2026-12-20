/**
 * HTML labels that follow meshes (cheap, crisp, no GUI dependency).
 */
import type { Camera } from '@babylonjs/core/Cameras/camera.js';
import { Matrix, Vector3 } from '@babylonjs/core/Maths/math.vector.js';
import type { AbstractMesh } from '@babylonjs/core/Meshes/abstractMesh.js';
import type { Scene } from '@babylonjs/core/scene.js';

/** HTML labels that follow meshes (cheap, crisp, no GUI dependency). */
export class LabelLayer {
	readonly #root: HTMLDivElement;
	readonly #labels = new Map<string, { el: HTMLDivElement; mesh: AbstractMesh; offset: number }>();
	readonly #scene: Scene;

	constructor(canvas: HTMLCanvasElement, scene: Scene) {
		this.#scene = scene;
		this.#root = document.createElement('div');
		this.#root.className = 'labels';
		canvas.parentElement?.appendChild(this.#root);
	}

	set(key: string, mesh: AbstractMesh, text: string, offset = 2.2, className = ''): void {
		let label = this.#labels.get(key);
		if (label === undefined) {
			const el = document.createElement('div');
			this.#root.appendChild(el);
			label = { el, mesh, offset };
			this.#labels.set(key, label);
		}
		label.mesh = mesh;
		label.offset = offset;
		if (label.el.textContent !== text) label.el.textContent = text;
		const cls = `label ${className}`.trim();
		if (label.el.className !== cls) label.el.className = cls;
	}

	delete(key: string): void {
		this.#labels.get(key)?.el.remove();
		this.#labels.delete(key);
	}

	update(): void {
		const engine = this.#scene.getEngine();
		const width = engine.getRenderWidth();
		const height = engine.getRenderHeight();
		const scale = engine.getHardwareScalingLevel();
		const camera: Camera | null = this.#scene.activeCamera;
		if (camera === null) return;
		const viewport = camera.viewport.toGlobal(width, height);
		const transform = this.#scene.getTransformMatrix();
		for (const { el, mesh, offset } of this.#labels.values()) {
			// Disabled (off screen or hidden): no projection.
			if (!mesh.isEnabled()) {
				if (el.style.display !== 'none') el.style.display = 'none';
				continue;
			}
			const world = mesh.getAbsolutePosition().add(new Vector3(0, offset, 0));
			const p = Vector3.Project(world, Matrix.IdentityReadOnly, transform, viewport);
			const visible = p.z > 0 && p.z < 1;
			el.style.display = visible ? '' : 'none';
			if (visible) el.style.transform = `translate(${p.x * scale}px, ${p.y * scale}px) translate(-50%, -100%)`;
		}
	}
}
