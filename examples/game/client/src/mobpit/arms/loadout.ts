// The yard accepts a pair and a shared pouch on entry to a match.
// Device preferences survive a late edit and the end of a match.
import { LOADOUTS, loadoutAt, GUN_IDS, type GunId } from './loadouts.ts';
import { fitted } from './attachments.ts';

export const KEY = 'mobpit.arms.loadout.v1';
/** What may be chosen, as the room allows (server/rooms/src/zone/arms/loadout.rs `PRIMARIES`, `SIDEARMS`). */
export const PRIMARIES: readonly GunId[] = ['assault', 'rifle', 'shotgun', 'laser'];
export const SIDEARMS: readonly GunId[] = ['pistol', 'laser'];
/** Grenades and canisters share three places in the pouch: each canister takes a grenade's (thrown.rs `carry`). */
export const POUCH_PLACES = 3;

export type Kit = {
	primary: GunId;
	sidearm: GunId;
	/** 0 fragmentation, 1 sticky. */
	grenade: 0 | 1;
	/** Smoke canisters, 0 to 2. */
	smoke: 0 | 1 | 2;
	/** The parts byte of each firearm, kept for every one chosen so far: switching back finds them as left. */
	parts: Partial<Record<GunId, number>>;
};

/** As the room fills a pouch without a loadout: the carbine and the pistol, two fragmentation grenades and a canister. */
export const DEFAULT: Kit = { primary: 'assault', sidearm: 'pistol', grenade: 0, smoke: 1, parts: {} };

/** A kit read from anywhere, kept only as far as the table allows it: anything else falls back to the default's. */
export function valid(raw: unknown): Kit {
	const r = (raw ?? {}) as Partial<Kit>;
	const primary = PRIMARIES.includes(r.primary as GunId) ? (r.primary as GunId) : DEFAULT.primary;
	let sidearm = SIDEARMS.includes(r.sidearm as GunId) ? (r.sidearm as GunId) : DEFAULT.sidearm;
	if (sidearm === primary) sidearm = 'pistol';
	const parts: Partial<Record<GunId, number>> = {};
	for (const [id, byte] of Object.entries(r.parts ?? {}))
		if (GUN_IDS.includes(id as GunId) && Number.isInteger(byte) && fitted(id as GunId, byte as number))
			parts[id as GunId] = byte as number;
	return {
		primary,
		sidearm,
		grenade: r.grenade === 1 ? 1 : 0,
		smoke: r.smoke === 0 || r.smoke === 2 ? r.smoke : 1,
		parts
	};
}

/** The wire's fields: room slots and each chosen firearm's parts. */
export function wireOf(k: Kit) {
	return {
		primary: LOADOUTS[k.primary].slot,
		sidearm: LOADOUTS[k.sidearm].slot,
		grenade: k.grenade,
		smoke: k.smoke,
		parts: [k.parts[k.primary] ?? 0, k.parts[k.sidearm] ?? 0] as [number, number]
	};
}

/** The accepted kit in MatchFighter. Keep the other three guns' fittings for later. */
export function matchKit(word: number, previous: Kit): Kit {
	const primary = loadoutAt(word & 15);
	const sidearm = loadoutAt((word >>> 4) & 15);
	return valid({
		primary,
		sidearm,
		grenade: (word >>> 8) & 1,
		smoke: (word >>> 9) & 3,
		parts: { ...previous.parts, [primary]: (word >>> 16) & 255, [sidearm]: word >>> 24 }
	});
}

type KeyValue = { getItem(key: string): string | null; setItem(key: string, value: string): void };

/** The device's stored kit. */
export function load(storage?: KeyValue): Kit {
	try {
		const raw = (storage ?? globalThis.localStorage)?.getItem(KEY);
		if (raw) {
			const parsed = JSON.parse(raw);
			if (parsed?.v === 1) return valid(parsed.kit);
		}
	} catch {
		/* a broken record is the default */
	}
	return valid(DEFAULT);
}

export function save(kit: Kit, storage?: KeyValue) {
	try {
		(storage ?? globalThis.localStorage)?.setItem(KEY, JSON.stringify({ v: 1, kit: valid(kit) }));
	} catch {
		/* private mode: kept for this page only */
	}
}
