# Distributed 5.0.0

**Upgrading from v4?** Read the [migration guide](https://github.com/hops-ops/distributed/blob/v5.0.0/docs/migrating-to-v5.md)
before deploying. Keep the Rust framework, the CLI and the JavaScript client
on the same version.

- **Commands and projections.** Typed commands use a shared command ledger.
  Projections own read model writes. Snapshot projections use source versions
  to ignore older inputs, and stream-ordered projections stop on an ordering
  violation.
- **GraphQL and TypeScript.** Run authorized queries inside an application-owned
  SQLx transaction. The [query client](https://github.com/hops-ops/distributed/blob/v5.0.0/docs/guides/query-client.md)
  runs generated queries over HTTP, including during SvelteKit server rendering.
- **Operations.** Use `distributed projections stopped`, `distributed outbox failed`
  and `distributed dead-letters list` to investigate delivery failures. A failed
  outbox row holds later messages in its stream until you requeue or discard it.
- **Games and leaderboards.** `distributed_game` and `distributed_game_macros`
  support authoritative multiplayer zones. Leaderboards have moved to
  `distributed_leaderboard`. Shared server-side game-service aggregates
  live in `distributed_game_toolkit`: identity, sessions, social, matchmaking,
  lobbies, economy, store, progression, leaderboards, sanctions, content
  review, and generation pipelines.

## Before upgrading

Plan a broker cutover. The v4 and v5 wire formats cannot share a broker.
Review [storage migration 0020](https://github.com/hops-ops/distributed/blob/v5.0.0/docs/migrating-to-v5.md#storage)
before upgrading an existing database. It clears projector receipts and
releases stopped partitions. Stream-ordered projections that cannot tolerate
reapplying inputs need a rebuild.

[Full comparison with v4.12.3](https://github.com/hops-ops/distributed/compare/v4.12.3...v5.0.0)
