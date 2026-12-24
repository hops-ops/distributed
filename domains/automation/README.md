# Scheduled commands and webhook endpoints

Schedule and dispatch work in a trusted service. The status operations omit command payloads and webhook secrets.

The Rust package is `distributed_domain_automation`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `admin` using the original model permissions.

- [ScheduledJobs](graphql/ScheduledJobs.graphql)
- [WebhookStatus](graphql/WebhookStatus.graphql)

The npm package `@hops-ops/distributed-domain-automation` exports the GraphQL files under `./graphql/*.graphql`.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/automation check` from the repository root.
