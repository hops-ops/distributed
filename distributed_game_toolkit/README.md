# distributed_game_toolkit

Reusable, server-side game-service aggregates for [`distributed`](../README.md).
Games such as Meridian, Mob Pit, and Dungeon Crawler share these
`#[sourced]` domains instead of copying identity, social, matchmaking,
content-review, and generation-pipeline cells.

The crate is renderer-agnostic: it has no WebGPU, WASM, or renderer
dependency. Zone runtime primitives stay in
[`distributed_game`](../distributed_game/README.md) (`ZoneLease`,
`ZoneState`, `ZoneActivity`, `ContentRollout`, `PlayerPresence`). External
async jobs use the core `Bus`, `Saga`, `Schedule`, and `.with_http_command`
primitives. Cross-cell friendship, mail delivery, and season close are
defined in [`sagas`](src/sagas.rs).

The [domain packages](../domains/README.md) own aggregates, projections and UI. Existing imports still work through this crate. To use one feature independently, depend directly on its package, for example `distributed_domain_economy` or `distributed_domain_relationships`.

For new integrations, use Relationship
as the owner of block and mute decisions for whispers, invitations and
voice. CommunicationPreferences still exposes legacy write commands.
Avoid writing to both aggregates. `social::reconcile_blocks` identifies
legacy blocks that still need a Relationship write.

## Aggregates

| Area | Aggregate | What it records |
|---|---|---|
| Identity | `PlayerProfile` | Display name, handle, entitlements/badges, metadata |
| Sessions | `PlaySession` | Login, heartbeat, disconnect (host clock) |
| Safety | `CommunicationPreferences` | Mute/block lists, whisper and chat flags |
| Social | `Guild` | Membership, roles, invites, disband |
| Social | `Party` | Leader, members, invites, decline/revoke, ready state |
| Match flow | `MatchmakingPool` | Solo and party queues, MMR windows, ready-check, `MatchFormed` |
| Match flow | `SkillRating` | Elo and Glicko-2 ratings, placement, season soft-reset |
| Match flow | `Lobby` | Host migration, join codes, voting, launch handoff |
| Social | `Relationship` | Friends, requests, directional block/mute |
| Social | `PlayerMail` | Inbox, attachments, idempotent claims, expiry |
| Progression | `Progression` | XP/level curve with idempotent grants |
| Progression | `QuestTracker` | Accept, advance, complete, abandon, daily/weekly reset |
| Progression | `SeasonPass` | Free and premium tiers with idempotent claims |
| Progression | `Achievement` | Unlock progress and idempotent reward claims |
| Leaderboard | `Leaderboard` | Ranked scores, top-N and around-player queries |
| Leaderboard | `SeasonRollover` | Frozen snapshot and reward-grant intents |
| Sanctions | `PlayerReport` | Behavior reports, evidence, resolution |
| Sanctions | `Sanction` | Mute, queue cooldown, bans, appeals, audit trail |
| Review | `ContentReview` | Moderator approve/reject with reason and audit trail |
| Release | `ContentRelease` | Channel/version promotion record |
| Pipelines | `GenerationJob` | Avatar, biome-kit, voice/foley, and world-chunk generation jobs |
| Economy | `Inventory` | Stackable and unique items, equipment, escrow locks |
| Economy | `Wallet` | Multi-currency available/held balances and a double-entry ledger |
| Economy | `TradeSession` | Two-player offer / lock / confirm / cancel protocol |
| Economy | `AuctionListing` | Escrow-backed bids, buyout, cancel, settlement, house fee |
| Store | `ItemCatalog` | Versioned item definitions and loot tables |
| Store | `StoreOffer` | Time-boxed offers with purchase limits and entitlements |
| Store | `RedemptionCode` | Single-use or capped promo/creator codes |
| Store | `LootRoll` | Weighted rolls with the seed recorded on the event |

`AssetGenerationSaga`, `VoiceGenerationSaga`, and `WorldCompileSaga` coordinate
a job with `ContentReview` (UGC and avatars) and `ContentRelease` (staging).
Native hosts dispatch workers through `GenerationWorkerClient`; the aggregate
itself stays `wasm32`-clean.

Cross-cell trade settlement is [`TradeSettlement`](../domains/economy/rust/src/economy/trade/mod.rs), a
`SagaDefinition` that prepares both inventories and wallets, records a
durable commit on the confirmed session, then finalizes the transfer.
Compensation before commit aborts the reservation; after commit it re-runs
the idempotent finalize.

Each aggregate publishes its post-transition state as a domain event.
[`views`](src/views.rs) projects those events into GraphQL read-model rows.

Parties are private groups. The `parties` GraphQL grant for `player` exposes
discovery columns only (`party_id`, `status`, `leader_id`, `member_count`).
Roster, pending invite ids, and ready ids are limited to `moderator` and
`admin`. Pending party invites count against the member cap; `party.decline`
and `party.revoke` release those slots.

## Tests

```bash
cargo test -p distributed_game_toolkit
```
