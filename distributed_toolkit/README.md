# distributed_toolkit

Web-app building blocks on [`distributed`](../README.md) and
[`distributed_identity`](../distributed_identity/README.md): feature flags,
outbound webhooks, moderation reviews, an agenda.js-style command
scheduler, community boards, and courses.

Identity (OIDC, users, machine users, API keys, orgs, entitlements) lives in
`distributed_identity` so `distributed_mcp` and automation workers can depend
on that crate without webhooks, moderation, scheduling, community, or
courses.

## Agenda

- `agenda.now` — run a command immediately, once
- `agenda.schedule` — one-shot at an ISO-8601 timestamp or a human string
  (`"in 20 minutes"`, `"tomorrow at noon"`, `"tomorrow at 5pm"`)
- `agenda.every` — idempotent singleton recurring job keyed by job id,
  accepting `"5 minutes"`, `"1 hour"`, `"3 days"`, or a 5-field cron
  (`"0 * * * *"`)
- `agenda.pause` / `agenda.resume` / `agenda.cancel` / `agenda.run_now`

Jobs arm a `distributed::schedule` tick. The tick stages the target command
on the outbox so the bus delivers it. Callers may only schedule commands on
the configured allowlist.

## Community

`Board` (space), `Post`, threaded `Comment`, idempotent `Reaction`, and
`CommunityEvent` with RSVP / waitlist. Flagging a post or comment records
the subject for a `ModerationReview`.

## Courses

`Course` modules and lessons (video / text / quiz / downloadable), drip
delays compatible with agenda day math, `Enrollment` gated by entitlement
or member level, `LessonProgress`, and `Certificate` with a deterministic
verification code.

```bash
cargo test -p distributed_identity
cargo test -p distributed_toolkit
```
