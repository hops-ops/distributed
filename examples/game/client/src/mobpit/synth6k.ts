/** Synth-6K v6.1.0 PBR bake for Mob Pit habitats.
 *
 * Presets decode once at load. The baker writes BC7, ASTC or RGBA8 maps that
 * match the renderer device, then releases compute scratch. WebGL2 / missing
 * WebGPU leaves the procedural materials untouched.
 */
import { runAssetWorker } from './asset-worker.ts';
import type { Atlas } from './synth6k-bake.ts';

export type Synth6kFormat = 'bc7' | 'astc' | 'rgba8' | 'fallback';

export type Synth6kTelemetry = {
	format: Synth6kFormat;
	side: number;
	enabled: boolean;
	uploaded: boolean;
	presetBytes: number;
	decodedVram: number;
	decodeMs: number;
	bakeMs: number;
	bakerCompression?: { bc7: boolean; astc: boolean };
	cached: boolean;
	reason?: string;
};

export type Synth6kTarget = {
	synth6kFormat(): string;
	setSynth6k(data: Uint8Array): void;
	setSynth6kEnabled(on: boolean): void;
	synth6kStats(): string;
};

let last: Synth6kTelemetry = fallbackTelemetry('waiting for materials');
let requested = true;
const changes = new EventTarget();

function publish(next: Synth6kTelemetry): Synth6kTelemetry {
	last = next;
	changes.dispatchEvent(new Event('change'));
	return next;
}

export function synth6kTelemetry(): Synth6kTelemetry {
	return last;
}

function fallbackTelemetry(reason: string): Synth6kTelemetry {
	return {
		format: 'fallback',
		side: 512,
		enabled: false,
		uploaded: false,
		presetBytes: 0,
		decodedVram: 0,
		decodeMs: 0,
		bakeMs: 0,
		cached: false,
		reason
	};
}

async function loadAtlas(format: string, signal: AbortSignal, allowSoftware: boolean): Promise<Atlas | { reason: string }> {
	try {
		return await runAssetWorker<Atlas | { reason: string }>(
			new Worker(new URL('./synth6k-worker.ts', import.meta.url), { type: 'module' }), { format, allowSoftware }, signal
		);
	} catch {
		// Some browsers expose WebGPU only on the page.
		signal.throwIfAborted();
		const { prepareAtlas } = await import('./synth6k-bake.ts');
		return prepareAtlas(format, signal, allowSoftware);
	}
}

let generation = 0;
export async function installSynth6k(
	view: Synth6kTarget,
	signal: AbortSignal,
	allowSoftware = false,
	bake = true
): Promise<Synth6kTelemetry> {
	if (signal.aborted) return last;
	const current = ++generation;
	if (!bake) return publish(fallbackTelemetry('Software adapter'));
	const started = performance.now();
	publish(fallbackTelemetry('baking'));
	if (typeof navigator === 'undefined' || !navigator.gpu) {
		return publish(fallbackTelemetry('WebGPU unavailable'));
	}
	try {
		signal.throwIfAborted();
		const result = await loadAtlas(view.synth6kFormat(), signal, allowSoftware);
		if (current !== generation || signal.aborted) return last;
		if ('reason' in result) {
			return publish(fallbackTelemetry(result.reason));
		}
		const { packed, format, presetBytes, bakeMs, cached } = result;
		// The worker transfers an owned copy. Keep user preferences out
		// of the shared cache and restore them before the first upload.
		new DataView(packed.buffer, packed.byteOffset, packed.byteLength).setUint32(16, Number(requested), true);
		view.setSynth6k(packed);
		const stats = JSON.parse(view.synth6kStats()) as { enabled?: boolean; uploaded?: boolean; side: number; vram: number };
		return publish({
			format, side: stats.side, presetBytes, bakeMs, cached,
			bakerCompression: result.bakerCompression,
			enabled: Boolean(stats.enabled),
			uploaded: Boolean(stats.uploaded),
			decodedVram: stats.vram,
			decodeMs: Math.round((performance.now() - started) * 10) / 10
		});
	} catch (error) {
		if (current === generation && !signal.aborted) {
			return publish(fallbackTelemetry(error instanceof Error ? error.message : String(error)));
		}
	}
	return last;
}

export function bindSynth6kControls(
	panel: HTMLElement,
	current: () => Synth6kTarget | undefined,
	signal: AbortSignal
): void {
	const toggle = panel.querySelector<HTMLInputElement>('[name=synth6k]');
	const status = panel.querySelector<HTMLElement>('#habitat-synth6k-status');
	if (!toggle || !status) return;
	const paint = () => {
		const t = last;
		status.textContent = t.format === 'fallback'
			? (t.reason === 'baking' ? 'Preparing surface textures…' : 'Procedural surfaces · ' + t.reason)
			: `${t.format} · ${(t.presetBytes / 1024).toFixed(1)} KiB presets · ${(t.decodedVram / 1048576).toFixed(2)} MiB VRAM · ${t.decodeMs} ms`;
		toggle.checked = t.enabled;
		toggle.disabled = !t.uploaded;
	};
	paint();
	changes.addEventListener('change', paint, { signal });
	toggle.addEventListener('input', () => {
		const view = current();
		if (!view || !last.uploaded) return paint();
		view.setSynth6kEnabled(toggle.checked);
		requested = toggle.checked;
		publish({ ...last, enabled: requested });
	}, { signal });
}
