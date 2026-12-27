import type { PitRoomContext } from '#mobpit';
import { loadWorkerModule, type WorkerModule } from './asset-worker.ts';

let ready: Promise<Awaited<ReturnType<typeof loadWorkerModule>> | undefined>;
self.onmessage = async ({ data }: MessageEvent<WorkerModule | PitRoomContext>) => {
	if ('module' in data) {
		ready = loadWorkerModule(data).catch(() => undefined);
		return;
	}
	try {
		const renderer = await ready;
		if (!renderer) throw new Error('Terrain worker unavailable');
		const samples = renderer.terrainSamples(data.seed, data.x, data.y);
		self.postMessage(samples, { transfer: [samples.buffer] });
	} catch {
		// Retire this lane. The renderer can always generate a missing grid.
		self.postMessage(null);
	}
};
