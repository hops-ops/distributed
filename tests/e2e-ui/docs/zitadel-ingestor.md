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
| `ZITADEL_SERVICE_USER_TOKEN` | PAT used to list users through the Management API |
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
    \"display_name\": \"Alice\",
    \"approval_status\": \"approved\"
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

## Stream and position

Every profile fact, from either path, goes on the user's own stream:
producer `zitadel`, stream the Zitadel user id, key `user_profile`. Its
position comes from Zitadel, never from a delivery, a command or a listing
index:

- A Zitadel user is one event-store aggregate. Each event on it takes the
  aggregate's next `sequence` (Zitadel keys events by `(instance_id,
  aggregate_type, aggregate_id, sequence)`), and an Actions v2 event body
  carries it (`aggregateID`, `aggregateType`, `sequence`, `event_type`,
  `created_at`, `event_payload`). The event at sequence `s` is position `2s`.
- A Management API user carries `details.sequence`, the sequence of the last
  event the user projection reduced. The listed state after sequence `s` is
  position `2s + 1`: after event `s`, before event `s + 1`. The two paths
  never put two different facts at one position.

A body without a sequence on the user's own aggregate is refused, not given
a position: a fixture body must send `sequence`, and an event on another
aggregate (a user grant, an org) carries that aggregate's sequence, which
says nothing about the user's order. A listed user without
`details.sequence` is skipped. The scrape publishes a profile only when it
differs from the `auth_users` row and sits later in the stream than the row
(`auth_users.source_position`); a listing that lags events already
delivered says nothing newer.

`AUTH_USERS` is declared `source: external_snapshot`: each fact is the whole
row, and one older than the row is superseded instead of applied, so an
event Zitadel delivers late never overwrites a newer profile.

### What an external producer owes

A projection takes order from the facts, not from the bus. A producer of
external facts owes two things: one stream per entity (every fact about one
user on that user's stream), and a position on it that only grows, taken
from the system of record. A delivery id, a command id or a list index is
none of these: each new delivery would start a new stream, and nothing would
order two facts about one user.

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
