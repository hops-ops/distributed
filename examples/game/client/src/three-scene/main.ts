/**
 * Second consumer of `distributed_game_three`. The wasm module draws
 * connected floors, outside wall corners and a ramp. It does not import
 * Mob Pit room types or `pit_room`.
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
	frameStats(): Uint32Array;
	readback(): Promise<Uint8Array>;
};

type SceneGlue = {
	default: () => Promise<unknown>;
	SceneApp: { mount(canvas: HTMLCanvasElement, quality?: string, temporal?: string): Promise<SceneView> };
};

const canvas = document.getElementById('stage');
const status = document.getElementById('status');
if (!(canvas instanceof HTMLCanvasElement) || status === null) {
	throw new Error('missing canvas');
}

const glue = await (new Function('url', 'return import(url)') as (url: string) => Promise<SceneGlue>)(GLUE_PATH);
await glue.default();
const options = new URLSearchParams(location.search);
const mount = () => glue.SceneApp.mount(canvas, options.get('quality') ?? undefined, options.get('temporal') ?? undefined);
for (const link of document.querySelectorAll<HTMLAnchorElement>('nav a')) {
	const preset = new URL(link.href).searchParams;
	if (['quality', 'temporal'].every(key => options.get(key) === preset.get(key))) link.setAttribute('aria-current', 'page');
}
let view = await mount().catch(error => {
	status.textContent = String(error);
	throw error;
});
status.title = view.info();

let last = performance.now();
let remounting = false;
const frame = (now: number) => {
	const dt = now - last;
	last = now;
	if (!remounting) {
		view.render(dt);
		const [w, h, width, height, stages, samples] = view.frameStats();
		const size = w === width && h === height ? '' : w + '×' + h + ' → ';
		const label = 'WebGPU · ' + size + width + '×' + height +
			(stages ? ' · ' + stages + ' stages' : '') + (samples && w === width ? ' · TAA' : '');
		if (status.textContent !== label) status.textContent = label;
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
		view = await mount();
		last = performance.now();
		remounting = false;
		return view.info();
	}
};
