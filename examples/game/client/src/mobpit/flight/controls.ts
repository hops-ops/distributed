import { BUTTON, type PitInput } from '#mobpit';
import { activeGamepad, toAxis, type Sample } from '../../shared/input.ts';
import { cruiseSwitch, type Director } from './cruise.ts';

/** Only engine and cruise control taps are queued. Boarding is a sustained
 * physical interaction, measured on the authority's 30 Hz clock. */
export function flightControls(signal: AbortSignal, blocked: () => boolean, trim: Director) {
	const down = new Set<string>();
	let blurred = false;
	let start = false;
	let cutoff = false;
	let controller = false;
	let engage = false;
	let padEngage = false;
	const cruise = cruiseSwitch();
	const zero = () => {
		down.clear();
		engage = false;
		cruise.clear();
		start = false;
		cutoff = false;
	};
	window.addEventListener('keydown', event => {
		if (blocked() || event.repeat || event.ctrlKey || event.metaKey || event.altKey ||
			(event.target instanceof HTMLElement && (event.target.isContentEditable ||
				event.target.matches('textarea, select, input:not([type="checkbox"])')))) return;
		controller = false;
		down.add(event.code);
		start ||= event.code === 'KeyR';
		cutoff ||= event.code === 'KeyK';
		engage ||= event.code === 'KeyJ';
	}, { signal });
	window.addEventListener('keyup', event => down.delete(event.code), { signal });
	window.addEventListener('blur', () => { blurred = true; zero(); }, { signal });
	window.addEventListener('focus', () => { blurred = false; }, { signal });
	const neutral = { mx: 0, my: 0, buttons: 0, yaw: 0, pitch: 0, shot: 0, delayMs: 0 };
	return {
		pad: () => controller,
		cruise: () => cruise.mode(performance.now()),
		command(sample: Sample, move: { x: number; y: number }, motor: number, site: number[]): PitInput {
			if (blocked() || blurred) {
				zero();
				return neutral;
			}
			const gamepad = activeGamepad();
			const pad = gamepad?.mapping === 'standard' ? gamepad : undefined;
			if (pad?.buttons.some(b => b.pressed) || pad?.axes.some(v => Math.abs(v) > .18)) controller = true;
			const held = (i: number) => !!pad?.buttons[i]?.pressed || sample.kept.has(i);
			const trigger = (i: number) => {
				const amount = pad?.buttons[i]?.value ?? 0;
				return amount < .045 ? 0 : amount;
			};
			const door = down.has('KeyF') || held(3) ? BUTTON.interact : 0;
			const ignition = start || held(2);
			const fuelOff = cutoff || held(13);
			const pending = held(15);
			const toggle = engage || (pending && !padEngage);
			padEngage = pending;
			engage = false;
			start = false;
			cutoff = false;
			if (!(motor & 15)) {
				cruise.clear();
				const jump = sample.jump || down.has('Space');
				return { ...neutral, mx: toAxis(move.x), my: toAxis(move.y),
					buttons: door | (jump ? BUTTON.jump : 0) };
			}
			const brake = down.has('KeyB') || held(1);
			const left = down.has('KeyQ') || held(4);
			const right = down.has('KeyE') || held(5);
			const lift = down.has('Space') ? 1 : trigger(7);
			const lower = down.has('ShiftLeft') || down.has('ShiftRight') ? 1 : trigger(6);
			return cruise.apply({ ...neutral, mx: toAxis(sample.x), my: toAxis(sample.y),
				buttons: door | (ignition ? BUTTON.attack : 0) | (brake ? BUTTON.dash : 0) | (fuelOff ? BUTTON.jump : 0),
				yaw: Number(left) - Number(right), pitch: lift - lower }, site, toggle, performance.now(), trim);
		}
	};
}
