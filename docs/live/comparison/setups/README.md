# Self-hosted setups

One directory for each of the other systems, with the schema, the permission
rule and the subscriptions of the [workload](../workload.md):
[Convex](convex/README.md), [Zero](zero/README.md),
[Hasura](hasura/README.md), [Supabase Realtime](supabase/README.md).

**None of these stacks has been started yet.** What was checked, on 2026-12-30:

| Check | Convex | Zero | Hasura | Supabase |
|---|---|---|---|---|
| `docker compose config` accepts the file | yes | yes | yes | yes, with Supabase's own file |
| The pinned image tags exist in the registry | yes | yes | yes | realtime, postgres and postgrest |
| The TypeScript compiles against the pinned packages | yes, with stand-ins for the types Convex generates | yes | no TypeScript | no TypeScript |
| SQL files run, and a policy shows a user only its own rows | not SQL | `schema.sql`, `seed.sql` | also `streaming.sql` | also `permissions.sql` |
| The example client starts in Node.js 26 and dials, with no server there | yes | yes | yes | yes |
| A server part was executed | no | the API server, alone: it answers a `/query` request with the right filter for the token's user, and 401 without a valid token | no | no |

The SQL ran in PGlite 0.6.4 (Postgres 19 compiled to WebAssembly), not in the
images the setups use. The first run of each stack has to confirm the rest.

## Shared files

- [`schema.sql`](schema.sql) and [`seed.sql`](seed.sql): the tables and rows,
  for the three systems that read Postgres directly.
- [`token.mjs`](token.mjs): signs a user's token. Hasura, Supabase and the Zero
  API server verify HS256 with a shared secret. Convex accepts RS256, ES256 and
  ES384 only
  ([docs](https://docs.convex.dev/auth/advanced/custom-jwt)), so its tokens are
  ES256. Tokens are verified when a client connects, so this affects the time
  to subscribe and not the time of a commit.

## Common conventions

- Ports listen on 127.0.0.1 only. Passwords and secrets in the files are for
  tests. To load a stack from another machine, change the port bindings and the
  secrets.
- Postgres is version 17 in all four: the version Convex says it has tested,
  and the one Supabase ships.
- `pg_stat_statements.track=all` counts statements inside functions too. Without
  it Supabase's per-subscriber checks, which run inside a function, would not
  show.
- Commands start in the setup's own directory. `docker compose down -v` removes
  the containers and the data.
- npm packages are pinned, their dependencies are not. Keep the
  `package-lock.json` of the measured run with its results.
