# distributed_identity

Identity, tenancy, and entitlements for apps on [`distributed`](../../README.md).

`distributed_mcp`, automation workers, `distributed_assets`, and
`distributed_game_toolkit` can depend on this crate without pulling in
webhooks, moderation, notifications, billing, search, community, courses, gamification, nurture,
or the agenda scheduler (`distributed_toolkit`).

## What it provides

- OIDC / Zitadel PKCE helpers and JWKS JWT verification, with an explicit
  dev-mode bypass. Zitadel stays the source of truth; this crate has no
  local password store
- Zitadel Action ingress (`zitadel.user.human.{created,updated,deactivated,reactivated}.v1`,
  `zitadel.user.machine.created.v1`) verified by shared secret header, plus
  on-demand `zitadel.scrape.v1` reconciliation
- `AuthUsers` read-model projector and `identity.user_provisioned` events
  that distinguish `human` vs `machine` users
- `#[sourced]` `UserAccount` with idempotent issuer+`sub` provisioning
- `#[sourced]` `MachineUser` for service and agent principals with scoped
  roles and permissions
- `#[sourced]` `ApiKey` for user or machine principals: only a cryptographic
  hash verifier is stored, with scoped permissions, rotation, and revocation
- `Organization` membership and `Invitation` lifecycle
- Per-user / org / machine `Entitlement` grants
- [`Principal`](src/principal.rs) and permission traits so hosts can authorize
  commands and read models from one vocabulary

Domain aggregates compile for `wasm32-unknown-unknown` with
`--no-default-features`. The default `oidc` feature adds JWT verification.

```bash
cargo test -p distributed_identity
```

## Package

Bind user and email claims to the authenticated principal. The account, invitation and entitlement operations rely on the original row grants.

The Rust package is `distributed_identity`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `user` using the original model permissions.

- [MyAccount](graphql/MyAccount.graphql)
- [MyEntitlements](graphql/MyEntitlements.graphql)
- [MyInvitations](graphql/MyInvitations.graphql)

The npm package `@hops-ops/distributed-domain-identity` exports the GraphQL files under `./graphql/*.graphql`.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/identity check` from the repository root.
