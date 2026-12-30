# Convex, self-hosted

Not started yet: see [what was checked](../README.md).

| Part | Version |
|---|---|
| `ghcr.io/convex/convex-backend` | `7f7680a6…` (release `precompiled-2026-12-30-7f7680a`) |
| `convex` (npm) | 1.52.0 |
| Postgres | 17.12 |

The compose file follows Convex's
[self-hosting guide](https://github.com/convex/convex-backend/blob/33f49647086f0030f6713dc36f69512cb4245dc6/self-hosted/README.md)
with two changes:

- **Postgres instead of SQLite.** SQLite is the default; the guide suggests a
  separate database for production. Postgres also lets all systems be counted
  with the same tool.
- **No dashboard**, which the workload does not use.

## Self-hosted and hosted

The guide says that self-hosted Convex "supports all the free-tier features"
and that the "cloud-hosted product is optimized for scale". The published
session limits (1,000 to 200,000) belong to the hosted
[deployment classes](https://docs.convex.dev/production/state/limits); no
equivalent is published for a self-hosted server. The licence is FSL-1.1 with a
change to Apache-2.0: it allows internal use, not a competing product. Read it
before publishing results.

## Run

```bash
npm install
docker compose up -d --wait
docker compose exec backend ./generate_admin_key.sh

# .env.local is ignored by git. The key is the last line printed above.
cat > .env.local <<END
CONVEX_SELF_HOSTED_URL='http://127.0.0.1:3210'
CONVEX_SELF_HOSTED_ADMIN_KEY='<the admin key>'
END

npx convex env set JWKS_DATA_URI "$(node ../token.mjs jwks)"
npx convex deploy

node client.mjs seed 1000
node client.mjs watch user-0     # in a second terminal
node client.mjs write row-0-0    # the watcher prints a new result
```

## Schema, permission rule, subscription

- [`convex/schema.ts`](convex/schema.ts): tables and indexes.
- [`convex/reads.ts`](convex/reads.ts): the permission rule is the first line of
  each query function, which takes the user from the verified token. There is no
  rule on the table itself: a new function that forgets the check is open.
- [`client.mjs`](client.mjs): `client.onUpdate(api.reads.myItems, {}, …)`.
- [`convex/writes.ts`](convex/writes.ts): writes are mutations. Convex has no
  way to write a row with SQL.

## Settings to vary

| Setting | Default | Why it matters here |
|---|---:|---|
| `SUBSCRIPTION_INVALIDATION_DELAY_THRESHOLD` | 200 | When one commit affects more subscriptions than this, each is told after a random delay. |
| `SUBSCRIPTION_INVALIDATION_DELAY_MULTIPLIER` | 5 (ms) | The longest delay is this times the number of subscriptions. |
| `APPLICATION_MAX_CONCURRENT_QUERIES`, `…_MUTATIONS` | 16 | How many functions run at once. |
| `SUBSCRIPTIONS_WORKER_QUEUE_SIZE` | 10,000 | When many clients subscribe at once and the queue is full, connections are closed. |

They are in
[`knobs.rs`](https://github.com/convex/convex-backend/blob/33f49647086f0030f6713dc36f69512cb4245dc6/crates/common/src/knobs.rs#L2228-L2258),
and Convex's
[tuning page](https://github.com/convex/convex-backend/blob/33f49647086f0030f6713dc36f69512cb4245dc6/self-hosted/advanced/knobs.md)
says to set them in the compose file:

```bash
INVALIDATION_DELAY_THRESHOLD=1000000 MAX_CONCURRENT_QUERIES=256 docker compose up -d
```

Setting the threshold above the number of subscribers turns the delay off.
