# Match queues, skill ratings, lobbies and readiness

Select a pool and a lobby from the current game session. Resolve party membership and rating before enqueueing a player.

The Rust package is `distributed_domain_matches`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `player` using the original model permissions.

- [LobbyReady](graphql/LobbyReady.graphql)
- [MatchQueue](graphql/MatchQueue.graphql)

The npm package `@hops-ops/distributed-domain-matches` exports the GraphQL files under `./graphql/*.graphql`. Import `LobbyReadyCheck`, `MatchQueueButton` from `./components` and load `./styles.css` once.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/matches check` from the repository root.
