import { isPit, pitFields, type EarthReport } from '#mobpit';
import type { RenderedEntity } from '@hops-ops/distributed/game';
import { parseRoom } from './client.ts';

export interface EarthView {
	observeEarth(seed: number, x: number, y: number, cuts: Uint8Array): boolean;
	/** `size` is a multiple of that of an impact charge. */
	blast(rx: number, ry: number, x: number, y: number, z: number, size: number): void;
}

/** A room can report before its streamed mesh is ready. Retry until both
 * the renderer (movement) and the generated pure module (aim) have it. */
export function earthUpdates(tell: (report: EarthReport) => boolean) {
	const sent = new Map<string, Uint8Array>();
	let previous: EarthView | undefined;
	let world: number | undefined;
	let focus: string | undefined;
	return (view: EarthView, seed: number, here: string | undefined, entities: readonly RenderedEntity[]) => {
		// A room that stays in the replica across a doorway can have a new
		// mesh and a cold movement cache after the renderer rebases.
		if (view !== previous || world !== seed || focus !== here) {
			focus = here;
			sent.clear();
			previous = view;
			world = seed;
		}
		const visible = new Set<string>();
		for (const row of entities) {
			if (row.stale || !isPit(row)) continue;
			visible.add(row.zoneId);
			const cuts = pitFields(row).earth;
			const last = sent.get(row.zoneId);
			if (last === cuts || (last && last.length === cuts.length && last.every((v, i) => v === cuts[i]))) continue;
			const room = parseRoom(row.zoneId);
			if (!room) continue;
			const [x, y] = room;
			if (view.observeEarth(seed, x, y, cuts) && tell({ seed, x, y, cuts })) {
				sent.set(row.zoneId, cuts);
			}
		}
		for (const id of sent.keys()) if (!visible.has(id)) sent.delete(id);
	};
}
