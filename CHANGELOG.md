# Unreleased

**Upgrading?** Read the [migration notes](docs/migrating-to-incremental-live.md)
before deploying. They say how to find out whether each change affects you. Keep
the Rust framework, the CLI and the JavaScript client on the same version.

A commit now wakes only the live queries that its rows can change, and the
JavaScript client is sent only what changed.

## Breaking changes

- **Breaking: database migration 0023.** Commits that change a read model also
  write to the new table `distributed_read_model_changes`, and fail without it.
  Run `migrate()` first. If roles are separate, grant them the table.
- **Breaking: do not serve the old and the new version at once.** Live queries in new
  processes never hear of commits by old ones, and the `NOTIFY` is gone. Stop the old
  version first, and replace gateways before you serve the new JavaScript client. See the
  [rollout steps](docs/migrating-to-incremental-live.md#do-not-serve-both-versions-at-once).
- **Breaking: PostgreSQL 13 or later.** The migration needs it. Upgrade older servers
  first.
- **Breaking: a row value must fit its column.** Hand-written rows, patches and keys
  with another kind of value are refused before any SQL. Use the `RowValue` of the
  column. Rows that were stored wrongly are not repaired: look for them with the
  queries in the migration notes.
- **Breaking: values in GraphQL results.** On SQLite a Boolean is `true` or `false`, not
  `1` or `0`, and a null `Bytea` is `null`, not `""`. On PostgreSQL a `Bytea` has no line
  breaks. Change code and tests that expect the old spelling.
- **Breaking: filters on JSON columns.** `_eq: "1"` no longer matches the number `1`.
  Write the value with the type that is stored.
- **Breaking: one root field for each subscription.** Send one subscription for each
  field.
- **Breaking: Rust API.** `without_read_model_change_notify`, `ChangeHub::subscribe` and
  `footprint_from_tables` are gone: remove the calls. `TableWritePlan::validate` is
  `conform`. Build a change with `ReadModelChange::new(tables)`, and end a
  `ProxyLimits` literal with `..Default::default()`.
- **Breaking: gateway adapters of your own.** `LiveRuntime`, `LiveOutlet`, `LiveFrame`
  and `LiveCoordinator` changed. Follow the table in the migration notes.
- **Breaking: Worker gateway memory.** Live sharing reserves more, so limits near 16 MiB
  can be refused at the start. Lower `groups`, `queue_frames` or `frame_bytes`.
- **Breaking: JavaScript errors.** A `fetch` without a network rejects with
  `GraphqlNetworkError`. Check for that, not for `TypeError`.
- **Breaking: optimistic layers by hand.** `createOptimisticLayer` throws until the
  command code is loaded. Call `await client.preloadCommands()` first.
- **Breaking: JavaScript transports and mocks.** `GraphqlWsConnection` needs
  `disconnect` and `newConnection`. `ReplicaDocumentTransport` needs `session`.

## Also changed

- **The change table holds row values**, also of rows that you deleted, until 65,536
  later commits have changed read models. Do not let people query it, and clear it when
  you erase data.
- **Plain SQL writes** to read models must be announced in that table, or live queries
  can miss them for longer than before.
- **Live queries** answer at once for a row that their reader certainly sees, and else
  at the next tick, 51 ms later on average and 102 ms at most. Each process that serves
  them looks for commits of other processes every 25 ms, on PostgreSQL over one
  connection of its own.
- **Sessions.** Ending a session closes its WebSockets. With a session cookie, name the
  user in the page data or call `client.invalidateAuthorization()`. A `getAuth` that
  rejects is asked again after 1 second, growing to 30.
- **A live query beside another query of its list** no longer stops showing new rows.
  While it is open, it alone says which rows are in the list, so a new row can come
  after `refresh()` has ended.
- **Live frames** have `errors` beside `data` when a field fails. The field was just
  missing before.
- **Claims.** `session.get("X-Tenant")` also finds `x-tenant`. Row policies already did.
- **Responses** carry the session's user id in `extensions.distributed.user`.
- **Gateways.** An answer above `frame_bytes` is no longer refused again and again: each
  client reads it alone. The native gateway pings the clients of shared live queries
  every 20 seconds.

## New

- **Use without a network.** `openOffline` from `@hops-ops/distributed/offline` keeps a
  copy of what a user last saw. It is off until you call it. Read
  [its rules](js/README.md#offline-use) first.

<!-- TODO, not merged as of 020589674. Add an entry when it is, or delete the line:
- #666: commands issued without a network. New protocol members and codes, other outcome
  codes for a command on its way, and a rollout rule (finish the server first).
- #685: the engine asks the database whom a commit concerns. Revise "Live queries". -->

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
  `distributed_leaderboard`.

## Before upgrading

Plan a broker cutover. The v4 and v5 wire formats cannot share a broker.
Review [storage migration 0020](https://github.com/hops-ops/distributed/blob/v5.0.0/docs/migrating-to-v5.md#storage)
before upgrading an existing database. It clears projector receipts and
releases stopped partitions. Stream-ordered projections that cannot tolerate
reapplying inputs need a rebuild.

[Full comparison with v4.12.3](https://github.com/hops-ops/distributed/compare/v4.12.3...v5.0.0)
