import { loadWorkerModule, type WorkerModule } from './asset-worker.ts';

self.onmessage = async ({ data }: MessageEvent<WorkerModule>) => {
	try {
		const renderer = await loadWorkerModule(data);
		const value = renderer.carveGuardians();
		self.postMessage({ value }, { transfer: value.flat().map(stream => stream.buffer) });
	} catch (error) {
		self.postMessage({ error: String(error) });
	}
};
