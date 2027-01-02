import { loadWorkerModule, type HairSeed, type WorkerModule } from './asset-worker.ts';

self.onmessage = async ({ data }: MessageEvent<WorkerModule & { seed: HairSeed }>) => {
	try {
		const renderer = await loadWorkerModule(data);
		const value = renderer.growHair(data.seed);
		const arrays = value.flat(Infinity).filter(part => ArrayBuffer.isView(part));
		self.postMessage({ value }, { transfer: arrays.map(part => part.buffer) });
	} catch (error) {
		self.postMessage({ error: String(error) });
	}
};
