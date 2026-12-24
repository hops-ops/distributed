# Feature flags and rollout rules

Supply organization membership and roles through the verified identity adapter. The flag query returns rollout inputs. The host evaluates access before running a command.

The Rust package is `distributed_domain_access`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `user` using the original model permissions.

- [FeatureFlag](graphql/FeatureFlag.graphql)

The npm package `@hops-ops/distributed-domain-access` exports the GraphQL files under `./graphql/*.graphql`. Import `FeatureGate`, `InviteMemberForm`, `MemberRoleSelect`, `OrgSwitcher` from `./components` and load `./styles.css` once.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/access check` from the repository root.
