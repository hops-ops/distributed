# Player profiles and play sessions

Combine public profile fields with authorized presence data. MySessions returns only sessions owned by the caller. The host provides any shared online roster.

The Rust package is `distributed_domain_players`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `player` using the original model permissions.

- [MySessions](graphql/MySessions.graphql)
- [PlayerDirectory](graphql/PlayerDirectory.graphql)

The npm package `@hops-ops/distributed-domain-players` exports the GraphQL files under `./graphql/*.graphql`. Import `OnlineRoster`, `PresenceDot` from `./components` and load `./styles.css` once.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/players check` from the repository root.
