/**
 * Babylon.js stage: engine + scene + light, a gridded floor, a third-person
 * follow camera with an optional first-person view (click to lock the
 * pointer, mouse to look), optional look-stick in both views, DOM name
 * labels and helpers.
 *
 * Coordinates: the server's 2D plane (x, y) maps to Babylon (x, 0, z = y),
 * Y up. Use `toWorld(x, y, height)`.
 */
// Deep imports keep the bundle small (the package root pulls in everything).
import { ArcRotateCamera } from '@babylonjs/core/Cameras/arcRotateCamera.js';
import { FreeCamera } from '@babylonjs/core/Cameras/freeCamera.js';
import { Engine } from '@babylonjs/core/Engines/engine.js';
import { DirectionalLight } from '@babylonjs/core/Lights/directionalLight.js';
import { HemisphericLight } from '@babylonjs/core/Lights/hemisphericLight.js';
import { StandardMaterial } from '@babylonjs/core/Materials/standardMaterial.js';
import { DynamicTexture } from '@babylonjs/core/Materials/Textures/dynamicTexture.js';
import { Color3, Color4 } from '@babylonjs/core/Maths/math.color.js';
import { Matrix, Vector3 } from '@babylonjs/core/Maths/math.vector.js';
import { CreateBox } from '@babylonjs/core/Meshes/Builders/boxBuilder.js';
import { CreateGround } from '@babylonjs/core/Meshes/Builders/groundBuilder.js';
import { Scene } from '@babylonjs/core/scene.js';
// Side effect: scene picking (pointer events) needs Ray.
import '@babylonjs/core/Culling/ray.js';
// Side effect: Mesh.prototype.createInstance.
import '@babylonjs/core/Meshes/instancedMesh.js';

import { LabelLayer } from './labels.ts';
import { material } from './material.ts';

/** Metres sideways and up, radians of roll (screen space). */
export type Shake = Readonly<{ x: number; y: number; roll: number }>;

/** Look stick in [-1, 1]²: +x right, +y up. */
export type LookStick = Readonly<{ x: number; y: number }>;

export type Stage = Readonly<{
	engine: Engine;
	scene: Scene;
	camera: ArcRotateCamera;
	labels: LabelLayer;
	/** Current view: orbiting third person, or first person at the followed position. */
	view(): CameraView;
	/** Switch view. Entering first person keeps the current facing
	 * direction unless restoring an aim in game coordinates. */
	setView(view: CameraView, aim?: { yaw: number; pitch: number }): void;
	/** Ground-plane direction the camera looks along (game x/y), for camera-relative input. */
	cameraForward(): { x: number; y: number };
	/** Where the view looks, in game terms: yaw (radians from +x on the floor) and pitch (up positive; 0 in third person). */
	aim(): { yaw: number; pitch: number };
	/** Follow a player. The eye uses the foot elevation in first person.
	 * The orbit target can track a separate elevation in world metres. */
	follow(x: number, y: number, dtMs: number, height?: number, orbitHeight?: number): void;
	/** Register a per-frame callback (after input, before render). */
	onFrame(callback: (now: number, dtMs: number) => void): void;
	/** Shake the view this frame: metres sideways and up, radians of roll (screen space). */
	shake(offset: Shake): void;
}>;

export type CameraView = 'third' | 'first';

/** First-person eye height (m) and mouse-look sensitivity (rad per pixel). */
const EYE_HEIGHT = 1.6;
const LOOK_SPEED = 0.0025;
/** Look-stick rates (rad/s). */
const STICK_YAW = 2.6;
const STICK_PITCH = 1.6;

/** The longest frame step animations take (ms). */
const MAX_FRAME_MS = 50;

const ZERO_SHAKE: Shake = { x: 0, y: 0, roll: 0 };
const ZERO_STICK: LookStick = { x: 0, y: 0 };

export type StageOptions = Readonly<{
	/** Floor half extent (m). */
	half: number;
	/** Grid line spacing (m). */
	gridStep?: number;
	background?: string;
	/**
	 * Optional look stick sampled each frame (gamepad right stick, …).
	 * The default is no stick look.
	 */
	lookStick?: () => LookStick;
}>;

export function createStage(canvas: HTMLCanvasElement, options: StageOptions): Stage {
	const engine = new Engine(canvas, true, { preserveDrawingBuffer: true, stencil: true });
	const scene = new Scene(engine);
	scene.clearColor = Color4.FromHexString(`${options.background ?? '#0e1116'}ff`);
	const lookStick = options.lookStick ?? (() => ZERO_STICK);

	const hemi = new HemisphericLight('sky', new Vector3(0, 1, 0), scene);
	hemi.intensity = 0.65;
	const sun = new DirectionalLight('sun', new Vector3(-0.4, -1, 0.3), scene);
	sun.intensity = 0.6;

	const camera = new ArcRotateCamera('camera', -Math.PI / 2, 0.95, 20, Vector3.Zero(), scene);
	camera.lowerRadiusLimit = 6;
	camera.upperRadiusLimit = 60;
	camera.upperBetaLimit = 1.45;
	camera.wheelDeltaPercentage = 0.02;
	camera.attachControl(canvas, true);
	// Arrow keys move the player, not the camera.
	camera.inputs.removeByType('ArcRotateCameraKeyboardMoveInput');

	// First person: a free camera with no built-in inputs; pointer lock +
	// mouse movement drive yaw/pitch, the follow target places the eye.
	const eye = new FreeCamera('eye', new Vector3(0, EYE_HEIGHT, 0), scene);
	eye.inputs.clear();
	eye.minZ = 0.05;
	eye.fov = 1.2;
	let view: CameraView = 'third';
	let yaw = 0;
	let pitch = 0;
	canvas.addEventListener('click', () => {
		// Pointer lock can be refused (e.g. headless or unfocused); mouse look then waits for the next click.
		if (view === 'first' && document.pointerLockElement !== canvas) Promise.resolve(canvas.requestPointerLock?.()).catch(() => {});
	});
	document.addEventListener('mousemove', (e) => {
		if (view !== 'first' || document.pointerLockElement !== canvas) return;
		yaw += e.movementX * LOOK_SPEED;
		pitch = Math.max(-1.3, Math.min(1.3, pitch + e.movementY * LOOK_SPEED));
		eye.rotation.set(pitch, yaw, 0);
	});
	const forward = () =>
		view === 'first' ? { x: Math.sin(yaw), y: Math.cos(yaw) } : { x: -Math.cos(camera.alpha), y: -Math.sin(camera.alpha) };

	createFloor(scene, options.half, options.gridStep ?? 1);

	const labels = new LabelLayer(canvas, scene);
	const frameCallbacks: ((now: number, dtMs: number) => void)[] = [];
	// The shake goes on the view Babylon is about to draw with (after its
	// camera update), and the clean view is rebuilt after the frame.
	let shake: Shake = ZERO_SHAKE;
	const shaken = new Matrix();
	scene.onBeforeCameraRenderObservable.add((cam) => {
		if (shake.x === 0 && shake.y === 0 && shake.roll === 0) return;
		const view = cam.getViewMatrix();
		Matrix.RotationZ(shake.roll).multiplyToRef(Matrix.Translation(shake.x, shake.y, 0), shaken);
		view.multiplyToRef(shaken, view);
		scene.setTransformMatrix(view, cam.getProjectionMatrix());
	});
	let last = performance.now();
	engine.runRenderLoop(() => {
		const now = performance.now();
		// Clamped: a stalled tab or a debugger pause never jumps animations.
		const dt = Math.min(now - last, MAX_FRAME_MS);
		last = now;
		// Look stick: turns the eye in first person, orbits in third.
		const stick = lookStick();
		if (stick.x !== 0 || stick.y !== 0) {
			const s = dt / 1000;
			if (view === 'first') {
				yaw += stick.x * STICK_YAW * s;
				pitch = Math.max(-1.3, Math.min(1.3, pitch - stick.y * STICK_PITCH * s));
				eye.rotation.set(pitch, yaw, 0);
			} else {
				camera.alpha -= stick.x * STICK_YAW * s;
				const lo = camera.lowerBetaLimit ?? 0.01;
				const hi = camera.upperBetaLimit ?? Math.PI - 0.01;
				camera.beta = Math.max(lo, Math.min(hi, camera.beta + stick.y * STICK_PITCH * s));
			}
		}
		for (const callback of frameCallbacks) callback(now, dt);
		scene.render();
		// Labels project with the shaken view, so they move with the world.
		labels.update();
		if (shake.x !== 0 || shake.y !== 0 || shake.roll !== 0) scene.activeCamera?.getViewMatrix(true);
	});
	window.addEventListener('resize', () => engine.resize());

	return {
		engine,
		scene,
		camera,
		labels,
		view: () => view,
		setView(next, aim) {
			if (next === view) return;
			const f = forward();
			view = next;
			if (next === 'first') {
				yaw = aim ? Math.PI / 2 - aim.yaw : Math.atan2(f.x, f.y);
				pitch = aim ? Math.max(-1.3, Math.min(1.3, -aim.pitch)) : 0;
				eye.rotation.set(pitch, yaw, 0);
				camera.detachControl();
				scene.activeCamera = eye;
			} else {
				if (document.pointerLockElement === canvas) document.exitPointerLock();
				camera.alpha = Math.atan2(-f.y, -f.x);
				camera.attachControl(canvas, true);
				scene.activeCamera = camera;
			}
		},
		cameraForward: forward,
		aim() {
			const f = forward();
			return { yaw: Math.atan2(f.y, f.x), pitch: view === 'first' ? -pitch : 0 };
		},
		follow(x, y, dtMs, height = 0, orbitHeight = 0) {
			if (view === 'first') {
				eye.position.set(x, EYE_HEIGHT + height, y);
				// Keep the orbit camera centred so switching back is seamless.
				camera.setTarget(new Vector3(x, orbitHeight, y), false, false, true);
				return;
			}
			const k = 1 - Math.exp(-dtMs / 120);
			const t = camera.target;
			// cloneAlphaBetaRadius: keep the orbit angles; the default rebuilds
			// them from the last rendered position, undoing stick look.
			camera.setTarget(
				new Vector3(t.x + (x - t.x) * k, t.y + (orbitHeight - t.y) * k, t.z + (y - t.z) * k),
				false, false, true
			);
		},
		onFrame(callback) {
			frameCallbacks.push(callback);
		},
		shake(offset) {
			shake = offset;
		}
	};
}

function createFloor(scene: Scene, half: number, step: number): void {
	const size = half * 2;
	const ground = CreateGround('floor', { width: size, height: size }, scene);
	const px = 2048;
	const texture = new DynamicTexture('grid', { width: px, height: px }, scene, true);
	const ctx = texture.getContext() as CanvasRenderingContext2D;
	ctx.fillStyle = '#1a1f27';
	ctx.fillRect(0, 0, px, px);
	const lines = Math.round(size / step);
	for (let i = 0; i <= lines; i += 1) {
		const p = (i / lines) * px;
		const major = i % 5 === 0;
		ctx.strokeStyle = major ? '#3a4556' : '#262d38';
		ctx.lineWidth = major ? 3 : 1.5;
		ctx.beginPath();
		ctx.moveTo(p, 0);
		ctx.lineTo(p, px);
		ctx.moveTo(0, p);
		ctx.lineTo(px, p);
		ctx.stroke();
	}
	texture.update();
	const m = new StandardMaterial('floor', scene);
	m.diffuseTexture = texture;
	m.specularColor = Color3.Black();
	ground.material = m;

	// Low walls on the border.
	const wall = material(scene, 'wall', '#4b5668');
	const h = 0.6;
	const t = 0.3;
	for (const [x, z, w, d] of [
		[0, half + t / 2, size + 2 * t, t],
		[0, -half - t / 2, size + 2 * t, t],
		[half + t / 2, 0, t, size],
		[-half - t / 2, 0, t, size]
	] as const) {
		const box = CreateBox('wall', { width: w, depth: d, height: h }, scene);
		box.position = new Vector3(x, h / 2, z);
		box.material = wall;
	}
}
