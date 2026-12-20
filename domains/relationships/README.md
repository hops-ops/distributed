# Friend requests, blocks, mutes, chat settings and mail

Use Relationship for new friendship, block and mute decisions. Use CommunicationPreferences for channel settings. Reconcile existing safety lists before changing writers. The legacy Identity friendship contract retains its own event history. No renderer or zone runtime is required.

The Rust package is `distributed_domain_relationships`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `player` using the original model permissions.

- [MyChatSettings](graphql/MyChatSettings.graphql)
- [MyMail](graphql/MyMail.graphql)
- [MyRelationships](graphql/MyRelationships.graphql)

The npm package `@hops-ops/distributed-domain-relationships` exports the GraphQL files under `./graphql/*.graphql`. Import `PlayerMailInbox`, `BlockMuteToggle`, `FriendRequestButton`, `FriendsList`, `MemberCard` from `./components` and load `./styles.css` once.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/relationships check` from the repository root.
