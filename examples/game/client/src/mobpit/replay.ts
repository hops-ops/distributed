/// <reference types="@webgpu/types" />
import { rendererScript, rendererWasm } from './renderer-assets.ts';
import { passCosts, saveFile } from './render-inspector.ts';
import { comparisonWindow, maxRecordingBytes, presentationDelay, recordingFromJson, mirrorsSoil, needsRecordedTransport, type RenderRecording } from './render-recording.ts';
import { denoiseOverride, filmName, renderStyle, stages, tierNames } from './render-quality.ts';
import { scenes, referenceRecording } from './replay-scenes.ts';
import { ReplayOutput, type Bindings, type ReplayStats } from './replay-output.ts';
import { replayBridge } from './replay-bridge.ts';

const el = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
let canvas = el<HTMLCanvasElement>('stage');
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
type Bridge = ReturnType<typeof replayBridge>;
let view: ReplayOutput | Bridge | undefined;
let output: ReplayOutput | Bridge | undefined;
let mounting: Promise<void> | undefined;
let stats: ReplayStats | undefined;
let generation = 0;
let drawing: Promise<void> | undefined;
let settling = false;
let recording: RenderRecording;
let index = 0;
let busy = false;
let playing = false;
let raf = 0;
let started = 0;
let elapsed = 0;
let stopAt = 0;

function show(text = '') {
	status.toggleAttribute('data-loading', busy && text.startsWith('Preparing'));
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
	generation++;
	drawing = undefined;
	settling = false;
	pause();
	view?.close();
	view = undefined;
	stats = undefined;
}

function fail(error: unknown) {
	release();
	show(String(error));
	busy = false;
	controls();
}

function showCounters(costs: ReturnType<typeof passCosts>, snapshot: ReplayStats) {
	const { surface, film, temporal, lights, visibility } = snapshot;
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
	const profile = view instanceof ReplayOutput ? view.snapshot(!el('counters').hidden) : stats;
	if (!profile) return;
	const frames = profile?.frames ?? [];
	const costs = passCosts(benchmark ? frames.filter(f => f.id > warmup) : frames);
	el('draws').textContent = costs.samples ? costs.draws.toLocaleString() : '—';
	el('tris').textContent = costs.triangles?.toLocaleString() ?? (costs.samples ? 'Unavailable' : '—');
	el('time').textContent = costs.ms === undefined ? 'Unavailable' : costs.ms.toFixed(2) + ' ms';
	const resources = profile?.resources;
	el('memory').textContent = !resources ? '—' :
		((resources.bufferBytes + resources.textureBytes) / 1048576).toFixed(1) + ' MiB';
	el('writes').textContent = !resources ? '—' : (costs.bytesPerFrame / 1024).toFixed(0) + ' KiB';
	el('resolution').textContent = profile.width + ' × ' + profile.height;
	if (!el('counters').hidden) return showCounters(costs, profile);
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

// The clock and controls stay on the page. Post at most one outstanding
// draw, even when a cold GPU takes several seconds to accept the first one.
function submitted() {
	elapsed += presentationDelay(recording.frames[index + 1]);
	position.dataset.frame = String(++index);
	seek.valueAsNumber = index;
	position.textContent = index + ' / ' + recording.frames.length;
	if (index === 1) {
		show();
		busy = false;
		controls();
	}
	if (index === recording.frames.length || index === stopAt) pause();
	if (!playing || index === 1 || index % 15 === 0) refresh();
}

function refresh() {
	const target = view;
	if (!target) return;
	const current = generation;
	if (target instanceof ReplayOutput) {
		report();
		if (!playing) void target.settled().then(() => {
			if (current === generation && !playing) report();
		}, () => {});
		return;
	}
	const settle = !playing;
	if (settle) settling = true;
	void target.stats(settle).then(next => {
		if (generation !== current) return;
		if (settle) settling = false;
		stats = next;
		report();
	}).catch(error => { if (current === generation) fail(error); });
}

function tick(now: number) {
	if (!playing || drawing || !view) return;
	try {
		const seeking = !benchmark && stopAt > 0;
		for (let i = 0; i < (seeking ? 2 : 1) && playing; i++) {
			if (!seeking && now - started < elapsed) break;
			const target = view;
			const frame = recording.frames[index];
			const wardrobe = index > 0 && recording.avatars === index;
			if (target instanceof ReplayOutput && !target.canDraw()) break;
			if (frame.size) resize(frame.size);
			if (target instanceof ReplayOutput && !wardrobe) {
				target.draw(frame);
				submitted();
				continue;
			}
			// The wardrobe belongs to this exact pose, even if loading it
			// takes longer than the recorded delay.
			const current = generation;
			const draw = target instanceof ReplayOutput ? target.wardrobe().then(installed => {
				if (!installed || current !== generation) return false;
				target.draw(frame);
				return true;
			}) : target.draw(frame, wardrobe);
			drawing = draw.then(drawn => {
				if (generation !== current) return;
				drawing = undefined;
				if (wardrobe || !index) started = performance.now() - elapsed;
				if (drawn) submitted();
				if (playing) raf = requestAnimationFrame(tick);
				else controls();
			}).catch(error => { if (generation === current) fail(error); });
			return;
		}
		if (playing) raf = requestAnimationFrame(tick);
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
function replaceCanvas() {
	// A transferred HTML canvas cannot be transferred a second time.
	const fresh = canvas.cloneNode(false) as HTMLCanvasElement;
	canvas.replaceWith(fresh);
	canvas = fresh;
}

async function createOutput(module: Bindings, signal: AbortSignal) {
	if (!benchmark && typeof Worker !== 'undefined' && module.rendererModule &&
		typeof canvas.transferControlToOffscreen === 'function' && typeof OffscreenCanvas !== 'undefined') {
		let bridge: Bridge | undefined;
		try {
			bridge = replayBridge(signal, fail);
			const offscreen = canvas.transferControlToOffscreen();
			await bridge.init(offscreen, {
				gluePath: new URL(rendererScript, location.origin).href, module: module.rendererModule()
			});
			return bridge;
		} catch (error) {
			bridge?.stop(error);
			signal.throwIfAborted();
			replaceCanvas();
			console.warn('Replay worker unavailable. Using the page renderer.', error);
		}
	}
	return new ReplayOutput(canvas, module, signal, fail);
}
window.addEventListener('pagehide', () => {
	lifetime.abort();
	release();
	if (!(output instanceof ReplayOutput)) replaceCanvas();
	output = undefined;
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
	index = elapsed = 0;
	const current = generation;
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
		if (signal.aborted || generation !== current) return;
		if (input instanceof File) {
			if (input.size > maxRecordingBytes) throw new Error('Recording exceeds 64 MiB');
			const take = await input.text();
			if (signal.aborted || generation !== current) return;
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
		resize(recording.size);
		seek.max = String(recording.frames.length);
		const style = renderStyle(params, recording.style);
		const film = recording.habitats && style.quality !== 'legacy';
		inspect.querySelector('optgroup')!.disabled = !film;
		if (!film) style.inspect = 0;
		quality.value = params.get('quality') ?? '';
		quality.options[0].textContent = recording.style ? 'As captured' : 'Device default';
		temporal.value = style.temporal;
		inspect.value = style.motion ? 'motion' : stages[style.inspect];
		mounting = (async () => {
			if (output && !(output instanceof ReplayOutput) && output.stopped) {
				replaceCanvas();
				output = undefined;
			}
			const target = output ?? await createOutput(module, signal);
			if (signal.aborted || generation !== current) return;
			output = view = target;
			canvas.dataset.renderer = target instanceof ReplayOutput ? 'page' : 'worker';
			await target.open({
				habitats: recording.habitats, practice: recording.practice, airfield: recording.airfield,
				compact: recording.compact, avatars: recording.avatars, size: recording.size,
				profile: params.get('profile') !== 'off', style, pinQuality: quality.value !== '',
				prepareTransport: needsRecordedTransport(recording, quality.value !== ''),
				denoise: denoiseOverride(params.get('denoise')),
				benchmarkFrames: benchmark ? recording.frames.length : undefined,
				mirrorMesh: mirrorsSoil(recording),
				spare: !recording.frames[0].commands.some(([key]) => key === 'spareShaders')
			});
		})();
		try { await mounting; } finally { mounting = undefined; }
		if (signal.aborted || generation !== current) return;
		show('Preparing first frame…');
		stopAt = Math.min(benchmark && params.has('paired') ? warmup : hold, recording.frames.length);
		play();
	} catch (error) { if (!signal.aborted && generation === current) fail(error); }
}

// A reference view can be linked at a particular pose. Never encode
// details of an imported file in a URL.
function linkFrame(frame = 0) {
	if (benchmark) return;
	if (scene.value && frame) params.set('frame', String(frame));
	else params.delete('frame');
	updateUrl();
}
toggle.onclick = async () => {
	if (!playing) {
		linkFrame();
		play();
		return;
	}
	const current = generation;
	pause();
	// A submitted worker frame can finish after the pause click. Keep
	// the link in sync with the pose that is actually held on screen.
	if (drawing) await drawing;
	else refresh();
	if (generation === current && !playing) linkFrame(index);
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
	if (to < index || (drawing && to === index)) void load(recording, to);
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
async function readImage(source: ReplayOutput | Bridge) {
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
	const current = generation;
	busy = true;
	pause();
	try {
		// A click can arrive during a worker submission. Name the exported
		// pixels after the frame that actually finished.
		await drawing;
		if (generation !== current) return;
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
		const renderer = (view as ReplayOutput).view!;
		const first = renderer.view() === 'first';
		const [yaw, pitch, radius] = first ? [renderer.aimYaw(), renderer.aimPitch(), 0] : renderer.cameraState();
		return [Number(first), Math.cos(yaw), Math.sin(yaw), pitch, radius];
	} : undefined,
	draws: benchmark ? () => (view as ReplayOutput | undefined)?.draws ?? [] : undefined,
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
		const profile = view instanceof ReplayOutput ? view.snapshot() : stats;
		const frames = profile?.frames ?? [];
		return {
			...profile,
			inFlight: settling ? 1 : profile?.inFlight ?? 0,
			work: passCosts(benchmark ? frames.filter(f => f.id > warmup) : frames)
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
