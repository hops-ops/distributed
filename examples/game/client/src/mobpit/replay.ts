/// <reference types="@webgpu/types" />
import { FramePacing, mountWithGpuTiming, profileGpuPasses, type GpuPassProfiler } from '@hops-ops/distributed/game';
import { avatarLoader, type AvatarBindings } from './avatars.ts';
import { rendererScript, rendererWasm, type RendererBindings } from './renderer-assets.ts';
import { passCosts, saveFile, type InstrumentedView } from './render-inspector.ts';
import { comparisonWindow, maxRecordingBytes, playFrame, presentationDelay, recordingFromJson, viewSoil, type RenderRecording, type SoilBinding } from './render-recording.ts';
import { applyStyle, filmName, renderStyle, stages, tierNames } from './render-quality.ts';
import { scenes, referenceRecording } from './replay-scenes.ts';

interface View extends InstrumentedView {
	view(): string;
	cameraState(): Float64Array;
	aimYaw(): number;
	aimPitch(): number;
	setAvatars(kael: Uint8Array, lyra: Uint8Array): void;
	restoreCamera(sample: Float64Array): void;
	setRecordedDisplay?(width: number, height: number, density: number): void;
	readback(): Promise<Uint8Array>;
	spareShaders?(): void;
	free(): void;
}
interface Bindings extends RendererBindings, AvatarBindings, SoilBinding {
	terrainSamples(seed: number, rx: number, ry: number): Float32Array;
	PitRenderer: {
		readonly prototype: Partial<View>;
		mount(canvas: HTMLCanvasElement, habitats: boolean, practice: number, airfield: boolean,
			guardians?: undefined, software?: () => boolean, temporal?: string, quality?: string, inspect?: boolean): Promise<View>;
	};
}

const el = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const canvas = el<HTMLCanvasElement>('stage');
const status = el('status');
const scene = el<HTMLSelectElement>('scene');
const file = el<HTMLInputElement>('file');
const quality = el<HTMLSelectElement>('quality');
const temporal = el<HTMLSelectElement>('temporal');
const inspect = el<HTMLSelectElement>('inspect');
const restart = el<HTMLButtonElement>('restart');
const step = el<HTMLButtonElement>('step');
const toggle = el<HTMLButtonElement>('play');
const save = el<HTMLButtonElement>('save');
const seek = el<HTMLInputElement>('seek');
const position = el('position');
const params = new URLSearchParams(location.search);
// Auto follows a live recording's choices, including an explicitly fixed tier.
if (params.get('quality') === 'auto') params.delete('quality');
const benchmark = params.get('benchmark') === '1';
let warmup = 0;
const draws: { at: number; cpu: number; queue?: number }[] = [];
let mountStart = 0;
let startup: { mountMs: number; firstSubmitMs?: number } | undefined;
let view: View | undefined;
let mounting: Promise<View> | undefined;
let device: GPUDevice | undefined;
let pacing: FramePacing | undefined;
let profiler: GpuPassProfiler | undefined;
let recording: RenderRecording;
let soil: ReturnType<typeof viewSoil> | undefined;
let index = 0;
let busy = false;
let playing = false;
let raf = 0;
let started = 0;
let elapsed = 0;
let stopAt = 0;
let pinQuality = false;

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

function resize([width, height, scale]: number[]) {
	// CSS can round a logical pixel. Reproduce the original drawing buffer
	// in Rust independently of the density of this browser or monitor.
	view?.setRecordedDisplay?.(width, height, scale);
	const density = Math.min(scale, 4096 / Math.max(width, height),
		Math.sqrt(8_294_400 / (width * height))) / devicePixelRatio;
	canvas.style.width = Math.max(1, Math.round(width * density)) + 'px';
	canvas.style.height = Math.max(1, Math.round(height * density)) + 'px';
	fit();
}

function controls() {
	const end = !recording || index >= recording.frames.length;
	toggle.textContent = playing ? 'Pause' : 'Play';
	step.disabled = busy || playing || end || !view;
	seek.disabled = busy || !view || !index || benchmark;
	toggle.disabled = busy || end || !view;
	restart.disabled = busy || !recording;
	scene.disabled = file.disabled = busy;
	quality.disabled = temporal.disabled = inspect.disabled = busy || !recording;
	save.disabled = busy || !index || !view;
}
function pause() {
	playing = false;
	stopAt = 0;
	cancelAnimationFrame(raf);
	controls();
}
function release() {
	pause();
	profiler?.dispose();
	profiler = undefined;
	pacing = undefined;
	soil?.clear();
	soil = undefined;
	// Free drops the RAII guards for canvas listeners as well.
	try { view?.free(); } catch { /* the device may already be lost */ }
	view = undefined;
	if (device) canvas.getContext('webgpu')?.unconfigure();
	device?.destroy();
	device = undefined;
}

function fail(error: unknown) {
	release();
	show(String(error));
	busy = false;
	controls();
}

function counters() {
	return {
		surface: Array.from(view?.surfaceStats() ?? []),
		film: Array.from(view?.filmStats?.() ?? []),
		temporal: Array.from(view?.temporalStats?.() ?? []),
		lights: Array.from(view?.localLightStats?.() ?? []),
		visibility: Array.from(view?.visibilityStats?.() ?? [])
	};
}

// Asking Rust for exact cluster occupancy scans the submitted bounds.
// Pay for that only when this panel is visible, or on an explicit snapshot.
function showCounters(costs: ReturnType<typeof passCosts>) {
	const { surface, film, temporal, lights, visibility } = counters();
	const nodes: HTMLElement[] = [];
	function row(label: string, value: string | number) {
		const name = document.createElement('dt');
		const stat = document.createElement('dd');
		name.textContent = label;
		stat.textContent = value.toLocaleString();
		nodes.push(name, stat);
	}
	const portion = (n: number, of: number) => n.toLocaleString() + ' / ' + of.toLocaleString();
	if (temporal[1]) row('Scene', temporal[1] + ' × ' + temporal[2]);
	if (temporal[0]) {
		row('Matched poses', portion(temporal[8], temporal[7]));
		row('History resets', temporal[6]);
	}
	if (film[7]) {
		row('Screen effects', filmName(film));
		row('Scratch images', portion(film[5], film[4]));
		if (film[11]) row('Lit probes', film[9]);
		if (film[15]) row('Blocked probe paths', film[15]);
	}
	if (lights[0]) {
		row('Active lights', portion(lights[1], lights[0]));
		row('Busiest cluster', lights[4]);
		row('Overflow lists', lights[5] + lights[8]);
	}
	if (visibility.length) {
		row('Geometry', tierNames[visibility[0]]);
		if (visibility[1]) row('Visible meshlets', portion(visibility[2], visibility[1]));
		if (visibility[4]) row('Resident pages', visibility[4]);
		if (visibility[10]) {
			row('Visible trees', portion(visibility[11], visibility[10]));
			row('Occluded trees', visibility[12]);
		}
		if (visibility[14]) row('Rooms pending', visibility[14]);
	}
	if (costs.directTriangles) row('Direct triangles', costs.directTriangles);
	if (costs.indirect) row('Indirect triangles', costs.indirectTriangles ?? 'Unavailable');
	if (surface[0]) row('Textures', surface[0]);
	el('counters').replaceChildren(...nodes);
}

const metrics = document.querySelectorAll<HTMLButtonElement>('#metrics button');
for (const button of metrics) button.onclick = () => {
	for (const option of metrics) {
		const selected = option === button;
		option.setAttribute('aria-pressed', String(selected));
		el(option.getAttribute('aria-controls')!).hidden = !selected;
	}
	report();
};

function report() {
	const profile = profiler?.snapshot();
	const frames = profile?.frames ?? [];
	const costs = passCosts(benchmark ? frames.filter(f => f.id > warmup) : frames);
	el('draws').textContent = costs.samples ? costs.draws.toLocaleString() : '—';
	el('tris').textContent = costs.triangles?.toLocaleString() ?? (costs.samples ? 'Unavailable' : '—');
	el('time').textContent = costs.ms === undefined ? 'Unavailable' : costs.ms.toFixed(2) + ' ms';
	const resources = profile?.resources;
	el('memory').textContent = !resources ? '—' :
		((resources.bufferBytes + resources.textureBytes) / 1048576).toFixed(1) + ' MiB';
	el('writes').textContent = !resources ? '—' : (costs.bytesPerFrame / 1024).toFixed(0) + ' KiB';
	el('resolution').textContent = canvas.width + ' × ' + canvas.height;
	if (!el('counters').hidden) return showCounters(costs);
	const nodes = costs.passes.map(p => {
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
	if (frame.size) resize(frame.size);
	const draw = () => {
		const at = benchmark ? performance.now() : 0;
		playFrame(view!, frame, pinQuality, soil);
		// Time the presentation boundary only. Inspector refresh, UI,
		// pauses between blocks and timestamp resolve stay outside.
		if (benchmark) {
			const end = performance.now();
			draws.push({ at, cpu: end - at });
			if (index === 0 && startup) startup.firstSubmitMs = end - mountStart;
		}
	};
	if (profiler) profiler.capture(draw);
	else draw();
	// Unprofiled runs use the live pacer's existing fence. Keep the
	// original row in case a new clip starts before completion.
	const row = benchmark ? draws.at(-1) : undefined;
	const queued = pacing?.submitted(undefined, row ? (_, elapsed) => { row.queue = elapsed; } : undefined);
	elapsed += presentationDelay(recording.frames[index + 1]);
	position.dataset.frame = String(++index);
	seek.valueAsNumber = index;
	if (index === 1) seek.disabled = busy || benchmark;
	position.textContent = index + ' / ' + recording.frames.length;
	if (index === recording.frames.length || index === stopAt) pause();
	if (!playing || index % 15 === 0) report();
	if (!playing) {
		const current = device;
		const refresh = () => {
			if (device !== current || playing) return;
			// A queue fence can finish before the last profiler map.
			if (profiler?.snapshot().inFlight) requestAnimationFrame(refresh);
			else report();
		};
		void (queued ?? current?.queue.onSubmittedWorkDone())?.then(refresh, () => {});
	}
}

function tick(now: number) {
	if (!playing) return;
	try {
		// Never skip a state transition. A slow machine can inspect the
		// same frame numbers, even when it plays a take below real time.
		// Catch up to a selected frame without replaying long idle times.
		// Keep the normal queue limit and yield to the UI between batches.
		const seeking = !benchmark && stopAt > 0;
		for (let i = 0; i < (seeking ? 2 : 1) && playing && !busy; i++) {
			if ((!seeking && now - started < elapsed) || (pacing && !pacing.canRender(device)) ||
				(benchmark && profiler && !profiler.canCapture())) break;
			present();
		}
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
let lifetime = new AbortController();
let install: ReturnType<typeof avatarLoader> | undefined;
window.addEventListener('pagehide', () => {
	lifetime.abort();
	install = undefined;
	release();
});
window.addEventListener('pageshow', event => {
	if (!event.persisted) return;
	// Back navigation can restore JS after the GPU and wardrobe were
	// released. Recreate the recorded state locally and hold that frame.
	lifetime = new AbortController();
	void load(recording, Math.max(1, index));
});

async function load(input?: RenderRecording | File, hold = params.has('paused') ? 1 : 0) {
	const { signal } = lifetime;
	busy = true;
	release();
	index = elapsed = draws.length = 0;
	position.dataset.frame = '0';
	position.textContent = '0 / 0';
	seek.valueAsNumber = 1;
	controls();
	show('Preparing scene…');
	try {
		const module = await glue;
		// A page may leave and return from the history cache while Rust is
		// opening the adapter. The previous owner must finish its cleanup
		// before this canvas can be configured for the next view.
		if (mounting) await mounting.catch(() => undefined);
		if (signal.aborted) return;
		if (input instanceof File) {
			if (input.size > maxRecordingBytes) throw new Error('Recording exceeds 64 MiB');
			const take = await input.text();
			if (signal.aborted) return;
			recording = recordingFromJson(take);
			scene.value = '';
		} else {
			recording = input ?? referenceRecording(scene.value as keyof typeof scenes, module.terrainSamples);
		}
		if (benchmark) {
			const requested = input instanceof File && params.has('end') ? Number(params.get('end')) : undefined;
			const range = comparisonWindow(recording.frames.length, requested);
			warmup = range.warmup;
			if (range.end < recording.frames.length) {
				recording.frames.length = range.end;
				if (recording.avatars !== undefined && recording.avatars >= range.end) delete recording.avatars;
			}
			if (input instanceof File && (!module.PitRenderer.prototype?.restoreCamera ||
				!module.PitRenderer.prototype.setRecordedDisplay)) {
				throw new Error('A recorded session needs a renderer with camera and display restoration');
			}
		}
		soil = viewSoil(module, recording);
		resize(recording.size);
		seek.max = String(recording.frames.length);
		const style = renderStyle(params, recording.style);
		const film = recording.habitats && style.quality !== 'legacy';
		inspect.querySelector('optgroup')!.disabled = !film;
		if (!film) style.inspect = 0;
		quality.value = params.get('quality') ?? '';
		quality.options[0].textContent = recording.style ? 'As captured' : 'Device default';
		pinQuality = quality.value !== '';
		temporal.value = style.temporal;
		inspect.value = style.motion ? 'motion' : stages[style.inspect];
		const open = () => module.PitRenderer.mount(canvas, recording.habitats, recording.practice, recording.airfield,
			undefined, () => recording.compact || softwareAdapter(canvas.getContext('webgpu')?.getConfiguration?.()?.device),
			style.temporal, style.quality, style.inspect !== 0);
		const profile = params.get('profile') !== 'off';
		const prepare = () => avatarLoader(signal, () => view, module.prepareAvatars);
		// Overlap the download and import with device setup. Installation
		// still belongs to the recorded frame. A benchmark keeps mountMs
		// separate from model preparation on both sides of the comparison.
		if (!benchmark && recording.avatars !== undefined) install ??= prepare();
		if (benchmark) mountStart = performance.now();
		mounting = profile ? mountWithGpuTiming(open) : open();
		try {
			view = await mounting;
		} finally {
			// Configuration can succeed before a shader fails to compile.
			mounting = undefined;
			device = canvas.getContext('webgpu')?.getConfiguration()?.device;
			if (signal.aborted) release();
		}
		if (signal.aborted) return;
		if (benchmark) startup = { mountMs: performance.now() - mountStart };
		if (!device) throw new Error('This viewer needs WebGPU');
		resize(recording.size);
		applyStyle(view, style);
		device.addEventListener('uncapturederror', event => {
			if (event.target === device) fail(event.error.message);
		});
		const owned = device;
		void device.lost.then(loss => { if (owned === device) fail('Device lost. ' + loss.message); });
		if (profile) {
			profiler = profileGpuPasses(canvas, benchmark ? recording.frames.length : undefined);
			if (profiler) view.setPassListener?.(profiler.stage);
		}
		// Timestamp slots bound the offline benchmark. For ordinary
		// playback or devices without queries use the live queue gate,
		// leaving all sizing decisions to the recorded frame.
		if (!benchmark || !profiler?.snapshot().timestamps) {
			pacing = new FramePacing();
			pacing.canRender(device);
		}
		if (recording.avatars !== undefined) {
			install ??= prepare();
			if (recording.avatars === 0 && (!await install(view) || signal.aborted)) return;
		}
		// Hardware captures and built-in clips omit the software-specific
		// shader switch. Match the live view before the first pose sync.
		if (softwareAdapter(device) && !recording.frames[0].commands.some(([key]) => key === 'spareShaders')) {
			view.spareShaders?.();
		}
		show();
		busy = false;
		stopAt = Math.min(benchmark && params.has('paired') ? warmup : hold, recording.frames.length);
		if (stopAt === 1) { present(); controls(); }
		else play();
	} catch (error) { if (!signal.aborted) fail(error); }
}

// A reference view can be linked at a particular pose. Never encode
// details of an imported file in a URL.
function linkFrame(frame = 0) {
	if (benchmark) return;
	if (scene.value && frame) params.set('frame', String(frame));
	else params.delete('frame');
	updateUrl();
}
toggle.onclick = () => {
	linkFrame(playing ? index : 0);
	if (playing) pause();
	else play();
};
step.onclick = () => {
	stopAt = index + 1;
	linkFrame(stopAt);
	play();
};
seek.oninput = () => {
	pause();
	position.textContent = seek.value + ' / ' + recording.frames.length;
};
seek.onchange = () => {
	const to = seek.valueAsNumber;
	linkFrame(to);
	// Draw every intervening pose. Earlier camera, clothing and room
	// changes also affect motion history, depth and exposure.
	if (to < index) void load(recording, to);
	else if (to > index) {
		stopAt = to;
		play();
	}
};
restart.onclick = () => {
	linkFrame();
	void load(recording);
};
function updateUrl() {
	const url = new URL(location.href);
	url.search = params.toString();
	history.replaceState(null, '', url);
}

scene.onchange = () => {
	params.set('scene', scene.value);
	linkFrame();
	void load();
};
quality.onchange = temporal.onchange = inspect.onchange = event => {
	// Rebuild from frame zero so previous poses, probes and exposure agree
	// with the selected mode. A paused comparison stops on the same frame.
	if (quality.value) params.set('quality', quality.value);
	else params.delete('quality');
	if (event.target === temporal && temporal.value === 'off' && inspect.value === 'motion') {
		inspect.value = 'final';
	}
	if (quality.value === 'legacy' && inspect.value !== 'motion') inspect.value = 'final';
	if (inspect.value === 'motion' && temporal.value === 'off') temporal.value = 'native';
	params.set('temporal', temporal.value);
	params.delete('motion');
	params.set('inspect', inspect.value);
	updateUrl();
	// A seek plays every intervening frame. Keep the selected destination
	// even if the mode changes before playback catches up.
	void load(recording, stopAt || (playing ? 0 : index || 1));
};
file.onchange = () => {
	const take = file.files?.[0];
	if (take) {
		linkFrame();
		void load(take);
	}
	file.value = '';
};
async function readImage(source: View) {
	// Cold initialization can take longer than the short watchdog on
	// the actual copy and map operation. Only an export waits here.
	await device?.queue.onSubmittedWorkDone();
	if (source !== view) return;
	const data = await source.readback();
	if (source !== view) return;
	const header = new DataView(data.buffer, data.byteOffset, 8);
	const output = document.createElement('canvas');
	output.width = header.getUint32(0, true);
	output.height = header.getUint32(4, true);
	const ctx = output.getContext('2d')!;
	const image = ctx.createImageData(output.width, output.height);
	image.data.set(data.subarray(8));
	ctx.putImageData(image, 0, 0);
	return output;
}
save.onclick = async () => {
	const source = view!;
	busy = true;
	pause();
	try {
		const frame = index;
		const image = await readImage(source);
		image?.toBlob(blob => { if (blob && view === source) saveFile(blob, 'frame-' + frame + '.png'); });
	} catch (error) { if (view === source) show(String(error)); }
	finally { if (view === source) { busy = false; controls(); } }
};
Object.assign(window, { replay: {
	// Let a local sequence export transfer pixels directly. Hundreds of
	// individual browser downloads incur long delays on some platforms.
	png: benchmark ? async (frame: number) => {
		if (playing || busy || !view || !index || index !== frame) throw new Error('Frame is not ready');
		const image = await readImage(view);
		if (!image || index !== frame) throw new Error('Frame changed during export');
		return image.toDataURL();
	} : undefined,
	reference: benchmark ? () => JSON.stringify(recording) : undefined,
	// Confirm the controls accepted by each build at each block boundary.
	// Older builds normalise first-person yaw to a different full turn.
	lens: benchmark ? () => {
		const first = view!.view() === 'first';
		const [yaw, pitch, radius] = first ? [view!.aimYaw(), view!.aimPitch(), 0] : view!.cameraState();
		return [Number(first), Math.cos(yaw), Math.sin(yaw), pitch, radius];
	} : undefined,
	draws: benchmark ? () => draws : undefined,
	// Interleave the same sequence of presented inputs across independent
	// devices. Hold the next block until the previous timestamps have mapped.
	playTo: benchmark ? (end: number) => {
		if (playing || busy || !view || !Number.isSafeInteger(end) || end <= index || end > recording.frames.length) {
			throw new Error('Invalid comparison interval');
		}
		stopAt = end;
		play();
	} : undefined,
	graphics: () => {
		const profile = profiler?.snapshot();
		const frames = profile?.frames ?? [];
		return {
			...profile,
			software: softwareAdapter(device),
			startup,
			work: passCosts(benchmark ? frames.filter(f => f.id > warmup) : frames),
			...counters()
		};
	}
} });
const name = params.get('scene');
if (name && Object.hasOwn(scenes, name)) scene.value = name;
const frame = Number(params.get('frame'));
// Automated local imports use the same File input, without mounting a
// reference scene or putting local paths in a query string.
if (benchmark && params.has('capture')) {
	show('Preparing local recording…');
	controls();
} else void load(undefined, !benchmark && Number.isSafeInteger(frame) && frame > 0 ? frame : undefined);
