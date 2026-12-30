import type { Instruments } from './state.ts';
import { activeGamepad } from '../../shared/input.ts';

type Pulse = [milliseconds: number, strong: number, weak: number];

/** Short impulses for actual changes of contact. Trigger on crossings, so
 * holding Y or rendering the same simulation tick twice makes no difference.
 * Landing strength follows the last airborne vertical velocity. */
export function impulse(from: Instruments, to: Instruments): Pulse | undefined {
	if (to.phase === 6 && from.phase !== 6) return [295, .79, .41];
	if (from.slot !== to.slot) return to.phase === 1 ? [52, .07, .24] : undefined;
	if (to.phase === 1) {
		// First boot on the tread and latch shut on the 78-tick climb.
		if (from.ticks < 32 && to.ticks >= 32) return [65, .17, .06];
		if (from.ticks < 72 && to.ticks >= 72) return [51, .13, .32];
	}
	if (to.phase !== 3) return;
	if (to.cut && !from.cut) return to.damage ? [230, .55, .44] : [90, .12, .28];
	if (from.phase === 2) return [152, .16, .32];
	if (from.air && !to.air) return [126, .19 + .52 * Math.min(1, Math.max(0, -from.climb / 5)), .23];
	if (!from.air && to.air) return [60, .09, .18];
	if (!(to.slot % 2) && to.air && to.stall > .14 && from.stall <= .14) return [179, .16, .47];
	if (!to.rotating || !to.air) return;
	// A brief load on entering the turn and a second, heavier one
	// pulling through the bottom of a loop. No buzz at inverted trim.
	if (!from.rotating) return [112, .11, .26];
	if (from.climb < 0 && to.climb >= 0 && to.pitch > .06 && Math.abs(to.bank) < .56 && to.airspeed > 38) {
		return [190, .35, .19];
	}
}

export function flightFeedback() {
	const motion = matchMedia('(prefers-reduced-motion: reduce)');
	let previous: Instruments | undefined;
	return (state: Instruments, controller: boolean) => {
		const old = previous;
		previous = state;
		if (!controller || !old || motion.matches || !document.hasFocus()) return;
		const pulse = impulse(old, state);
		if (!pulse) return;
		const pad = activeGamepad();
		if (pad?.mapping !== 'standard' || !pad.vibrationActuator?.playEffect) return;
		const [duration, strongMagnitude, weakMagnitude] = pulse;
		try {
			void pad.vibrationActuator.playEffect('dual-rumble', {
				duration, strongMagnitude, weakMagnitude
			}).catch(() => {});
		} catch { /* disconnected or unsupported actuator */ }
	};
}
