# Points, streaks, achievements and community rankings

Supply the ledger, streak and organization identifiers for the active membership. Campaign enrollment and delivery belong to the separate Nurture package.

The Rust package is `distributed_domain_engagement`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `user` using the original model permissions.

- [CommunityRankings](graphql/CommunityRankings.graphql)
- [MemberPoints](graphql/MemberPoints.graphql)
- [MemberStreak](graphql/MemberStreak.graphql)

The npm package `@hops-ops/distributed-domain-engagement` exports the GraphQL files under `./graphql/*.graphql`. Import `LeaderboardTable`, `PointsBadge`, `StreakCounter` from `./components` and load `./styles.css` once.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/engagement check` from the repository root.
