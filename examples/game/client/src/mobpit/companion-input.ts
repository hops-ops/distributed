import { BUTTON, type PitInput } from '#mobpit';

// The existing bird protocol reserves shot 3 for an ability.
const CAST = 3;
const RETRY_MS = 750;
const EXPIRE_MS = 12_000;

/** Repeat absolute choices until the room confirms them. Casts are one-shot. */
export class CompanionOrders {
	#choice?: number;
	#cast?: number;
	#retryAt = 0;
	#expires = 0;

	get choice(): number | undefined { return this.#choice; }

	clear() {
		this.#cast = this.#choice = undefined;
	}

	choose(kind: number, now: number) {
		this.#cast = undefined;
		this.#choice = kind;
		this.#retryAt = 0;
		this.#expires = now + EXPIRE_MS;
	}

	cast(pet: number) {
		if (pet && this.#choice === undefined) this.#cast = pet;
	}

	observe(pet: number, dead: boolean) {
		if (dead || this.#cast !== pet) this.#cast = undefined;
		// Always send the last choice once. The snapshot might still show
		// the original pet after two quick presses in opposite directions.
		if (dead || (this.#retryAt && this.#choice === pet)) this.#choice = undefined;
	}

	take(now: number, connected: boolean, explore: boolean): PitInput | undefined {
		const kind = this.#choice;
		let shot: number;
		if (kind === undefined) {
			if (this.#cast === undefined) return;
			this.#cast = undefined;
			if (!connected) return;
			shot = CAST;
		} else {
			if (now >= this.#expires) {
				this.#choice = undefined;
				return;
			}
			if (!connected || now < this.#retryAt) return;
			this.#retryAt = now + RETRY_MS;
			shot = kind >= CAST ? kind + 1 : kind;
		}
		return {
			mx: 0, my: 0, yaw: 0, pitch: 0, shot, delayMs: 0,
			buttons: BUTTON.bedTwo | BUTTON.noComp | BUTTON.dive | (explore ? BUTTON.explore : 0)
		};
	}
}
