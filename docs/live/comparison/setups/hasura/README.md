# Hasura, self-hosted

Not started yet: see [what was checked](../README.md).

| Part | Version |
|---|---|
| `hasura/graphql-engine` (Community Edition) | v2.51.11 |
| Postgres | 17.12 |
| `graphql-ws`, `graphql` (npm) | 6.5.0, 16.16.0 |

The compose file is Hasura's
[own](https://github.com/hasura/graphql-engine/blob/15af404206c3243d4cd88feec1783775ed8425e5/install-manifests/docker-compose/docker-compose.yaml)
without the data connector agent, which Postgres does not need.

**Why v2.** Hasura's repository calls v2 "the current stable version", and v2
has both live queries and streaming subscriptions. v3 (DDN) has subscriptions
too, which its
[documentation](https://hasura.io/docs/3.0/graphql-api/subscriptions/) calls
beta. Its source starts
[a polling loop for each subscription](https://github.com/hasura/graphql-engine/blob/15af404206c3243d4cd88feec1783775ed8425e5/v3/crates/graphql/graphql-ws/src/protocol/subscribe.rs#L427-L438),
so v2's results would say nothing about it.

## Self-hosted and hosted

The Community Edition is Apache-2.0 and has everything the workload needs. The
Prometheus metrics for subscriptions are in the
[Enterprise Edition](https://hasura.io/docs/2.0/subscriptions/observability-and-performance/)
only. The Community Edition writes the same timings to a log
(`livequery-poller-log`).

## Run

```bash
export HS256_SECRET=live-comparison-secret-of-32-bytes-or-more
npm install

docker compose up -d --wait postgres
docker compose exec -T postgres psql -U postgres -d live -v users=1000 < ../seed.sql
docker compose up -d
curl --retry 30 --retry-all-errors -sf http://127.0.0.1:8080/healthz

curl -sf http://127.0.0.1:8080/v1/metadata \
  -H 'x-hasura-admin-secret: live-comparison' -d @metadata.json

node watch.mjs user-0 MyItems          # in a second terminal
node watch.mjs user-0 MyItemsStream    # or the streaming form

docker compose exec postgres psql -U postgres -d live \
  -c "update items set title = 'changed', version = default where id = 'row-0-0'"
```

## Schema, permission rule, subscription

- [`../schema.sql`](../schema.sql), and [`streaming.sql`](streaming.sql), which
  adds the growing `version` column that a streaming subscription follows.
- [`metadata.json`](metadata.json): the permission rules, for example
  `{"owner_id": {"_eq": "X-Hasura-User-Id"}}` on `items` and
  `{"members": {"user_id": {"_eq": "X-Hasura-User-Id"}}}` on `tasks`.
- [`subscriptions.graphql`](subscriptions.graphql): the subscriptions.
- The workload writes with SQL. Hasura reads Postgres, so any writer counts.

The streaming form has a condition from
[Hasura's own description](https://github.com/hasura/graphql-engine/blob/15af404206c3243d4cd88feec1783775ed8425e5/architecture/streaming-subscriptions.md):
two transactions can commit in another order than their `version` numbers, and
a reader that has already passed the lower number misses it. The workload's
writer commits one transaction at a time, except in W6, where the streaming
form must be checked for lost rows.

## Settings to vary

| Setting | Default | Why it matters here |
|---|---:|---|
| `…_MULTIPLEXED_REFETCH_INTERVAL` | 1000 (ms) | How often every subscription is read again. It bounds the delay, and it is the load. |
| `…_MULTIPLEXED_BATCH_SIZE` | 100 | How many users one SQL statement reads for. |
| Source pool, `max_connections` | 50 | How many of these statements run at once. |

```bash
REFETCH_INTERVAL_MS=100 docker compose up -d
```
