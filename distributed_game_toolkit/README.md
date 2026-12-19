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
primitives. Cross-cell friendship, mail delivery, and season close are
defined in [`sagas`](src/sagas.rs).

## Aggregates

| Area | Aggregate | What it records |
|---|---|---|
| Identity | `PlayerProfile` | Display name, handle, entitlements/badges, metadata |
| Sessions | `PlaySession` | Login, heartbeat, disconnect (host clock) |
| Safety | `CommunicationPreferences` | Mute/block lists, whisper and chat flags |
| Social | `Guild` | Membership, roles, invites, disband |
| Social | `Party` | Leader, members, invites, decline/revoke, ready state |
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
