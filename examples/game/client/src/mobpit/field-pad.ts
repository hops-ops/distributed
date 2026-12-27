// Firearms own the D-pad and stick clicks while drawn. Otherwise one
// direction (or L3) gets one action until all five buttons are released.
const bindings = [
	[10, 'blast'], [12, 'ability'], [13, 'camera'], [14, 'previous'], [15, 'next']
] as const;

export type FieldAction = typeof bindings[number][1];

export class FieldPad {
	#index?: number;
	#id?: string;
	#neutral = false;

	reset() {
		this.#neutral = false;
	}

	read(pad: Gamepad | undefined, blocked: boolean): FieldAction | undefined {
		if (!pad?.connected || pad.mapping !== 'standard' || blocked) {
			this.reset();
			return;
		}
		const edge = this.#neutral && this.#index === pad.index && this.#id === pad.id;
		this.#index = pad.index;
		this.#id = pad.id;
		let action: FieldAction | undefined;
		this.#neutral = true;
		for (const [index, name] of bindings) {
			if (!pad.buttons[index]?.pressed) continue;
			this.#neutral = false;
			if (!edge || action !== undefined) return;
			action = name;
		}
		return action;
	}
}
