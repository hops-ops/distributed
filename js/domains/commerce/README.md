# `@hops-ops/distributed-domain-commerce`

Client-only Svelte 5 UI for [`distributed_domain_commerce`](../../../domains/commerce/).
This package ships no server or service code.

```bash
npm ci
npm test
```

Components: `PlanSelector`, `SubscriptionStatusCard`, `EntitlementGate`,
`BillingPortalButton`. `CommerceStore` applies optimistic plan switches,
rolls back on rejection, and refreshes read models after reconnect when
`history_gap` is set.
