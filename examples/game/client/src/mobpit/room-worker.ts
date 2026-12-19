import { PersistentPureCache, contentHash, openPureCacheStore } from '@hops-ops/distributed/game/preparation';
import { createMobpitPures, PURES_WASM_URL } from '../generated/mobpit/pures.ts';
import type { PitRoomContext, RoomTerrain } from '../generated/mobpit/events.ts';
import type { RoomReply } from './room-preparation.ts';

const send = (reply: RoomReply) => self.postMessage(reply);
const source = fetch(PURES_WASM_URL);
const generator = source.then(async response => contentHash(await response.clone().arrayBuffer())).catch(() => undefined);
const pures = createMobpitPures(source);

// Only cache the height grid. All fields have a lossless f32 representation
// (dimensions are u16). Live entities and even room layouts stay out of storage.
const ready = Promise.all([pures.ready, generator]).then(([, identity]) => new PersistentPureCache<RoomTerrain>({
	identity: () => identity,
	open: () => openPureCacheStore(indexedDB, { database: 'mobpit-room-terrain-v1', store: 'terrain' }),
	slots: 128, maxBytes: 64 * 1024,
	encode: ({ minX, minY, cell, nx, ny, heights }) => new Float32Array([minX, minY, cell, nx, ny, ...heights]).buffer,
	decode(bytes) {
		if (bytes.byteLength < 20 || bytes.byteLength % 4) return;
		const values = new Float32Array(bytes);
		const [minX, minY, cell, nx, ny] = values;
		if (!values.every(Number.isFinite) || cell <= 0 || !Number.isInteger(nx) || !Number.isInteger(ny) ||
			nx < 2 || ny < 2 || nx * ny !== values.length - 5) return;
		return { minX, minY, cell, nx, ny, heights: Array.from(values.subarray(5)) };
	},
	report: stats => send({ stats })
}));

self.onmessage = ({ data: job }: MessageEvent<PitRoomContext>) => {
	void ready.then(async cache => {
		const terrain = await cache.get(`${job.seed}:${job.x}:${job.y}`, true, () => pures.terrain(job));
		send({ stats: cache.stats, samples: { terrain, layout: pures.pitRoom(job) } });
	}).catch(error => {
		// Signal a failed lane via Worker.onerror. The page can generate every room synchronously.
		setTimeout(() => { throw error; });
	});
};
