import { loadWorkerModule, type WorkerModule } from './asset-worker.ts';

self.onmessage = async ({ data }: MessageEvent<WorkerModule & { bytes: Uint8Array }>) => {
	try {
		const glue = await loadWorkerModule(data);
		const value = await glue.expandAvatarBundle(data.bytes);
		self.postMessage({ value }, { transfer: [value.buffer] });
	} catch (error) {
		self.postMessage({ error: String(error) });
	}
};
