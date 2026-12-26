// Compatibility for pre-wardrobe recordings. Live players have a
// server-confirmed look whose low bit selects the fitted frame.
export function avatarIndex(name: string): number {
	let hash = 2166136261;
	for (let i = 0; i < name.length; i++) hash = Math.imul(hash ^ name.charCodeAt(i), 16777619);
	return hash & 1;
}

/** Cache successful downloads for the document. Retry a failed pair on demand. */
type AvatarTarget = { setAvatars(kael: Uint8Array, lyra: Uint8Array): void };

async function model(name: string, signal: AbortSignal): Promise<Uint8Array> {
	const path = '/mobpit-renderer/vesper/' + name + '.glb';
	const response = await fetch(path, { signal });
	if (!response.ok) throw new Error(`${path} returned HTTP ${response.status}`);
	return new Uint8Array(await response.arrayBuffer());
}

export function avatarLoader(signal: AbortSignal, active: () => AvatarTarget | undefined) {
	let models: Promise<[Uint8Array, Uint8Array]> | undefined;
	return async (view: AvatarTarget) => {
		try {
			models ??= Promise.all([model('kael', signal), model('lyra', signal)]);
			const [kael, lyra] = await models;
			// A remount can free this wasm object while the downloads are pending.
			if (signal.aborted || active() !== view) return false;
			view.setAvatars(kael, lyra);
			return true;
		} catch (error) {
			if (!signal.aborted && active() === view) {
				models = undefined;
				console.warn('Mob Pit could not load Vesper avatars. Keeping procedural players.', error);
			}
			return false;
		}
	};
}
