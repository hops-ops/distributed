# Zitadel ingestor local runbook

Normative architecture, authenticity, reconciliation, identity, and projection
design lives in the Distributed GitKB at
`specs/e2e-ui/zitadel-ingestor`. This file intentionally contains only the
commands needed to operate and verify the in-repository teaching fixture.

## Configuration

| Environment variable | Purpose |
|---|---|
| `ZITADEL_INGESTOR_SECRET` | shared secret required by Action ingress and the on-demand scrape command |
| `ZITADEL_INGESTOR_ALLOW_ACTION_EVENTS` | local-only exception for native Actions v2 bodies |
| `ZITADEL_SERVICE_USER_TOKEN` | PAT used to list users and user grants through the Management API |
| `ZITADEL_API_URL` or `OIDC_ISSUER` | Zitadel API base |
| `ZITADEL_SCRAPE_INTERVAL_SECS` | background reconciliation interval; `0` disables it |
| `ZITADEL_SCRAPE_ON_START` | run one reconciliation at process start |

The fixture accepts the ingress secret through
`x-zitadel-ingestor-secret: <secret>` or
`Authorization: Bearer <secret>`. A missing or invalid secret returns HTTP 401.

Both commands are exposed with `Service::with_http_command`: each has an HTTP
edge (`http_edge`) that checks the secret and dispatches the command as the
ingestor, so no request header reaches it. No other command has an HTTP path;
`POST /todo.create` is a 404 from the service, not the UI.

## Start the fixture

```bash
cd tests/e2e-ui
export ZITADEL_INGESTOR_SECRET=dev-secret-change-me
# The same value may instead be placed in e2e-ui.env before make run.
make run
```

The `e2e-runner` process starts the outbox dispatcher and bus consumers.

## Run an on-demand scrape

```bash
curl -sS -X POST "http://127.0.0.1:8791/zitadel.scrape.v1" \
  -H "content-type: application/json" \
  -H "x-zitadel-ingestor-secret: $ZITADEL_INGESTOR_SECRET" \
  -d '{}'
```

The response is `{ payload: { listed, published, skipped }, receipt }`.

## Verify ingress authentication

```bash
BASE=http://127.0.0.1:8791

curl -sS -o /dev/null -w "%{http_code}\n" \
  -X POST "$BASE/zitadel.ingress.v1" \
  -H 'content-type: application/json' \
  -d '{"event_type":"user.human.created","provider_subject":"u1","delivery_id":"d0","sequence":1}'
```

The unauthenticated request must return `401`.

## Import one human

Run this after `make up` has produced `e2e-ui.env`:

```bash
set -a && source e2e-ui.env && set +a
BASE=http://127.0.0.1:8791
SECRET="${ZITADEL_INGESTOR_SECRET:-e2e-zitadel-ingestor-secret}"

curl -sS -X POST "$BASE/zitadel.ingress.v1" \
  -H "content-type: application/json" \
  -H "x-zitadel-ingestor-secret: $SECRET" \
  -d "{
    \"delivery_id\": \"local-create-alice\",
    \"event_type\": \"user.human.created\",
    \"sequence\": 1,
    \"provider_subject\": \"$E2E_HUMAN_ALICE_UID\",
    \"email\": \"alice@e2e.local\",
    \"display_name\": \"Alice\"
  }"
```

The response is `{ payload, receipt }`; `payload.published` names the Zitadel
event the delivery was (`zitadel.user.human.created.v1`). The command
publishes the user's profile as a `zitadel.user_profile` external fact
(`publish_external`) with its ledger receipt. After the outbox drains, the
`AUTH_USERS` projection (`crates/projections/src/auth_users.rs`) writes the
`auth_users` row that supplies chat-author and Blob Game owner display data.
A redelivery of the same `delivery_id` replays the receipt and publishes
nothing more.

A fixture body states the user's whole profile. A native Action event is
published only when it carries a whole row:

| Action event | Published |
|---|---|
| `user.human.added`, `user.human.selfregistered`, `user.machine.added` | the user's profile |
| `user.grant.added` | the grant (`zitadel.user_grant`) |
| `user.grant.removed`, `user.grant.cascade.removed` | the grant's removal (`zitadel.user_grant_removed`) |
| any other user or grant event | nothing (`skipped: partial_event`) |

An event that changed part of a row (an email, a state, a grant's roles) does
not hold the rest of it, so publishing it as the row would overwrite what it
does not carry. The next scrape publishes the row as Zitadel lists it.

## Approval

Approval is not part of a user's profile. It follows from the user's grants
(`e2e_readmodels::approval_status`): a machine user is approved, and a human
is approved while one of their active grants holds the role `approved`. The
`AUTH_USER_GRANTS` projection keeps one `auth_user_grants` row per Zitadel
user grant. Grant one through Zitadel (an Action delivers
`user.grant.added`), or post the Action body yourself:

```bash
curl -sS -X POST "$BASE/zitadel.ingress.v1" \
  -H "content-type: application/json" \
  -H "x-zitadel-ingestor-secret: $SECRET" \
  -d "{
    \"aggregateID\": \"grant-alice\",
    \"aggregateType\": \"usergrant\",
    \"sequence\": 1,
    \"type\": \"user.grant.added\",
    \"event_payload\": {
      \"userId\": \"$E2E_HUMAN_ALICE_UID\",
      \"projectId\": \"project\",
      \"roleKeys\": [\"approved\"]
    }
  }"
```

A native Action body is accepted only with
`ZITADEL_INGESTOR_ALLOW_ACTION_EVENTS` set.

## Stream and position

Every profile fact, from either path, goes on the user's own stream:
producer `zitadel`, stream the Zitadel user id, key `user_profile`. Every
grant fact goes on the grant's own stream: producer `zitadel`, stream the
`usergrant` aggregate id, key `user_grant`. A grant is its own Zitadel
aggregate with its own sequence, so it never shares a stream with its user.
Positions come from Zitadel, never from a delivery, a command or a listing
index:

- A Zitadel user is one event-store aggregate. Each event on it takes the
  aggregate's next `sequence` (Zitadel keys events by `(instance_id,
  aggregate_type, aggregate_id, sequence)`), and an Actions v2 event body
  carries it (`aggregateID`, `aggregateType`, `sequence`, `event_type`,
  `created_at`, `event_payload`). The event at sequence `s` is position `2s`.
- A Management API user or user grant carries `details.sequence`, the
  sequence of the last event its projection reduced. The listed state after
  sequence `s` is position `2s + 1`: after event `s`, before event `s + 1`.
  The two paths never put two different facts at one position.

A body without a sequence is refused, not given a position: a fixture body
must send `sequence`. A listed user or grant without `details.sequence` is
skipped. The scrape publishes a profile or grant only when it differs from
its row and sits later in the stream than the row (`source_position`); a
listing that lags events already delivered says nothing newer.

`AUTH_USERS` and `AUTH_USER_GRANTS` are declared `source:
external_snapshot`: each fact is the whole row (or a grant's removal), and
one older than the row is superseded instead of applied, so an event Zitadel
delivers late never overwrites a newer row, and never brings back a removed
grant.

### Limits

- Zitadel does not retry an Action target that fails: a refused or lost
  delivery waits for the next scrape.
- Zitadel's user projection changes the state on some events without moving
  `details.sequence` (an initialisation code added or verified, a password
  change, an MFA step skipped). **A Zitadel change that does not advance the
  user's sequence is not reflected until the sequence next advances**: the
  scrape publishes only a listing later in the stream than the row, and a
  listing at the row's position says nothing newer. Two different states
  listed at one sequence before either is projected are two facts at one
  version (see below), and the projection keeps the first. The profile's
  columns other than `status` are not affected.
- A grant removed while no Action reached the ingestor is no longer listed,
  and an absent row has no position: its `auth_user_grants` row stays until a
  removal event arrives. Removing an organisation removes its users and
  grants without a user or grant event.
- Two scrapes of one unchanged state, before the first is projected, publish
  the same fact twice, byte for byte. While the first is still in the outbox
  the second scrape's commit is refused (a duplicate outbox message: that
  scrape publishes nothing, and the next one retries); once both reach a
  bus that delivers both, the projector applies one and takes the other as
  a duplicate.

### One fact, one set of bytes

A fact at one position is one immutable fact, and every delivery of it must
be the same bytes, or the projector refuses the second as a reused message
id and stops. So the ingestor puts nothing of its own run into a fact:

- `occurred_at` is Zitadel's time for it: an Action event's `created_at`, a
  listed row's `details.changeDate`. A fixture body may send `created_at`;
  without one the fact is dated the Unix epoch, never the ingestor's clock.
- The causation is the fact's own id (`publish_external`), not the command
  that relayed it, and a fact carries no trace context. A scrape or Action
  command cannot wait for the facts it publishes.
- A listed fact's identity also names its content and change date (the
  source's `variant`), because one listed position can show different
  states. An Action event's position names one event, so it has none.

### What an external producer owes

A projection takes order from the facts, not from the bus. A producer of
external facts owes three things: one stream per entity (every fact about
one user on that user's stream), a position on it that only grows, taken
from the system of record, and identical bytes for the same fact at the same
position. A delivery id, a command id or a list index is no position: each
new delivery would start a new stream, and nothing would order two facts
about one user. A wall-clock time or a per-run id in a fact makes two
deliveries of it different bytes.

## Verify GraphQL joins

```graphql
query DirectoryJoins {
  chat_messages(where: { room_id: { _eq: "lobby" } }) {
    body
    author_id
    author { display_name email status }
  }
  blob_games {
    game_id
    owner_id
    owner { display_name email }
  }
  todos {
    title
    owner { display_name }
  }
}
```

`auth_users.user_id` is the Zitadel subject. Chat `author_id`, Blob Game
`owner_id` and Todo `owner_id` are the OIDC `sub`, so the joins resolve after
that subject has been ingested.

The relationships are one way: `ChatMessages.author`, `BlobGames.owner` and
`Todos.owner` point at `AuthUsers`, and `AuthUsers` declares none back (see
`crates/readmodels/src/lib.rs`), so `auth_users { chat_messages { … } }` is not
part of the schema. Query the referencing model and filter by its foreign key
instead.

## Tests

```bash
cd tests/e2e-ui
cargo test -p e2e-service --lib
cargo test -p e2e-projections --lib
cargo test -p e2e-readmodels --lib
```
