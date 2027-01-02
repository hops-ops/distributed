import { PIT_WORLD, createMobpitPures, type MobpitPures, type PitRoomContext, type StormChart, type StormQuery, type DryFuel } from '#mobpit';
import { MAP_TILE_SIZE, atlasName, chartRoom, rasterTopography, surveyPoint, surveyableRoom, type RoomGuide } from './map-topography.ts';
import { landmarks, owner, rasterKey, roomKey, sameSurvey, waterReading, type Burn, type Landmark, type RoomSurvey } from './map-survey.ts';

const keyOf = ({ seed, x, y }: PitRoomContext) => `${seed}:${x}:${y}`;
// The maximum zoom shows at most 13 × 13 rooms. The excess entries permit
// crossing seams without discarding the previous survey.
const MAX_TILES = 196;
const SIZE = PIT_WORLD.roomSize;
const HALF = PIT_WORLD.half;

type BaseTile = ReturnType<typeof chartRoom>;
type BaseWork = { kind: 'base'; job: PitRoomContext; guide?: boolean };
type LiveWork = { kind: 'live'; job: PitRoomContext; bed: BaseTile['bed']; biome: number; survey: RoomSurvey; signature: string };
export type MapWork = BaseWork | LiveWork;
export type MapReply = ({ kind: 'base'; job: PitRoomContext } & BaseTile) | {
	kind: 'live'; job: PitRoomContext; signature: string; pixels: BaseTile['pixels'];
};
export type StormWork = { kind: 'storm'; job: StormQuery };
export type StormReply = StormWork & { chart: StormChart };
export type FuelWork = { kind: 'fuel'; job: StormQuery };
export type FuelReply = FuelWork & { result: DryFuel };
type Tile = { canvas: HTMLCanvasElement; bed: BaseTile['bed']; biome: number; name: string; guide?: RoomGuide; live?: { canvas: HTMLCanvasElement; signature: string } };
type AtlasOptions = { changed(): void; failed(): void };

/** Bounded, viewport-driven raster cache. Base terrain is immutable. A live
 * raster reuses the cached half-metre bed in the same worker and replaces only
 * its visible water, ice and soil, at most one job at a time. */
export class TerrainMap {
	private readonly tiles = new Map<string, Tile>();
	private readonly unavailable = new Set<string>();
	private readonly liveQueue = new Map<string, LiveWork>();
	private live = new Map<string, RoomSurvey>();
	private sites: Landmark[] = [];
	private burns: Burn[] = [];
	private revision = 0;
	private rasters = 0;
	private worker?: Worker;
	private queue: PitRoomContext[] = [];
	private pending?: MapWork;
	private lastBase = false;
	private seed?: number;
	private viewport?: string;
	private timer?: ReturnType<typeof setTimeout>;
	private disposed = false;
	private forecast?: (reply: StormReply) => void;
	private fuel?: (reply?: FuelReply) => void;
	private readonly atlas?: AtlasOptions;
	constructor(pures: (MobpitPures & { simulation?: WebAssembly.Module }) | undefined, atlas?: AtlasOptions) {
		this.atlas = atlas;
		this.pures = pures;
		try {
			this.worker = new Worker(new URL('./map-worker.ts', import.meta.url), { type: 'module' });
			// A compiled module can be cloned into the map worker without another download.
			if (pures?.simulation) this.worker.postMessage(pures.simulation);
			this.worker.onmessage = ({ data }: MessageEvent<MapReply | StormReply | FuelReply>) => {
				if (data.kind === 'storm') {
					const deliver = this.forecast;
					this.forecast = undefined;
					if (!this.disposed) deliver?.(data);
				} else if (data.kind === 'fuel') {
					const deliver = this.fuel;
					this.fuel = undefined;
					if (!this.disposed) deliver?.(data);
				} else this.complete(data);
			};
			this.worker.onerror = (event) => { event.preventDefault(); this.workerFailed(); };
		} catch {
			this.workerFailed();
		}
	}
	private pures?: MobpitPures;

	/** The weather lens reuses the terrain worker. Bound the queue to one
	 * sample during rapid pans and keep transient data out of the tile cache. */
	sampleStorm(job: StormQuery, deliver: (reply: StormReply) => void): boolean {
		if (this.disposed || this.forecast || this.fuel) return false;
		if (this.worker) {
			this.forecast = deliver;
			this.worker.postMessage({ kind: 'storm', job } satisfies StormWork);
		} else if (this.pures?.loaded()) {
			deliver({ kind: 'storm', job, chart: this.pures.stormChart(job) });
		} else return false;
		return true;
	}

	/** One explicit search on the worker, sharing the transient forecast slot.
	 * Never block map interaction with a multi-room search on the main thread. */
	sampleFuel(job: StormQuery, deliver: (reply?: FuelReply) => void): boolean {
		if (this.disposed || this.forecast || this.fuel || !this.worker) return false;
		this.fuel = deliver;
		this.worker.postMessage({ kind: 'fuel', job } satisfies FuelWork);
		return true;
	}

	prepare(seed: number, cx: number, cy: number, span: number, height = span): void {
		if (this.disposed) return;
		if (seed !== this.seed) {
			this.seed = seed;
			this.tiles.clear();
			this.unavailable.clear();
			this.setSurvey([]);
		}
		const lo = (v: number, width: number) => Math.floor((v - width / 2 - HALF) / SIZE) + 1;
		const hi = (v: number, width: number) => Math.ceil((v + width / 2 + HALF) / SIZE) - 1;
		const x0 = lo(cx, span), x1 = hi(cx, span), y0 = lo(cy, height), y1 = hi(cy, height);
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
				if (!this.tiles.has(key) && !this.unavailable.has(key) && (!this.pending || keyOf(this.pending.job) !== key)) jobs.push(job);
			}
		}
		for (const [key, { job }] of this.liveQueue) {
			if (job.seed !== seed || job.x < x0 || job.x > x1 || job.y < y0 || job.y > y1) this.liveQueue.delete(key);
		}
		// Centre/current room, then nearby doorways. The measured room centre
		// is stable through a floating-origin transition.
		const distance = (job: PitRoomContext) => Math.hypot(job.x * SIZE - cx, job.y * SIZE - cy);
		jobs.sort((a, b) => distance(a) - distance(b));
		this.queue = jobs.slice(0, MAX_TILES);
		this.pump();
	}
	setSurvey(surveys: readonly RoomSurvey[]): void {
		// Heat can move several cells while the bed remains unchanged.
		// Keep it separate from terrain worker messages and raster revisions.
		this.burns = [];
		const water = surveys.map(({ burns, ...survey }) => {
			if (burns) this.burns.push(...burns);
			return survey;
		});
		this.burns.sort((a, b) => a.heat - b.heat);
		const next = new Map(water.map(survey => [roomKey(survey.x, survey.y), survey]));
		if (next.size === this.live.size && [...next].every(([key, survey]) => {
			const current = this.live.get(key);
			return current !== undefined && sameSurvey(current, survey);
		})) return;
		if (next.size !== this.live.size || [...next].some(([key, survey]) => {
			const current = this.live.get(key);
			return !current || rasterKey(current) !== rasterKey(survey);
		})) this.rasters++;
		this.live = next;
		this.sites = landmarks(water);
		this.revision++;
		for (const [key, work] of this.liveQueue) {
			const current = this.live.get(roomKey(work.job.x, work.job.y));
			if (!current || rasterKey(current) !== work.signature || work.job.seed !== this.seed) this.liveQueue.delete(key);
		}
	}
	get surveyVersion() { return this.revision; }
	/** A survey can switch a room back to its base chart immediately.
	 * A worker can finish painting the new water or terrain later. */
	get rasterVersion() { return this.rasters; }
	get liveSites(): readonly Landmark[] { return this.sites; }
	get liveBurns(): readonly Burn[] { return this.burns; }
	get hasSurvey() { return this.live.size > 0; }
	guideAt(seed: number, x: number, y: number): RoomGuide | undefined {
		return this.tiles.get(keyOf({ seed, x, y }))?.guide;
	}
	nameAt(seed: number, x: number, y: number): string {
		const job = { seed, x, y };
		return this.tiles.get(keyOf(job))?.name ?? atlasName(job) ?? 'Uncharted';
	}
	waterAt(seed: number, wx: number, wy: number) {
		const [x, y] = owner(wx, wy);
		const live = seed === this.seed ? this.live.get(roomKey(x, y)) : undefined;
		const reading = waterReading(live, wx - x*SIZE, wy - y*SIZE);
		if (live?.earth) {
			const tile = this.tiles.get(keyOf({ seed, x, y }));
			const point = tile && surveyPoint(tile.bed, wx - x*SIZE, wy - y*SIZE, live.earth);
			if (point?.water !== undefined) return {
				level: point.water, ice: !point.dry && reading.ice && point.water - point.height > 0.035,
				live: true, ...(point.above ? { above: point.above } : {})
			};
			if (point?.dry) return { level: Math.min(reading.level, point.height), ice: false, live: true };
		}
		return reading;
	}
	get(seed: number, x: number, y: number): HTMLCanvasElement | undefined {
		const job = { seed, x, y };
		const key = keyOf(job);
		const tile = this.tiles.get(key);
		if (!tile) return undefined;
		// Preserve visible tiles when old explored rooms are evicted.
		this.tiles.delete(key);
		this.tiles.set(key, tile);
		const survey = seed === this.seed ? this.live.get(roomKey(x, y)) : undefined;
		if (!survey) return tile.canvas;
		const signature = rasterKey(survey);
		if (tile.live?.signature !== signature && this.liveQueue.get(key)?.signature !== signature &&
			!(this.pending?.kind === 'live' && keyOf(this.pending.job) === key && this.pending.signature === signature)) {
			this.liveQueue.set(key, { kind: 'live', job, bed: tile.bed, biome: tile.biome, survey, signature });
			this.pump();
		}
		// Keep the last live raster while its successor is queued. Once the
		// room leaves the live survey, immediately return to the base chart.
		return tile.live?.canvas ?? tile.canvas;
	}
	get surveying() {
		return this.pending?.kind === 'base' || this.queue.length > 0;
	}
	/** Absolute bed elevation. Keep unknown tiles distinct from open pits. */
	heightAt(seed: number, wx: number, wy: number): number | null | undefined {
		const sample = this.sampleAt(seed, wx, wy);
		return sample == null ? sample : sample.height;
	}
	sampleAt(seed: number, wx: number, wy: number) {
		const [x, y] = owner(wx, wy);
		if (!surveyableRoom(x, y)) return undefined;
		const job = { seed, x, y };
		const key = keyOf(job);
		const tile = this.tiles.get(key);
		if (!tile) {
			// A cut exactly on the viewport edge needs its far bank too.
			// Prioritize the requested tile over the rest of a wide survey.
			if (!this.disposed && seed === this.seed && !this.unavailable.has(key) &&
				(!this.pending || keyOf(this.pending.job) !== key)) {
				const index = this.queue.findIndex(entry => entry.x === x && entry.y === y);
				if (index > 0) this.queue.splice(index, 1);
				if (index !== 0) this.queue.unshift(job);
				this.pump();
			}
			return undefined;
		}
		const survey = seed === this.seed ? this.live.get(roomKey(x, y)) : undefined;
		return surveyPoint(tile.bed, wx - x * SIZE, wy - y * SIZE, survey?.earth) ?? null;
	}
	private pump(): void {
		if (this.disposed || this.pending) return;
		let work: MapWork | undefined;
		// Alternate base/live when both are queued. A wide chart still fills
		// progressively while already surveyed resident rooms refresh.
		if (this.liveQueue.size && (this.lastBase || !this.queue.length)) {
			const [key, job] = this.liveQueue.entries().next().value!;
			this.liveQueue.delete(key);
			work = job;
		} else if (this.queue.length && (this.worker || this.pures?.loaded())) {
			work = { kind: 'base', job: this.queue.shift()!, guide: !!this.atlas };
		}
		if (!work) return;
		this.lastBase = work.kind === 'base';
		this.pending = work;
		if (this.worker) {
			this.worker.postMessage(work);
			return;
		}
		// Rare Worker-free fallback: one tile per task, after the frame gets
		// a chance to paint. The standard route keeps all sampling off-thread.
		this.timer = setTimeout(() => {
			try {
				if (work.kind === 'base') {
					const job = work.job;
					this.complete({ kind: 'base', job, ...chartRoom(this.pures!, job, work.guide) });
				} else this.complete({ kind: 'live', job: work.job, signature: work.signature,
					pixels: rasterTopography(work.bed, work.biome, MAP_TILE_SIZE, work.survey) });
			} catch {
				this.pending = undefined;
				if (work.kind === 'base' && work.job.seed === this.seed) this.markUnavailable(keyOf(work.job));
				this.pump();
			}
		}, 32);
	}
	private workerFailed(): void {
		this.forecast = undefined;
		const cancelled = this.fuel;
		this.fuel = undefined;
		if (!this.disposed) cancelled?.();
		this.worker?.terminate();
		this.worker = undefined;
		if (this.disposed) return;
		if (!this.pures && this.atlas) {
			// A standalone atlas needs no second Wasm instance unless its
			// worker failed. In the game, reuse the running prediction guest.
			this.pures = createMobpitPures();
			void this.pures.ready.then(() => this.pump(), () => {
				if (!this.disposed) this.atlas?.failed();
			});
		}
		if (this.pending && this.pending.job.seed === this.seed) {
			if (this.pending.kind === 'base') this.queue.unshift(this.pending.job);
			else this.liveQueue.set(keyOf(this.pending.job), this.pending);
		}
		this.pending = undefined;
		this.pump();
	}
	private complete(reply: MapReply): void {
		const { job } = reply;
		if (this.disposed || !this.pending || this.pending.kind !== reply.kind || keyOf(this.pending.job) !== keyOf(job)) return;
		this.pending = undefined;
		if (job.seed === this.seed) {
			const key = keyOf(job);
			const canvas = document.createElement('canvas');
			canvas.width = canvas.height = MAP_TILE_SIZE;
			const ctx = canvas.getContext('2d');
			if (ctx) {
				ctx.putImageData(new ImageData(reply.pixels, MAP_TILE_SIZE, MAP_TILE_SIZE), 0, 0);
				this.rasters++;
				if (reply.kind === 'base') {
					this.tiles.set(key, { canvas, bed: reply.bed, biome: reply.biome, name: reply.name, guide: reply.guide });
					while (this.tiles.size > MAX_TILES) this.tiles.delete(this.tiles.keys().next().value!);
				} else {
					const tile = this.tiles.get(key), live = this.live.get(roomKey(job.x, job.y));
					if (tile && live && rasterKey(live) === reply.signature) tile.live = { canvas, signature: reply.signature };
				}
			} else if (reply.kind === 'base') this.markUnavailable(key);
			this.atlas?.changed();
		}
		this.pump();
	}
	private markUnavailable(key: string): void {
		this.atlas?.failed();
		this.unavailable.add(key);
		while (this.unavailable.size > MAX_TILES) this.unavailable.delete(this.unavailable.values().next().value!);
	}
	dispose(): void {
		this.disposed = true;
		this.forecast = undefined;
		this.fuel = undefined;
		this.worker?.terminate();
		if (this.timer !== undefined) clearTimeout(this.timer);
		this.tiles.clear();
		this.unavailable.clear();
		this.liveQueue.clear();
		this.live.clear();
		this.queue = [];
	}
}
