// Fathom Range as the client knows it: the same table the room
// reads (`server/sim/src/mobpit/arms/range.rs`), where each target stands at a room tick,
// and what the panel says of a hit the room judged. Pure: no scene, no DOM.
//
// A moving target is a function of the room tick alone, so the client draws
// it where the room, rewound to the tick the shooter saw, judges it, without a
// byte on the wire. `client/tests/range-cases.json` holds both sides to it.

import TABLE from './range.json' with { type: 'json' };
import { dropAt } from './flight.ts';
import { pointsAt, type Gun } from './loadouts.ts';
import { YARD, LANE } from './yard-site.ts';

const m = (cm: number) => cm / 100;
const [lane, banks, wall] = TABLE as number[][];
const HEAD = 3;

/** The lane, in the range room's own frame (metres; x east, y north). */
export const RANGE = {
	zoneX: LANE.zoneX,
	zoneY: LANE.zoneY,
	x: m(lane[0]),
	firing: m(lane[1]),
	halfWidth: m(lane[2]),
	berm: [m(lane[3]), m(lane[4]), m(lane[5])] as const,
	banks: [m(banks[0]), m(banks[1]), m(banks[2])] as const,
	station: [m(lane[0]) + m(banks[3]), m(lane[1])] as const,
	wallStation: [m(lane[0]) + m(banks[4]), m(lane[1])] as const,
	riseMs: banks[5],
	wall: {
		x: m(lane[0]) + m(wall[1]),
		y: m(lane[1]) + m(wall[0]),
		width: m(wall[2]),
		height: m(wall[3]),
		foot: m(wall[4]),
		thickness: m(wall[5])
	},
	floor: YARD.floor,
	/** A target's height and facing: a standing person's capsules facing the firing line (south). */
	height: 1.74,
	facing: -Math.PI / 2
} as const;

export type RangeTarget = {
	distance: number;
	across: number;
	sweep: number;
	period: number;
	health: number;
	moving: boolean;
};

export const TARGETS: readonly RangeTarget[] = (TABLE as number[][]).slice(HEAD).map((r) => ({
	distance: m(r[0]),
	across: m(r[1]),
	sweep: m(r[2]),
	period: r[3],
	health: r[4],
	moving: r[2] > 0 && r[3] > 0
}));

const stations = [...new Set(TARGETS.map((t) => t.distance))];

/** Reference values at the marked distances, for a direct shot with a level bore.
 * The range receipt uses the actual path to the contact, including lateral offset. */
export function rangeCard(g: Gun) {
	return stations.map((metres) => ({
		metres,
		hit: metres > g.range ? undefined : {
			torso: pointsAt(g, metres),
			head: pointsAt(g, metres, 'head'),
			ms: g.speed ? Math.round((1000 * metres) / g.speed) : 0,
			cm: g.speed ? Math.round(1000 * dropAt(g.speed, metres)) / 10 : 0
		}
	}));
}

/** Where target `i`'s feet stand at room tick `tick` (fractional), room-local: [x east, y north, z up]. */
export function feet(i: number, tick: number): [number, number, number] {
	const t = TARGETS[i];
	let across = t.across;
	if (t.moving) {
		const phase = (((tick % t.period) + t.period) % t.period) / t.period;
		across += t.sweep * Math.sin(2 * Math.PI * phase);
	}
	return [RANGE.x + across, RANGE.firing + t.distance, RANGE.floor];
}

/** Room-local: on the lane between its banks, from `margin` behind the firing line to the berm (range.rs `on_lane`). */
export const onLane = (x: number, y: number, margin = 0) =>
	Math.abs(x - RANGE.x) < RANGE.halfWidth + margin && y > RANGE.firing - margin && y < RANGE.firing + RANGE.berm[0];

/** Room-local: on the recoil wall's station mat (1.2 m across, with a little to spare). */
export const atWall = (x: number, y: number) =>
	Math.abs(x - RANGE.wallStation[0]) < 0.9 && Math.abs(y - RANGE.wallStation[1]) < 0.9;

/** A hit the room judged (PitEvent::RangeHit), as the panel shows it. */
export type RangeHit = {
	by: number;
	shot: number;
	round: number;
	target: number;
	zone: number;
	damage: number;
	down: boolean;
	distance: number;
	time: number;
};

const REGIONS: Record<number, string> = {
	0: 'Torso',
	1: 'Head',
	2: 'Limb',
	3: 'Left arm',
	4: 'Right arm',
	5: 'Left leg',
	6: 'Right leg'
};

/**
 * The panel's line for a hit, every figure the room's own: the region it names, the points that round
 * would take from a person there, the distance it flew to the target (centimetres on the wire, shown to the tenth of a
 * metre) and its time of flight from the muzzle (milliseconds; a lance's beam is instant).
 */
export function hitLine(h: RangeHit) {
	const target = TARGETS[h.target];
	return {
		region: REGIONS[h.zone] ?? 'Body',
		damage: String(h.damage),
		distance: (h.distance / 100).toFixed(1) + ' m',
		time: h.time ? h.time + ' ms' : 'instant',
		target: target ? `${target.distance} m ${target.moving ? 'moving' : 'still'}` : '',
		down: h.down
	};
}

/** A burst ends when the trigger has rested this long (ms). */
export const BURST_GAP_MS = 700;
/** The most marks a burst keeps on the wall: a full assault magazine and more. */
export const WALL_MARKS = 48;
/** Which burst a mark belongs to, and where to keep the next (pure, for the unit tests). */
export class WallMarks {
	current: [number, number][] = [];
	previous: [number, number][] = [];
	#last = -Infinity;
	/** A round of this traveller's met the board at (across, up) metres from its foot's centre, at `now` (ms). */
	add(across: number, up: number, now: number) {
		if (now - this.#last > BURST_GAP_MS && this.current.length) {
			this.previous = this.current;
			this.current = [];
		}
		this.#last = now;
		if (this.current.length < WALL_MARKS) this.current.push([across, up]);
	}
	clear() {
		this.current = [];
		this.previous = [];
		this.#last = -Infinity;
	}
}

/** Whether a point the room reported, room-local, lies on the recoil wall's face toward the firing line. */
export function onWall(x: number, y: number, z: number) {
	const w = RANGE.wall;
	return (
		Math.abs(x - w.x) < w.width / 2 + 0.02 &&
		Math.abs(y - (w.y - w.thickness / 2)) < 0.06 &&
		z > RANGE.floor + w.foot - 0.02 &&
		z < RANGE.floor + w.foot + w.height + 0.02
	);
}
