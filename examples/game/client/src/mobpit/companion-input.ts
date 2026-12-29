import { BUTTON, type PitInput } from '#mobpit';

// Shot 3 is reserved for an ability. Appearance orders include the
// species so a late packet cannot change a newly summoned pet.
const CALL = 0;
const CAST = 3;
const COAT = 0x100;
const CHARM = 0x200;
const GREET = 0x300;
const RETRY_MS = 750;
const EXPIRE_MS = 12_000;

// An idle companion uses the low five bits for the remaining
// greeting time. A nonzero action has its own countdown there.
export const greeting = (status: number) => (status & 255) > 0 && (status & 255) <= 30;
export const greetingBlocked = (status: number) => (status & 255) === 31;

export const petKind = (appearance: number) => appearance & 7;
export const petCoat = (appearance: number) => (appearance >> 3) & 3;
export const petCharm = (appearance: number) => (appearance >> 5) & 3;

type Pending = { order: number; retryAt: number; expires: number };

/** Repeat absolute choices until the room confirms them. An equipment save
 * can take longer than a coat change. Neither should cancel the other. */
export class CompanionOrders {
	#pending = new Map<number, Pending>();
	#once?: { kind: number; shot: number };

	get choice(): number | undefined {
		const first = this.#pending.values().next().value;
		return first && petKind(first.order);
	}

	get coat(): number | undefined {
		const coat = this.#pending.get(COAT);
		return coat && (coat.order >> 3);
	}

	get charm(): number | undefined {
		const charm = this.#pending.get(CHARM);
		return charm && (charm.order >> 3);
	}

	clear() {
		this.#once = undefined;
		this.#pending.clear();
	}

	choose(kind: number, now: number) {
		this.clear();
		this.#queue(CALL, kind, now);
	}

	recolor(kind: number, coat: number, now: number) {
		if (kind < 3 || kind > 5 || coat < 0 || coat > 2 || this.#pending.has(CALL)) return;
		this.#queue(COAT, coat << 3 | kind, now);
	}

	equip(kind: number, charm: number, now: number) {
		if (kind < 1 || kind > 5 || charm < 0 || charm > 2 || this.#pending.has(CALL)) return;
		this.#queue(CHARM, charm << 3 | kind, now);
	}

	rejectCharm(kind: number) {
		const request = this.#pending.get(CHARM);
		if (request && petKind(request.order) === kind) this.#pending.delete(CHARM);
	}

	#queue(slot: number, order: number, now: number) {
		this.#pending.set(slot, { order, retryAt: 0, expires: now + EXPIRE_MS });
	}

	cast(pet: number) {
		if (pet && !this.#pending.has(CALL)) this.#once = { kind: pet, shot: CAST };
	}

	// A cast always wins the input frame, even if the greeting arrived first.
	greet(kind: number): boolean {
		if (kind < 1 || kind > 5 || this.#once || this.#pending.has(CALL)) return false;
		this.#once = { kind, shot: GREET | kind };
		return true;
	}

	observe(appearance: number, dead: boolean) {
		if (dead) return this.clear();
		const kind = petKind(appearance);
		if (this.#once?.kind !== kind) this.#once = undefined;
		for (const [slot, { order, retryAt }] of this.#pending) {
			// Send the last choice at least once, even on a quick return
			// to the original pet before the next snapshot.
			const match = slot === CALL ? kind === order :
				(slot === COAT ? petCoat(appearance) : petCharm(appearance)) === (order >> 3);
			if ((slot !== CALL && kind !== petKind(order)) || (retryAt && match)) this.#pending.delete(slot);
		}
	}

	#next(now: number, connected: boolean): number | undefined {
		if (this.#once) {
			const { shot } = this.#once;
			this.#once = undefined;
			return connected ? shot : undefined;
		}
		for (const [slot, choice] of this.#pending) {
			if (now >= choice.expires) {
				this.#pending.delete(slot);
				continue;
			}
			if (!connected || now < choice.retryAt) continue;
			choice.retryAt = now + RETRY_MS;
			if (slot) return slot | choice.order;
			return choice.order >= CAST ? choice.order + 1 : choice.order;
		}
	}

	take(now: number, connected: boolean, explore: boolean): PitInput | undefined {
		const shot = this.#next(now, connected);
		if (shot === undefined) return;
		return {
			mx: 0, my: 0, yaw: 0, pitch: 0, shot, delayMs: 0,
			buttons: BUTTON.bedTwo | BUTTON.noComp | BUTTON.dive | (explore ? BUTTON.explore : 0)
		};
	}
}
