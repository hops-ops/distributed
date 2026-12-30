import type { PoolLevels } from './pools.ts';
import { PIT_WORLD } from '#mobpit';

export type SurveyPoint = readonly [number, number];
export type WaterLevels = readonly [number, number, number, number];
export const SITE_KINDS = ['garden', 'tree', 'smithy', 'fall', 'vent'] as const;
export type SiteKind = typeof SITE_KINDS[number];
/** Three-bit fire state at a surveyed fuel anchor, in world metres. */
export type Burn = { x: number; y: number; heat: number; char: number };
/** Absolute elevations of a solid roof over one half-metre quad. */
export type SoilRoof = { base: number; top: number; below?: SoilRoof[] };
export type RoomSurvey = {
	readonly x: number;
	readonly y: number;
	/** Absolute water elevations at SW, SE, NW, NE room corners. */
	readonly levels: WaterLevels;
	/** 8×8 load-bearing ice cells, west to east and south to north. */
	readonly ice: string;
	/** Post index → metres removed, negative for a sealed depression. */
	earth?: { key: string; cuts: Map<number, number>; roofs?: Map<number, SoilRoof>; pools?: PoolLevels; poolKey?: string };
	burns?: Burn[];
} & Partial<Record<SiteKind, SurveyPoint | null>>;
export type SurfacePool = { level: number; bed: number };
export type WaterReading = { level: number; ice: boolean; live: boolean; above?: SurfacePool };
export type Landmark = { kind: SiteKind; x: number; y: number };

const ROOM = PIT_WORLD.roomSize;
const HALF = PIT_WORLD.half;
const clamp = (n: number) => Math.max(0, Math.min(1, n));
export const roomKey = (x: number, y: number) => `${x}:${y}`;
export const owner = (wx: number, wy: number): [number, number] => [Math.floor((wx + HALF) / ROOM), Math.floor((wy + HALF) / ROOM)];
const finite = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value);
const point = (value: unknown): value is [number, number] => Array.isArray(value) && value.length === 2 && value.every(v => finite(v) && Math.abs(v) <= HALF);
const intensity = (value: unknown): value is number => finite(value) && Number.isInteger(value) && value >= 0 && value <= 7;

/** Accept only the bounded, resident-room snapshot supplied by the local
 * renderer. Parsing happens at the chart's cadence, never during a draw. */
export function parseRoomSurveys(json: string): RoomSurvey[] | undefined {
	let raw: unknown;
	try { raw = JSON.parse(json); } catch { return undefined; }
	if (!Array.isArray(raw)) return undefined;
	const rooms = new Map<string, RoomSurvey>();
	for (const entry of raw) {
		if (!entry || typeof entry !== 'object') continue;
		const { x, y, levels, ice } = entry as Record<string, unknown>;
		if (!finite(x) || !finite(y) || !Number.isInteger(x) || !Number.isInteger(y) ||
			Math.max(Math.abs(x), Math.abs(y)) > PIT_WORLD.maxRoom ||
			!Array.isArray(levels) || levels.length !== 4 || !levels.every(finite) ||
			typeof ice !== 'string' || !/^[01]{64}$/.test(ice)) continue;
		const survey: RoomSurvey = { x, y, levels: [levels[0]!, levels[1]!, levels[2]!, levels[3]!], ice };
		const { burns, earth, roofs, pools } = entry as Record<string, unknown>;
		// Compute the cache key just once at survey time. Unchanged rooms
		// keep sharing the original worker tile.
		if (Array.isArray(earth) && earth.length > 0 && earth.length <= 8192 &&
			earth.every(post => Array.isArray(post) && post.length === 2 && Number.isInteger(post[0]) &&
				post[0] >= 0 && post[0] < 8192 && finite(post[1]) && Math.abs(post[1]) <= 11.01)) {
			survey.earth = { key: JSON.stringify(earth), cuts: new Map(earth) };

			// A skylight can change the roof without touching the floor.
			// Malformed or absent roofs must not erase a valid bed survey.
			if (Array.isArray(roofs) && roofs.length > 0 && roofs.length <= 8192 * 5 &&
				roofs.every(r => Array.isArray(r) && r.length === 3 && Number.isInteger(r[0]) &&
					r[0] >= 0 && r[0] < 8192 && finite(r[1]) && finite(r[2]) &&
					r[1] > -100 && r[2] < 100 && r[1] < r[2])) {
				survey.earth.roofs = new Map();
				for (const [i, base, top] of roofs) {
					const deck = survey.earth.roofs.get(i);
					if (deck) (deck.below ??= []).push({ base, top });
					else survey.earth.roofs.set(i, { base, top });
				}
				survey.earth.key += JSON.stringify(roofs);
			}
		}
		if (Array.isArray(pools) && pools.length > 0 && pools.length <= 8192 && pools.every(p => Array.isArray(p)
			&& p.length === 2 && Number.isInteger(p[0]) && p[0] >= 0 && p[0] < 8192
			&& (p[1] === null || finite(p[1]) && p[1] >= -14.601 && p[1] <= 0))) {
			const geometry: NonNullable<RoomSurvey['earth']> = survey.earth ?? { key: '', cuts: new Map() };
			geometry.pools = new Map(pools);
			geometry.poolKey = [...geometry.pools].map(([i, h]) => `${i}:${h === null ? 'dry' : Math.round(h * 100)}`).join(',');
			survey.earth = geometry;
		}
		if (Array.isArray(burns) && burns.length <= 100) {
			for (const cell of burns) {
				if (!Array.isArray(cell)) continue;
				const [p, heat, char] = cell;
				if (point(p) && intensity(heat) && intensity(char) && (heat || char)) {
					(survey.burns ??= []).push({ x: x * ROOM + p[0], y: y * ROOM + p[1], heat, char });
				}
			}
		}
		for (const kind of SITE_KINDS) {
			const value = (entry as Record<string, unknown>)[kind];
			if (point(value)) survey[kind] = [value[0], value[1]];
		}
		rooms.set(roomKey(x, y), survey);
	}
	return [...rooms.values()].sort((a,b) => a.y - b.y || a.x - b.x);
}

/** The same bilinear water field as the authority, in room-local metres. */
export function waterLevel(survey: RoomSurvey, x: number, y: number): number {
	const u = clamp((x + HALF) / ROOM), v = clamp((y + HALF) / ROOM);
	const [a, b, c, d] = survey.levels;
	return (a * (1-u) + b*u) * (1-v) + (c * (1-u) + d*u) * v;
}

export function iceAt(survey: RoomSurvey, x: number, y: number): boolean {
	const col = Math.min(7, Math.floor(clamp((x + HALF) / ROOM) * 8));
	const row = Math.min(7, Math.floor(clamp((y + HALF) / ROOM) * 8));
	return survey.ice[row * 8 + col] === '1';
}

/** A one-centimetre raster key avoids remaking textures for imperceptible
 * changes; pointer and passage readings still use the exact live levels. */
export function rasterKey(survey: RoomSurvey): string {
	return survey.levels.map(v => Math.round(v * 100)).join(':') + ':' + survey.ice + (survey.earth?.key ?? '') + '|' + (survey.earth?.poolKey ?? '');
}

/** Compare the exact live readings without serializing the survey again. */
export function sameSurvey(a: RoomSurvey, b: RoomSurvey): boolean {
	if (a.ice !== b.ice || a.earth?.key !== b.earth?.key ||
		!a.levels.every((level, i) => level === b.levels[i]) ||
		SITE_KINDS.some(kind => a[kind]?.[0] !== b[kind]?.[0] || a[kind]?.[1] !== b[kind]?.[1])) return false;
	const left = a.earth?.pools, right = b.earth?.pools;
	if ((left?.size ?? 0) !== (right?.size ?? 0)) return false;
	if (left) for (const [i, level] of left) if (right?.get(i) !== level) return false;
	return true;
}

export function waterReading(survey: RoomSurvey | undefined, x: number, y: number): WaterReading {
	return survey ? { level: waterLevel(survey, x, y), ice: iceAt(survey, x, y), live: true } :
		{ level: PIT_WORLD.waterLevel, ice: false, live: false };
}

export function landmarks(surveys: Iterable<RoomSurvey>): Landmark[] {
	const out: Landmark[] = [];
	for (const room of surveys) for (const kind of SITE_KINDS) {
		const p = room[kind];
		if (p) out.push({ kind, x: room.x * ROOM + p[0], y: room.y * ROOM + p[1] });
	}
	return out;
}
