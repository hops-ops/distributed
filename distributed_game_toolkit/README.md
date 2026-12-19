# distributed_game_toolkit

Reusable, server-side game-service aggregates for [`distributed`](../README.md).
Games such as Meridian, Mob Pit, and Dungeon Crawler share these
`#[sourced]` domains instead of copying identity, social, matchmaking, and
content-review cells.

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
| Match flow | `MatchmakingPool` | Solo and party queues, MMR windows, ready-check, `MatchFormed` |
| Match flow | `SkillRating` | Elo and Glicko-2 ratings, placement, season soft-reset |
| Match flow | `Lobby` | Host migration, join codes, voting, launch handoff |
| Review | `ContentReview` | Moderator approve/reject with reason and audit trail |
| Release | `ContentRelease` | Channel/version promotion record |

Each aggregate publishes its post-transition state as a domain event.
[`views`](src/views.rs) projects those events into GraphQL read-model rows.

## Tests

```bash
cargo test -p distributed_game_toolkit
```
