import { rendererScript, rendererWasm } from '../renderer-assets.ts';

export interface Mat {
	readonly hz: number;
	step(player: number, partner: number): void;
	status(): string;
	/** Project the joints from the last rendered pose, for opt-in visual review. */
	joints(): string;
	reset(mode: number, swap: boolean, armed?: boolean): void;
	draw(alpha: number, elapsedMs: number, reduced: boolean, yaw: number): void;
	free(): void;
}

interface Library {
	openMat(canvas: HTMLCanvasElement, motion: Uint8Array, software: boolean): Promise<Mat>;
	free(): void;
}

interface Glue {
	default(options: { module_or_path: string }): Promise<void>;
	prepareAvatars(bytes: Uint8Array): Promise<Library>;
}

export const bank = new URL('../../../../renderer/vesper/motion/sparring/poses.bin', import.meta.url);

async function load(path: string | URL): Promise<Uint8Array> {
	const res = await fetch(path);
	if (!res.ok) throw Error('Missing practice asset (' + res.status + '). Build the Mob Pit renderer.');
	return new Uint8Array(await res.arrayBuffer());
}

export async function mount(canvas: HTMLCanvasElement, report: (message: string) => void): Promise<Mat> {
	const adapter = await navigator.gpu?.requestAdapter();
	if (!adapter) throw Error('Open this page on localhost or HTTPS in a browser with WebGPU enabled.');
	const gluePath = new URL(rendererScript, location.href).href;
	const [glue, bodies, motions] = await Promise.all([
		import(/* @vite-ignore */ gluePath) as Promise<Glue>,
		load('/mobpit-renderer/vesper/vesper-v3.zst'),
		load(bank)
	]);
	report('Preparing the Vesper rigs…');
	await glue.default({ module_or_path: rendererWasm });
	const library = await glue.prepareAvatars(bodies);
	try {
		report('Lighting the mat…');
		if (!library.openMat) throw Error('Rebuild the Mob Pit renderer to enable Open Mat.');
		return await library.openMat(canvas, motions, adapter.info?.isFallbackAdapter ?? false);
	} finally {
		library.free();
	}
}
