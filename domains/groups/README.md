# Guilds, parties and invitations

The player grant exposes a party summary. Populate roster and invitation state from a membership-authorized service. Member IDs and pending invitations stay outside the public party operation.

The Rust package is `distributed_domain_groups`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `player` using the original model permissions.

- [GuildSummary](graphql/GuildSummary.graphql)
- [PartySummary](graphql/PartySummary.graphql)

The npm package `@hops-ops/distributed-domain-groups` exports the GraphQL files under `./graphql/*.graphql`. Import `PartyInviteBanner`, `PartyRoster` from `./components` and load `./styles.css` once.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/groups check` from the repository root.
