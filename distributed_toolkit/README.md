# distributed_toolkit

Web-app building blocks on [`distributed`](../README.md) and
[`distributed_identity`](../distributed_identity/README.md): feature flags,
outbound webhooks, moderation reviews, an agenda.js-style command
scheduler, universal gamification, and business lifecycle nurturing.

Identity (OIDC, users, machine users, API keys, orgs, entitlements) lives in
`distributed_identity` so `distributed_mcp` and automation workers can depend
on that crate without webhooks, moderation, or scheduling.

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
