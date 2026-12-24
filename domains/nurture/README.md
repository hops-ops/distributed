# Contacts, segments, campaign enrollment, referrals and waitlists

Restrict the campaign dashboard to administrators. The campaign saga checks consent and stages notifications through the Notifications domain.

The Rust package is `distributed_domain_nurture`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `admin` using the original model permissions.

- [CampaignEnrollments](graphql/CampaignEnrollments.graphql)
- [CampaignStatus](graphql/CampaignStatus.graphql)

The npm package `@hops-ops/distributed-domain-nurture` exports the GraphQL files under `./graphql/*.graphql`.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/nurture check` from the repository root.
