# Existing toolkit billing accounts and subscriptions

Use the account and subscription identifiers from a verified billing context. The toolkit billing events and Commerce events use different contracts. Preserve the original stream when upgrading a host.

The Rust package is `distributed_domain_billing`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `user` using the original model permissions.

- [BillingAccount](graphql/BillingAccount.graphql)
- [BillingSubscription](graphql/BillingSubscription.graphql)

The npm package `@hops-ops/distributed-domain-billing` exports the GraphQL files under `./graphql/*.graphql`.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/billing check` from the repository root.
