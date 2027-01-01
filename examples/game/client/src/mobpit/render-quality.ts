import type { GpuFrameSample, GpuPassProfiler } from '@hops-ops/distributed/game';

export const tierNames = ['low', 'medium', 'high', 'ultra'] as const;
export const qualityLevels = ['auto', ...tierNames] as const;
/** The controller's screen tier can be zero for a shot without tiered film. */
export function filmName(film: ArrayLike<number>) {
	if (!film[7]) return 'off';
	if (film[14]) return 'basic';
	return film[17] ? 'legacy' : tierNames[film[3]];
}

export const stages = ['final', 'depth', 'normals', 'indirect', 'reflection', 'air', 'probes',
	'obscurance', 'bloom', 'exposure', 'radiance'] as const;
const temporalModes = ['off', 'native', 'upscale'] as const;

export type RenderStyle = {
	quality: 'legacy' | 'auto' | typeof tierNames[number];
	temporal: typeof temporalModes[number];
	inspect: number;
	motion: boolean;
	effects: number;
};

export function validStyle(style: RenderStyle): boolean {
	return !!style && ['legacy', 'auto', ...tierNames].includes(style.quality) &&
		temporalModes.includes(style.temporal) && typeof style.motion === 'boolean' &&
		Number.isInteger(style.inspect) && style.inspect >= 0 && style.inspect < stages.length &&
		Number.isInteger(style.effects) && style.effects >= 0 && style.effects < 8;
}

export function renderStyle(query: URLSearchParams, base?: RenderStyle): RenderStyle {
	const quality = query.get('quality') ?? base?.quality ?? 'auto';
	const stage = query.get('inspect');
	const motion = stage === 'motion' || query.get('motion') === '1' ||
		(!stage && !query.has('motion') && !!base?.motion);
	const requested = query.get('temporal') ?? base?.temporal ?? 'off';
	// A motion image needs the velocity attachment. Retain the upscaler
	// when switching to motion inspection on a captured upscaled view.
	const temporal = motion && requested === 'off' ? 'native' : requested;
	let effects = base?.effects ?? 7;
	for (const [key, bit] of [['indirect', 1], ['reflections', 2], ['volumetrics', 4]] as const) {
		if (query.has(key)) effects = query.get(key) === '0' ? effects & ~bit : effects | bit;
	}
	const result = {
		quality, temporal, motion, effects,
		inspect: motion ? 0 : stage ? stages.findIndex(s => s === stage) : base?.inspect ?? 0
	} as RenderStyle;
	if (!validStyle(result)) throw new Error('Unknown quality, temporal mode or inspection view');
	return result;
}

/** A shared game URL can have unrelated or stale query values. Keep the
 * live game available. The offline player and benchmark are strict so a
 * misspelled experiment cannot silently use the wrong settings. */
export function liveRenderStyle(query: URLSearchParams, saved?: string | null): RenderStyle {
	const controls = new URLSearchParams(query);
	for (const [key, allowed] of [
		['quality', ['legacy', 'auto', ...tierNames]],
		['temporal', temporalModes], ['inspect', ['motion', ...stages]]
	] as const) {
		const value = controls.get(key);
		if (value !== null && !allowed.some(option => option === value)) controls.delete(key);
	}
	// A link can temporarily override the device preference. Developer-only
	// modes and replay overrides never become the default for live play.
	if (!controls.has('quality') && saved && qualityLevels.some(level => level === saved)) {
		controls.set('quality', saved);
	}
	return renderStyle(controls);
}

/** Only the live Habitats view negotiates sampling with the acquired GPU.
 * Leave explicit comparisons and the replay format device-independent. */
export function liveSampling(query: URLSearchParams, style: RenderStyle, habitats: boolean) {
	if (!habitats || style.quality === 'legacy' || style.quality === 'low' || style.motion ||
		temporalModes.some(mode => mode === query.get('temporal'))) return style.temporal;
	return 'auto';
}

export function initialTier(style: RenderStyle, software = false) {
	if (style.quality === 'legacy') return undefined;
	return style.quality === 'auto' ? (software ? 0 : 2) : tierNames.indexOf(style.quality);
}

/** A diagnostic URL can force filtered rays, raw rays or neither.
 * In live play the screen budget and frame pacer can both shed this work. */
export function denoiseOverride(value: string | null) {
	if (value === null) return;
	if (value === 'off') return 0;
	if (value === 'on') return 1;
	if (value === 'raw') return 2;
	throw new Error('Unknown denoise mode');
}

export function liveDenoising(override: number | undefined, screenTier: number,
	software: boolean, constrained: boolean) {
	return override ?? Number(screenTier >= 2 && !software && !constrained);
}

export type QualityView = {
	inspectFilm?(inspect: number, effects: number): void;
	setMotionDebug?(enabled: boolean): void;
	prepareQuality?(tier: number): Promise<void> | undefined;
	setQuality?(tier: number): void;
	setDenoising?(mode: number): void;
	filmStats?(): Uint32Array;
	observeQuality?(at: number, sample: Float32Array): boolean;
};

export function applyStyle(view: QualityView, style: RenderStyle) {
	view.inspectFilm?.(style.inspect, style.effects);
	if (style.motion) view.setMotionDebug?.(true);
}

/** Each timed frame covers the union of timestamp windows. Group estimates
 * by work the Rust view can reduce independently. */
export function costsForBudget(frame: GpuFrameSample) {
	if (frame.passMs === undefined) return [];
	let shadow = 0, light = 0, screen = 0, scene = 0;
	for (const pass of frame.passes) {
		const ms = pass.coveredMs ?? pass.ms ?? 0;
		if (/shadow depth|shadow map/i.test(pass.name)) shadow += ms;
		else if (/local light cluster/i.test(pass.name)) light += ms;
		else if (pass.name === 'World / scene') scene += ms;
		else if (/^(Rays|Surface|Depth hierarchy|Indirect|Reflection|Atmosphere|Reconstruct|Temporal|Bloom|Obscurance|Exposure|Develop)\b/.test(pass.name)) screen += ms;
	}
	return [frame.passMs, shadow, light, screen, scene];
}

/** Reuse the frame pacer's completions. No extra queue fences or synchronous
 * readbacks. Queue completions can belong to an old device after remount. */
export class QualitySamples {
	private pending = new Map<number, [number, boolean]>();
	private blocked = false;
	private phase: 'fresh' | 'visible' | 'suspended' = 'fresh';
	private lastId = 0;
	// Two hardware frames can finish between animation callbacks. Preserve
	// each observation, including which submission waited for a queue slot.
	private ready: [number, number, number, boolean][] = [];

	reset() {
		if (this.phase === 'visible') this.phase = 'suspended';
		this.pending.clear();
		this.blocked = false;
		this.ready.length = 0;
		this.lastId = 0;
	}

	defer() { this.blocked = true; }

	submit(at: number, cpu: number) {
		this.pending.set(at, [cpu, this.blocked]);
		this.blocked = false;
	}

	complete(at: number, elapsed: number) {
		const sample = this.pending.get(at);
		this.pending.delete(at);
		if (sample) this.ready.push([at, sample[0], elapsed, sample[1]]);
	}

	/** The last complete pass sample can trail the queue fence by a frame.
	 * Never count the same measurement twice when readback slots are busy. */
	apply(view: QualityView, profiler?: GpuPassProfiler) {
		if (!this.ready.length) return;
		if (!view.observeQuality) {
			this.ready.length = 0;
			return;
		}
		if (this.ready.length > 1) this.ready.sort((a, b) => a[0] - b[0]);
		const frame = profiler?.snapshot().frames.at(-1);
		if (this.phase === 'suspended') {
			// Clear the Rust pressure window once on resumption. A short
			// wardrobe visit can be shorter than its idle timeout. Never
			// invoke a detached renderer from a visibilitychange listener.
			view.observeQuality(this.ready[0][0], new Float32Array());
			this.lastId = frame?.id ?? 0;
		}
		this.phase = 'visible';
		const costs = frame && frame.id > this.lastId ? costsForBudget(frame) : [];
		if (frame) this.lastId = frame.id;
		let changed = false;
		for (let i = 0; i < this.ready.length; i++) {
			const [at, cpu, queue, deferred] = this.ready[i];
			const timing = i === this.ready.length - 1 ? costs : [];
			if (view.observeQuality(at, new Float32Array([cpu, queue, Number(deferred), ...timing]))) changed = true;
		}
		this.ready.length = 0;
		if (changed) return view.filmStats?.().slice(0, 4);
	}
}
