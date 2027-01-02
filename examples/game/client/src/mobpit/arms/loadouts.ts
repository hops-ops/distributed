// Field arms, in the room's slot order (server/sim/src/mobpit/arms/loadouts.rs).
// Angles are degrees, distances metres, times seconds. The room owns ammunition
// and damage. These numbers shape how a weapon handles before its verdict.
import type { Optic } from './optic.ts';

export type GunId = 'pistol' | 'rifle' | 'assault' | 'shotgun' | 'laser' | 'launcher';
export type MeleeId = 'fists' | 'sword' | 'spatula' | 'hammer';
export type LoadoutId = GunId | MeleeId;

export type Spread = {
	/** Half-angle of the cone from the hip and fully sighted. */
	hip: number;
	ads: number;
	/** Added at full walking speed and while airborne. */
	move: number;
	air: number;
	/** Multiplier while crouched or prone. */
	crouch: number;
	/** Bloom per shot, its ceiling and how fast it settles (per second). */
	bloom: number;
	max: number;
	settle: number;
};

export type Kick = {
	/** View climb and drift per shot. The pattern repeats from `loop`. */
	pattern: readonly (readonly [up: number, side: number])[];
	loop: number;
	/** Random share of each step, sighted scale and recentring speed (1/s). */
	jitter: number;
	ads: number;
	recover: number;
	/** Seconds without a shot before the pattern starts over. */
	reset: number;
};

export type Gun = {
	kind: 'gun';
	slot: number;
	name: string;
	model: string;
	label: string;
	automatic: boolean;
	/** Seconds between shots. */
	interval: number;
	magazine: number;
	reserve: number;
	/** Seconds for a reload with a round chambered, and from empty. */
	reload: number;
	reloadEmpty: number;
	/** Fraction of the reload at which the rounds are in the weapon. */
	loaded: number;
	/** Loads one round at a time (pump shotgun). */
	singly?: { start: number; shell: number; finish: number };
	pellets: number;
	/** Damage at close range and beyond the far distance. */
	damage: readonly [near: number, far: number];
	falloff: readonly [near: number, far: number];
	range: number;
	head: number;
	limb: number;
	spread: Spread;
	kick: Kick;
	/** Seconds to raise the sights, magnification and optional scope overlay. */
	adsTime: number;
	zoom: number;
	scope?: boolean;
	/** A scope drawn through: the eyepiece on the model and the view around it (optic.ts). The lens magnifies by `zoom`. */
	optic?: Optic;
	/** Seconds before a shot after sprinting, to raise the weapon, and to lower it before another rises. */
	sprintOut: number;
	draw: number;
	putAway: number;
	/** Movement speed scale carried and sighted. */
	move: number;
	adsMove: number;
	/** Beam weapons heat up instead of emptying a magazine. */
	heat?: { shot: number; cool: number; vent: number };
	bounces?: number;
	/** One tracer per this many rounds. */
	tracer: number;
	/** Metres a second a round leaves at, 0 for a beam (judged at once), and the millimetres of timber it can pass through (flight.ts). */
	speed: number;
	penetration: number;
	/** With the sights up, metres the eye sits behind the sight, when a fitted optic sets it (viewmodel.ts `ads.eye` otherwise). */
	adsEye?: number;
	/** The parts fitted (attachments.ts): the room's parts byte, 0 or absent for none. */
	parts?: number;
	/** What a muzzle part does to the report and the flash: shares of the weapon's own level, how far it carries and the flash's size (0 hidden). Absent: all 1. */
	report?: { level: number; carry: number; flash: number };
};

export type Melee = { kind: 'melee'; slot: number; name: string; label: string; damage: number; range: number };
export type Loadout = Gun | Melee;

const climb = (steps: number, up: number, drift: number, turn: number): [number, number][] =>
	Array.from({ length: steps }, (_, i) => [
		// A burst climbs hard, then walks side to side around a held aim.
		up * (i < 3 ? 1.25 : i < 8 ? 1 : 0.55),
		drift * Math.sin((i + 1) * turn) * (i < 3 ? 0.35 : 1)
	]);

export const LOADOUTS = {
	fists: { kind: 'melee', slot: 0, name: 'Empty hands', label: 'Hands', damage: 12, range: 1.35 },
	sword: { kind: 'melee', slot: 1, name: 'Sword & shield', label: 'Sword', damage: 24, range: 1.85 },
	pistol: {
		kind: 'gun', slot: 2, name: 'DW-9 Striker', model: 'pistol', label: 'Pistol', automatic: false, interval: 0.14,
		magazine: 12, reserve: 48, reload: 1.45, reloadEmpty: 1.75, loaded: 0.7, pellets: 1,
		damage: [34, 20], falloff: [12, 34], range: 90, head: 1.6, limb: 0.9,
		spread: { hip: 1.5, ads: 0.1, move: 1.1, air: 3.2, crouch: 0.75, bloom: 0.62, max: 3.4, settle: 9 },
		kick: { pattern: climb(12, 1.05, 0.32, 1.9), loop: 4, jitter: 0.35, ads: 0.8, recover: 11, reset: 0.32 },
		adsTime: 0.17, zoom: 1.22, sprintOut: 0.13, draw: 0.3, putAway: 0.25, move: 1, adsMove: 0.86, tracer: 2, speed: 370, penetration: 120
	},
	rifle: {
		kind: 'gun', slot: 3, name: 'DW Fathom', model: 'rifle', label: 'Marksman rifle', automatic: false, interval: 1.12,
		magazine: 8, reserve: 32, reload: 2.25, reloadEmpty: 2.7, loaded: 0.7, pellets: 1,
		damage: [96, 82], falloff: [60, 140], range: 320, head: 2.1, limb: 0.85,
		spread: { hip: 4.6, ads: 0, move: 2.4, air: 6, crouch: 0.7, bloom: 1.8, max: 6.5, settle: 4.5 },
		kick: { pattern: [[3.6, 0.5]], loop: 0, jitter: 0.3, ads: 0.9, recover: 6.5, reset: 0.1 },
		adsTime: 0.3, zoom: 4.2, scope: true, optic: { lens: [0, 0.093, -0.108], radius: 0.0216, surround: 1.3 }, sprintOut: 0.24, draw: 0.5, putAway: 0.4, move: 0.92, adsMove: 0.52, tracer: 1, speed: 760, penetration: 450
	},
	assault: {
		kind: 'gun', slot: 4, name: 'DW-C7 Carbine', model: 'assault', label: 'Assault rifle', automatic: true, interval: 0.092,
		magazine: 30, reserve: 90, reload: 2.05, reloadEmpty: 2.45, loaded: 0.7, pellets: 1,
		damage: [27, 19], falloff: [26, 58], range: 160, head: 1.5, limb: 0.9,
		spread: { hip: 2.5, ads: 0.16, move: 1.5, air: 4.2, crouch: 0.72, bloom: 0.24, max: 4.6, settle: 7 },
		kick: { pattern: climb(30, 0.5, 0.34, 0.72), loop: 9, jitter: 0.28, ads: 0.78, recover: 12, reset: 0.26 },
		adsTime: 0.22, zoom: 1.38, sprintOut: 0.2, draw: 0.42, putAway: 0.35, move: 0.96, adsMove: 0.72, tracer: 3, speed: 880, penetration: 300
	},
	shotgun: {
		kind: 'gun', slot: 5, name: 'DW Breakwater', model: 'shotgun', label: 'Pump shotgun', automatic: false, interval: 0.82,
		magazine: 6, reserve: 24, reload: 0.56, reloadEmpty: 0.56, loaded: 0.78,
		singly: { start: 0.34, shell: 0.56, finish: 0.38 }, pellets: 8,
		damage: [17, 5], falloff: [6, 19], range: 38, head: 1.25, limb: 0.9,
		spread: { hip: 3.8, ads: 2.9, move: 0.8, air: 2.2, crouch: 0.85, bloom: 0.9, max: 5.2, settle: 5 },
		kick: { pattern: [[4.6, 0.9]], loop: 0, jitter: 0.4, ads: 0.88, recover: 7.5, reset: 0.1 },
		adsTime: 0.23, zoom: 1.18, sprintOut: 0.2, draw: 0.45, putAway: 0.38, move: 0.95, adsMove: 0.8, tracer: 2, speed: 400, penetration: 40
	},
	spatula: { kind: 'melee', slot: 6, name: 'Spatula', label: 'Spatula', damage: 2, range: 1.6 },
	hammer: { kind: 'melee', slot: 7, name: 'Hammer', label: 'Hammer', damage: 30, range: 1.7 },
	// The beam reflects off whatever it meets. The room resolves the same path.
	laser: {
		kind: 'gun', slot: 8, name: 'Prism Lance', model: 'laser', label: 'Laser', automatic: true, interval: 0.4,
		magazine: 0, reserve: 0, reload: 0, reloadEmpty: 0, loaded: 1, pellets: 1,
		damage: [42, 42], falloff: [100, 100], range: 100, head: 1.5, limb: 1,
		spread: { hip: 0.25, ads: 0, move: 0.2, air: 0.8, crouch: 1, bloom: 0.1, max: 0.6, settle: 6 },
		kick: { pattern: [[0.5, 0.12]], loop: 0, jitter: 0.5, ads: 0.7, recover: 14, reset: 0.1 },
		adsTime: 0.18, zoom: 1.3, sprintOut: 0.16, draw: 0.38, putAway: 0.32, move: 1, adsMove: 0.85,
		heat: { shot: 0.24, cool: 0.34, vent: 1.7 }, bounces: 4, tracer: 1, speed: 0, penetration: 0
	},
	// What its rocket does where it lands is the room's (server/rooms/src/zone/blast.rs `ROCKET`).
	launcher: {
		kind: 'gun', slot: 9, name: 'DW-84 Longshore', model: 'launcher', label: 'Rocket launcher', automatic: false, interval: 1,
		magazine: 1, reserve: 19, reload: 4, reloadEmpty: 4, loaded: 0.7, pellets: 1,
		damage: [100, 100], falloff: [200, 200], range: 200, head: 1, limb: 1,
		spread: { hip: 1.6, ads: 0, move: 1.2, air: 3, crouch: 0.7, bloom: 0, max: 4, settle: 5 },
		kick: { pattern: [[2.4, 0.4]], loop: 0, jitter: 0.3, ads: 0.9, recover: 5, reset: 0.1 },
		adsTime: 0.34, zoom: 1.3, sprintOut: 0.28, draw: 0.7, putAway: 0.55, move: 0.88, adsMove: 0.5, tracer: 1, speed: 90, penetration: 0
	}
} as const satisfies Record<LoadoutId, Loadout>;

/** Loadout ids by room slot. */
export const SLOT_IDS: readonly LoadoutId[] = ['fists', 'sword', 'pistol', 'rifle', 'assault', 'shotgun', 'spatula', 'hammer', 'laser', 'launcher'];
export const GUN_IDS: readonly GunId[] = ['pistol', 'rifle', 'assault', 'shotgun', 'laser', 'launcher'];

export const isGun = (id: LoadoutId | undefined): id is GunId => !!id && LOADOUTS[id].kind === 'gun';
export const gun = (id: GunId): Gun => LOADOUTS[id];
export const loadoutAt = (slot: number): LoadoutId => SLOT_IDS[slot] ?? 'fists';

/** Seconds a change of weapon takes before the new one can fire: the old one's put-away, then the new one's draw. Empty hands and blades take none. The room waits four fifths of it (arms.rs). */
export function swapTime(from: LoadoutId, to: LoadoutId) {
	return (isGun(from) ? gun(from).putAway : 0) + (isGun(to) ? gun(to).draw : 0);
}

type HitZone = 'head' | 'body' | 'limb';

/** Damage of one round or pellet after `distance` metres. */
export function damageAt(g: Gun, distance: number, zone: HitZone = 'body') {
	const [near, far] = g.falloff;
	const t = far <= near ? 0 : Math.max(0, Math.min(1, (distance - near) / (far - near)));
	const base = g.damage[0] + (g.damage[1] - g.damage[0]) * t;
	return base * (zone === 'head' ? g.head : zone === 'limb' ? g.limb : 1);
}

/** Ballistics::points rounds and caps a direct hit before accounting for cover. */
export function pointsAt(g: Gun, distance: number, zone: HitZone = 'body') {
	return Math.min(100, Math.max(1, Math.round(damageAt(g, distance, zone))));
}
