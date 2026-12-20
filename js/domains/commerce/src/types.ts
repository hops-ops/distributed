/** Catalog plan shown by the commerce UI. */
export type CommercePlan = Readonly<{
	plan_id: string;
	name: string;
	price_id: string;
	active: boolean;
}>;

/** Current subscription snapshot. */
export type CommerceSubscription = Readonly<{
	subscription_id: string;
	plan: string;
	status: string;
	cancel_at_period_end: boolean;
	current_period_end_ms: number | null;
}>;

/** Read-model snapshot the host loads from GraphQL. */
export type CommerceReadModel = Readonly<{
	plans: readonly CommercePlan[];
	subscription: CommerceSubscription | null;
	entitlements: readonly string[];
}>;

/** Host command transport. Failures reject and trigger rollback. */
export type CommerceTransport = Readonly<{
	selectPlan(planId: string): Promise<void>;
	openPortal(): Promise<string>;
	refresh(): Promise<CommerceReadModel>;
}>;

/** Live reconnect signal from the replica or host socket. */
export type CommerceReconnect = Readonly<{
	history_gap?: boolean;
}>;
