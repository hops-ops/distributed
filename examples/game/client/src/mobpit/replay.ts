/// <reference types="@webgpu/types" />
import { mountWithGpuTiming, profileGpuPasses, type GpuPassProfiler } from '@hops-ops/distributed/game';
import { avatarLoader, type AvatarBindings } from './avatars.ts';
import { rendererScript, rendererWasm, type RendererBindings } from './renderer-assets.ts';
import { passCosts, saveFile, type InstrumentedView } from './render-inspector.ts';
import { maxRecordingBytes, playFrame, recordingFromJson, type RenderRecording } from './render-recording.ts';
import { applyStyle, initialTier, renderStyle } from './render-quality.ts';
import { scenes, referenceRecording } from './replay-scenes.ts';

interface View extends InstrumentedView {
	setAvatars(kael: Uint8Array, lyra: Uint8Array): void;
	restoreCamera(sample: Float64Array): void;
	readback(): Promise<Uint8Array>;
	free(): void;
}
interface Bindings extends RendererBindings, AvatarBindings {
	terrainSamples(seed: number, rx: number, ry: number): Float32Array;
	PitRenderer: {
		mount(canvas: HTMLCanvasElement, habitats: boolean, practice: number, airfield: boolean,
			guardians?: undefined, temporal?: string, quality?: number): Promise<View>;
	};
}

const el = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const canvas = el<HTMLCanvasElement>('stage');
const status = el('status');
const scene = el<HTMLSelectElement>('scene');
const file = el<HTMLInputElement>('file');
const restart = el<HTMLButtonElement>('restart');
const step = el<HTMLButtonElement>('step');
const toggle = el<HTMLButtonElement>('play');
const save = el<HTMLButtonElement>('save');
const progress = document.querySelector('progress')!;
const params = new URLSearchParams(location.search);
let view: View | undefined;
let device: GPUDevice | undefined;
let profiler: GpuPassProfiler | undefined;
let recording: RenderRecording;
let index = 0;
let busy = false;
let playing = false;
let raf = 0;
let started = 0;
let elapsed = 0;

function show(text = '') {
	status.textContent = text;
	status.hidden = !text;
}

function fit() {
	const box = el('monitor');
	const ratio = Math.min(box.clientWidth / canvas.clientWidth, box.clientHeight / canvas.clientHeight);
	canvas.style.transform = 'translate(-50%, -50%) scale(' + ratio + ')';
}
new ResizeObserver(fit).observe(el('monitor'));

function controls() {
	const end = !recording || index >= recording.frames.length;
	toggle.textContent = playing ? 'Pause' : 'Play';
	step.disabled = busy || playing || end || !view;
	toggle.disabled = busy || end || !view;
	restart.disabled = busy || !recording;
	scene.disabled = file.disabled = busy;
	save.disabled = busy || !index || !view;
}
function pause() {
	playing = false;
	cancelAnimationFrame(raf);
	controls();
}
function release() {
	pause();
	profiler?.dispose();
	profiler = undefined;
	view?.free();
	view = undefined;
	canvas.getContext('webgpu')?.unconfigure();
	device?.destroy();
	device = undefined;
}
window.addEventListener('pagehide', release);

function fail(error: unknown) {
	release();
	show(String(error));
	busy = false;
	controls();
}

function report() {
	const profile = profiler?.snapshot();
	const costs = passCosts(profile?.frames ?? []);
	el('draws').textContent = costs.draws.toLocaleString();
	el('tris').textContent = costs.directTriangles.toLocaleString();
	el('time').textContent = costs.ms === undefined ? 'Unavailable' : costs.ms.toFixed(2) + ' ms';
	const resources = profile?.resources;
	el('memory').textContent = !resources ? '—' :
		((resources.bufferBytes + resources.textureBytes) / 1048576).toFixed(1) + ' MiB';
	el('writes').textContent = !resources ? '—' : (costs.bytesPerFrame / 1024).toFixed(0) + ' KiB';
	el('resolution').textContent = canvas.width + ' × ' + canvas.height;
	const nodes = costs.passes.slice(0, 9).map(p => {
		const row = document.createElement('div');
		const value = document.createElement('span');
		value.textContent = p.ms === undefined ? (p.draws + p.dispatches).toFixed(0) + ' calls' : p.ms.toFixed(2) + ' ms';
		row.append(p.name, value);
		row.style.setProperty('--width', (100 * (p.ms ?? 0) / (costs.ms || 1)).toFixed(2) + '%');
		return row;
	});
	el('passes').replaceChildren(...nodes);
}

// A wardrobe may have arrived after several placeholder frames in a live take.
// Pause the replay clock for preparation and install on that exact frame.
function present() {
	if (index > 0 && recording.avatars === index && install) {
		busy = true;
		controls();
		void install(view!).then(installed => {
			if (!installed) return;
			busy = false;
			started = performance.now() - elapsed;
			drawFrame();
			controls();
			if (playing) raf = requestAnimationFrame(tick);
		}).catch(fail);
		return;
	}
	drawFrame();
}

function drawFrame() {
	const frame = recording.frames[index];
	const draw = () => playFrame(view!, frame);
	if (profiler) profiler.capture(draw);
	else draw();
	elapsed += frame.ms;
	progress.value = ++index;
	el('position').textContent = index + ' / ' + recording.frames.length;
	if (index === recording.frames.length) pause();
	if (!playing || index % 15 === 0) report();
	if (!playing) {
		const current = device;
		void current?.queue.onSubmittedWorkDone().then(() => {
			if (device === current) report();
		}, () => {});
	}
}

function tick(now: number) {
	if (!playing) return;
	try {
		// Never skip a state transition. A slow machine can inspect the
		// same frame numbers, even when it plays a take below real time.
		if (now - started >= elapsed) present();
		if (playing && !busy) raf = requestAnimationFrame(tick);
	} catch (error) { fail(error); }
}
function play() {
	playing = true;
	started = performance.now() - elapsed;
	controls();
	raf = requestAnimationFrame(tick);
}

const glue = (async () => {
	const script = new URL(rendererScript, location.origin).href;
	const module: Bindings = await import(/* @vite-ignore */ script);
	await module.default({ module_or_path: rendererWasm });
	return module;
})();
const lifetime = new AbortController();
window.addEventListener('pagehide', () => lifetime.abort(), { once: true });
let install: ReturnType<typeof avatarLoader> | undefined;

async function load(input?: RenderRecording | File) {
	busy = true;
	release();
	index = elapsed = 0;
	controls();
	show('Preparing scene…');
	try {
		const module = await glue;
		if (input instanceof File) {
			if (input.size > maxRecordingBytes) throw new Error('Recording exceeds 64 MiB');
			recording = recordingFromJson(await input.text());
			scene.selectedIndex = -1;
		} else {
			recording = input ?? referenceRecording(scene.value as keyof typeof scenes, module.terrainSamples);
		}
		const [w, h, scale] = recording.size;
		const density = Math.min(scale, 4096 / Math.max(w, h), Math.sqrt(8_294_400 / (w * h))) / devicePixelRatio;
		canvas.style.width = Math.max(1, Math.round(w * density)) + 'px';
		canvas.style.height = Math.max(1, Math.round(h * density)) + 'px';
		fit();
		progress.max = recording.frames.length;
		progress.value = 0;
		const style = renderStyle(params, recording.style);
		const open = () => module.PitRenderer.mount(canvas, recording.habitats, recording.practice, recording.airfield,
			undefined, style.temporal, initialTier(style));
		const profile = params.get('profile') !== 'off';
		view = await (profile ? mountWithGpuTiming(open) : open());
		applyStyle(view, style);
		if (lifetime.signal.aborted) return release();
		device = canvas.getContext('webgpu')?.getConfiguration()?.device;
		if (!device) throw new Error('This viewer needs WebGPU');
		device.addEventListener('uncapturederror', event => {
			if (event.target === device) fail(event.error.message);
		});
		const owned = device;
		void device.lost.then(loss => { if (owned === device) fail('Device lost. ' + loss.message); });
		if (profile) {
			profiler = profileGpuPasses(canvas);
			if (profiler) view.setPassListener?.(profiler.stage);
		}
		if (recording.avatars !== undefined) {
			install ??= avatarLoader(lifetime.signal, () => view, module.prepareAvatars);
			if (recording.avatars === 0 && !await install(view)) return;
		}
		show();
		busy = false;
		if (params.has('paused')) { present(); controls(); }
		else play();
	} catch (error) { fail(error); }
}

toggle.onclick = () => playing ? pause() : play();
step.onclick = () => { try { present(); } catch (error) { fail(error); } };
restart.onclick = () => void load(recording);
scene.onchange = () => void load();
file.onchange = () => {
	const take = file.files?.[0];
	if (take) void load(take);
	file.value = '';
};
save.onclick = async () => {
	pause();
	try {
		const frame = index;
		const data = await view!.readback();
		const header = new DataView(data.buffer, data.byteOffset, 8);
		const output = document.createElement('canvas');
		output.width = header.getUint32(0, true);
		output.height = header.getUint32(4, true);
		const ctx = output.getContext('2d')!;
		const image = ctx.createImageData(output.width, output.height);
		image.data.set(data.subarray(8));
		ctx.putImageData(image, 0, 0);
		output.toBlob(blob => { if (blob) saveFile(blob, 'frame-' + frame + '.png'); });
	} catch (error) { show(String(error)); }
};
Object.assign(window, { replay: {
	graphics: () => ({
		...profiler?.snapshot(),
		surface: Array.from(view?.surfaceStats() ?? []),
		film: Array.from(view?.filmStats?.() ?? []),
		temporal: Array.from(view?.temporalStats?.() ?? []),
		lights: Array.from(view?.localLightStats?.() ?? []),
		visibility: Array.from(view?.visibilityStats?.() ?? [])
	})
} });
const name = params.get('scene');
if (name && Object.hasOwn(scenes, name)) scene.value = name;
void load();
