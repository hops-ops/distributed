/**
 * Keyboard + gamepad sampling.
 *
 * `InputSampler.sample()` returns a stick in [-1, 1]² (+x right, +y forward,
 * length ≤ 1) and named buttons. With `drive`, steering and pedals are
 * independent axes. The SDK's `InputPacer` turns render frames
 * into command frames at the server tick rate: each command frame is one
 * input the server simulates for exactly one tick (`InputCredits`), which is
 * what makes client prediction line up with the authoritative simulation.
 */

export type Sample = Readonly<{
	x: number;
	y: number;
	/** Primary action (attack, fire …): Space / gamepad X (PS: Square), and RB outside on-foot melee. */
	action: boolean;
	/** Guard with Shift or LT in melee mode. Other games keep Shift as primary. */
	guard: boolean;
	/** Secondary action (dash): E / F / gamepad B (PS: Circle) or a bumper. */
	alt: boolean;
	/** Jump: Q / gamepad A (PS: Cross). */
	jump: boolean;
	/** Fire (ranged): gamepad RT, held. Keyboard / mouse firing is per game. */
	fire: boolean;
	/** Interact on the standard gamepad's Y / Triangle button. */
	interact: boolean;
	/** Run (melee bindings): W tapped twice and held, or a click of the left stick. */
	sprint: boolean;
	/** Gamepad buttons pressed while commands waited (see `keep`). */
	kept: ReadonlySet<number>;
}>;

const UP = ['KeyW', 'ArrowUp'];
const DOWN = ['KeyS', 'ArrowDown'];
const LEFT = ['KeyA', 'ArrowLeft'];
const RIGHT = ['KeyD', 'ArrowRight'];
const DIRECTIONS = new Set([...UP, ...DOWN, ...LEFT, ...RIGHT]);
const GUARD = ['ShiftLeft', 'ShiftRight'];
const ALT = ['KeyE', 'KeyF'];
const JUMP = ['KeyQ'];
const DEADZONE = 0.15;
/** How soon after the first tap the second one makes a run (ms). */
const DOUBLE_TAP = 300;

/** A click of the left stick runs until the stick is back in the middle, or until
 * the next click. */
export class StickRun {
	#down = false;
	on = false;

	step(down: boolean, tilt: number): boolean {
		if (down && !this.#down) this.on = !this.on;
		if (tilt <= DEADZONE) this.on = false;
		this.#down = down;
		return this.on;
	}
}

export class InputSampler {
	readonly #down = new Set<string>();
	readonly #taps = new Set<string>();
	#kept = new Set<number>();
	readonly #melee: boolean;
	#blurred = false;
	#usingPad = false;
	readonly #run = new StickRun();
	/** The last press of a key that leads forward, and whether it was the second one. */
	#forward = { code: '', at: -Infinity, twice: false };
	readonly #dispose: () => void;

	readonly #blocked?: () => boolean;

	/** A fresh movement press, after typing and focus checks and before
	 * the next command tick. The consumer can sample immediately. */
	onMove?: () => void;

	constructor(target: Window = window, blocked?: () => boolean, bindings: 'standard' | 'melee' = 'standard') {
		this.#blocked = blocked;
		this.#melee = bindings === 'melee';
		const down = (e: KeyboardEvent) => {
			if (blocked?.() || isTyping(e)) return;
			const move = DIRECTIONS.has(e.code);
			if (move || e.code === 'Space') e.preventDefault();
			if (e.repeat) return;
			this.#usingPad = false;
			this.#down.add(e.code);
			if (UP.includes(e.code)) {
				const { code, at, twice } = this.#forward;
				this.#forward = { code: e.code, at: e.timeStamp, twice: !twice && code === e.code && e.timeStamp - at < DOUBLE_TAP };
			}
			// Remember presses shorter than a command frame, including the
			// direction of a quick dodge. Never replay them after a pause.
			if (this.#melee) this.#taps.add(e.code);
			if (move && !this.#blurred && !e.ctrlKey && !e.metaKey && !e.altKey) this.onMove?.();
		};
		const up = (e: KeyboardEvent) => this.#down.delete(e.code);
		const blur = () => { this.#blurred = true; this.#clear(); };
		const focus = () => { this.#blurred = false; };
		target.addEventListener('keydown', down);
		target.addEventListener('keyup', up);
		target.addEventListener('blur', blur);
		target.addEventListener('focus', focus);
		this.#dispose = () => {
			target.removeEventListener('keydown', down);
			target.removeEventListener('keyup', up);
			target.removeEventListener('blur', blur);
			target.removeEventListener('focus', focus);
		};
	}

	#clear(): void {
		this.#down.clear();
		this.#taps.clear();
		this.#kept.clear();
		this.#forward.twice = this.#run.on = false;
	}

	/** This command frame is left out: keep what is pressed for the next one.
	 * The standard bindings remember no taps, and a gamepad has no events. */
	keep(): void {
		if (this.#blocked?.() || this.#blurred) return this.#clear();
		for (const code of this.#down) this.#taps.add(code);
		firstGamepad()?.buttons.forEach((button, i) => { if (button.value > 0.5) this.#kept.add(i); });
	}

	#any(codes: readonly string[]): boolean {
		return codes.some((c) => this.#down.has(c) || this.#taps.has(c));
	}

	/** Keep hints on the last device used, even between button presses. */
	get usingPad(): boolean { return this.#usingPad; }

	sample(mode: 'move' | 'drive' = 'move'): Sample {
		const driving = mode === 'drive';
		if (this.#blocked?.()) {
			this.#clear();
			return { x: 0, y: 0, action: false, guard: false, alt: false, jump: false, fire: false, interact: false, sprint: false, kept: new Set() };
		}
		let x = (this.#any(RIGHT) ? 1 : 0) - (this.#any(LEFT) ? 1 : 0);
		let y = (this.#any(UP) ? 1 : 0) - (this.#any(DOWN) ? 1 : 0);
		const shift = this.#any(GUARD);
		let action = this.#any(['Space']) || (!this.#melee && shift);
		let guard = this.#melee && shift && !driving;
		let alt = this.#melee ? this.#any(['KeyE']) || (driving && shift) : this.#any(ALT);
		let jump = this.#any(JUMP);
		this.#taps.clear();
		const kept = this.#kept;
		this.#kept = new Set();
		let fire = false;
		let interact = false;
		let sprint = this.#forward.twice && this.#down.has(this.#forward.code);
		const pad = this.#blurred ? undefined : firstGamepad();
		if (pad?.mapping !== 'standard') this.#usingPad = false;
		if (pad !== undefined) {
			const gx = pad.axes[0] ?? 0;
			const gy = -(pad.axes[1] ?? 0);
			const standard = pad.mapping === 'standard';
			const throttle = pad.buttons[7]?.value ?? 0;
			const brake = pad.buttons[6]?.value ?? 0;
			const tilt = Math.hypot(gx, gy);
			const stick = tilt > DEADZONE;
			const pressed = (i: number) => pad.buttons[i]?.pressed === true || kept.has(i);
			interact = standard && pressed(3);
			if (standard && (stick || interact || pressed(2) || pressed(1) ||
				brake > 0.05 || throttle > 0.05)) {
				this.#usingPad = true;
			}
			if (driving && standard) {
				// A diagonal turn must not apply throttle. Give the brake
				// priority if both triggers are squeezed.
				if (Math.abs(gx) > DEADZONE) x = gx;
				if (brake > 0.05) y = -brake;
				else if (throttle > 0.05) y = throttle;
			} else if (stick) {
				x = gx;
				y = gy;
			}
			// Standard mapping (Xbox and PlayStation alike): 0 A/Cross, 1 B/Circle,
			// 2 X/Square, 3 Y/Triangle, 4 LB, 5 RB.
			action ||= pressed(2) || ((!this.#melee || driving) && pressed(5));
			// On foot LB opens the weapon wheel. Vehicles keep their handbrake.
			alt ||= pressed(1) || (this.#melee && !driving ? pressed(5) && !pressed(4) : pressed(4));
			jump ||= pressed(0);
			guard ||= !driving && this.#melee && standard && (brake > 0.5 || kept.has(6));
			fire = !driving && (throttle > 0.5 || kept.has(7));
			if (standard && this.#run.step(pressed(10), tilt)) sprint = true;
		}
		const length = Math.hypot(x, y);
		if (!driving && length > 1) {
			x /= length;
			y /= length;
		}
		return { x, y, action, guard, alt, jump, fire, interact, sprint: sprint && this.#melee && !driving, kept };
	}

	dispose(): void {
		this.#dispose();
	}
}

/**
 * The gamepad to read: the first connected pad with the W3C `standard`
 * layout, else the first connected pad (whose left stick is still axes 0/1
 * on every layout we know). Slots can be sparse, so scan them all.
 */
export function activeGamepad(): Gamepad | undefined {
	const pads = globalThis.navigator?.getGamepads?.() ?? [];
	let fallback: Gamepad | undefined;
	for (const pad of pads) {
		if (!pad?.connected) continue;
		if (pad.mapping === 'standard') return pad;
		fallback ??= pad;
	}
	return fallback;
}

function firstGamepad(): Gamepad | undefined {
	return activeGamepad();
}

/**
 * Pads whose right stick has been seen at rest, by `index:id`. Browsers return
 * a fresh snapshot object from every `getGamepads()` call, so the pad object
 * itself cannot be the key.
 */
const neutralSeen = new Set<string>();

/**
 * Right stick (+x right, +y up) of a `standard` pad, with deadzone. Other
 * layouts return zero: their axes 2/3 may be triggers that rest at -1 and
 * would read as a stick held hard over. The stick is also ignored until it
 * has been seen at rest once.
 */
export function rightStick(deadzone = DEADZONE): { x: number; y: number } {
	const pad = activeGamepad();
	if (pad === undefined || pad.mapping !== 'standard') return { x: 0, y: 0 };
	const x = pad.axes[2] ?? 0;
	const y = -(pad.axes[3] ?? 0);
	const key = `${pad.index}:${pad.id}`;
	if (!neutralSeen.has(key)) {
		if (Math.hypot(x, y) > deadzone) return { x: 0, y: 0 };
		neutralSeen.add(key);
	}
	return { x: Math.abs(x) > deadzone ? x : 0, y: Math.abs(y) > deadzone ? y : 0 };
}

/** `standard` layout buttons the HUD's toggles can take. */
export const PAD = { view: 8, menu: 9, l3: 10, r3: 11 } as const;
const PAD_NAME: Record<number, string> = { 8: 'View', 9: 'Menu', 10: 'L3', 11: 'R3' };
export const padButtonName = (index: number): string => PAD_NAME[index] ?? `pad ${index}`;

/** Is button `index` of the active pad down? */
export function padPressed(index: number, pad = activeGamepad()): boolean {
	return pad?.buttons[index]?.pressed === true;
}

/** One-line description of the active pad for HUD diagnostics. */
export function describeGamepad(): string {
	const pad = activeGamepad();
	if (pad === undefined) return 'none (press a button)';
	const f = (v: number | undefined) => (v ?? 0).toFixed(2);
	const name = pad.id.length > 28 ? `${pad.id.slice(0, 28)}…` : pad.id;
	return `${name} · ${pad.mapping || 'non-standard'} · L ${f(pad.axes[0])},${f(pad.axes[1])} R ${f(pad.axes[2])},${f(pad.axes[3])}`;
}

function isTyping(e: KeyboardEvent): boolean {
	const t = e.target as HTMLElement | null;
	return t !== null && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.isContentEditable);
}

/** Rotate a stick by the camera so "forward" is away from the camera. */
export function cameraRelative(
	stick: Readonly<{ x: number; y: number }>,
	forward: Readonly<{ x: number; y: number }>
): { x: number; y: number } {
	const l = Math.hypot(forward.x, forward.y) || 1;
	const fx = forward.x / l;
	const fy = forward.y / l;
	// right = forward rotated -90° on the ground plane.
	return { x: fy * stick.x + fx * stick.y, y: -fx * stick.x + fy * stick.y };
}

/** Map [-1, 1] to an i8 axis in [-127, 127]. */
export function toAxis(v: number): number {
	return Math.round(Math.max(-1, Math.min(1, v)) * 127);
}
