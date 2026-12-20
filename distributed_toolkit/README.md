# distributed_toolkit

This crate keeps existing imports working. The [domain packages](../domains/README.md) own the implementations, operations and optional Svelte views. Applications can depend on a single crate such as `distributed_domain_notifications`.

Web-app building blocks on [`distributed`](../README.md) and
[`distributed_identity`](../domains/identity/README.md): feature flags,
outbound webhooks, moderation reviews, notifications, billing, search,
community boards, courses, gamification, nurture, and an agenda.js-style command scheduler.

Identity (OIDC, users, machine users, API keys, orgs, entitlements) lives in
`distributed_identity` so `distributed_mcp` and automation workers can depend
on that crate without webhooks, moderation, notifications, billing, search,
community, courses, gamification, nurture, or scheduling.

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

## Notifications

`Notification` tracks `Queued` → `Sent` → `Delivered` / `Failed`, plus
`Read` for in-app messages. `NotificationPreference` stores per-principal,
per-category channel opt-in. Queueing stages `toolkit.notification.dispatch`
on the outbox. `mount_notification_dispatch` handles that command, stores the
provider receipt on the aggregate, and relies on transport idempotency so a
retry after send does not deliver twice. `DevInboxTransport` records rendered
Email, Push, SMS, and in-app messages for local development and tests.

## Billing

`BillingAccount` and `Subscription` cover Stripe and Paddle. Checkout and
customer-portal helpers emit HTTP JSON requests. Webhook ingest verifies
HMAC-SHA256 signatures (`Stripe-Signature`, `Paddle-Signature`). Hosts apply
the subscription write first, then record a `BillingWebhookReceipt` so a
failed write can be retried. `apply_verified_webhook` is the optional
workflow that applies subscription and entitlement changes before marking
the receipt. Active plans sync into
`distributed_identity::Entitlement` grants, renew expiry on later periods,
and restore access after reactivation; canceled plans revoke them.

## Search

`SearchIndex` upserts, deletes, and queries documents with filters and
facets. `SearchProjector` applies those mutations once per domain-event
occurrence id, records that id only after the index write succeeds, and
ignores stale document versions so a late upsert cannot revive a delete.
`SearchIndexReceipt` is the durable occurrence marker. `InMemorySearchIndex`
is the deterministic test/dev backend.
Postgres helpers build `tsvector` / `plainto_tsquery` SQL. Meilisearch and
Typesense HTTP JSON adapters compile on native targets.

## Community

`Board` (space), `Post`, threaded `Comment`, idempotent `Reaction`, and
`CommunityEvent` with RSVP / waitlist. Flagging a post or comment records
the subject for a `ModerationReview`.

## Courses

`Course` modules and lessons (video / text / quiz / downloadable), drip
delays compatible with agenda day math, `Enrollment` gated by entitlement
or member level, `LessonProgress`, and `Certificate` with a deterministic
verification code.

## Gamification

Tenant-scoped modules for SaaS, Skool-style communities, and games:

- `PointsLedger` — configurable level thresholds (Skool Level 1–9 by
  default), idempotent `award_points` / `revoke_points` keyed by
  `source_event_id`, and `toolkit.level.unlocked` events
- `Achievement` — single-shot or progressive milestones with idempotent
  `record_progress`
- `Streak` — daily or weekly activity, grace periods, and streak freezes
- `CommunityLeaderboard` — rolling 7-day, 30-day, and all-time rankings
  per organization

## Nurture

- `Contact` — lifecycle stages (`anonymous` → `waitlisted` → `lead` →
  `trial` → `customer` → `churned`), tags, attributes, consent, and
  immediate unsubscribe
- `Segment` — predicates over stage, tags, and activity timestamps
- `DripCampaign` + `DripCampaignSaga` — timed steps compatible with Agenda
  job ids; remaining steps cancel on the conversion goal or opt-out.
  `DripNotifySaga` dispatches `nurture.notify` intents
- `Referral` / `Waitlist` — deterministic referral codes, signup and
  conversion attribution, reward-eligibility events, and priority bumps

```bash
cargo test -p distributed_identity
cargo test -p distributed_toolkit
```
