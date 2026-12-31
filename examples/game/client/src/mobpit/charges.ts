import { BUTTON, PIT_RULES } from '#mobpit';
import type { FieldAction } from './field-pad.ts';

export type Charge = 'blast' | 'bomb' | 'bore';

export function keyboardCharge(event: KeyboardEvent): Charge | false {
	if (event.repeat || event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey ||
		event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement ||
		event.target instanceof HTMLSelectElement || (event.target instanceof HTMLElement && event.target.isContentEditable)) return false;
	if (event.code === 'KeyX' && event.shiftKey) return 'bore';
	if (event.code === 'KeyZ') return event.shiftKey ? 'bomb' : 'blast';
	return false;
}

/** The left stick sets off the small charge. With the left trigger held it
 * digs, and up on the D-pad sets off the demolition charge. */
export function padCharge(action: FieldAction | undefined, pad: Gamepad | undefined): Charge | false {
	const held = (pad?.buttons[6]?.value ?? 0) >= 0.5;
	if (action === 'blast') return held ? 'bore' : 'blast';
	return action === 'ability' && held && 'bomb';
}

/** Guard and dodge can set AIM too. Only the first-person crosshair
 * overrides the five-metre orbit target. A guard must never change Z
 * into a bore, or a tunnel into a demolition charge. */
export function chargeButtons(buttons: number, charge: Charge, first: boolean) {
	return (buttons & ~(BUTTON.bedOne | BUTTON.aim | BUTTON.noComp)) |
		BUTTON.bedTwo | BUTTON.fire | (first ? BUTTON.aim : 0) |
		(charge === 'bore' ? BUTTON.bedOne : charge === 'bomb' ? BUTTON.noComp : 0);
}

/** Apply the demolition charge's longer lockout to the shared fire clock. */
export function chargeFireTime(now: number, charge: Charge) {
	return charge === 'bomb' ? now + (PIT_RULES.bombCooldown - PIT_RULES.fireCooldown) * 1000 / 30 : now;
}
