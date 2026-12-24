# Sharing a domain

A domain owns a business capability. Each folder keeps the implementation, public operations and optional views for one capability together. Hosts can use the server, the query documents, or the default Svelte views independently.

| Source | Domain responsibilities | Application responsibilities |
| --- | --- | --- |
| `rust/` | Aggregates and invariants, versioned events, projections, read models, default grants | Register commands and models, provide repositories, verified identity, workers and integrations |
| `graphql/` | Named operations with the fields and load or live behavior the views require | Select operations and resolve variables from the authorized session or page |
| `js/` | Optional typed components, styles and client adapters | Supply commands, handle errors, choose navigation and theme |
| `Makefile` | Check the documents against a reference Rust surface and test both packages | Recompile the selected documents against the host's actual grants and schema |

## What crosses the package boundary

Ship source GraphQL documents with the npm package. The application's normal build produces the typed operations, island plan and hydration bindings. A compiled reference client carries the reference surface’s schema fingerprint and role selection. Copying it into an application with different projections or grants can give the wrong contract.

A Svelte view should accept rows, callbacks and slots or snippets. It can then be used with a generated host client, replaced with application UI, or tested with sample data. Only the server can grant access. The browser can preview a pending selection while it waits for confirmation.

## Packages

Use `distributed_domain_<name>` for Rust. Assets and Identity retain the crate names `distributed_assets` and `distributed_identity`. The npm packages use `@hops-ops/distributed-domain-<name>`. The role in the table selects the schema for checking the bundled operations. A host must still authorize each command and read.

| Domain | Owns | Reference role | Optional Svelte views |
| --- | --- | --- | --- |
| [access](access/README.md) | Feature flags and rollout rules | `user` | FeatureGate, InviteMemberForm, MemberRoleSelect, OrgSwitcher |
| [assets](assets/README.md) | Asset metadata, pack versions and object storage | `asset-publisher` | — |
| [automation](automation/README.md) | Scheduled commands and webhook endpoints | `admin` | — |
| [billing](billing/README.md) | Existing toolkit billing accounts and subscriptions | `user` | — |
| [commerce](commerce/README.md) | Plans, subscriptions and entitlements | `user` | PlanSelector, SubscriptionStatusCard, EntitlementGate, BillingPortalButton |
| [community](community/README.md) | Boards, posts, comments, reactions and events | `user` | CommentThread, CommunityFeed, PostComposer, ReactionBar |
| [content](content/README.md) | Content review, generation jobs and releases | `moderator` | — |
| [discovery](discovery/README.md) | Search indexes and projection adapters | Host-defined | — |
| [economy](economy/README.md) | Inventory, wallets, trading, auctions and stores | `player` | InventoryGrid, TradeWindow, WalletBalance |
| [engagement](engagement/README.md) | Points, streaks, achievements and community rankings | `user` | LeaderboardTable, PointsBadge, StreakCounter |
| [groups](groups/README.md) | Guilds, parties and invitations | `player` | PartyInviteBanner, PartyRoster |
| [identity](identity/README.md) | Accounts, organizations, invitations and entitlements | `user` | — |
| [learning](learning/README.md) | Courses, enrollment, lesson progress and certificates | `user` | CertificateBadge, CourseOutline, CourseProgressBar, LessonCompleteButton |
| [matches](matches/README.md) | Match queues, skill ratings, lobbies and readiness | `player` | LobbyReadyCheck, MatchQueueButton |
| [moderation](moderation/README.md) | Moderation reviews and decisions | `moderator` | — |
| [notifications](notifications/README.md) | Inbox, read status, preferences and dispatch | `user` | NotificationBell, NotificationFeed |
| [nurture](nurture/README.md) | Contacts, segments, campaign enrollment, referrals and waitlists | `admin` | — |
| [players](players/README.md) | Player profiles and play sessions | `player` | OnlineRoster, PresenceDot |
| [progression](progression/README.md) | Experience, quests, achievements, season passes and leaderboards | `player` | — |
| [relationships](relationships/README.md) | Friend requests, blocks, mutes, chat settings and mail | `player` | PlayerMailInbox, BlockMuteToggle, FriendRequestButton, FriendsList, MemberCard |
| [safety](safety/README.md) | Player reports, appeals and sanctions | `moderator` | — |

## Build and verify

Run from the repository root. The JS builds share one tool installation. Commerce keeps its standalone build. The default Make targets use the checkout’s CLI through Cargo. Set `DISTRIBUTED` to the absolute path of a built CLI to reuse it.

```sh
npm ci --prefix domains
npm ci --prefix domains/commerce/js
make -C domains/notifications check
make -C domains queries
npm test --prefix domains
npm test --prefix domains/commerce/js
```

`make -C domains build` builds the query packages together. `make -C domains check` also runs the Rust tests and verifies installed packages. Discovery supplies a search adapter with a host-defined API. It has a Rust-only check. [Support](support/README.md) contains common Rust helpers.

## Mount a domain

1. Add the crate from its `rust/` directory. Register its commands and projections in the host. Each `read_models()` function describes the domain catalog with the original row grants.
2. Select documents under `node_modules/@hops-ops/distributed-domain-notifications/dist/graphql/` or the corresponding checkout folder. Use the host’s normal Distributed build for its typed client, island definitions and live subscriptions.
3. Map the selected rows into view state and bind commands to your authenticated client. A host can provide a `UiClient` directly or call `provideDistributedUi` in a parent component. Commerce provides a separate transport and store.

```svelte
<script lang="ts">
  import { NotificationFeed } from '@hops-ops/distributed-domain-notifications/components';
  import type { NotificationState, UiClient } from '@hops-ops/distributed-domain-notifications';
  import '@hops-ops/distributed-domain-notifications/styles.css';

  let { client, state }: { client: UiClient; state: NotificationState } = $props();
</script>

<NotificationFeed {client} {state} />
```

## Existing consumers

`distributed_toolkit`, `distributed_game_toolkit` and `@hops-ops/distributed-ui` continue to expose the original imports. The UI build assembles its compatibility exports from the same component sources. Edit the files in each domain’s `js/src/` directory. The shared binding runtime lives in [js/ui](../js/ui/README.md).

Existing local path dependencies for Assets and Identity move to `domains/assets/rust` and `domains/identity/rust`. Their package names, commands, events and tables stay the same. Moving sources does not migrate persisted data. Keep one writer per event stream. In particular, retain the existing billing or friendship contract when upgrading an application until its data has been reconciled.
