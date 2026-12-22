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
