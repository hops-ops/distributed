import { BUTTON, type PitInput } from '#mobpit';
import { activeGamepad, PAD, padPressed, toAxis, type Sample } from '../../shared/input.ts';
import { cruiseSwitch, type Director } from './cruise.ts';

/** Read the stick independently of walking. Thrust, rudder, aileron and
 * elevator must all be available at once, including on a laptop keyboard.
 * A real stick has a circular gate, so keep the direction of a diagonal. */
export function flightAxes(slot: number, down: ReadonlySet<string>, pad?: Gamepad,
	mouse = { x: 0, y: 0 }) {
	const key = (code: string) => Number(down.has(code));
	const trigger = (i: number) => {
		const amount = pad?.buttons[i]?.value ?? 0;
		return amount < .045 ? 0 : amount;
	};
	const x = pad?.axes[0] ?? 0, y = pad?.axes[1] ?? 0;
	const radius = Math.hypot(x, y);
	const gain = radius <= .14 ? 0 : Math.min(1, (radius - .14) / .83) / radius;
	const roll = (key('Numpad6') || key('ArrowRight')) - (key('Numpad4') || key('ArrowLeft')) || mouse.x || x * gain;
	const pull = (key('Numpad5') || key('Numpad2') || key('ArrowDown')) - (key('Numpad8') || key('ArrowUp')) || mouse.y || y * gain;
	const power = (key('KeyW') || trigger(7)) - (key('KeyS') || trigger(6));
	// The shared simulator expects cyclic on x/y and collective on the
	// pitch channel for a helicopter. The plane uses y for the propeller.
	const rotor = slot % 2 === 1;
	return { mx: toAxis(roll), my: toAxis(rotor ? -pull : power), pitch: rotor ? power : pull, power };
}

/** Only engine and cruise control taps are queued. Boarding is a sustained
 * physical interaction, measured on the authority's 30 Hz clock. */
export function flightControls(signal: AbortSignal, blocked: () => boolean, trim: Director, mouse = { x: 0, y: 0 }) {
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
		rear: () => !blurred && (down.has('KeyC') || padPressed(PAD.r3)),
		cruise: () => cruise.mode(performance.now()),
		command(sample: Sample, move: { x: number; y: number }, motor: number, site: number[]): PitInput {
			if (blocked() || blurred) {
				zero();
				return neutral;
			}
			const gamepad = activeGamepad();
			const pad = gamepad?.mapping === 'standard' ? gamepad : undefined;
			if (mouse.x || mouse.y) controller = false;
			else if (pad?.buttons.some(b => b.pressed) || pad?.axes.some(v => Math.abs(v) > .18)) controller = true;
			const held = (i: number) => !!pad?.buttons[i]?.pressed || sample.kept.has(i);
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
			const brake = down.has('Space') || down.has('KeyB') || held(1);
			const left = down.has('KeyA') || held(4);
			const right = down.has('KeyD') || held(5);
			const { mx, my, pitch, power } = flightAxes(motor & 15, down, pad, mouse);
			// Applying power can start a cold aircraft once the pilot is
			// seated. Only an explicit restart can undo a fuel cut in flight.
			const starter = ignition || ((motor & 240) === 0x20 && power > .1 && !door);
			return cruise.apply({ ...neutral, mx, my, pitch,
				buttons: door | (starter ? BUTTON.attack : 0) | (brake ? BUTTON.dash : 0) | (fuelOff ? BUTTON.jump : 0),
				yaw: Number(left) - Number(right) }, site, toggle, performance.now(), trim);
		}
	};
}
