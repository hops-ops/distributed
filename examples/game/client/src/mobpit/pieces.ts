/**
 * The stones of old walls, from the rooms to the renderer and to the predictor.
 * Each part of a building of which something is gone is an entity of its own, and
 * so is each thing that came loose, and each part of the list of what players built.
 */
import { campFields, isCamp, isLoose, isPit, isRuin, looseFields, pitFields, ruinFields } from '#mobpit';
import type { PiecesReport } from '#mobpit';
import type { RenderedEntity } from '@hops-ops/distributed/game';
import { parseRoom } from './client.ts';

export interface PiecesView {
	/** Returns what the hero collides with in their room, where that changed. */
	observePieces(packet: string): string | undefined;
}

/** How often stones that lie still are looked at (ms). */
const STILL = 100;

type Block = { ruin: Uint8Array; built: Uint8Array; city: Uint8Array; parking: Uint8Array; loose: string };

export function sameBytes(a: Uint8Array | undefined, b: Uint8Array): boolean {
	if (!a || a.length !== b.length) return false;
	for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
	return true;
}

/** Two bits per member. Missing bytes describe an intact building. */
export function cityStanding(damage: Uint8Array | undefined, member: number): boolean {
	return (((damage?.[member >> 2] ?? 0) >> ((member & 3) * 2)) & 3) !== 3;
}

function byRoom(rendered: readonly RenderedEntity[], is: (row: RenderedEntity) => boolean, bytes: (row: RenderedEntity) => Uint8Array) {
	const parts = rendered.filter(row => !row.stale && is(row)).sort((a, b) => a.id - b.id);
	const rooms = new Map<string, Uint8Array[]>();
	for (const part of parts) {
		const room = rooms.get(part.zoneId) ?? [];
		room.push(bytes(part));
		rooms.set(part.zoneId, room);
	}
	return rooms;
}

/** What stands no longer of the building in each room, part by part. */
export const ruins = (rendered: readonly RenderedEntity[]) => byRoom(rendered, isRuin, row => ruinFields(row).damage);

/** What players built in each room, part by part. */
export const camps = (rendered: readonly RenderedEntity[]) => byRoom(rendered, isCamp, row => campFields(row).records);

/** All parts of a building together. */
export function whole(parts: readonly Uint8Array[]): Uint8Array {
	const all = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
	let at = 0;
	for (const part of parts) {
		all.set(part, at);
		at += part.length;
	}
	return all;
}

export function pieces(tell: (report: PiecesReport) => void) {
	// The renderer keeps News for the watched neighbourhood, including
	// rooms whose meshes are still streaming. Invalidate on remount or a
	// new world, and forget rooms as soon as the subscription goes away.
	const sent = new Map<string, Block>();
	let previous: PiecesView | undefined;
	let world: number | undefined;
	let next = 0;
	let focus: string | undefined;
	return {
		refresh(view: PiecesView, rendered: readonly RenderedEntity[], now: number, here: string | undefined, seed: number) {
			if (view !== previous || world !== seed) {
				sent.clear();
				previous = view;
				world = seed;
				next = 0;
			}
			// An already watched neighbour can become our prediction context.
			const crossing = focus !== here;
			focus = here;
			if (now < next && !crossing) return;
			const loose = new Map<string, unknown[]>();
			let moving = false;
			for (const row of rendered) {
				if (row.stale || !isLoose(row)) continue;
				const { pieces, still, x, y, z, qx, qy, qz, qw } = looseFields(row);
				moving ||= !still;
				const rows = loose.get(row.zoneId) ?? [];
				rows.push({ id: row.id, still, at: [x, y, z], turn: [qx, qy, qz, qw], pieces: [...pieces] });
				loose.set(row.zoneId, rows);
			}
			next = moving ? 0 : now + STILL;
			const news: string[] = [];
			const unseen = new Set(sent.keys());
			const broken = ruins(rendered), added = camps(rendered);
			for (const row of rendered) {
				if (row.stale || !isPit(row)) continue;
				const at = parseRoom(row.zoneId);
				if (!at) continue;
				const { ruin: count, built: lists, cityDamage, parking } = pitFields(row);
				unseen.delete(row.zoneId);
				const parts = broken.get(row.zoneId) ?? [], records = added.get(row.zoneId) ?? [];
				const stones = loose.get(row.zoneId);
				const state = stones ? JSON.stringify(stones) : '';
				const last = sent.get(row.zoneId);
				// Who comes late or comes back gets the parts over some patches. Until
				// then the last whole one counts, or old damage would look like a new blow.
				const ruin = parts.length < count ? last?.ruin : whole(parts);
				const built = records.length < lists ? last?.built : whole(records);
				if (!ruin || !built) continue;
				if (!(crossing && row.zoneId === here) && last && last.loose === state &&
					sameBytes(last.ruin, ruin) && sameBytes(last.built, built) && sameBytes(last.city, cityDamage) && sameBytes(last.parking, parking)) continue;
				sent.set(row.zoneId, { ruin, built, city: cityDamage.slice(), parking: parking.slice(), loose: state });
				news.push(JSON.stringify({ rx: at[0], ry: at[1], damage: [...ruin], built: [...built], city: [...cityDamage], parking: [...parking], loose: stones ?? [] }));
			}
			for (const id of unseen) sent.delete(id);
			if (news.length === 0) return;
			const report = view.observePieces('[' + news.join(',') + ']');
			if (report === undefined) return;
			const { damage, built, city, parking, loose: lying, ...room } = JSON.parse(report);
			tell({ ...room, damage: Uint8Array.from(damage), built: Uint8Array.from(built ?? []), city: Uint8Array.from(city ?? []), parking: Uint8Array.from(parking ?? []), loose: Uint8Array.from(lying) });
		}
	};
}
