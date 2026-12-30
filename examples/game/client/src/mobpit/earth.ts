import { isPit, pitFields, type EarthReport } from '#mobpit';
import type { EntityReplica, GameZoneView, RenderedEntity } from '@hops-ops/distributed/game';
import { parseRoom } from './room-layout.ts';

export interface EarthView {
	observeEarth(seed: number, x: number, y: number, cuts: Uint8Array): boolean;
	/** `size` is a multiple of that of an impact charge. */
	blast(rx: number, ry: number, x: number, y: number, z: number, size: number): void;
}

type Reading = { id: number; tick: number; report: EarthReport; aimed: boolean };

function same(a: Uint8Array | undefined, b: Uint8Array) {
	return a === b || (a && a.length === b.length && a.every((v, i) => v === b[i]));
}

/** Reconciliation and input can run while WebGPU is busy. The two Wasm
 * worlds need the latest authoritative soil even before a room has a mesh.
 * Only the mesh follows the display clock. */
export function earthUpdates(
	move: (report: EarthReport) => boolean,
	aim: (report: EarthReport) => boolean = () => true
) {
	const readings = new WeakMap<EntityReplica, Reading>();
	const sent = new Map<string, Uint8Array>();
	const blasts: { view: EarthView; hit: Parameters<EarthView['blast']> }[] = [];
	let previous: EarthView | undefined;
	let world: number | undefined;
	let focus: string | undefined;

	// An effect can arrive before the new mesh. Its debris must see
	// the remaining ceiling, including a skylight made by this charge.
	function blast(view: EarthView, ...hit: Parameters<EarthView['blast']>) {
		// Four charges fill the renderer's pool of 28 puffs.
		if (blasts.length === 4) blasts.shift();
		blasts.push({ view, hit });
	}

	// A room can replay many unacknowledged inputs against one delta.
	// Read the pit entity once per tick and share its bytes across replays.
	function sync(zone: GameZoneView | undefined, seed: number, created?: number) {
		if (!zone || zone.role === 'retired') return;
		const { replica, zoneId } = zone;
		const last = readings.get(replica);
		// The SDK can replay a held input on the first snapshot before
		// notifying us of Create. Resolve the id once on that path.
		const id = created ?? last?.id ?? replica.entities().find(isPit)?.id;
		if (id === undefined) return;
		if (last && created === undefined && last.tick === replica.serverTick && last.report.seed === seed && last.aimed)
			return last.report;
		const row = replica.get(id);
		if (!row || !isPit(row)) return;
		const cuts = pitFields(row).earth;
		let reading = last;
		if (!reading || reading.report.seed !== seed || reading.id !== id || !same(reading.report.cuts, cuts)) {
			const room = parseRoom(zoneId);
			if (!room) return;
			const [x, y] = room;
			const report = { seed, x, y, cuts };
			if (!move(report)) return;
			reading = { id, tick: replica.serverTick, report, aimed: false };
			readings.set(replica, reading);
		}
		reading.tick = replica.serverTick;
		if (!reading.aimed) reading.aimed = aim(reading.report);
		return reading.report;
	}

	function draw(view: EarthView, seed: number, here: string | undefined, entities: readonly RenderedEntity[],
		zoneFor: (zoneId: string) => GameZoneView | undefined) {
		if (view !== previous || world !== seed || focus !== here) {
			focus = here;
			sent.clear();
			previous = view;
			world = seed;
		}
		const visible = new Set<string>();
		for (const row of entities) {
			if (row.stale || !isPit(row)) continue;
			const zone = zoneFor(row.zoneId);
			if (!zone) continue;
			visible.add(row.zoneId);
			// A late Hello can follow the first Create. Bootstrap from the
			// replica here too. Never put older interpolated bytes back.
			const report = sync(zone, seed, readings.has(zone.replica) ? undefined : row.id);
			if (!report || same(sent.get(row.zoneId), report.cuts)) continue;
			if (view.observeEarth(seed, report.x, report.y, report.cuts)) sent.set(row.zoneId, report.cuts);
		}
		for (const id of sent.keys()) if (!visible.has(id)) sent.delete(id);
		for (const effect of blasts) if (view === effect.view) view.blast(...effect.hit);
		blasts.length = 0;
	}

	return { sync, draw, blast };
}
