import './cloud-controls.css';

export interface CloudRenderer {
	setClouds(formation: number): void;
	setCloudProfile(settings: Float32Array): void;
	cloudProfile(formation: number): Float32Array;
}

const key = 'cloudProfile';
const empty = new Float32Array();
const fields = [
	{ name: 'cloud-bearing', label: 'Bearing', min: 0, max: 360, step: 1, display: (v: number) => `${Math.round(v)}°` },
	{ name: 'cloud-spacing', label: 'Spacing', min: 180, max: 1800, step: 1, display: (v: number) => `${Math.round(v)} m` },
	{ name: 'cloud-density', label: 'Density', min: 0.1, max: 1.6, step: 0.01, display: (v: number) => `${v.toFixed(2)}×` },
	{ name: 'cloud-height', label: 'Height', min: 0.4, max: 1.6, step: 0.01, display: (v: number) => `${v.toFixed(2)}×` },
	{ name: 'cloud-wisps', label: 'High wisps', min: 0, max: 1, step: 0.01, display: (v: number) => `${Math.round(v * 100)}%` },
];

function valid(values: number[]) {
	return values.length === fields.length && values.every((v, i) => Number.isFinite(v) && v >= fields[i].min && v <= fields[i].max);
}

function fromUrl(params: URLSearchParams): number[] | undefined {
	const parts = params.get(key)?.split(',');
	if (!parts || parts.some(part => !part.trim())) return;
	const values = parts.map(Number);
	if (valid(values)) return values;
}

export function cloudControls(detail: HTMLDetailsElement, formation: HTMLSelectElement, params: URLSearchParams, signal: AbortSignal, remember: () => void) {
	detail.innerHTML = `
		<summary>Shape clouds <span class="cloud-custom" hidden>Custom</span></summary>
		<small class="cloud-hint">Choose a cloud formation to shape its local preview.</small>
		<div class="cloud-editor" hidden>
			<div class="cloud-fields"></div>
			<div class="cloud-actions"><small>Local sky only</small><button type="button">Reset shape</button></div>
		</div>`;
	const fieldset = detail.querySelector('.cloud-fields')!;
	const editor = detail.querySelector<HTMLElement>('.cloud-editor')!;
	const hint = detail.querySelector<HTMLElement>('.cloud-hint')!;
	const badge = detail.querySelector<HTMLElement>('.cloud-custom')!;
	const reset = detail.querySelector('button')!;
	const sliders = fields.map(field => {
		const label = document.createElement('label');
		const name = document.createElement('span');
		name.textContent = field.label;
		const output = document.createElement('output');
		output.setAttribute('aria-hidden', 'true');
		const input = document.createElement('input');
		input.type = 'range';
		input.name = field.name;
		input.min = String(field.min);
		input.max = String(field.max);
		input.step = String(field.step);
		input.setAttribute('aria-label', field.label);
		label.append(name, output, input);
		fieldset.append(label);
		return { input, output };
	});
	let family = formation.selectedIndex;
	let custom = family > 0 ? fromUrl(params) : undefined;
	let defaults: number[] | undefined;
	let renderer: CloudRenderer | undefined;
	detail.open = !!custom;

	function display() {
		badge.hidden = !custom;
		const values = custom ?? defaults;
		editor.hidden = family === 0 || !values;
		hint.hidden = !editor.hidden;
		hint.textContent = family === 0 ? 'Choose a cloud formation to shape its local preview.' : 'Cloud controls will be ready when the scene loads.';
		reset.disabled = !custom;
		if (!values) return;
		for (const [i, { input, output }] of sliders.entries()) {
			input.valueAsNumber = values[i];
			input.disabled = !renderer;
			const text = fields[i].display(values[i]);
			output.textContent = text;
			input.setAttribute('aria-valuetext', text);
		}
	}
	function apply() {
		if (!renderer) return;
		renderer.setClouds(family);
		renderer.setCloudProfile(custom ? Float32Array.from(custom) : empty);
	}
	for (const [i, { input }] of sliders.entries()) {
		input.addEventListener('input', () => {
			const values = custom ?? defaults;
			if (family === 0 || !values || !renderer) return;
			custom = [...values];
			custom[i] = input.valueAsNumber;
			apply();
			display();
		}, { signal });
	}
	reset.addEventListener('click', () => {
		custom = undefined;
		apply();
		display();
		remember();
	}, { signal });
	display();
	return {
		update(view: CloudRenderer | undefined) {
			const next = formation.selectedIndex;
			if (next === family && renderer === view) return;
			if (next !== family) {
				family = next;
				custom = undefined;
			}
			renderer = view;
			const values = renderer && family > 0 ? Array.from(renderer.cloudProfile(family)) : undefined;
			// Native f32 limits may round slightly beyond a decimal HTML limit.
			defaults = values?.length === fields.length && values.every(Number.isFinite)
				? values.map((v, i) => Math.min(fields[i].max, Math.max(fields[i].min, v))) : undefined;
			apply();
			display();
		},
		write(params: URLSearchParams) {
			if (custom && family > 0) params.set(key, custom.join(','));
			else params.delete(key);
		}
	};
}
