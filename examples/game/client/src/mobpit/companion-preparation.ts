import { runAssetWorker, type MeshStreams, type WorkerModule } from './asset-worker.ts';

/** A crowd entering the room can ask for five close meshes in one
 * frame. Share one job per species in the renderer and limit live
 * WebAssembly heaps to one extra at a time. Retire it after transfer. */
export function companionBuilder(bindings: WorkerModule, signal: AbortSignal) {
	let previous = Promise.resolve();
	let unavailable = false;
	return (kind: number) => {
		const job = previous.then(async () => {
			if (unavailable || signal.aborted) return;
			try {
				const bounded = AbortSignal.any([signal, AbortSignal.timeout(5_000)]);
				return await runAssetWorker<MeshStreams>(
					new Worker(new URL('./companion-worker.ts', import.meta.url), { type: 'module' }),
					{ ...bindings, kind }, bounded
				);
			} catch {
				// Returning no streams enables the normal local builder for
				// this and subsequent requests, including blocked imports.
				unavailable = true;
				return undefined;
			}
		});
		previous = job.then(() => {});
		return job;
	};
}
