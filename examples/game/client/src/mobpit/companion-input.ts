import { BUTTON, type PitInput } from '#mobpit';

// The original protocol reserves shot 3 for an ability. A coat order
// includes its species so a delayed packet can never change a different pet.
const CAST = 3;
const COAT = 0x100;
const RETRY_MS = 750;
const EXPIRE_MS = 12_000;

export const petKind = (appearance: number) => appearance & 7;
export const petCoat = (appearance: number) => appearance >> 3;

/** Repeat absolute choices until the room confirms them. Casts are one-shot. */
export class CompanionOrders {
	#selection?: number;
	#cast?: number;
	#retryAt = 0;
	#expires = 0;

	get choice(): number | undefined {
		return this.#selection === undefined ? undefined : petKind(this.#selection);
	}

	get coat(): number | undefined {
		return this.#selection !== undefined && this.#selection >= COAT
			? petCoat(this.#selection - COAT) : undefined;
	}

	clear() {
		this.#cast = this.#selection = undefined;
	}

	choose(kind: number, now: number) {
		this.#cast = undefined;
		this.#queue(kind, now);
	}

	recolor(kind: number, coat: number, now: number) {
		if (kind < 3 || kind > 5 || coat < 0 || coat > 2) return;
		if (this.#selection !== undefined && this.#selection < COAT) return;
		this.#queue(COAT | coat << 3 | kind, now);
	}

	#queue(order: number, now: number) {
		this.#selection = order;
		this.#retryAt = 0;
		this.#expires = now + EXPIRE_MS;
	}

	cast(pet: number) {
		if (pet && (this.#selection === undefined || this.#selection >= COAT)) this.#cast = pet;
	}

	observe(appearance: number, dead: boolean) {
		const kind = petKind(appearance);
		if (dead || this.#cast !== kind) this.#cast = undefined;
		const order = this.#selection;
		if (order === undefined) return;
		// Always send the last choice once. The snapshot might still show
		// the original pet after two quick presses in opposite directions.
		const matched = order >= COAT ? appearance === order - COAT : kind === order;
		if (dead || (order >= COAT && kind !== this.choice) || (this.#retryAt && matched)) {
			this.#selection = undefined;
		}
	}

	take(now: number, connected: boolean, explore: boolean): PitInput | undefined {
		let shot: number;
		if (this.#cast !== undefined) {
			this.#cast = undefined;
			if (!connected) return;
			shot = CAST;
		} else {
			const order = this.#selection;
			if (order === undefined) return;
			if (now >= this.#expires) {
				this.#selection = undefined;
				return;
			}
			if (!connected || now < this.#retryAt) return;
			this.#retryAt = now + RETRY_MS;
			shot = order >= CAST && order < COAT ? order + 1 : order;
		}
		return {
			mx: 0, my: 0, yaw: 0, pitch: 0, shot, delayMs: 0,
			buttons: BUTTON.bedTwo | BUTTON.noComp | BUTTON.dive | (explore ? BUTTON.explore : 0)
		};
	}
}
