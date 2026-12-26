// What each firearm control is bound to, on the keyboard and mouse and on a
// pad: the one table the HUD's key row, the Firearms panel's key line and the
// walkthrough (ARMS-REQ-025) all read, so none of them can name a control the
// others do not. The handlers are in `field-arms.ts` (`key`, `button`, `pad`)
// and `controls.ts` (look and move); `client/tests/walkthrough.test.mjs`
// holds this table to them by their source.
//
// Pad labels are written as an Xbox pad names its buttons; `padLabel`
// (pad-labels.ts) turns them into a PlayStation pad's where that is the pad in use.

const sony: Record<string, string> = {
	A: '✕', B: '○', X: '□', Y: '△', LB: 'L1', RB: 'R1', LT: 'L2', RT: 'R2',
	'LS click': 'L3', 'RS click': 'R3', 'Hold RS': 'Hold R3', View: 'Share', Menu: 'Options',
};

// Apply only to authored controller instructions, never player or story text.
export function padLabel(text: string, layout = document.documentElement.dataset.input) {
	if (layout !== 'playstation') return text;
	return text.replace(/\b(?:[LR]S click|Hold RS|[ABXY]|[LR][BT]|View|Menu)\b/g, token => sony[token]);
}

export type Action = 'draw' | 'look' | 'move' | 'fire' | 'aim' | 'reload' | 'swap' | 'lean' | 'throw' | 'kind' | 'melee' | 'crouch' | 'holster' | 'previous';

export type Binding = {
	action: Action;
	/** What the control does, as the key row says it. */
	name: string;
	/** The keyboard and mouse: its label, and the `KeyboardEvent.code`s (or `Mouse0`..`Mouse2`, `Wheel`) the handlers follow. */
	keys: { label: string; codes: readonly string[] };
	/** The pad: its label (Xbox names) and the `PadFrame` buttons the handlers follow (`rt`, `lt`, `ls`, `rs` for the sticks' axes). */
	pad: { label: string; buttons: readonly string[] };
	/** Only where grenades may be thrown (a match's live round, the yard or the range). */
	grenades?: boolean;
};

export const BINDINGS: readonly Binding[] = [
	{ action: 'look', name: 'Look', keys: { label: 'Mouse', codes: ['MouseMove'] }, pad: { label: 'RS', buttons: ['rightStick'] } },
	{ action: 'move', name: 'Move', keys: { label: 'W A S D', codes: ['KeyW', 'KeyA', 'KeyS', 'KeyD'] }, pad: { label: 'LS', buttons: ['leftStick'] } },
	{ action: 'draw', name: 'Draw', keys: { label: '`', codes: ['Backquote'] }, pad: { label: 'Y', buttons: ['y'] } },
	{ action: 'fire', name: 'Fire', keys: { label: 'LMB', codes: ['Mouse0'] }, pad: { label: 'RT', buttons: ['rt'] } },
	{ action: 'aim', name: 'Aim', keys: { label: 'RMB', codes: ['Mouse2'] }, pad: { label: 'LT', buttons: ['lt'] } },
	{ action: 'lean', name: 'Lean', keys: { label: 'Q E', codes: ['KeyQ', 'KeyE'] }, pad: { label: 'LT + ← →', buttons: ['left', 'right'] } },
	{ action: 'reload', name: 'Reload', keys: { label: 'R', codes: ['KeyR'] }, pad: { label: 'X', buttons: ['x'] } },
	{ action: 'swap', name: 'Weapon', keys: { label: '1-6', codes: ['Digit1', 'Digit2', 'Digit3', 'Digit4', 'Digit5', 'Digit6', 'Wheel'] }, pad: { label: 'Y', buttons: ['y', 'left', 'right'] } },
	{ action: 'previous', name: 'Previous', keys: { label: 'G', codes: ['KeyG'] }, pad: { label: '', buttons: [] } },
	{ action: 'melee', name: 'Melee', keys: { label: 'V / F / MMB', codes: ['KeyV', 'KeyF', 'Mouse1'] }, pad: { label: 'R3', buttons: ['rs'] } },
	{ action: 'crouch', name: 'Crouch · hold prone', keys: { label: 'C', codes: ['KeyC'] }, pad: { label: 'B', buttons: ['b'] } },
	{ action: 'holster', name: 'Holster', keys: { label: 'H', codes: ['KeyH'] }, pad: { label: '↑', buttons: ['up'] } },
	{ action: 'throw', name: 'Grenade', keys: { label: 'B hold', codes: ['KeyB'] }, pad: { label: 'LB hold', buttons: ['lb'] }, grenades: true },
	// The kit's own grenade and its smoke, if it carries any: the other grenade kind is chosen in the loadout (ARMS-REQ-018).
	{ action: 'kind', name: 'Grenade ⇄ smoke', keys: { label: 'K', codes: ['KeyK'] }, pad: { label: 'LB tap', buttons: ['lb'] }, grenades: true }
];

export function binding(action: Action): Binding {
	return BINDINGS.find((b) => b.action === action)!;
}

/** The device a prompt is written for: the keyboard and mouse, or a pad of either layout. */
export type Device = 'keyboard' | 'xbox' | 'playstation';

/** The label of `action`'s control on `device`. */
export function glyph(action: Action, device: Device): string {
	const b = binding(action);
	return device === 'keyboard' ? b.keys.label : padLabel(b.pad.label, device);
}

/** The key row under the reticle: every control a drawn firearm has, in the table's order, the grenades' only where they may be thrown. */
export const ROW: readonly Action[] = ['fire', 'aim', 'lean', 'reload', 'swap', 'melee', 'crouch', 'holster', 'throw', 'kind'];

const escape = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;');

/** The row as HTML: each control's glyph in a `<kbd>`, then its name. */
export function keyRow(device: Device, grenades: boolean): string {
	return ROW.map(binding)
		.filter((b) => grenades || !b.grenades)
		.map((b) => `<kbd>${escape(glyph(b.action, device))}</kbd>${escape(b.name)}`)
		.join('');
}
