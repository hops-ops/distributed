import sizes from 'virtual:entry-sizes';
import { rendererWasm } from '$arena/mobpit/renderer-assets.ts';
import { BUNDLE_PATH } from '$arena/mobpit/avatars.ts';
import { PURES_WASM_URL } from '#mobpit';
import type { PitHost } from '$arena/mobpit/host.ts';

type Entry = NonNullable<PitHost['entry']>;
type Asset = keyof Entry;
type Downloads = Record<Asset, ArrayBuffer>;

const files = {
	renderer: { name: 'World renderer', url: rendererWasm },
	characters: { name: 'Characters & outfits', url: BUNDLE_PATH },
	simulation: { name: 'World simulation', url: PURES_WASM_URL }
};

// A single browser document spans the enhanced name form and the pit.
// Only onMount starts a transfer. SSR never retains a player's state.
export const transfer = $state({
	files: (Object.keys(files) as Asset[]).map(key => ({
		key, name: files[key].name, size: sizes[key], bytes: 0, done: false
	})),
	error: '', ready: false
});

let pending: Promise<Downloads> | undefined;

export function downloadEntry() {
	return pending ??= download();
}

async function download(): Promise<Downloads> {
	const controller = new AbortController();
	async function fetchFile(file: typeof transfer.files[number]) {
		try {
			const response = await fetch(files[file.key].url, { signal: controller.signal });
			if (!response.ok || !response.body) throw new Error('Missing file');
			const length = Number(response.headers.get('content-length'));
			if (length && !response.headers.has('content-encoding')) file.size = length;
			const stream = response.body.pipeThrough(new TransformStream<Uint8Array, Uint8Array>({
				transform(chunk, out) {
					file.bytes += chunk.byteLength;
					out.enqueue(chunk);
				}
			}));
			const buffer = await new Response(stream).arrayBuffer();
			if (!buffer.byteLength || (file.size && buffer.byteLength !== file.size)) throw new Error('Incomplete file');
			file.size = buffer.byteLength;
			file.done = true;
			return [file.key, buffer] as const;
		} catch (error) {
			if (!controller.signal.aborted) {
				transfer.error = 'Couldn’t download ' + file.name.toLowerCase() + '.';
				controller.abort();
			}
			throw error;
		}
	}
	const entries = await Promise.all(transfer.files.map(fetchFile));
	transfer.ready = true;
	return Object.fromEntries(entries) as Downloads;
}

export async function takeEntry(): Promise<Entry> {
	const entry = await downloadEntry();
	pending = undefined;
	return { ...entry, simulation: await WebAssembly.compile(entry.simulation) };
}
