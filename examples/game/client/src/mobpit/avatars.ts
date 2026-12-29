import { runAssetWorker } from './asset-worker.ts';

// Compatibility for pre-wardrobe recordings. Live players have a
// server-confirmed look whose low bit selects the fitted frame.
export function avatarIndex(name: string): number {
	let hash = 2166136261;
	for (let i = 0; i < name.length; i++) hash = Math.imul(hash ^ name.charCodeAt(i), 16777619);
	return hash & 1;
}

type AvatarTarget = { setAvatars(kael: Uint8Array, lyra: Uint8Array): void };
type Library = { install(target: AvatarTarget): void; free(): void };
export type PrepareAvatars = (bytes: Uint8Array) => Promise<Library>;

export type AvatarBindings = {
	prepareAvatars?: PrepareAvatars;
	rendererModule?(): WebAssembly.Module;
	prepareExpandedAvatars?: PrepareAvatars;
};

export function avatarPreparation(glue: AvatarBindings, gluePath: string, signal: AbortSignal): PrepareAvatars | undefined {
	const { prepareAvatars, prepareExpandedAvatars, rendererModule } = glue;
	if (!prepareExpandedAvatars || !rendererModule || !prepareAvatars || typeof Worker === 'undefined') {
		return prepareAvatars;
	}
	return async bytes => {
		let expanded: Uint8Array;
		try {
			const request = { gluePath, module: rendererModule(), bytes };
			expanded = await runAssetWorker<Uint8Array>(
				new Worker(new URL('./avatar-worker.ts', import.meta.url), { type: 'module' }), request, signal
			);
		} catch {
			// A blocked worker or a browser unable to clone a Wasm module can
			// still open the same bundle in short slices on the page.
			signal.throwIfAborted();
			return prepareAvatars(bytes);
		}
		signal.throwIfAborted();
		return prepareExpandedAvatars(expanded);
	};
}

type Progress = (fraction?: number) => void;

export const AVATAR_BUNDLE = 'vesper-v2.zst';
const modelPath = (name: string) => '/mobpit-renderer/vesper/' + name;

// Overlap the wardrobe download with Wasm compilation. A static preload
// in either host would also fetch it for first-person solo practice.
export function preloadAvatars(): void {
	const preload = document.createElement('link');
	preload.rel = 'preload';
	preload.as = 'fetch';
	preload.crossOrigin = 'anonymous';
	preload.href = modelPath(AVATAR_BUNDLE);
	document.head.append(preload);
}

async function model(name: string, signal: AbortSignal, progress?: Progress): Promise<Uint8Array> {
	const path = modelPath(name);
	const response = await fetch(path, { signal });
	if (!response.ok) throw new Error(`${path} returned HTTP ${response.status}`);
	// Content-Length only describes the bytes we read on an unencoded response.
	const size = Number(response.headers.get('content-length'));
	if (progress && response.body && size > 0 && !response.headers.has('content-encoding')) {
		let received = 0;
		const stream = response.body.pipeThrough(new TransformStream<Uint8Array, Uint8Array>({
			transform(chunk, controller) {
				received += chunk.byteLength;
				if (received < size) progress(received / size);
				controller.enqueue(chunk);
			}
		}));
		return new Uint8Array(await new Response(stream).arrayBuffer());
	}
	return new Uint8Array(await response.arrayBuffer());
}

async function load(signal: AbortSignal, prepare?: PrepareAvatars, progress?: Progress): Promise<Library> {
	if (prepare) {
		try {
			const bytes = await model(AVATAR_BUNDLE, signal, progress);
			signal.throwIfAborted();
			progress?.(1);
			return await prepare(bytes);
		} catch (error) {
			signal.throwIfAborted();
			progress?.();
			console.warn('Vesper bundle unavailable. Loading the individual models.', error);
		}
	}
	const [kael, lyra] = await Promise.all([model('kael.glb', signal), model('lyra.glb', signal)]);
	return { install: target => target.setAvatars(kael, lyra), free() {} };
}

/** Reuse imported models on renderer recovery. The document owns the
 * library and each live renderer holds its own reference to the same data. */
export function avatarLoader(signal: AbortSignal, active: () => AvatarTarget | undefined, prepare?: PrepareAvatars, progress?: Progress) {
	// Overlap the first download and expansion with GPU initialization.
	// Installation below observes failures even if they precede mount.
	let models = signal.aborted ? undefined : load(signal, prepare, progress);
	void models?.catch(() => {});
	const release = () => {
		void models?.then(library => library.free(), () => {});
		models = undefined;
	};
	signal.addEventListener('abort', release, { once: true });
	return async (view: AvatarTarget) => {
		if (signal.aborted) return false;
		const pending = models ??= load(signal, prepare, progress);
		try {
			const library = await pending;
			// A remount can free this wasm object while the downloads are pending.
			if (signal.aborted || active() !== view || pending !== models) return false;
			library.install(view);
			return true;
		} catch (error) {
			if (signal.aborted || active() !== view || pending !== models) return false;
			release();
			throw error;
		}
	};
}
