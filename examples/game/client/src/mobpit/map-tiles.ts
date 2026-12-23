import { PIT_WORLD, type MobpitPures, type PitRoomContext } from '#mobpit';
import { MAP_TILE_SIZE, chartTile, surveyPoint, surveyableRoom } from './map-topography.ts';

const keyOf = ({ seed, x, y }: PitRoomContext) => `${seed}:${x}:${y}`;
// The maximum zoom shows at most 13 × 13 rooms. The excess entries permit
// crossing seams without discarding the previous survey.
const MAX_TILES = 196;
const SIZE = PIT_WORLD.roomSize;
const HALF = PIT_WORLD.half;

type Reply = { job: PitRoomContext } & ReturnType<typeof chartTile>;
type Tile = { canvas: HTMLCanvasElement; bed: Reply['bed'] };

/** Bounded, viewport-driven raster cache. Only one terrain generation is
 * outstanding, and currently visible rooms always outrank speculative ones. */
export class TerrainMap {
	private readonly tiles = new Map<string, Tile>();
	private readonly unavailable = new Set<string>();
	private worker?: Worker;
	private queue: PitRoomContext[] = [];
	private pending?: PitRoomContext;
	private seed?: number;
	private viewport?: string;
	private timer?: ReturnType<typeof setTimeout>;
	private disposed = false;
	constructor(pures: MobpitPures) {
		this.pures = pures;
		try {
			this.worker = new Worker(new URL('./map-worker.ts', import.meta.url), { type: 'module' });
			this.worker.onmessage = ({ data }: MessageEvent<Reply>) => this.complete(data);
			this.worker.onerror = (event) => { event.preventDefault(); this.workerFailed(); };
		} catch {
			this.worker = undefined;
		}
	}
	private readonly pures: MobpitPures;
	prepare(seed: number, cx: number, cy: number, span: number): void {
		if (this.disposed) return;
		if (seed !== this.seed) {
			this.seed = seed;
			this.tiles.clear();
			this.unavailable.clear();
		}
		const lo = (v: number) => Math.floor((v - span / 2 - HALF) / SIZE) + 1;
		const hi = (v: number) => Math.ceil((v + span / 2 + HALF) / SIZE) - 1;
		const x0 = lo(cx), x1 = hi(cx), y0 = lo(cy), y1 = hi(cy);
		const viewport = `${seed}:${x0}:${x1}:${y0}:${y1}:${Math.round(cx / SIZE)}:${Math.round(cy / SIZE)}`;
		if (viewport === this.viewport) {
			this.pump();
			return;
		}
		this.viewport = viewport;
		const jobs: PitRoomContext[] = [];
		for (let y = y0; y <= y1; y++) {
			for (let x = x0; x <= x1; x++) {
				if (!surveyableRoom(x, y)) continue;
				const job = { seed, x, y };
				const key = keyOf(job);
				if (!this.tiles.has(key) && !this.unavailable.has(key) && (!this.pending || keyOf(this.pending) !== key)) jobs.push(job);
			}
		}
		// Centre/current room, then nearby doorways. The measured room centre
		// is stable through a floating-origin transition.
		const distance = (job: PitRoomContext) => Math.hypot(job.x * SIZE - cx, job.y * SIZE - cy);
		jobs.sort((a, b) => distance(a) - distance(b));
		this.queue = jobs.slice(0, MAX_TILES);
		this.pump();
	}
	get(seed: number, x: number, y: number): HTMLCanvasElement | undefined {
		const key = keyOf({ seed, x, y });
		const tile = this.tiles.get(key);
		if (tile) {
			// Preserve visible tiles when old explored rooms are evicted.
			this.tiles.delete(key);
			this.tiles.set(key, tile);
		}
		return tile?.canvas;
	}
	get surveying() {
		return this.pending !== undefined || this.queue.length > 0;
	}
	/** Absolute bed elevation. Keep unknown tiles distinct from open pits. */
	heightAt(seed: number, wx: number, wy: number): number | null | undefined {
		const x = Math.floor((wx + HALF) / SIZE), y = Math.floor((wy + HALF) / SIZE);
		if (!surveyableRoom(x, y)) return undefined;
		const job = { seed, x, y };
		const key = keyOf(job);
		const tile = this.tiles.get(key);
		if (!tile) {
			// A cut exactly on the viewport edge needs its far bank too.
			// Prioritize the requested tile over the rest of a wide survey.
			if (!this.disposed && seed === this.seed && !this.unavailable.has(key) &&
				(!this.pending || keyOf(this.pending) !== key)) {
				const index = this.queue.findIndex(entry => entry.x === x && entry.y === y);
				if (index > 0) this.queue.splice(index, 1);
				if (index !== 0) this.queue.unshift(job);
				this.pump();
			}
			return undefined;
		}
		const sample = surveyPoint(tile.bed, wx - x * SIZE, wy - y * SIZE);
		return sample?.height ?? null;
	}
	private pump(): void {
		if (this.disposed || this.pending || !this.queue.length) return;
		if (!this.worker && !this.pures.loaded()) return;
		const job = this.queue.shift()!;
		this.pending = job;
		if (this.worker) {
			this.worker.postMessage(job);
			return;
		}
		// Rare Worker-free fallback: one tile per task, after the frame gets
		// a chance to paint. The standard route keeps all sampling off-thread.
		this.timer = setTimeout(() => {
			try {
				this.complete({ job, ...chartTile(this.pures.terrain(job), this.pures.pitRoom(job).biome) });
			} catch {
				this.pending = undefined;
				if (job.seed === this.seed) this.markUnavailable(keyOf(job));
				this.pump();
			}
		}, 32);
	}
	private workerFailed(): void {
		this.worker?.terminate();
		this.worker = undefined;
		if (this.pending && this.pending.seed === this.seed) this.queue.unshift(this.pending);
		this.pending = undefined;
		this.pump();
	}
	private complete({ job, pixels, bed }: Reply): void {
		if (this.disposed || !this.pending || keyOf(this.pending) !== keyOf(job)) return;
		this.pending = undefined;
		if (job.seed === this.seed) {
			const canvas = document.createElement('canvas');
			canvas.width = canvas.height = MAP_TILE_SIZE;
			const ctx = canvas.getContext('2d');
			if (ctx) {
				ctx.putImageData(new ImageData(pixels, MAP_TILE_SIZE, MAP_TILE_SIZE), 0, 0);
				this.tiles.set(keyOf(job), { canvas, bed });
				while (this.tiles.size > MAX_TILES) this.tiles.delete(this.tiles.keys().next().value!);
			} else this.markUnavailable(keyOf(job));
		}
		this.pump();
	}
	private markUnavailable(key: string): void {
		this.unavailable.add(key);
		while (this.unavailable.size > MAX_TILES) this.unavailable.delete(this.unavailable.values().next().value!);
	}
	dispose(): void {
		this.disposed = true;
		this.worker?.terminate();
		if (this.timer !== undefined) clearTimeout(this.timer);
		this.tiles.clear();
		this.unavailable.clear();
		this.queue = [];
	}
}
