import type { Instruments } from './state.ts';

/** Destinations are runway centres and helipads in field coordinates.
 * Navigation is advisory. Every control input still comes from the pilot. */
export const stations = [
	{ name: 'Kestrel field', x: 216, y: 0, elevation: 0, strip: '09 / 27', half: 216, north: false },
	{ name: 'North strip', x: 603, y: 510, elevation: 18, strip: '36 / 18', half: 174, north: true },
	{ name: 'Relay peak', x: -594, y: 546, elevation: 162, strip: 'Helipad' },
	{ name: 'East channel', x: 2340, y: 0, elevation: 24, strip: '09 / 27', half: 270, north: false },
	{ name: 'Cape light', x: -2178, y: -1278, elevation: 63, strip: 'Helipad' }
];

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

export function approachHint(s: Instruments, route: Course, pad: boolean): [string, string] | undefined {
	const throttle = pad ? 'L ↑' : 'W';
	const descend = pad ? 'LT' : 'Shift';
	if (s.slot % 2) {
		if (route.distance < 48 && s.speed > 6) return [pad ? 'L' : 'WASD', 'Release cyclic to hover'];
		if (route.distance < 7 && s.speed < 1.5 && s.climb < .5) return [descend, 'Lower onto the pad'];
		return;
	}
	const { runway, height } = route;
	if (!runway) return;
	const { remaining, cross } = runway;
	if (remaining > 20 && Math.abs(cross) > 7) {
		const right = cross > 0;
		return [pad ? (right ? 'RB' : 'LB') : (right ? 'E' : 'Q'), 'Line up with the centreline'];
	}
	if (remaining < -46 && height > 52 || remaining < -190 && height > 12) {
		return [pad ? 'L ↑ + RT' : 'W + Space', 'Too high   ·   Go around'];
	}
	if (remaining > 18 && height < -1) return [pad ? 'RT' : 'Space', 'Climb above the runway'];
	// Allow for the propeller winding down and a period at idle. Prompt
	// for the flare separately from the initial reduction in power.
	const reduce = Math.max(88, .069 * s.speed * s.speed - 26);
	const lower = Math.min(290, Math.max(48, height * 2.18 - 30));
	if (remaining <= lower && height > 0 && s.climb < 1) {
		return [pad ? 'L ↓ + LT' : 'S + Shift', 'Descend and brake on touchdown'];
	}
	if (s.speed > 43 && s.power > .29 && remaining <= reduce) {
		return [pad ? 'L ↓' : 'S', 'Reduce power for landing'];
	}
	if (s.speed < 19 && remaining > 65) return [throttle, 'Maintain approach speed'];
}
