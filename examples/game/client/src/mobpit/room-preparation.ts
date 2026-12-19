import { PreparationPool, preparationWorker, type PureCacheStats } from '@hops-ops/distributed/game/preparation';
import type { PitRoomContext, PitRoomLayout, RoomTerrain } from '../generated/mobpit/index.ts';

export type RoomSamples = { layout: PitRoomLayout; terrain: RoomTerrain };
export type RoomReply = { stats: PureCacheStats; samples?: RoomSamples };
const keyOf = ({ seed, x, y }: PitRoomContext) => `${seed}:${x}:${y}`;

/** All four sides are passable. A closed side still has a doorway at the centre.
 * Only one strip outside the visible square is exposed per crossing. */
export function nextRooms(at: PitRoomContext, radius: number) {
	const jobs = [];
	for (const [dx, dy] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
		for (let offset = -radius; offset <= radius; offset++) {
			const job = {
				seed: at.seed,
				x: at.x + dx * (radius + 1) + dy * offset,
				y: at.y + dy * (radius + 1) + dx * offset
			};
			jobs.push({ key: keyOf(job), job, priority: () => Math.abs(offset) });
		}
	}
	return jobs;
}

/** Visuals only. Never block the current frame, prediction or a server handoff on a worker. */
export function prepareRooms(radius: number) {
	let disk: PureCacheStats | undefined;
	const pool = new PreparationPool<PitRoomContext, RoomSamples>({
		size: 1, reserveWorkers: 0, maxPrepared: 4 * (2 * radius + 1),
		createWorker: () => preparationWorker<PitRoomContext, RoomSamples, RoomReply>(
			new Worker(new URL('./room-worker.ts', import.meta.url), { type: 'module' }),
			reply => { disk = reply.stats; return reply.samples; }
		)
	});
	return {
		predict(at: PitRoomContext) {
			const target = keyOf(at);
			if (pool.stats.target !== target && !pool.unavailable) pool.prepare(target, nextRooms(at, radius));
		},
		take: (at: PitRoomContext) => pool.takePrepared(keyOf(at)),
		stats: () => ({ ...pool.stats, disk, unavailable: pool.unavailable }),
		dispose: () => pool.dispose()
	};
}
