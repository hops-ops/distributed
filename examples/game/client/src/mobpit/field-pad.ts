// Firearms own the D-pad and stick clicks while drawn. Otherwise the
// menu button opens the roster. Read one action per deliberate press.
const bindings = [
	[9, 'menu'], [10, 'blast'], [12, 'ability'], [13, 'camera'], [14, 'previous'], [15, 'next']
] as const;

const navigation = [
	[9, 'menu'], [0, 'accept'], [1, 'back'], [12, 'up'], [13, 'down'], [14, 'left'], [15, 'right']
] as const;

export type FieldAction = typeof bindings[number][1] | typeof navigation[number][1] | 'demolish';

export class FieldPad {
	#index?: number;
	#id?: string;
	#neutral = false;
	#consumed = false;

	/** Keep a held menu confirmation from becoming a jump or dodge on close. */
	get consumed() { return this.#consumed; }

	reset() {
		this.#neutral = false;
	}

	read(pad: Gamepad | undefined, blocked: boolean, menu = false): FieldAction | undefined {
		if (!pad?.connected || pad.mapping !== 'standard' || blocked) {
			this.reset();
			if (!pad?.connected) this.#consumed = false;
			return;
		}
		const held = pad.buttons[0]?.pressed || pad.buttons[1]?.pressed;
		this.#consumed = (menu || this.#consumed) && !!held;
		// Read the actions inside the menu even while A or B is held.
		if (!menu && this.#consumed) {
			this.reset();
			return;
		}
		const edge = this.#neutral && this.#index === pad.index && this.#id === pad.id;
		this.#index = pad.index;
		this.#id = pad.id;
		let action: FieldAction | undefined;
		this.#neutral = true;
		for (const [index, name] of menu ? navigation : bindings) {
			if (!pad.buttons[index]?.pressed) continue;
			this.#neutral = false;
			if (!edge || action !== undefined) return;
			// With the left trigger, as for all that takes force.
			action = name === 'blast' && pad.buttons[6]?.pressed ? 'demolish' : name;
		}
		return action;
	}
}
