import { activeGamepad, StickRun } from '../../shared/input.ts';
import { BINDINGS, GRENADE_BUTTON, WHEEL_BUTTON, type Device } from './bindings.ts';
import { type ArmsOptions } from './arms-settings.ts';
import type { PanelFrame } from './panel-pad.ts';
import { ORDER, wrap } from './command.ts';
import { Latch, lockPointer, mouseTurn } from './look.ts';
import { follow, followShare, nudge, Ramp, seenFor, slowdown, spend, stickTurn, type Sought } from './pad-aim.ts';
import type { GunId } from './loadouts.ts';
import { scene, direction } from './feedback.ts';
import type { Point } from './sight.ts';

type Options = {
	training(code: string, shift: boolean, down: boolean): boolean;
	canvas: HTMLCanvasElement;
	signal: AbortSignal;
	options(): Readonly<ArmsOptions>;
	paused(): boolean;
	/** The weapon wheel is open. */
	choosing(): boolean;
	/** Empty hands reserve Y for a nearby ride or street defense. */
	interactOnY(): boolean;
	modal(): boolean;
	current(): GunId | undefined;
	primary(): GunId;
	paired(): boolean;
	equip(id: GunId): void;
	stow(): void;
	previous(): void;
	panel(tab: 'bench' | 'controls'): void;
	navigate(frame: PanelFrame): void;
	skip(): void;
	aim(): { yaw: number; pitch: number; ads: number; focal: number };
	turn(yaw: number, pitch: number): void;
	gesture(): void;
	press(at: number): void;
};
const codes = new Set([
	...BINDINGS.flatMap((b) => (b.action === 'move' ? [] : b.keys.codes)),
	'KeyT',
	'KeyM',
	'KeyL',
	'KeyI',
	'Backspace',
	'Space'
]);
/** Both bumpers, RT, Y and the D-pad are owned by the open wheel. */
const CHOICE = [3, WHEEL_BUTTON, GRENADE_BUTTON, 7, 12, 13, 14, 15].reduce((bits, i) => bits | (1 << i), 0);
const textField = (el: EventTarget | null) =>
	el instanceof Element && !!el.closest('input,textarea,select,[contenteditable=true]');

export function controls(o: Options) {
	const { canvas, signal } = o;
	const keys = new Set<string>(),
		taps = new Set<string>(),
		aim = new Latch(),
		sprint = new Latch(),
		run = new StickRun();
	const ramp = new Ramp();
	let device: Device = 'keyboard',
		blurred = false,
		turned = 0,
		lastWheel = -Infinity;
	let lastPad = 0,
		suppressed = 0,
		padThrow = -Infinity,
		drag = false;
	let followed: { key: string; yaw: number; pitch: number } | undefined;
	let plan = { yaw: 0, pitch: 0 },
		before = 0;
	const clear = () => {
		keys.clear();
		taps.clear();
		aim.clear();
		sprint.clear();
		run.on = false;
		ramp.reset();
		followed = undefined;
		plan = { yaw: 0, pitch: 0 };
		before = 0;
		padThrow = -Infinity;
	};
	const clearWheelPad = () => {
		padThrow = -Infinity;
		for (const code of ['PadMouse0', 'PadB', 'PadKeyK', 'PadKeyT', 'PadKeyQ', 'PadKeyE']) {
			keys.delete(code);
			taps.delete(code);
		}
	};
	const take = (code: string, down: boolean) => {
		if (down) {
			if (!keys.has(code)) taps.add(code);
			keys.add(code);
		} else keys.delete(code);
	};
	const cycle = (delta: number) => {
		const last = o.current();
		if (last && o.paired()) return o.previous();
		o.equip(last ? ORDER[(ORDER.indexOf(last) + delta + ORDER.length) % ORDER.length] : o.primary());
	};
	const key = (e: KeyboardEvent, down: boolean) => {
		if (e.altKey || e.ctrlKey || e.metaKey) return;
		if (!down) take(e.code, false);
		if (o.modal()) {
			if (
				e.target instanceof Element &&
				e.target.closest('.fp-inspect') &&
				(e.code.startsWith('Arrow') || ['Home', '+', '=', '-'].includes(e.key))
			)
				return;
			// Stop the legacy view and movement handlers while editing an option.
			e.stopImmediatePropagation();
			if (down && !e.repeat && !textField(e.target)) {
				if (e.code === 'KeyI' || e.code === 'KeyL') o.panel(e.code === 'KeyI' ? 'controls' : 'bench');
			}
			return;
		}
		if (o.paused() || textField(e.target)) return;
		if (o.current() && ['KeyJ', 'KeyY', 'KeyN', 'KeyU', 'Tab'].includes(e.code)) {
			if (!e.repeat && o.training(e.code, e.shiftKey, down)) {
				if (down) o.gesture();
				e.stopImmediatePropagation();
				e.preventDefault();
			}
			return;
		}
		if (!codes.has(e.code)) return;
		const current = o.current();
		if (!current && !/^Digit[1-5]$/.test(e.code) && e.code !== 'Backquote') return;
		e.stopImmediatePropagation();
		e.preventDefault();
		if (!down || e.repeat) return;
		device = 'keyboard';
		o.gesture();
		const i = Number(e.code.at(-1)) - 1;
		if (e.code.startsWith('Digit') && ORDER[i]) o.equip(ORDER[i]);
		else if (e.code === 'KeyH' || e.code === 'Digit6' || (current && e.code === 'Backquote')) o.stow();
		else if (e.code === 'Backquote') o.equip(o.primary());
		else if (e.code === 'KeyG') o.previous();
		else if (e.code === 'KeyL' || e.code === 'KeyI') o.panel(e.code === 'KeyI' ? 'controls' : 'bench');
		else if (e.code === 'Backspace') o.skip();
		else take(e.code, true);
	};
	const capture = { capture: true, signal };
	window.addEventListener('keydown', (e) => key(e, true), capture);
	window.addEventListener('keyup', (e) => key(e, false), capture);
	window.addEventListener(
		'blur',
		() => {
			blurred = true;
			clear();
		},
		{ signal }
	);
	window.addEventListener(
		'focus',
		() => {
			blurred = false;
		},
		{ signal }
	);
	document.addEventListener(
		'visibilitychange',
		() => {
			if (document.hidden) clear();
		},
		{ signal }
	);
	document.addEventListener(
		'pointerlockchange',
		() => {
			if (document.pointerLockElement !== canvas) clear();
			else drag = false;
		},
		{ signal }
	);
	canvas.addEventListener(
		'contextmenu',
		(e) => {
			if (o.current()) e.preventDefault();
		},
		{ signal }
	);
	// A mouse can fire with the sight held. Pointer events only report the first button down and last up.
	canvas.addEventListener(
		'mousedown',
		(e) => {
			if (!o.current()) return;
			e.stopImmediatePropagation();
			if (o.paused() || o.modal()) return;
			o.gesture();
			device = 'keyboard';
			if (!drag && document.pointerLockElement !== canvas) {
				void lockPointer(canvas, true).then((grant) => {
					// The persistent mouse prompt explains drag mode. Keep the
					// centre of the optic clear when capture is unavailable.
					if (grant === 'refused' && !signal.aborted) drag = true;
				});
				return;
			}
			if (e.button === 0) o.press(e.timeStamp);
			take('Mouse' + e.button, true);
		},
		capture
	);
	window.addEventListener('mouseup', (e) => take('Mouse' + e.button, false), capture);
	document.addEventListener(
		'mousemove',
		(e) => {
			if (!o.current()) return;
			if (
				document.pointerLockElement !== canvas &&
				!(drag && (keys.has('Mouse0') || keys.has('Mouse2') || keys.has('Mouse1')))
			)
				return;
			e.stopImmediatePropagation();
			if (o.paused() || o.modal()) return;
			const { ads, focal } = o.aim();
			const turn = mouseTurn(e.movementX, e.movementY, o.options(), ads, focal);
			if (turn.yaw || turn.pitch) {
				device = 'keyboard';
				o.turn(turn.yaw, -turn.pitch);
				turned += Math.hypot(turn.yaw, turn.pitch);
			}
		},
		capture
	);
	canvas.addEventListener(
		'wheel',
		(e) => {
			if (!o.current() || o.modal() || o.paused()) return;
			e.preventDefault();
			e.stopImmediatePropagation();
			if (performance.now() - lastWheel > 140 && e.deltaY !== 0) {
				lastWheel = performance.now();
				cycle(Math.sign(e.deltaY));
			}
		},
		{ ...capture, passive: false }
	);

	return {
		clear,
		get device() {
			return device;
		},
		get drag() {
			return drag;
		},
		get locked() {
			return document.pointerLockElement === canvas;
		},
		get away() {
			return blurred || document.hidden;
		},
		pad(dt: number, eye: Point, targets: Sought[]) {
			const pad = activeGamepad();
			if (!pad || pad.mapping !== 'standard' || blurred || document.hidden) {
				if (lastPad || suppressed) {
					for (const key of keys) if (key.startsWith('Pad')) keys.delete(key);
					for (const key of taps) if (key.startsWith('Pad')) taps.delete(key);
					suppressed = 0;
					run.on = false;
					padThrow = -Infinity;
					lastPad = 0;
				}
				return;
			}
			const raw = pad.buttons.reduce((n, b, i) => (b.pressed || b.value > 0.48 ? n | (1 << i) : n), 0);
			// What was pressed for the wheel has to come up before it does anything else.
			if (o.choosing()) {
				suppressed |= raw & CHOICE;
				clearWheelPad();
			}
			suppressed &= raw;
			const bits = raw & ~suppressed;
			const edge = bits & ~lastPad;
			lastPad = bits;
			const pressed = (i: number) => (edge & (1 << i)) !== 0;
			const down = (i: number) => (bits & (1 << i)) !== 0;
			if (o.paused()) return;
			const [x, y] = o.choosing() ? [0, 0] : [pad.axes[2] ?? 0, pad.axes[3] ?? 0];
			if (edge || Math.hypot(x, y) > 0.18)
				device = /DualShock|DualSense|PlayStation|054c/i.test(pad.id) ? 'playstation' : 'xbox';
			if (edge) o.gesture();
			// With empty hands Y can board a ride or reverse a street attack.
			if (!o.modal() && pressed(3) && (o.current() || !o.interactOnY())) cycle(1);
			if (!o.current()) return;
			if (o.modal() || pressed(8) || pressed(9)) {
				if (pressed(8) || pressed(9)) o.panel(pressed(8) ? 'bench' : 'controls');
				if (o.modal()) o.navigate({ dt, pressed, down, x, y, lx: pad.axes[0] ?? 0, ly: pad.axes[1] ?? 0 });
				if (!o.modal()) suppressed |= raw;
				return;
			}
			const opts = o.options(),
				a = o.aim();
			const turn = stickTurn(x, y, opts, ramp.step(x, dt), a.ads, a.focal);
			if (pressed(12)) {
				o.stow();
				return;
			}
			if (pressed(7)) o.press(pad.timestamp || performance.now());
			const sighted = down(6) || a.ads > 0.5;
			if (!sighted && (pressed(14) || pressed(15))) cycle(pressed(14) ? -1 : 1);
			const now = performance.now();
			if (pressed(GRENADE_BUTTON)) padThrow = now;
			if (pressed(13)) {
				if (o.training('KeyJ', down(GRENADE_BUTTON), true)) padThrow = -Infinity;
				else taps.add('PadKeyT');
			}
			if (!down(GRENADE_BUTTON) && Number.isFinite(padThrow)) {
				if (now - padThrow < 175) taps.add('PadKeyK');
				padThrow = -Infinity;
			}
			take('PadB', down(GRENADE_BUTTON) && Number.isFinite(padThrow) && now - padThrow >= 175);
			for (const [i, name] of [
				[0, 'Space'],
				[1, 'KeyC'],
				[2, 'KeyR'],
				[6, 'Mouse2'],
				[7, 'Mouse0'],
				[11, 'KeyV'],
				[14, 'KeyQ'],
				[15, 'KeyE']
			] as const)
				take('Pad' + name, down(i) && (i < 14 || sighted));
			// On the sights a click of the left stick holds the breath.
			take('PadBreath', down(10) && sighted);
			run.step(down(10) && !sighted, sighted ? 0 : Math.hypot(pad.axes[0] ?? 0, pad.axes[1] ?? 0));
			if (device === 'keyboard') return;
			const seen =
				(opts.assist || opts.nudge) && (turn.deflection || down(6) || a.ads)
					? seenFor(eye, scene(direction(a.yaw, a.pitch)), 90, targets)
					: undefined;
			const slow = seen && opts.assist ? slowdown(seen.miss, seen.distance) : 1;
			const look = { yaw: -turn.yaw * dt * slow, pitch: -turn.pitch * dt * slow };
			if (seen) {
				const v = seen.chest;
				const yaw = Math.atan2(v.z - eye.z, v.x - eye.x);
				const pitch = Math.atan2(v.y - eye.y, Math.hypot(v.x - eye.x, v.z - eye.z));
				if (!before)
					plan = nudge({ on: opts.nudge, stick: true, visible: true }, { yaw: wrap(yaw - a.yaw), pitch: pitch - a.pitch });
				const share = spend(before, a.ads);
				look.yaw += plan.yaw * share;
				look.pitch += plan.pitch * share;
				if (followed?.key === seen.key) {
					const f = follow(
						followShare({ assist: opts.assist, stick: true, visible: true, miss: seen.miss, deflection: turn.deflection }),
						{ yaw: wrap(yaw - followed.yaw), pitch: pitch - followed.pitch }
					);
					look.yaw += f.yaw;
					look.pitch += f.pitch;
				}
				followed = { key: seen.key, yaw, pitch };
			} else followed = undefined;
			before = a.ads;
			turned += Math.hypot(look.yaw, look.pitch);
			o.turn(look.yaw, look.pitch);
		},
		sample() {
			// The wheel takes the finger off the button, as it does off the trigger.
			if (o.choosing()) {
				clearWheelPad();
				keys.delete('Mouse0');
				taps.delete('Mouse0');
			}
			const held = (code: string) => keys.has(code) || keys.has('Pad' + code);
			const tap = (code: string) => taps.has(code) || taps.has('Pad' + code);
			const press = (code: string) => held(code) || tap(code);
			const opts = o.options(),
				shift = press('ShiftLeft') || press('ShiftRight');
			const value = {
				ads: aim.press(press('Mouse2'), opts.aim),
				sprint: sprint.press(shift, opts.sprint) || run.on,
				breath: shift || press('Breath'),
				fire: press('Mouse0'),
				jump: press('Space'),
				low: press('KeyC'),
				mount: press('KeyM'),
				reload: tap('KeyR'),
				inspect: tap('KeyT'),
				melee: tap('KeyV') || tap('KeyF') || tap('Mouse1'),
				left: held('KeyQ'),
				right: held('KeyE'),
				grenade: press('KeyB') || press('PadB'),
				kind: tap('KeyK'),
				turned
			};
			turned = 0;
			taps.clear();
			return value;
		}
	};
}
