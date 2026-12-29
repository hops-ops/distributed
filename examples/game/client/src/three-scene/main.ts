/**
 * Second consumer of `distributed_game_three`. The wasm module draws
 * connected floors, outside wall corners, a ramp and animated Foxes.
 * Query: `count` (1..100), `shadows=0|1`.
 */
export {};

const GLUE_PATH = '/three-scene/three_scene.js';

type SceneView = {
	dispose(): void;
	free(): void;
	render(dtMs: number): void;
	cameraState(): Float64Array;
	setCamera(alpha: number, beta: number, radius: number): void;
	info(): string;
	adapterName(): string;
	shadowsEnabled(): boolean;
	readback(): Promise<Uint8Array>;
	holdPose(clip: string, time: number): void;
};

type SceneGlue = {
	default: () => Promise<unknown>;
	SceneApp: {
		mount(canvas: HTMLCanvasElement, count?: number, shadows?: boolean): Promise<SceneView>;
	};
};

const canvas = document.getElementById('stage');
const status = document.getElementById('status');
if (!(canvas instanceof HTMLCanvasElement) || status === null) {
	throw new Error('missing canvas');
}

const params = new URLSearchParams(location.search);
const count = Math.min(100, Math.max(1, Number(params.get('count') ?? '1') || 1));
const shadows = params.get('shadows') !== '0';

const glue = await (new Function('url', 'return import(url)') as (url: string) => Promise<SceneGlue>)(GLUE_PATH);
await glue.default();
let view = await glue.SceneApp.mount(canvas, count, shadows);
status.textContent = view.info();

let last = performance.now();
let remounting = false;
const frameTimes: number[] = [];
const frame = (now: number) => {
	const dt = now - last;
	last = now;
	if (!remounting) {
		view.render(dt);
		frameTimes.push(dt);
		if (frameTimes.length > 240) frameTimes.shift();
		status.textContent = view.info();
	}
	requestAnimationFrame(frame);
};
requestAnimationFrame(frame);

declare global {
	interface Window {
		threeScene?: {
			renderer: SceneView;
			cameraState(): number[];
			setCamera(alpha: number, beta: number, radius: number): void;
			remount(): Promise<string>;
			adapterName(): string;
			frameTimes(): number[];
			holdPose(clip: string, time: number): void;
			count: number;
			shadows: boolean;
		};
	}
}

window.threeScene = {
	get renderer() {
		return view;
	},
	cameraState: () => Array.from(view.cameraState()),
	setCamera: (alpha: number, beta: number, radius: number) => view.setCamera(alpha, beta, radius),
	async remount() {
		remounting = true;
		await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
		view.dispose();
		view.free();
		view = await glue.SceneApp.mount(canvas, count, shadows);
		remounting = false;
		return view.info();
	},
	adapterName: () => view.adapterName(),
	frameTimes: () => frameTimes.slice(),
	holdPose: (clip: string, time: number) => view.holdPose(clip, time),
	count,
	shadows
};
