import type { PitInput } from '#mobpit';
import type { Instruments } from './state.ts';
import type { Course } from './navigation.ts';

export type Cruise = 'off' | 'engaged' | 'released' | 'busy' | 'unavailable';
export type Director = (site: number[], engage: boolean) => Float64Array;

export function canEngage(s: Instruments, route: Course) {
	const rotor = s.slot % 2 === 1;
	const dx = route.site.x - s.x;
	const leg = rotor ? Math.hypot(dx, route.site.y - s.y) : Math.abs(dx);
	return s.phase === 3 && s.air && !s.cut && !s.damage && !s.boundary && !s.rotating && s.stall < .25 &&
		s.height >= 22 && leg >= 2200 &&
		(rotor || (!!route.site.half && !route.site.north && s.speed >= 18));
}

/** The ordinary pilot command has priority, including on the engagement
 * tick. The director has no access to switches, doors or player positions. */
export function cruiseSwitch() {
	let active: number[] | undefined;
	let status: Cruise = 'off';
	let until = 0;
	function clear() { active = undefined; status = 'off'; }
	return {
		clear,
		mode(now: number): Cruise { return active ? 'engaged' : now < until ? status : 'off'; },
		apply(manual: PitInput, site: number[], toggle: boolean, now: number, trim: Director): PitInput {
			if (manual.buttons || manual.mx || manual.my || manual.yaw || manual.pitch) {
				clear();
				if (toggle) {
					status = 'busy';
					until = now + 2400;
				}
				return manual;
			}
			if (active && (active !== site || toggle)) clear();
			else if (toggle || active) {
				const axes = trim(site, !active);
				if (axes.length === 4) {
					active = site;
					const [mx, my, yaw, pitch] = axes;
					return { ...manual, mx, my, yaw, pitch };
				}
				status = active ? 'released' : 'unavailable';
				until = now + 3600;
				active = undefined;
			}
			return manual;
		}
	};
}
