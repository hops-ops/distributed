/** Image-derived world surfaces use the same worker and local decode policy
 * as houses. They do not own geometry, camera control or the masonry menu. */
import { generateRegion, type RegionMaterial } from './concept.ts';
import './region-controls.css';

export type RegionRenderer = {
	setRegion(pack: Uint8Array, strength: number): void;
	setRegionStrength(strength: number): void;
};

const roles = ['Stone', 'Soil', 'Timber', 'Leaves', 'Accent'];
type Evidence = {
	colors: [number, number, number][];
	crops: [number, number, number, number][];
	layers: number;
};

function evidence({ metadata, preview }: RegionMaterial): Evidence {
	const data = JSON.parse(metadata) as Evidence;
	const { width, height, rgb } = preview;
	if (!Number.isInteger(width) || !Number.isInteger(height) ||
		Math.min(width, height) < 16 || Math.max(width, height) > 512 || rgb.length !== width * height * 3 ||
		data.layers !== 12 || data.colors.length !== roles.length || data.crops.length !== roles.length ||
		data.colors.some(c => c.length !== 3 || c.some(n => !Number.isInteger(n) || n < 0 || n > 255)) ||
		data.crops.some(c => c.length !== 4 || c.some(n => !Number.isInteger(n) || n < 0) ||
			c[2] === 0 || c[3] === 0 || c[0] + c[2] > width || c[1] + c[3] > height)) {
		throw new Error('Incomplete landscape survey.');
	}
	return data;
}

function proof(canvas: HTMLCanvasElement, source: RegionMaterial, sample: number, data: Evidence) {
	const ctx = canvas.getContext('2d');
	if (!ctx) return;
	const { width, height, rgb } = source.preview;
	const image = ctx.createImageData(width, height);
	for (let i = 0, j = 0; i < rgb.length; i += 3, j += 4) {
		image.data[j] = rgb[i];
		image.data[j + 1] = rgb[i + 1];
		image.data[j + 2] = rgb[i + 2];
		image.data[j + 3] = 255;
	}
	canvas.width = width;
	canvas.height = height;
	ctx.putImageData(image, 0, 0);
	const [x, y, w, h] = data.crops[sample];
	const line = Math.max(0.45, Math.max(width, height) / 175);
	for (const [ink, weight] of [['#102328', 3], ['#fff1c2', 1]] as const) {
		ctx.strokeStyle = ink;
		ctx.lineWidth = line * weight;
		ctx.strokeRect(x + line, y + line, Math.max(1, w - line * 2), Math.max(1, h - line * 2));
	}
	canvas.setAttribute('aria-label', roles[sample] + ' sample from the landscape reference');
}

export function regionControls(root: HTMLElement, signal: AbortSignal) {
	root.innerHTML = `
		<span class="habitat-note">Choose a landscape or painting. Local samples shape terrain, buildings and plants across rooms. Your image stays here.</span>
		<input type="file" name="region" aria-label="Choose a landscape image" accept="image/jpeg,image/png">
		<output class="region-status" role="status"></output>
		<button type="button" class="region-cancel" hidden>Cancel import</button>
		<div class="region-studio" hidden>
			<div class="concept-source"><span class="concept-filename"></span><span class="region-count"></span></div>
			<figure class="concept-preview"><canvas role="img"></canvas></figure>
			<div role="group" aria-label="Show sampled area" class="region-samples"></div>
			<label class="region-mix">Blend with world <output></output>
				<input name="region-strength" type="range" min="0" max="100" value="82" aria-label="Landscape material strength">
			</label>
			<div class="concept-actions">
				<button type="button" class="region-compare" aria-pressed="false">Show original</button>
				<button type="button" class="region-clear">Remove image</button>
			</div>
			<span class="habitat-note">Session only. A chosen masonry finish or house facade keeps its own stone.</span>
		</div>`;
	const select = <T extends HTMLElement>(s: string) => root.querySelector<T>(s)!;
	const input = select<HTMLInputElement>('[name=region]');
	const report = select<HTMLOutputElement>('.region-status');
	const cancel = select<HTMLButtonElement>('.region-cancel');
	const studio = select<HTMLElement>('.region-studio');
	const mix = select<HTMLInputElement>('[name=region-strength]');
	const amount = select<HTMLOutputElement>('.region-mix output');
	const samples = select<HTMLElement>('.region-samples');
	const canvas = select<HTMLCanvasElement>('canvas');
	const original = select<HTMLButtonElement>('.region-compare');
	let renderer: RegionRenderer | undefined;
	let active: { source: RegionMaterial; data: Evidence } | undefined;
	let job: AbortController | undefined;
	let compare = false;
	function sample(index: number) {
		if (!active) return;
		proof(canvas, active.source, index, active.data);
		for (const [i, button] of buttons.entries()) button.setAttribute('aria-pressed', String(i === index));
	}
	const buttons = roles.map((name, i) => {
		const button = document.createElement('button');
		button.type = 'button';
		button.setAttribute('aria-label', 'Show ' + name.toLowerCase() + ' sample');
		button.append(document.createElement('i'), name);
		button.onclick = () => sample(i);
		samples.append(button);
		return button;
	});
	const strength = () => compare ? 0 : mix.valueAsNumber / 100;
	function adjust() {
		amount.value = compare ? 'Original' : mix.value + '%';
		original.textContent = compare ? 'Show changes' : 'Show original';
		original.setAttribute('aria-pressed', String(compare));
		renderer?.setRegionStrength(strength());
	}
	original.onclick = () => { compare = !compare; adjust(); };
	mix.oninput = () => { compare = false; adjust(); };
	function stop() {
		job?.abort();
		job = undefined;
		cancel.hidden = true;
		input.value = '';
		report.value = '';
	}
	function clear() {
		stop();
		if (active) renderer?.setRegion(new Uint8Array(), 0);
		active = undefined;
		compare = false;
		mix.value = mix.defaultValue;
		canvas.width = canvas.height = 0;
		studio.hidden = true;
	}
	cancel.onclick = stop;
	select<HTMLButtonElement>('.region-clear').onclick = clear;
	input.onchange = async () => {
		const file = input.files?.[0];
		if (!file) return;
		stop();
		const pending = new AbortController();
		job = pending;
		cancel.hidden = false;
		report.value = 'Sampling colors and baking materials…';
		try {
			const source = await generateRegion(file, pending.signal);
			if (job !== pending) return;
			const data = evidence(source);
			// On validation or upload failure retain the previous selection.
			renderer?.setRegion(source.packed, mix.valueAsNumber / 100);
			active = { source, data };
			compare = false;
			studio.hidden = false;
			select('.concept-filename').textContent = file.name;
			select('.region-count').textContent = data.layers + ' materials';
			data.colors.forEach((rgb, i) => {
				(buttons[i].firstElementChild as HTMLElement).style.backgroundColor = 'rgb(' + rgb.join(',') + ')';
				buttons[i].title = roles[i] + ' · #' + rgb.map(n => n.toString(16).padStart(2, '0')).join('');
			});
			sample(1);
			adjust();
			report.value = '';
		} catch (error) {
			if (job === pending) report.value = error instanceof Error ? error.message : String(error);
		} finally {
			if (job === pending) {
				cancel.hidden = true;
				job = undefined;
			}
		}
	};
	signal.addEventListener('abort', stop, { once: true });
	return {
		attach(view: RegionRenderer) {
			renderer = view;
			if (active) view.setRegion(active.source.packed, strength());
		},
		detach() { renderer = undefined; },
		clear
	};
}
