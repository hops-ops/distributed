# Zero, self-hosted

Not started yet: see [what was checked](../README.md).

| Part | Version |
|---|---|
| `rocicorp/zero` (zero-cache) and `@rocicorp/zero` | 1.14.0 |
| Node.js, for the API server | 24 |
| Postgres | 17.12, with `wal_level=logical` |

This is the "Minimum Viable Strategy" of the
[self-hosting guide](https://zero.rocicorp.dev/docs/self-host): one node. The
guide's larger form (a replication manager, several view-syncers, and backups
in object storage) is for more than one machine.

Zero needs a server of the application's own. zero-cache asks it which rows a
named query may return for the signed-in user. [`api/`](api) is that server.

## Self-hosted and hosted

Self-hosting is supported and documented. The vendor recommends its hosted
[Cloud Zero](https://zero.rocicorp.dev/docs/cloud-zero) for most users. Zero is
under Apache-2.0. We found no statement of features that only one of the two
has.

## Run

```bash
export HS256_SECRET=live-comparison-secret-of-32-bytes-or-more

# The rows first: zero-cache copies them when it starts.
docker compose up -d --wait postgres
docker compose exec -T postgres psql -U postgres -d live -v users=1000 < ../seed.sql
docker compose up -d --build --wait

(cd api && npm install && node watch.ts user-0)   # in a second terminal, Node 24

docker compose exec postgres psql -U postgres -d live \
  -c "update items set title = 'changed' where id = 'row-0-0'"
```

`watch.ts` uses Zero's client in Node.js with in-memory storage. The docs
describe browsers and React Native. In Node.js 26 the client started and tried
to connect; that it works against a server is not confirmed.

## Schema, permission rule, subscription

- [`../schema.sql`](../schema.sql) in Postgres, and the same tables in
  [`api/schema.ts`](api/schema.ts).
- [`api/queries.ts`](api/queries.ts): the permission rule is part of each query,
  which filters by the user of the verified token. A client sends only the
  query's name.
- [`api/watch.ts`](api/watch.ts): `zero.materialize(queries.myItems())`.
- The workload writes with SQL. Zero follows the Postgres log, so any writer
  counts, and no `ZERO_MUTATE_URL` is needed.

## Settings to vary

| Setting | Default | Why it matters here |
|---|---:|---|
| `ZERO_NUM_SYNC_WORKERS` | cores − 1 | Every client group belongs to one worker, which is one thread. |
| `ZERO_YIELD_THRESHOLD_MS` | 10 | How long one client group may hold its worker. |
| `ZERO_CVR_MAX_CONNS` | 30 | Connections that store in Postgres what each client has. |

They are in the
[configuration reference](https://zero.rocicorp.dev/docs/zero-cache-config).

Each simulated user must have its own `clientGroupID`, as each user's browser
does. Sharing one would share the work and flatter the result.
