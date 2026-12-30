# Supabase Realtime, self-hosted

Not started yet: see [what was checked](../README.md).

| Part | Version |
|---|---|
| Supabase's compose files | release `self-hosted/v0.8.7` (`9a003b4a…`) |
| `supabase/realtime` | v2.190.20 |
| `supabase/postgres` | 17.6.1.136 |
| `postgrest/postgrest` | v14.18 |
| `@supabase/supabase-js` | 2.121.0 |

The [self-hosting guide](https://supabase.com/docs/guides/self-hosting/docker)
uses Supabase's own compose file, so this directory holds only
[what is laid over it](docker-compose.live.yml): open ports and higher limits.
The guide allows leaving services out. The workload needs the database,
Realtime, PostgREST for the first read, and the gateway.

## Self-hosted and hosted

- Hosted projects have
  [limits by plan](https://supabase.com/docs/guides/realtime/limits), such as
  200 connections on Free and 10,000 on Pro. Self-hosted Realtime has its own,
  lower, defaults, among them 200 concurrent users
  ([ENVS.md](https://github.com/supabase/realtime/blob/v2.190.20/ENVS.md)).
  The file here raises them, and a result must say so.
- The published benchmarks ran on a hosted cluster, not on this compose file.
- `ENVS.md` gives 16,384 as the default of `MAX_CONNECTIONS`, and
  [Supabase's own configuration guide](https://github.com/supabase/supabase/blob/9a003b4ac08434d9b2cdce9d024ebf3785f653ca/docker/CONFIG.md)
  gives 1,000. The file here sets it.

## Run

From the repository's root, because Supabase's files go to `target/`:

```bash
setup=$PWD/docs/live/comparison/setups
git clone --depth 1 --branch self-hosted/v0.8.7 \
  https://github.com/supabase/supabase target/supabase
cp -R target/supabase/docker target/supabase-stack
cp "$setup/supabase/docker-compose.live.yml" target/supabase-stack/
cd target/supabase-stack
cp .env.example .env
sh utils/generate-keys.sh     # answer y: it writes the secrets to .env

export COMPOSE_FILE=docker-compose.yml:docker-compose.live.yml
docker compose up -d --wait db realtime rest api-gw

docker compose exec -T db psql -U postgres < "$setup/schema.sql"
docker compose exec -T db psql -U postgres -v users=1000 < "$setup/seed.sql"
docker compose exec -T db psql -U postgres < "$setup/supabase/permissions.sql"

# In a second terminal, in setups/supabase, after npm install:
#   HS256_SECRET=<JWT_SECRET of .env> ANON_KEY=<ANON_KEY of .env> node watch.mjs user-0

docker compose exec db psql -U postgres \
  -c "update items set title = 'changed' where id = 'row-0-0'"
```

To count the statements inside functions as well:

```bash
docker compose exec db psql -U supabase_admin -d postgres \
  -c "alter system set pg_stat_statements.track = 'all'" -c "select pg_reload_conf()"
```

This assumes that the image loads `pg_stat_statements`. Check it with
`show shared_preload_libraries`.

`docker compose down -v` leaves the database's files in
`volumes/db/data`. Delete `target/supabase-stack` to start again.

## Schema, permission rule, subscription

- [`../schema.sql`](../schema.sql), then [`permissions.sql`](permissions.sql):
  row level security policies, and the publication that Realtime follows.
- [`watch.mjs`](watch.mjs): `channel.on("postgres_changes", { table: "items",
  filter: "owner_id=eq.user-0" }, …)`, joined with a first read over REST.
- The workload writes with SQL. Realtime follows the Postgres log, so any writer
  counts.

What a Postgres Changes subscription cannot express, and what the client does
instead:

| Case | Instead |
|---|---|
| W4, tasks through a membership | The client reads its projects and filters `tasks` by `project_id=in.(…)`. The policy still decides. A new membership sends no event for the tasks it opens, so the client follows `project_members` too and reads again. |
| W5, the ten highest | The client follows all its rows of `ranked_items` and keeps the ten itself, or reads them again after each event. |

## A second variant: Broadcast from the database

Supabase
[recommends Broadcast](https://supabase.com/docs/guides/realtime/subscribing-to-database-changes)
over Postgres Changes for scale: a trigger sends each change once to a topic,
and a policy on `realtime.messages` is checked when a client joins the topic.
It is a different feature: the application chooses the topics, so it does the
routing itself. For W1 the topic would be the owner, for W3 the feed. The
comparison is about Postgres Changes, which was asked for, but a report should
have this variant beside it, or it shows Supabase at its weakest. Its trigger
and policy are not written yet.
