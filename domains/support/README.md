# Distributed domain support

Shared helpers for domain crates built with Distributed. Pin the support
crate and the framework at the same release version. Your domain can use
its own version.

- Validate identifiers and bounded text with `validation`. The domain
  chooses the size limits for its data.
- Read entitlements from the host's authenticated session with
  `roles::session_entitlements`. Authorize operations on the service.
- Use `clock::now_ms` to obtain a timestamp from the command context and
  store that value in the event. Replaying the event needs no clock.
- Enable `graphql` for `client_surface`, which exports a reference
  application surface for one role. Hosts build their own authorized
  surface before generating client bindings.

The toolkit also uses the shared UTC calendar and RFC 3339 parser in
`time`, role names in `roles`, and bounded validation for commands in
`validation`. These names are conventions. The host chooses which roles
and data a verified identity may access. `clock::saga_reply_message` stages
a reply only for commands carrying a saga session. Commit it with the
aggregate through the outbox.
