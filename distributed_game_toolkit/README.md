# distributed_game_toolkit

Reusable, server-side game-service aggregates for [`distributed`](../README.md).
Games such as Meridian, Mob Pit, and Dungeon Crawler share these
`#[sourced]` domains instead of copying identity, social, and content-review
cells.

The crate is renderer-agnostic: it has no WebGPU, WASM, or renderer
dependency. Zone runtime primitives stay in
[`distributed_game`](../distributed_game/README.md) (`ZoneLease`,
`ZoneState`, `ZoneActivity`, `ContentRollout`, `PlayerPresence`). External
async jobs use the core `Bus`, `Saga`, `Schedule`, and `.with_http_command`
primitives.

## Aggregates

| Area | Aggregate | What it records |
|---|---|---|
| Identity | `PlayerProfile` | Display name, handle, entitlements/badges, metadata |
| Sessions | `PlaySession` | Login, heartbeat, disconnect (host clock) |
| Safety | `CommunicationPreferences` | Mute/block lists, whisper and chat flags |
| Social | `Guild` | Membership, roles, invites, disband |
| Social | `Party` | Leader, members, invites, ready state |
| Review | `ContentReview` | Moderator approve/reject with reason and audit trail |
| Release | `ContentRelease` | Channel/version promotion record |
| Economy | `Inventory` | Stackable and unique items, equipment, escrow locks |
| Economy | `Wallet` | Multi-currency available/held balances and a double-entry ledger |
| Economy | `TradeSession` | Two-player offer / lock / confirm / cancel protocol |
| Economy | `AuctionListing` | Escrow-backed bids, buyout, cancel, settlement, house fee |
| Store | `ItemCatalog` | Versioned item definitions and loot tables |
| Store | `StoreOffer` | Time-boxed offers with purchase limits and entitlements |
| Store | `RedemptionCode` | Single-use or capped promo/creator codes |
| Store | `LootRoll` | Weighted rolls with the seed recorded on the event |

Cross-cell trade settlement is [`TradeSettlement`](src/trade/mod.rs), a
`SagaDefinition` that prepares both inventories and wallets, records a
durable commit on the confirmed session, then finalizes the transfer.
Compensation before commit aborts the reservation; after commit it re-runs
the idempotent finalize.

Each aggregate publishes its post-transition state as a domain event.
[`views`](src/views.rs) projects those events into GraphQL read-model rows.

## Tests

```bash
cargo test -p distributed_game_toolkit
```
