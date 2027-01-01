import { LEFT, RIGHT, UP, DOWN, LIGHT, HEAVY, GRAB, GUARD, EVADE } from './moves.ts';

export const WRESTLE = 512, MODIFIER = 1024;
const DIRECTIONS = LEFT | RIGHT | UP | DOWN;
const ATTACKS = LIGHT | HEAVY | GRAB;
const ACTIONS = ATTACKS | GUARD | EVADE;
const GRAB_FOLLOWUP = 22; // Reach contact plus the first open Clinch tick at 30 Hz.

type Control = 'light' | 'heavy' | 'grab' | 'guard' | 'evade' | 'shift' | 'x' | 'a' | 'b' | 'y' | 'rb' | 'touch';
interface Press {
	control: Control;
	directions: number;
	modified: boolean;
	// Only touch supplies an already-resolved bit mask.
	bits?: number;
	sent: number;
	sentArmed?: boolean;
	prioritizedGuard?: boolean;
}

const directions = new Map<string, number>([
	['KeyA', LEFT], ['KeyD', RIGHT], ['KeyW', UP], ['KeyS', DOWN],
	['ArrowLeft', LEFT], ['ArrowRight', RIGHT], ['ArrowUp', UP], ['ArrowDown', DOWN]
]);
const keyboard = new Map<string, Control>([
	['KeyJ', 'light'], ['KeyK', 'heavy'], ['KeyL', 'grab'], ['KeyU', 'guard'], ['KeyE', 'evade'],
	['ShiftLeft', 'shift'], ['ShiftRight', 'shift']
]);
const padControls: [number, Control][] = [[2, 'x'], [0, 'a'], [1, 'b'], [3, 'y'], [4, 'evade'], [5, 'rb']];
type StandardPad = Pick<Gamepad, 'mapping' | 'axes' | 'buttons'>;

function resolve(press: Press, armed: boolean, grappling: boolean, reversing: boolean): number {
	const modifier = !armed && press.modified ? MODIFIER : 0;
	switch (press.control) {
		case 'light': return LIGHT | modifier;
		case 'heavy': return HEAVY | modifier;
		case 'grab': return GRAB | modifier;
		case 'guard': return GUARD;
		case 'evade': return EVADE;
		case 'shift': return armed ? GUARD : 0;
		case 'x': return grappling && !armed ? LIGHT | modifier : press.modified ? HEAVY : LIGHT;
		case 'a': return grappling && !armed ? HEAVY | modifier : 0;
		case 'b': return GRAB | (grappling ? 0 : modifier);
		case 'y': return !grappling && !reversing && modifier ? LIGHT | modifier : GUARD;
		case 'rb': return !grappling && modifier ? HEAVY | modifier : 0;
		case 'touch': return (press.bits ?? 0) & (ACTIONS | (armed ? 0 : MODIFIER));
	}
}

/** Capture physical presses between simulation reads. The caller owns focus,
 * device selection, event cancellation and the authoritative grapple context. */
export class FieldInput {
	private keys = new Set<string>();
	private held = new Map<string, Press>();
	private pending: Press[] = [];
	private directionalTaps = 0;
	private padDirections = 0;
	private pointers = new Map<number, number>();
	private padButtons = 0;
	private rightTrigger = false;
	private lastActions = 0;
	private grabFollowup = 0;

	private get shift() { return this.keys.has('ShiftLeft') || this.keys.has('ShiftRight'); }

	get direction() { return this.directionMask(); }
	get evading() { return this.pending.some(p => resolve(p, false, false, false) & EVADE); }

	/** A modified Y belongs to the body shot from the physical edge
	 * through its outgoing tick, even if the trigger is released first. */
	get modifiedY() {
		return !!this.held.get('pad-3')?.modified || this.pending.some(p => p.control === 'y' && p.modified);
	}

	private directionMask() {
		let bits = this.padDirections;
		for (const directions of this.pointers.values()) bits |= directions;
		for (const key of this.keys) bits |= directions.get(key) ?? 0;
		return bits;
	}

	private press(source: string, control: Control, modified: boolean) {
		const press: Press = { control, modified, directions: this.directionMask(), sent: 0 };
		this.held.set(source, press);
		this.pending.push(press);
	}

	/** True when the key belongs to field combat. Repeated keydown is ignored. */
	keyDown(code: string): boolean {
		const direction = directions.get(code), control = keyboard.get(code);
		if (!direction && !control) return false;
		if (this.keys.has(code)) return true;
		this.keys.add(code);
		this.directionalTaps |= direction ?? 0;
		if (control) this.press(code, control, this.shift);
		return true;
	}

	keyUp(code: string): boolean {
		this.keys.delete(code);
		this.held.delete(code);
		return directions.has(code) || keyboard.has(code);
	}

	/** Poll the selected Standard-mapped Xbox/PlayStation pad every frame.
	 * While idle or blocked, observe button releases without queuing combat. */
	pad(pad: StandardPad | undefined, capture = true) {
		const standard = pad?.mapping === 'standard' ? pad : undefined;
		const buttons = standard?.buttons ?? [];
		const press = (i: number) => buttons[i]?.pressed === true;
		const [x = 0, y = 0] = standard?.axes ?? [];
		const nextDirections = (x < -0.36 || press(14) ? LEFT : 0) | (x > 0.36 || press(15) ? RIGHT : 0)
			| (y < -0.44 || press(12) ? UP : 0) | (y > 0.44 || press(13) ? DOWN : 0);
		if (capture) this.directionalTaps |= nextDirections & ~this.padDirections;
		this.padDirections = capture ? nextDirections : 0;
		this.rightTrigger = capture && ((buttons[7]?.value ?? 0) > 0.35 || press(7));
		let nextButtons = 0;
		for (const [index, control] of padControls) {
			const bit = 1 << index, source = `pad-${index}`;
			if (press(index)) nextButtons |= bit;
			if (!capture || !press(index)) this.held.delete(source);
			else if (!(this.padButtons & bit)) this.press(source, control, this.rightTrigger);
		}
		this.padButtons = nextButtons;
	}

	/** Keyboard activation is a pulse. Pointer presses also support a held
	 * guard or sustained movement until the same finger is lifted. */
	touch(bits: number, pointer?: number) {
		if (pointer !== undefined) {
			this.held.delete('touch-' + pointer);
			this.pointers.delete(pointer);
			if (!bits) return;
			this.pointers.set(pointer, bits & DIRECTIONS);
		}
		this.directionalTaps |= bits & DIRECTIONS;
		if (!(bits & ACTIONS)) return;
		const press: Press = {
			control: 'touch', modified: false, directions: (bits & DIRECTIONS) || this.directionMask(), bits, sent: 0
		};
		this.pending.push(press);
		if (pointer !== undefined) this.held.set('touch-' + pointer, press);
	}

	/** Cancel the follow-up with its original target. A physically held
	 * direction still belongs to the player after releasing focus. */
	discardActions() {
		this.held.clear();
		this.pending.length = 0;
		this.directionalTaps = this.lastActions = this.grabFollowup = 0;
	}

	clear() {
		this.keys.clear();
		this.pointers.clear();
		this.discardActions();
		this.padDirections = 0;
		this.rightTrigger = false;
		// Keep the last physical pad button state. A button held across a
		// focus change must be released before it can create a new press.
	}

	/** A refused opener can be retried once on the same pedestrian.
	 * Restore its second press before any newer ones, even if the next
	 * attempt gets a reply before its first follow-up frame. */
	restoreAttack(keys: number) {
		this.pending.unshift({ control: 'touch', modified: false, directions: keys & DIRECTIONS, bits: keys, sent: 0 });
	}

	/** While the first press is in flight, send at most one deliberate
	 * follow-up. Never consume a defensive tap or synthesize a hold. */
	followUp(grappling: boolean): number {
		const next = this.pending.find(p => resolve(p, false, grappling, false) !== 0);
		if (!next || !(resolve(next, false, grappling, false) & ATTACKS)) return 0;
		// A tagged Follow inserts its own release in the room. Waiting a
		// sample here would consume the release in a plain movement packet
		// if the opener is acknowledged before the next sample.
		this.lastActions &= ~ATTACKS;
		const keys = this.read(false, grappling);
		return keys & ATTACKS ? keys & ~GUARD : 0;
	}

	/** One input sample per outgoing combat tick. Attacks and evades are
	 * fresh edges. Guard remains held for the simulator's tap/hold defense. */
	read(armed: boolean, grappling: boolean, reversing = false): number {
		if (armed || grappling) this.grabFollowup = 0;
		const gripping = !armed && (grappling || this.grabFollowup > 0);
		if (this.grabFollowup > 0) this.grabFollowup--;
		let dir = this.directionMask() | this.directionalTaps;
		this.directionalTaps = 0;
		let held = 0;
		for (const press of this.held.values()) {
			if (press.sentArmed !== armed) continue;
			held |= press.sent & GUARD;
			// Preserve the armed slash hold from Open Mat; wrestling uses
			// edge-triggered strikes even while a physical button stays down.
			if (armed) held |= press.sent & LIGHT;
		}
		let command = 0;
		if (!armed && reversing) {
			// A fresh Y press reverses before choosing a standing RT special,
			// even when another attack was tapped in the same input interval.
			const index = this.pending.findIndex(press => press.control === 'y');
			if (index > 0) this.pending.unshift(this.pending.splice(index, 1)[0]);
		}
		while (this.pending.length) {
			const press = this.pending[0];
			if (!armed && reversing && press.control === 'y') press.prioritizedGuard = true;
			const mask = press.prioritizedGuard ? GUARD : resolve(press, armed, gripping, reversing);
			if (mask & this.lastActions & ACTIONS) {
				// Two taps within one tick still need a released sample before
				// the next identical edge can reach the authoritative controller.
				held &= ~mask;
				break;
			}
			this.pending.shift();
			press.sent = mask;
			press.sentArmed = armed;
			if (!mask) continue;
			command = mask;
			dir = press.directions;
			if (!armed && !gripping && (mask & GRAB) && !(mask & MODIFIER) && !(dir & DOWN)) this.grabFollowup = GRAB_FOLLOWUP;
			break;
		}
		if (command & ATTACKS) held &= GUARD;
		const bits = command | held;
		this.lastActions = bits & ACTIONS;
		return dir | bits | (armed ? 0 : WRESTLE | (!bits && (this.shift || this.rightTrigger) ? MODIFIER : 0));
	}
}
