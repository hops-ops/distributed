# Content review, generation jobs and releases

Run generation workers with their own service roles. The moderator operations expose review decisions and retry status without exposing the raw generation request.

The Rust package is `distributed_domain_content`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `moderator` using the original model permissions.

- [ContentReviews](graphql/ContentReviews.graphql)
- [GenerationStatus](graphql/GenerationStatus.graphql)

The npm package `@hops-ops/distributed-domain-content` exports the GraphQL files under `./graphql/*.graphql`.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/content check` from the repository root.
