# @hops-ops/distributed-domain-commerce

The root entry exposes a framework-independent store. Svelte 5 applications can import the views and their stylesheet separately.

```ts
import { CommerceStore } from '@hops-ops/distributed-domain-commerce';
import {
  PlanSelector, SubscriptionStatusCard, EntitlementGate, BillingPortalButton
} from '@hops-ops/distributed-domain-commerce/components';
import '@hops-ops/distributed-domain-commerce/styles.css';
```

The package includes `./graphql/CommercePlans.graphql` and `./graphql/CommerceSubscription.graphql`. Compile these operations against the application's own Distributed surface. The host supplies the subscription binding, command transport, verified grants and navigation. A UI visibility check never substitutes for server authorization.
