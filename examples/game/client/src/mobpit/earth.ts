import { isPit, pitFields, type EarthReport, type PoolReport } from '#mobpit';
import type { EntityReplica, GameZoneView, RenderedEntity } from '@hops-ops/distributed/game';
import { parseRoom } from './room-layout.ts';

export interface EarthView {
	observeEarth(seed: number, x: number, y: number, cuts: Uint8Array, pools: Uint8Array): boolean;
	observePools(seed: number, x: number, y: number, pools: Uint8Array): boolean;
	/** `size` is a multiple of that of an impact charge. */
	blast(rx: number, ry: number, x: number, y: number, z: number, size: number): number | void;
}

type Reading = { id: number; tick: number; key: string; report: EarthReport; pools: Uint8Array };
type Destination = { module: object; send(report: EarthReport): boolean; water(report: PoolReport): boolean };
const empty = new Uint8Array();

function same(a: Uint8Array | undefined, b: Uint8Array) {
	return a === b || (a && a.length === b.length && a.every((v, i) => v === b[i]));
}

// The generated step and the pures share one Wasm instance per URL, even
// across clients. A reading belongs to a replica, installation to a module.
const installed = new WeakMap<object, Map<string, Reading>>();

function writer({ module, send, water }: Destination) {
	const rooms = installed.get(module) ?? new Map<string, Reading>();
	installed.set(module, rooms);
	return (reading: Reading) => {
		const { key, report, pools } = reading;
		const prev = rooms.get(key);
		if (prev === reading) return true;
		const recut = !same(prev?.report.cuts, report.cuts);
		if (recut && !send(report)) return false;
		if ((pools.length || prev?.pools.length) && (recut || !same(prev?.pools, pools))) {
			const { seed, x, y } = report;
			if (!water({ seed, x, y, pools })) return false;
		}
		// Only soil publications refresh a slot in earth::observe's
		// five-by-five window. A moving pool must not change eviction order.
		if (recut) {
			rooms.delete(key);
			if (rooms.size >= 25) rooms.delete(rooms.keys().next().value!);
		}
		rooms.set(key, reading);
		return true;
	};
}

/** Reconciliation and input can run while WebGPU is busy. The two Wasm
 * worlds need the latest authoritative soil even before a room has a mesh.
 * Only the mesh follows the display clock. */
export function earthUpdates(movement: Destination, targeting?: Destination) {
	const move = writer(movement);
	const aim = targeting && writer(targeting);
	const readings = new WeakMap<EntityReplica, Reading>();
	const sent = new Map<string, Reading>();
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
	function read(zone: GameZoneView, seed: number, created?: number) {
		const { replica, zoneId } = zone;
		const last = readings.get(replica);
		// The SDK can replay a held input on the first snapshot before
		// notifying us of Create. Resolve the id once on that path.
		const id = created ?? last?.id ?? replica.entities().find(isPit)?.id;
		if (id === undefined) return;
		if (last && created === undefined && last.tick === replica.serverTick && last.report.seed === seed)
			return last;
		const row = replica.get(id);
		if (!row || !isPit(row)) return;
		const { earth: cuts, pools = empty } = pitFields(row);
		let reading = last;
		if (!reading || reading.report.seed !== seed || reading.id !== id || !same(reading.report.cuts, cuts) || !same(reading.pools, pools)) {
			const room = parseRoom(zoneId);
			if (!room) return;
			const [x, y] = room;
			reading = { id, tick: replica.serverTick, key: `${seed}/${zoneId}`, report: { seed, x, y, cuts }, pools };
			readings.set(replica, reading);
		}
		reading.tick = replica.serverTick;
		return reading;
	}

	function sync(zone: GameZoneView | undefined, seed: number, created?: number) {
		if (!zone || zone.role === 'retired') return;
		const reading = read(zone, seed, created);
		if (!reading || !move(reading)) return;
		aim?.(reading);
		return reading;
	}

	function draw(view: EarthView, seed: number, here: string | undefined, entities: readonly RenderedEntity[],
		zoneFor: (zoneId: string) => GameZoneView | undefined,
		burst?: (hit: Parameters<EarthView['blast']>, level: number | void) => void) {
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
			const now = sync(zone, seed, readings.has(zone.replica) ? undefined : row.id);
			const prior = sent.get(row.zoneId);
			if (!now || now === prior) continue;
			const { report: { x, y, cuts }, pools } = now;
			if (!same(prior?.report.cuts, cuts)) {
				if (!view.observeEarth(seed, x, y, cuts, pools)) continue;
			} else if (!same(prior?.pools, pools) && !view.observePools(seed, x, y, pools)) continue;
			sent.set(row.zoneId, now);
		}
		for (const id of sent.keys()) if (!visible.has(id)) sent.delete(id);
		for (const effect of blasts) {
			if (view !== effect.view) continue;
			const level = view.blast(...effect.hit);
			burst?.(effect.hit, level);
		}
		blasts.length = 0;
	}

	return { sync, draw, blast };
}
