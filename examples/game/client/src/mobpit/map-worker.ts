import { createMobpitPures } from '#mobpit';
import { MAP_TILE_SIZE, chartRoom, rasterTopography } from './map-topography.ts';
import type { MapWork, MapReply, StormWork, StormReply, FuelWork, FuelReply } from './map-tiles.ts';

let library: ReturnType<typeof createMobpitPures> | undefined;
self.onmessage = ({ data: work }: MessageEvent<WebAssembly.Module | MapWork | StormWork | FuelWork>) => {
	if (work instanceof WebAssembly.Module) {
		library = createMobpitPures(work);
		return;
	}
	const pures = library ??= createMobpitPures();
	void pures.ready.then(() => {
		if (work.kind === 'storm') {
			self.postMessage({ ...work, chart: pures.stormChart(work.job) } satisfies StormReply);
			return;
		}
		if (work.kind === 'fuel') {
			self.postMessage({ ...work, result: pures.dryFuel(work.job) } satisfies FuelReply);
			return;
		}
		const { job } = work;
		if (work.kind === 'live') {
			// Only the cached half-metre bed crosses the worker boundary; live
			// soil cuts, levels and broken ice need no new native terrain invocation.
			const pixels = rasterTopography(work.bed, work.biome, MAP_TILE_SIZE, work.survey);
			const reply: MapReply = { kind: 'live', job, signature: work.signature, pixels };
			self.postMessage(reply, { transfer: [pixels.buffer] });
		} else {
			const tile = chartRoom(pures, job, work.guide);
			const reply: MapReply = { kind: 'base', job, ...tile };
			self.postMessage(reply, { transfer: [tile.pixels.buffer, tile.bed.heights.buffer] });
		}
	}).catch(error => {
		// The optional map lane can be replaced by incremental main-thread
		// generation when Worker or Wasm initialization is unavailable.
		setTimeout(() => { throw error; });
	});
};
