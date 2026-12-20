# distributed_domain_commerce

Pilot commerce domain for the `distributed_domain_<name>` convention.
Plans, billing accounts, subscriptions, entitlements, Stripe-compatible
webhook verification, and a deterministic in-memory billing provider live
here as a standalone workspace crate. Hosts depend on this crate directly;
there is no monolithic toolkit crate.

The matching client-only Svelte 5 UI is [`js/domains/commerce/`](../../js/domains/commerce/).

## `distributed_domain_<name>` layout

Every domain crate follows this shape so `access`, `messaging`, `community`,
`learning`, `engagement`, `automation`, and game domains can copy it 1:1.

| Path | Role |
|---|---|
| `domains/<name>/` | Rust crate `distributed_domain_<name>` |
| `domains/<name>/src/` | Aggregates, commands, events, provider traits, workflow |
| `domains/<name>/src/read_models.rs` | Query rows and tenant-scoped GraphQL permissions |
| `domains/<name>/src/projections.rs` | Snapshot projections onto those rows |
| `domains/<name>/src/service.rs` | In-process command facade with actor/tenant checks |
| `domains/<name>/src/http.rs` | Portable webhook ingress helpers |
| `domains/<name>/src/graphql.rs` | Read-model catalog registration |
| `domains/<name>/tests/` | Behavioral tests for the domain contract |
| `js/domains/<name>/` | Client-only Svelte 5 components and optimistic store |

Workspace members live under `domains/` so domain crates stay grouped
instead of joining the top-level crate list (`distributed_game`,
`distributed_leaderboard`, …). JavaScript UI stays under `js/domains/`
beside `@hops-ops/distributed`.

## Public API boundaries

- Aggregates (`Plan`, `BillingAccount`, `Subscription`, `Entitlement`,
  `BillingWebhookReceipt`) own invariants. Commands never trust a tenant id
  from an unauthenticated payload.
- [`BillingProviderClient`] is the Stripe-compatible seam: checkout and
  portal helpers emit HTTP JSON and never open sockets.
  [`StripeCompatibleProvider`] signs with HMAC-SHA256.
  [`InMemoryBillingProvider`] is the deterministic test provider.
- [`apply_verified_webhook`] applies subscription and entitlement changes
  first, then marks the receipt. A crash before the receipt write leaves
  the provider event retryable.
- Plan switches revoke the previous grant, then grant the new plan. Replay
  after a partial switch is safe.
- [`Actor`] carries the verified principal, tenant, and roles.
  `require_manage_billing` / `require_read_billing` reject cross-tenant
  access.
- Read models filter rows by `tenant_id` against `x-tenant-id`. Webhook
  receipts are admin-only.

The portable core compiles for `wasm32-unknown-unknown`
(`scripts/check-wasm32-domains.sh`). GraphQL execution and HTTP servers
remain host concerns.

## Client UI bindings

`js/domains/commerce` exports `PlanSelector`, `SubscriptionStatusCard`,
`EntitlementGate`, and `BillingPortalButton`. The store applies optimistic
updates, rolls back on command rejection, and refreshes read models after
reconnect when the host reports `history_gap`. Components style themselves
through CSS custom properties and accept Svelte 5 snippets for host chrome.
The package ships no server or service code.

## Test contract

```bash
cargo fmt --check
cargo clippy -p distributed_domain_commerce --all-targets --no-deps -- -D warnings
cargo test -p distributed_domain_commerce
scripts/check-wasm32-domains.sh
python3 scripts/check-doc-paths.py
cd js/domains/commerce && npm ci && npm test
```

Behavioral tests cover plan-switch replay, idempotent webhook handling,
entitlement grant/revoke, authorization, and multi-tenant isolation.
JS tests cover optimistic updates, rollback on rejection, reconnect/gap
refresh, and SSR `render()`.

## Adding another domain

1. Create `domains/<name>/` as crate `distributed_domain_<name>`.
2. Keep the portable core free of Tokio `net`, native SQLite, and sockets.
3. Put the client UI in `js/domains/<name>/`.
4. Add the crate to the workspace `members` list and to
   `scripts/check-wasm32-domains.sh`.
5. Mirror this README's sections: layout, public API, client bindings, tests.
