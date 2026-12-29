// Matches game_sim::mobpit::arms. No new packet, so movement prediction,
// input pacing and acknowledgements all follow the usual PitInput path.
import { BUTTON, type PitInput } from '#mobpit';
import { LOADOUTS, type GunId } from './loadouts.ts';
import { wireOf, type Kit } from './loadout.ts';
import type { Shot } from './gunplay.ts';
import type { Kind } from './thrown.ts';

export const ORDER: readonly GunId[] = ['assault', 'rifle', 'shotgun', 'pistol', 'laser'];
export const DEG = Math.PI / 180;
export const wrap = (n: number) => Math.atan2(Math.sin(n), Math.cos(n));
export const serial = (id: number) => ((id - 1) % 1023) + 1;
export const height = (stance: number) => (stance === 2 ? 0.59 : stance === 1 ? 1.14 : 1.5);
export const grenadeWord = (kind: Kind, held: boolean, lob: boolean) => kind + (held ? 1 : lob ? 7 : 4);

export type Action = {
	id: GunId;
	parts: number;
	seed: number;
	smoke?: 0 | 1 | 2;
	ads: boolean;
	sprint: boolean;
	stance: number;
	sliding?: boolean;
	lean: number;
	reload: boolean;
	jump: boolean;
	strike: boolean;
	shot?: Shot;
	delay: number;
	gear: number;
};

export function armed(input: PitInput, a: Action): PitInput {
	const code = LOADOUTS[a.id].slot | (a.ads ? 16 : 0);
	const flags = (a.jump ? BUTTON.jump : 0) | (a.strike ? BUTTON.attack : 0) | (a.shot ? BUTTON.fire : 0);
	const stance = a.sprint ? 3 : a.stance;
	// Seven is unused by the seven signed lean steps. During a slide the player cannot lean.
	const lean = a.sliding ? 7 : Math.round(Math.max(-1, Math.min(1, a.lean)) * 3) + 3;
	// The peer mesh uses a compact seed with the same six finishes.
	// Code zero keeps the default split for existing profiles.
	const pouch = a.smoke === 0 ? 1 : a.smoke === 2 ? 2 : 0;
	const sequence = a.shot ? serial(a.shot.id) : a.gear | ((a.seed % 12) << 4) | (pouch << 8);
	// Only the centre of the shotgun pattern goes over the wire. The room
	// sweeps each pellet using the serial as the pattern seed.
	const offset = a.shot?.pellets.length === 1 ? a.shot.pellets[0] : a.shot?.centre;
	return {
		mx: input.mx,
		my: input.my,
		buttons: (input.buttons & BUTTON.explore) | BUTTON.aim | flags | (code * BUTTON.seedOne),
		yaw: wrap(input.yaw - DEG * (offset?.x ?? 0)),
		pitch: Math.max(-1.5, Math.min(1.5, input.pitch + DEG * (offset?.y ?? 0))),
		shot: sequence | (stance << 10) | (lean << 12) | (a.reload ? 0x8000 : 0),
		delayMs: ((a.parts & 255) << 8) | Math.max(0, Math.min(255, Math.round(a.delay)))
	};
}

// A join or edit is one idle frame. With no shot or grenade in this frame,
// the serial can carry the pouch and the delay can carry the second fit.
export function enlist(input: PitInput, kit: Kit, gear: number): PitInput {
	const { primary, sidearm, parts, grenade, smoke } = wireOf(kit);
	return {
		mx: input.mx,
		my: input.my,
		buttons: (input.buttons & BUTTON.explore) | BUTTON.aim | (primary * BUTTON.seedOne),
		yaw: wrap(input.yaw),
		pitch: input.pitch,
		shot: gear | (sidearm === LOADOUTS.laser.slot ? 16 : 0) | (grenade << 5) | (smoke << 6) | (3 << 12),
		delayMs: (parts[0] << 8) | parts[1]
	};
}

/** A single player update carries both words. A stowed weapon has no bytes. */
export function weaponState(bytes: Uint8Array): { arms?: number; ammo?: number } {
	if (bytes.byteLength !== 8) return {};
	const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
	return { arms: view.getUint32(0, true), ammo: view.getUint32(4, true) };
}

export function inventory(word: number) {
	return {
		mag: word & 255,
		reserve: (word >>> 8) & 255,
		heat: ((word >>> 16) & 255) / 255,
		grenades: (word >>> 24) & 3,
		smoke: (word >>> 26) & 3,
		finish: word >>> 28
	};
}
