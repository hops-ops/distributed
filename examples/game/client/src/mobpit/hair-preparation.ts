import { runAssetWorker, type HairMeshes, type HairSeed, type WorkerModule } from './asset-worker.ts';

/** Grow hair for the figures that come close, one head after another: a whole
 * crowd may need it at once, and each worker has a WebAssembly heap of its own. */
export function hairGrower(bindings: WorkerModule, signal: AbortSignal) {
	let previous = Promise.resolve();
	return (seed: HairSeed): Promise<HairMeshes | undefined> => {
		const job = previous.then(async () => {
			if (signal.aborted) return;
			try {
				return await runAssetWorker<HairMeshes>(
					new Worker(new URL('./hair-worker.ts', import.meta.url), { type: 'module' }),
					{ ...bindings, seed }, AbortSignal.any([signal, AbortSignal.timeout(20_000)])
				);
			} catch {
				// Without a reply the renderer grows this one itself.
				return undefined;
			}
		});
		previous = job.then(() => {});
		return job;
	};
}
