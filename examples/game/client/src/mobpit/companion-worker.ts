import { loadWorkerModule, type WorkerModule } from './asset-worker.ts';

self.onmessage = async ({ data }: MessageEvent<WorkerModule & { kind: number }>) => {
	try {
		const renderer = await loadWorkerModule(data);
		const value = renderer.buildCompanion(data.kind);
		self.postMessage({ value }, { transfer: value.map(stream => stream.buffer) });
	} catch (error) {
		self.postMessage({ error: String(error) });
	}
};
