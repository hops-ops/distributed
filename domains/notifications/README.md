# Inbox, read status, preferences and dispatch

Bind x-user-id to the verified recipient. The feed omits delivery destinations, template variables and provider IDs. Supply a transport when mounting notification dispatch.

The Rust package is `distributed_domain_notifications`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `user` using the original model permissions.

- [MyNotificationPreferences](graphql/MyNotificationPreferences.graphql)
- [MyNotifications](graphql/MyNotifications.graphql)

The npm package `@hops-ops/distributed-domain-notifications` exports the GraphQL files under `./graphql/*.graphql`. Import `NotificationBell`, `NotificationFeed` from `./components` and load `./styles.css` once.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/notifications check` from the repository root.
