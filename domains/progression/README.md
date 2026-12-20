# Experience, quests, achievements, season passes and leaderboards

Load progress for the authenticated player. Keep reward rules in the game and use the season close saga when freezing a leaderboard.

The Rust package is `distributed_domain_progression`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `player` using the original model permissions.

- [MyAchievements](graphql/MyAchievements.graphql)
- [MyProgress](graphql/MyProgress.graphql)
- [MyQuests](graphql/MyQuests.graphql)

The npm package `@hops-ops/distributed-domain-progression` exports the GraphQL files under `./graphql/*.graphql`.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/progression check` from the repository root.
