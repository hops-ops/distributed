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

async function model(name: string, signal: AbortSignal): Promise<Uint8Array> {
	const path = '/mobpit-renderer/vesper/' + name;
	const response = await fetch(path, { signal });
	if (!response.ok) throw new Error(`${path} returned HTTP ${response.status}`);
	return new Uint8Array(await response.arrayBuffer());
}

async function load(signal: AbortSignal, prepare?: PrepareAvatars): Promise<Library> {
	if (prepare) {
		try {
			const bytes = await model('vesper-v2.zst', signal);
			signal.throwIfAborted();
			return await prepare(bytes);
		} catch (error) {
			signal.throwIfAborted();
			console.warn('Vesper bundle unavailable. Loading the individual models.', error);
		}
	}
	const [kael, lyra] = await Promise.all([model('kael.glb', signal), model('lyra.glb', signal)]);
	return { install: target => target.setAvatars(kael, lyra), free() {} };
}

/** Reuse imported models on renderer recovery. The document owns the
 * library and each live renderer holds its own reference to the same data. */
export function avatarLoader(signal: AbortSignal, active: () => AvatarTarget | undefined, prepare?: PrepareAvatars) {
	// Overlap the first download and expansion with GPU initialization.
	// Installation below observes failures even if they precede mount.
	let models = signal.aborted ? undefined : load(signal, prepare);
	void models?.catch(() => {});
	const release = () => {
		void models?.then(library => library.free(), () => {});
		models = undefined;
	};
	signal.addEventListener('abort', release, { once: true });
	return async (view: AvatarTarget) => {
		if (signal.aborted) return false;
		const pending = models ??= load(signal, prepare);
		try {
			const library = await pending;
			// A remount can free this wasm object while the downloads are pending.
			if (signal.aborted || active() !== view || pending !== models) return false;
			library.install(view);
			return true;
		} catch (error) {
			if (!signal.aborted && active() === view && pending === models) {
				release();
				console.warn('Mob Pit could not load Vesper avatars. Keeping procedural players.', error);
			}
			return false;
		}
	};
}
