# Moderation reviews and decisions

Run the queue with the moderator role. The subject identifies the original post or comment. The source application owns content changes.

The Rust package is `distributed_domain_moderation`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `moderator` using the original model permissions.

- [ReviewQueue](graphql/ReviewQueue.graphql)

The npm package `@hops-ops/distributed-domain-moderation` exports the GraphQL files under `./graphql/*.graphql`.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/moderation check` from the repository root.
