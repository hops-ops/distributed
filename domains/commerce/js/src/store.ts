import type {
	CommerceReadModel,
	CommerceReconnect,
	CommerceSubscription,
	CommerceTransport
} from './types.js';

export type CommerceStoreState = CommerceReadModel &
	Readonly<{
		pending: boolean;
		error: string | null;
		selectedPlanId: string | null;
	}>;

type Listener = (state: CommerceStoreState) => void;

const EMPTY: CommerceStoreState = Object.freeze({
	plans: [],
	subscription: null,
	entitlements: [],
	pending: false,
	error: null,
	selectedPlanId: null
});

/** Optimistic commerce store with rollback and gap refresh. */
export class CommerceStore {
	#transport: CommerceTransport;
	#state: CommerceStoreState = EMPTY;
	#listeners = new Set<Listener>();
	#revision = 0;

	constructor(transport: CommerceTransport, initial?: CommerceReadModel) {
		this.#transport = transport;
		if (initial) this.replace(initial);
	}

	get state(): CommerceStoreState {
		return this.#state;
	}

	subscribe(listener: Listener): () => void {
		this.#listeners.add(listener);
		listener(this.#state);
		return () => {
			this.#listeners.delete(listener);
		};
	}

	replace(model: CommerceReadModel): void {
		this.#revision++;
		this.#set({
			...this.#state,
			plans: model.plans,
			subscription: model.subscription,
			entitlements: model.entitlements,
			selectedPlanId: model.subscription?.plan ?? null,
			pending: false,
			error: null
		});
	}

	async selectPlan(planId: string): Promise<void> {
		if (this.#state.pending) throw new Error('Plan switch already pending');
		const previous = this.#state;
		const revision = ++this.#revision;
		const optimistic: CommerceSubscription | null = this.#state.subscription
			? { ...this.#state.subscription, plan: planId }
			: {
					subscription_id: 'pending',
					plan: planId,
					status: 'incomplete',
					cancel_at_period_end: false,
					current_period_end_ms: null
				};
		this.#set({
			...this.#state,
			subscription: optimistic,
			selectedPlanId: planId,
			// A proposed plan never grants access. Keep the last confirmed entitlements.
			pending: true,
			error: null
		});
		try {
			await this.#transport.selectPlan(planId);
			const fresh = await this.#transport.refresh();
			if (revision === this.#revision) this.replace(fresh);
		} catch (error) {
			if (revision !== this.#revision) return;
			this.#set({
				...previous,
				pending: false,
				error: error instanceof Error ? error.message : 'command rejected'
			});
		}
	}

	async openPortal(): Promise<string> {
		return this.#transport.openPortal();
	}

	async onReconnect(signal: CommerceReconnect = {}): Promise<void> {
		if (signal.history_gap) {
			const revision = this.#revision;
			const fresh = await this.#transport.refresh();
			if (revision === this.#revision) this.replace(fresh);
		}
	}

	hasEntitlement(kind: string): boolean {
		return this.#state.entitlements.includes(kind);
	}

	#set(next: CommerceStoreState): void {
		this.#state = Object.freeze({
			...next,
			plans: Object.freeze([...next.plans]),
			entitlements: Object.freeze([...next.entitlements])
		});
		for (const listener of this.#listeners) listener(this.#state);
	}
}
