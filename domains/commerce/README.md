# Commerce

Commerce groups one business domain in three directories. Applications can use the Rust crate alone, supply their own frontend or adopt the default Svelte views.

| Directory | What it owns | Consumer |
| --- | --- | --- |
| `rust/` | Aggregates, domain events, projections, authorized read models, provider interfaces and webhook verification | `distributed_domain_commerce` |
| `graphql/` | Named plan and subscription queries with `@load` and `@live` | Distributed client compiler |
| `js/` | Store, typed Svelte 5 components, styles and the packaged queries | `@hops-ops/distributed-domain-commerce` |

## Build and test

From the repository root, install the JavaScript dependencies once and check the complete domain.

```sh
npm ci --prefix domains/commerce/js
make -C domains/commerce check
```

`make -C domains/commerce build` builds the npm package and compiles both queries against a user-only surface built from the Rust read models. The resulting client and island definitions under `target/commerce/client` are reference outputs. They exercise the contract without a service, database or payment credentials.

## Use in an application

1. Mount the aggregates and projections in the host service. Use `read_models()` for the table catalog and grants. Supply the verified tenant claim and enforce billing permissions on commands. The example `CommerceService` uses an in-memory repository and a process-local subscription index. A production host needs durable storage and a replayable subscription lookup.
2. Add the selected documents to the application's `distributed.clients.json` document list. For a standard npm installation the glob is `node_modules/@hops-ops/distributed-domain-commerce/dist/graphql/*.graphql`. The package also exports each document under `./graphql` for installations with a different layout. Bind `subscriptionId` in the host's verified billing context. A supplied identifier alone never authorizes a read.
3. Run the host's usual Distributed build. It compiles the selected documents against the composed application surface, using that application's grants, routes and schema fingerprint. Keep the generated client and island bindings in the host. A host using only the catalog can select just `CommercePlans.graphql`.
4. Pass the generated plan rows to `PlanSelector` and the selected subscription row to `SubscriptionStatusCard`. Supply command handlers, portal navigation and the current entitlement list from the host. Keep payments, secrets and authorization checks on the server.

The optional store previews a selection immediately. Access continues to follow the last confirmed entitlement list. It rolls back rejected commands and refreshes after a history gap. The server must still authorize every protected action.
