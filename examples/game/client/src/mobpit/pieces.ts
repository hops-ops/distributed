/**
 * The stones of old walls, from the rooms to the renderer and to the predictor.
 * What stands is a field of a room's pit, and each thing that came loose is an
 * entity of its own.
 */
import { isLoose, isPit, looseFields, pitFields } from '#mobpit';
import type { PiecesReport } from '#mobpit';
import type { RenderedEntity } from '@hops-ops/distributed/game';
import { parseRoom } from './client.ts';

export interface PiecesView {
	/** Returns what the hero collides with in their room, where that changed. */
	observePieces(packet: string): string | undefined;
}

/** How often stones that lie still are looked at (ms). */
const STILL = 100;
/** How often a room is told again, which may have been built anew (ms). */
const AGAIN = 2000;

export function pieces(tell: (report: PiecesReport) => void) {
	const sent = new Map<string, { text: string; at: number }>();
	let next = 0;
	return {
		refresh(view: PiecesView, rendered: readonly RenderedEntity[], now: number) {
			if (now < next) return;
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
			for (const row of rendered) {
				if (row.stale || !isPit(row)) continue;
				const at = parseRoom(row.zoneId);
				if (!at) continue;
				const damage = [...pitFields(row).ruin];
				const text = JSON.stringify({ rx: at[0], ry: at[1], damage, loose: loose.get(row.zoneId) ?? [] });
				const last = sent.get(row.zoneId);
				if (last?.text === text && now - last.at < AGAIN) continue;
				sent.set(row.zoneId, { text, at: now });
				news.push(text);
			}
			if (news.length === 0) return;
			const report = view.observePieces('[' + news.join(',') + ']');
			if (report === undefined) return;
			const { damage, loose: lying, ...room } = JSON.parse(report);
			tell({ ...room, damage: Uint8Array.from(damage), loose: Uint8Array.from(lying) });
		}
	};
}
