import { AIRFIELD_ZONE } from '#mobpit';
import type { Instruments } from './state.ts';

/** Keep this pilot's guest slot on the trip back from the market.
 * A player label selects a different local identity in the same browser. */
export function guestAirfield(params: URLSearchParams) {
	const query = new URLSearchParams({ world: 'habitats', zone: AIRFIELD_ZONE });
	for (const key of ['player', 'name']) {
		const value = params.get(key);
		if (value) query.set(key, value);
	}
	return '/mobpit/webgpu/?' + query;
}

/** Destinations are runway centres and helipads in field coordinates.
 * The optional cruise director uses the same survey as the cockpit chart. */
export const stations = [
	{ name: 'Kestrel field', x: 216, y: 0, elevation: 0, strip: '09 / 27', half: 216, north: false },
	{ name: 'North strip', x: 603, y: 510, elevation: 18, strip: '36 / 18', half: 174, north: true },
	{ name: 'Relay peak', x: -594, y: 546, elevation: 162, strip: 'Helipad' },
	{ name: 'East channel', x: 2340, y: 0, elevation: 24, strip: '09 / 27', half: 270, north: false },
	{ name: 'Cape light', x: -2178, y: -1278, elevation: 63, strip: 'Helipad' },
	{ name: 'Breakwater', x: -8334, y: 864, elevation: 9, strip: '09 / 27', half: 216, north: false },
	{ name: 'Coppercross', x: -16326, y: 1620, elevation: 16, strip: '09 / 27', half: 360, north: false },
	{ name: 'Coppercross apron', x: -16366, y: 1689, elevation: 16, strip: 'Helipad' }
];

// The signed half length gives the GPU chart both the runway axis
// and the location of both thresholds. A zero denotes a landing pad.
export const waypoints = stations.map(s => [s.x, s.y, s.elevation, (s.half ?? 0) * (s.north ? -1 : 1)]);

export type ApronTarget = 'market' | 'aircraft';

/** Front of the arrivals hall on the north edge of the apron. A fresh
 * interaction here changes rooms only after the pilot is back on foot. */
export function arrivals(s: Instruments, selected?: ApronTarget) {
	if (s.slot || s.phase) return;
	const dx = -16320 - s.x, dy = 1713.5 - s.y;
	const distance = Math.hypot(dx, dy);
	if (distance > 840) return;
	const enter = !s.air && !s.door && Math.abs(dx) < 2.6 && dy > -0.5 && dy < 3.8 && Math.abs(s.z - 16) < .3;
	// A pilot coming back through the market needs directions to the
	// nearest free door. Keep that choice as they walk away from the hall.
	const target: ApronTarget | undefined = s.closest && s.distance <= 840
		? selected ?? (enter ? 'aircraft' : 'market') : undefined;
	return { distance, bearing: Math.atan2(dy, dx), enter, target };
}

/** Show the nearest free step of each kind on this apron. A plane
 * taken to another strip can leave its spare behind the arrival camera.
 * Keep the closest door as a way home even outside the local fleet. */
export function apronDoors(s: Instruments) {
	const targets: { slot: number; x: number; y: number; z: number; distance: number }[] = [];
	for (let i = 0; i < s.anchors.length; i += 5) {
		const slot = s.anchors[i], x = s.anchors[i+1], y = s.anchors[i+2];
		if (s.anchors[i+4]) continue;
		const distance = Math.hypot(x - s.x, y - s.y);
		if (distance > 155 && slot !== s.closest) continue;
		const kind = slot % 2;
		if (!targets[kind] || targets[kind].distance > distance)
			targets[kind] = { slot, x, y, z: s.anchors[i+3], distance };
	}
	return targets.filter(Boolean).sort((a, b) => a.distance - b.distance);
}

export function nextDestination(index: number, slot: number) {
	do {
		index = (index + 1) % stations.length;
	} while (slot % 2 === 0 && !stations[index].half);
	return index;
}

export function course(s: Instruments, index: number) {
	const site = stations[index];
	const dx = site.x - s.x, dy = site.y - s.y;
	const distance = Math.hypot(dx, dy);
	const bearing = s.yaw - Math.atan2(dy, dx);
	const height = s.z - site.elevation;
	if (s.slot % 2 || !site.half) {
		return { site, bearing, distance, height, runway: undefined };
	}
	// Select the end the pilot is pointed towards. Project onto the
	// runway axis so cross-track guidance still works after crossing it.
	const facing = site.north ? Math.sin(s.yaw) : Math.cos(s.yaw);
	const side = facing < 0 ? -1 : 1;
	const remaining = (site.north ? dy : dx) * side - site.half;
	const cross = (site.north ? dx : -dy) * side;
	const width = Math.max(15, remaining * .30);
	const final = Math.abs(facing) > .90 && Math.abs(cross) < width &&
		remaining < 760 && remaining > -site.half * 1.48 && s.air;
	const end = site.strip.split(' / ')[side > 0 ? 0 : 1];
	const runway = final ? { remaining, end, cross } : undefined;
	return { site, distance, bearing, height, runway };
}

export type Course = ReturnType<typeof course>;

/** Effective coasting time after releasing cyclic at this speed.
 * Fit to neutral-input stops from 1 to 30 m/s in the fixed-step flight
 * simulation. The cockpit chart uses this curve too (instruments.wgsl). */
export function coastSeconds(speed: number) {
	return .63 + speed * (.054 - .000655 * speed);
}

export function hoverCue(s: Instruments, route: Course) {
	const dx = route.site.x - s.x, dy = route.site.y - s.y;
	const coast = coastSeconds(s.speed);
	const range = Math.max(12, route.distance, s.speed * coast);
	const sin = Math.sin(s.yaw), cos = Math.cos(s.yaw);
	// Heading up, with CSS positive Y down the screen.
	function screen(x: number, y: number) {
		return { x: (sin*x - cos*y) / range, y: -(cos*x + sin*y) / range };
	}
	return {
		pad: screen(dx, dy),
		stop: screen(s.vx * coast, s.vy * coast),
		settled: route.distance <= 5.5 && s.speed < 1.5
	};
}

export function approachHint(s: Instruments, route: Course, pad: boolean): [string, string] | undefined {
	const throttle = pad ? 'RT' : 'W';
	const descend = pad ? 'LT' : 'S';
	if (s.slot % 2) {
		const { distance, site, height } = route;
		const closing = ((site.x - s.x)*s.vx + (site.y - s.y)*s.vy) / Math.max(distance, .01);
		if (closing > 4 && distance <= closing * (coastSeconds(s.speed) + .25)) {
			return [pad ? 'L' : 'Arrows', 'Release cyclic to hover'];
		}
		if (height < 0 && (distance < 44 || distance < closing * (4 + (26 - height) / 9))) {
			return [throttle, 'Climb above the landing site'];
		}
		if (distance <= 5.5 && s.speed < 1.5 && height > 0 && s.climb < .5) {
			return [descend, site.half ? 'Lower onto the runway' : 'Lower onto the pad'];
		}
		return;
	}
	const { runway, height } = route;
	if (!runway) return;
	const { remaining, cross } = runway;
	if (remaining > 20 && Math.abs(cross) > 7) {
		const right = cross > 0;
		return [pad ? (right ? 'RB' : 'LB') : (right ? 'D' : 'A'), 'Line up with the centreline'];
	}
	if (remaining < -46 && height > 52 || remaining < -190 && height > 12) {
		return [pad ? 'RT + L ↓' : 'W + ↓', 'Too high   ·   Go around'];
	}
	if (remaining > 18 && height < -1) return [pad ? 'L ↓' : '↓', 'Climb above the runway'];
	// Allow for the propeller winding down and a period at idle. Prompt
	// for the flare separately from the initial reduction in power.
	const reduce = Math.max(88, .069 * s.speed * s.speed - 26);
	const lower = Math.min(290, Math.max(48, height * 2.18 - 30));
	if (remaining <= lower && height > 0 && s.climb < 1) {
		return [pad ? 'LT + L ↑' : 'S + ↑', 'Descend and brake on touchdown'];
	}
	if (s.speed > 43 && s.power > .29 && remaining <= reduce) {
		return [descend, 'Reduce power for landing'];
	}
	if (s.airspeed < 19 && remaining > 65) return [throttle, 'Maintain approach speed'];
}
