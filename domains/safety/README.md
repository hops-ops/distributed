# Player reports, appeals and sanctions

Restrict the review operations to moderators. The queue omits evidence and the sanction summary omits the decision history.

The Rust package is `distributed_domain_safety`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `moderator` using the original model permissions.

- [PlayerReports](graphql/PlayerReports.graphql)
- [SanctionSummary](graphql/SanctionSummary.graphql)

The npm package `@hops-ops/distributed-domain-safety` exports the GraphQL files under `./graphql/*.graphql`.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/safety check` from the repository root.
