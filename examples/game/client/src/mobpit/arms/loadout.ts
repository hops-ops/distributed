// A traveller's loadout for Fathom Yard (ARMS-REQ-018): a primary, a sidearm,
// a grenade kind, how many smoke canisters, and the parts on each firearm.
// Kept on this device beside the firearm settings, versioned, and sent to the
// room whenever the traveller arrives in the yard's room or changes it there:
// the room checks it against the table and its answer, never this, is what
// the weapons carry (`fitted`). Everything is open to everyone.
import { LOADOUTS, GUN_IDS, type GunId } from './loadouts.ts';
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
	for (const [id, byte] of Object.entries(r.parts ?? {})) if (GUN_IDS.includes(id as GunId) && Number.isInteger(byte) && fitted(id as GunId, byte as number)) parts[id as GunId] = byte as number;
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
	return { primary: LOADOUTS[k.primary].slot, sidearm: LOADOUTS[k.sidearm].slot, grenade: k.grenade, smoke: k.smoke, parts: [k.parts[k.primary] ?? 0, k.parts[k.sidearm] ?? 0] as [number, number] };
}

type KeyValue = { getItem(key: string): string | null; setItem(key: string, value: string): void };

/** The device's stored kit. */
export function load(storage: KeyValue | undefined = globalThis.localStorage): Kit {
	try {
		const raw = storage?.getItem(KEY);
		if (raw) {
			const parsed = JSON.parse(raw);
			if (parsed?.v === 1) return valid(parsed.kit);
		}
	} catch {
		/* a broken record is the default */
	}
	return valid(DEFAULT);
}

export function save(kit: Kit, storage: KeyValue | undefined = globalThis.localStorage) {
	try {
		storage?.setItem(KEY, JSON.stringify({ v: 1, kit: valid(kit) }));
	} catch {
		/* private mode: kept for this page only */
	}
}
