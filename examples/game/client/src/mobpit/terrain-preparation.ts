import { PreparationPool, preparationWorker } from '@hops-ops/distributed/game/preparation';
import type { PitRoomContext } from '#mobpit';
import type { WorkerModule } from './asset-worker.ts';
import { nextRooms } from './room-preparation.ts';

const RADIUS = 2;
const keyOf = ({ seed, x, y }: PitRoomContext) => `${seed}:${x}:${y}`;
type Motion = { rx: number; ry: number; x: number; y: number; vx?: number; vy?: number };
type Target = { stageTerrain?(seed: number, x: number, y: number, heights: Float32Array): boolean };

function windowRooms({ seed, x, y }: PitRoomContext) {
	const jobs = [];
	for (let dx = -RADIUS; dx <= RADIUS; dx++) {
		for (let dy = -RADIUS; dy <= RADIUS; dy++) {
			const job = { seed, x: x + dx, y: y + dy };
			const distance = dx * dx + dy * dy;
			jobs.push({ key: keyOf(job), job, priority: () => distance });
		}
	}
	return jobs;
}

/** Work ahead during mount, then predict the four exposed strips. A focus
 * change consumes ready samples only. The renderer owns the room window,
 * its mesh budget and the synchronous path for missing or late grids. */
export function prepareTerrain(bindings: WorkerModule, signal: AbortSignal) {
	const pool = new PreparationPool<PitRoomContext, Float32Array>({
		size: 1, reserveWorkers: 0, maxPrepared: (2 * RADIUS + 1) ** 2,
		createWorker() {
			const worker = new Worker(new URL('./terrain-worker.ts', import.meta.url), { type: 'module' });
			try {
				worker.postMessage(bindings);
				return preparationWorker<PitRoomContext, Float32Array, Float32Array | null>(worker, heights => {
					if (!heights) throw new Error('Terrain generation failed');
					return heights;
				});
			} catch (error) {
				worker.terminate();
				throw error;
			}
		}
	});
	signal.addEventListener('abort', () => pool.dispose(), { once: true });
	let previous: PitRoomContext | undefined;
	// Preserve the active window for device recovery. On a crossing the
	// outgoing strip and part of the previous forecast are still useful.
	// Keep only those that fall on the next four strips (25 + 20 grids).
	let resident = new Map<string, Float32Array>();
	let nearby = new Map<string, Float32Array>();
	let staged = 0;
	let reused = 0;
	let aheadX = 0;
	let aheadY = 0;
	return {
		// Score the pending strips at dispatch, so turning around reorders
		// work without discarding any completed grids or joining a zone.
		forecast(row: Motion, size: number) {
			const { rx, ry, x, y, vx = 0, vy = 0 } = row;
			const speed = Math.hypot(vx, vy);
			if (!Number.isFinite(speed) || !Number.isFinite(x + y) || !(size > 0)) return;
			const seconds = speed ? Math.min(.75, .5 * size / speed) : 0;
			aheadX = rx + (x + vx * seconds) / size;
			aheadY = ry + (y + vy * seconds) / size;
		},
		prime(at = previous) {
			if (!at) return;
			previous = undefined;
			const missing = windowRooms(at).filter(({ key }) => !resident.has(key));
			if (missing.length && !pool.unavailable) pool.prepare('mount:' + keyOf(at), missing);
		},
		supply(view: Target, seed: number, x: number, y: number) {
			if (previous?.seed === seed && previous.x === x && previous.y === y) return;
			const mount = !previous;
			if (previous?.seed !== seed || Math.abs(previous.x - x) > 1 || Math.abs(previous.y - y) > 1) {
				aheadX = x;
				aheadY = y;
			}
			previous = { seed, x, y };
			if (!view.stageTerrain) return;
			const active = new Map<string, Float32Array>();
			for (const { key, job } of windowRooms(previous)) {
				const kept = resident.get(key) ?? nearby.get(key);
				const heights = kept ?? pool.takePrepared(key);
				if (!heights) continue;
				if (mount || !resident.has(key)) {
					if (!view.stageTerrain(seed, job.x, job.y, heights)) continue;
					staged++;
					if (kept) reused++;
				}
				active.set(key, heights);
			}
			const edge = new Map<string, Float32Array>();
			const missing = nextRooms(previous, RADIUS).filter(({ key }) => {
				const heights = resident.get(key) ?? nearby.get(key) ?? pool.takePrepared(key);
				if (!heights) return true;
				edge.set(key, heights);
				return false;
			});
			nearby = edge;
			resident = active;
			if (!pool.unavailable) pool.prepare(keyOf(previous), missing.map(({ key, job }) => ({
				key, job, priority: () => (job.x - aheadX) ** 2 + (job.y - aheadY) ** 2
			})));
		},
		stats() {
			const stats = pool.stats;
			return {
				...stats, ready: stats.ready + nearby.size, retained: stats.retained + nearby.size,
				resident: resident.size, staged, reused, unavailable: pool.unavailable
			};
		}
	};
}
