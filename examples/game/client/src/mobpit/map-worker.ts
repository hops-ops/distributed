import { createMobpitPures, type PitRoomContext } from '#mobpit';
import { chartTile } from './map-topography.ts';

const pures = createMobpitPures();
self.onmessage = ({ data: job }: MessageEvent<PitRoomContext>) => {
	void pures.ready.then(() => {
		const terrain = pures.terrain(job);
		const { pixels, bed } = chartTile(terrain, pures.pitRoom(job).biome);
		self.postMessage({ job, pixels, bed }, { transfer: [pixels.buffer, bed.heights.buffer] });
	}).catch(error => {
		// The optional map lane can be replaced by incremental main-thread
		// generation when Worker or Wasm initialization is unavailable.
		setTimeout(() => { throw error; });
	});
};
