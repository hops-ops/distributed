import type { Instruments } from './state.ts';
import { approachHint, type Course } from './navigation.ts';

export const typeName = (slot: number) => slot % 2 ? 'K-61' : 'NX 42';

export function guidance(s: Instruments, pad: boolean, route: Course | undefined, hasFlown: boolean): [string, string] {
	const use = pad ? 'Y' : 'F';
	const lift = pad ? 'RT' : 'W';
	const lower = pad ? 'LT' : 'S';
	const pull = pad ? 'L ↓' : '↓';
	const heli = s.slot % 2 === 1;
	if (!s.slot) {
		if (s.door < 0) return ['', 'Pilot seat occupied'];
		if (s.door) return [use, `Hold to board   ·   ${typeName(s.door)}`];
		if (!s.closest) return ['', 'All aircraft in use'];
		return [pad ? 'L' : 'WASD', 'Walk to a pilot door'];
	}
	if (s.phase === 1) return ['', 'Boarding'];
	const blocked = !s.air && s.speed < .42 && s.door < 0;
	if (s.phase === 2 && blocked) return [pad ? 'X' : 'R', 'Door blocked   ·   Start to reposition'];
	if (s.phase === 2) return [pad ? 'X' : 'R', heli ? 'Start turbine' : 'Start engine'];
	if (s.phase === 4) return ['', 'Shutting down'];
	if (s.phase === 5) return ['', 'Climbing out'];
	if (s.phase === 6) return ['', 'Impact   ·   Returning to the field'];
	if (s.boundary) return ['', 'Airspace limit   ·   Turning inland'];
	if (s.cut) {
		if (!s.air) {
			if (s.speed >= .42) return heli ? ['', 'Engine off   ·   Skids sliding'] : [lower, 'Brake to a stop'];
			// The room won't let the pilot step out here. Wait for the
			// engine to cool before offering to reposition under power.
			if (blocked && s.damage) return ['', 'Door blocked   ·   Engine cooling'];
			if (blocked) return [pad ? 'X' : 'R', 'Door blocked   ·   Restart to reposition'];
			if (s.damage > 0) return [use, 'Hard landing   ·   Hold to exit'];
			return [use, 'Hold to shut down and exit'];
		}
		if (heli && s.height < 4.2 && s.climb < -2.4) return [lift, 'Flare   ·   Cushion touchdown'];
		if (s.damage > 0) return [heli ? lower : '', heli ? 'Rotor strike   ·   Lower collective' : 'Wing strike   ·   Land ahead'];
		if (heli && s.rpm < .84) return [lower, 'Autorotation   ·   Lower collective'];
		return [pad ? 'X' : 'R', heli ? 'Autorotation   ·   Restart turbine' : 'Gliding   ·   Restart engine'];
	}
	if (heli ? s.rpm < .88 : s.rpm < .22) return ['', heli ? 'Rotors spooling up' : 'Engine starting'];
	if (s.air) {
		if (!heli && (s.airspeed < 14.8 || s.stall > .28)) return [pad ? 'L ↑ + RT' : '↑ + W', 'Stall   ·   Lower nose and add power'];
		// The collective governor is already reducing the normal descent
		// rate below ten metres. Warn only if that reduction is late.
		if (s.height < (heli ? 3.5 : 8) && s.climb < -5.1) return [heli ? lift : pull, heli ? 'Arrest descent' : 'Flare'];
		const approach = route && approachHint(s, route, pad);
		if (approach) return approach;
		if (!heli && s.height < 28 && s.climb < -0.6 && s.speed < 43) {
			return [pad ? 'LT + L ↑' : 'S + ↑', 'Reduce power to land'];
		}
		if (s.height < 5 && s.climb <= 0 && heli) return [lower, 'Lower onto the skids'];
		return ['', ''];
	}
	if (blocked) return [lift, heli ? 'Door blocked   ·   Lift to level ground' : 'Door blocked   ·   Taxi clear'];
	if (s.ticks > 0 || (hasFlown && s.speed < .42)) return [use, 'Hold to shut down and exit'];
	if (heli) return [lift, 'Raise collective to lift off'];
	if (s.speed >= .42 && s.power < .18) return [lower, 'Brake to a stop'];
	if (s.airspeed >= 17) return [pull, 'Rotate   ·   Ease the nose up'];
	if (s.speed < .42 && s.power < .1) return [lift, 'Advance throttle'];
	return ['', 'Rotate at 34 kt'];
}

export function bindings(s: Instruments, pad: boolean, atGate = false): string[][] {
	const active = s.phase === 2 || s.phase === 3;
	const heli = !!(s.slot % 2);
	const keys = (keyboard: string, gamepad: string, action: string) => [pad ? gamepad : keyboard, action];
	const view = keys('V', 'View', s.slot ? 'Camera' : 'View');
	if (!s.slot) {
		const action = atGate ? keys('F', 'Y', 'Enter market')
			: s.door > 0 ? keys('F', 'Y', 'Hold to board') : keys('Space', 'A', 'Jump');
		return [keys('Drag', 'R', 'Look'), action, view];
	}
	if (!active) return [];
	const list = [
		keys('W / S', 'RT / LT', heli ? 'Lift' : 'Throttle'),
		keys('A / D', 'LB / RB', !heli && !s.air ? 'Steer' : 'Yaw'),
		...heli ? [keys('Arrows', 'L', 'Cyclic')] : [
			keys('↑ / ↓', 'L ↕', 'Pitch'), keys('← / →', 'L ↔', 'Roll')
		],
		...heli || s.air ? [] : [keys('Space', 'B', 'Brake')],
		view, keys('C', 'R3', 'Look back')
	];
	if (s.phase === 3 && !s.damage) {
		if (s.cut) list.push(keys('R', 'X', 'Restart'));
		else if (s.air) list.push(keys('K', '↓', 'Cut engine'));
	}
	if (!s.air && s.speed < .42 && s.door >= 0) list.push(keys('F', 'Y', 'Hold to exit'));
	return list;
}
