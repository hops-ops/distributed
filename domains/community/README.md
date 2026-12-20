# Boards, posts, comments, reactions and events

Resolve the board from the current organization. Flagging a post supplies a subject for a moderation review. The host decides when to open that review.

The Rust package is `distributed_domain_community`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `user` using the original model permissions.

- [BoardFeed](graphql/BoardFeed.graphql)
- [PostComments](graphql/PostComments.graphql)
- [PostReactions](graphql/PostReactions.graphql)

The npm package `@hops-ops/distributed-domain-community` exports the GraphQL files under `./graphql/*.graphql`. Import `CommentThread`, `CommunityFeed`, `PostComposer`, `ReactionBar` from `./components` and load `./styles.css` once.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/community check` from the repository root.
