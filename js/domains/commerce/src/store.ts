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
	#rollback: CommerceStoreState | null = null;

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
		this.#set({
			...this.#state,
			plans: model.plans,
			subscription: model.subscription,
			entitlements: model.entitlements,
			selectedPlanId: model.subscription?.plan ?? this.#state.selectedPlanId,
			pending: false,
			error: null
		});
	}

	async selectPlan(planId: string): Promise<void> {
		this.#rollback = this.#state;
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
			entitlements: [planId],
			pending: true,
			error: null
		});
		try {
			await this.#transport.selectPlan(planId);
			const fresh = await this.#transport.refresh();
			this.replace(fresh);
		} catch (error) {
			const previous = this.#rollback ?? EMPTY;
			this.#set({
				...previous,
				pending: false,
				error: error instanceof Error ? error.message : 'command rejected'
			});
		} finally {
			this.#rollback = null;
		}
	}

	async openPortal(): Promise<string> {
		return this.#transport.openPortal();
	}

	async onReconnect(signal: CommerceReconnect = {}): Promise<void> {
		if (signal.history_gap) {
			const fresh = await this.#transport.refresh();
			this.replace(fresh);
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
