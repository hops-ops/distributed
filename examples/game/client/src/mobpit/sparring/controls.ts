import { LEFT, RIGHT, DOWN, UP, LIGHT, HEAVY, GRAB, GUARD, EVADE } from './moves.ts';

const keys: Record<string, [number, number]> = {
	KeyA: [0, LEFT], KeyD: [0, RIGHT], KeyW: [0, UP], KeyS: [0, DOWN],
	KeyJ: [0, LIGHT], KeyK: [0, HEAVY], KeyL: [0, GRAB], KeyE: [0, EVADE], ShiftLeft: [0, GUARD],
	ArrowLeft: [1, LEFT], ArrowRight: [1, RIGHT], ArrowUp: [1, UP], ArrowDown: [1, DOWN],
	Numpad1: [1, LIGHT], Numpad2: [1, HEAVY], Numpad3: [1, GRAB], Numpad0: [1, EVADE],
	Digit1: [1, LIGHT], Digit2: [1, HEAVY], Digit3: [1, GRAB], Digit0: [1, EVADE], ShiftRight: [1, GUARD]
};

function controller(pad: Gamepad): number {
	const press = (n: number) => pad.buttons[n]?.pressed;
	const [x, y] = pad.axes;
	return (x < -0.36 || press(14) ? LEFT : 0) | (x > 0.36 || press(15) ? RIGHT : 0)
		| (y < -0.44 || press(12) ? UP : 0) | (y > 0.44 || press(13) ? DOWN : 0)
		| (press(2) ? LIGHT : 0) | (press(0) ? HEAVY : 0) | (press(1) ? GRAB : 0)
		| (press(3) ? GUARD : 0) | (press(4) ? EVADE : 0);
}

/** Preserve taps between two simulation ticks, including a one-frame touch. */
export class Inputs {
	private held = new Map<string, [number, number]>();
	private taps = [0, 0];
	private buttons = Array.from(document.querySelectorAll<HTMLButtonElement>('[data-key]'));

	constructor(accept: () => boolean, versus: () => boolean) {
		const hold = (id: string, code: [number, number]) => {
			if (!accept()) return;
			this.held.set(id, code);
			this.taps[code[0]] |= code[1];
		};
		window.addEventListener('keydown', e => {
			if (!(e.code in keys) || e.target instanceof HTMLSelectElement
				|| (e.target instanceof HTMLInputElement && e.code.startsWith('Arrow'))
				|| e.ctrlKey || e.metaKey || e.altKey || document.querySelector('dialog[open]')) return;
			const key = !versus() && e.code === 'ShiftRight' ? keys.ShiftLeft : keys[e.code];
			if (key[0] === 1 && !versus()) return;
			e.preventDefault();
			if (!e.repeat) hold(e.code, key);
		});
		window.addEventListener('keyup', e => this.held.delete(e.code));
		for (const el of this.buttons) {
			el.onpointerdown = e => {
				e.preventDefault();
				el.setPointerCapture(e.pointerId);
				hold('touch' + e.pointerId, [0, Number(el.dataset.key)]);
			};
			el.onlostpointercapture = e => this.held.delete('touch' + e.pointerId);
			el.oncontextmenu = e => e.preventDefault();
			el.onclick = e => {
				if (e.detail === 0 && accept()) this.taps[0] |= Number(el.dataset.key);
			};
		}
	}

	clear() {
		this.taps.fill(0);
		this.held.clear();
		this.mark(0);
	}

	private mark(keys: number) {
		for (const button of this.buttons) button.classList.toggle('held', !!(Number(button.dataset.key) & keys));
	}

	read(): [number, number] {
		const current: [number, number] = [this.taps[0], this.taps[1]];
		this.taps.fill(0);
		for (const [i, key] of this.held.values()) current[i] |= key;
		const pads = Array.from(navigator.getGamepads?.() ?? []).filter((p): p is Gamepad => !!p && p.mapping === 'standard');
		for (let i = 0; i < Math.min(2, pads.length); i++) current[i] |= controller(pads[i]);
		this.mark(current[0]);
		return current;
	}
}
