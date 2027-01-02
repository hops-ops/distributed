# `@hops-ops/distributed`

The generated, end-to-end typed client for
[Distributed](https://github.com/hops-ops/distributed) services.

Rust table, relationship, role, and command definitions produce one authorized
client surface. `distributed client` combines that surface with application GraphQL
documents and emits typed operations, live companions, island metadata, and
commands.

For ordinary GraphQL responses, use the [query client](../docs/guides/query-client.md).
The `/query` entry supports typed execution, result caching and reactive
watches. The `/query/sveltekit` entry loads generated islands for SSR.

For protocol-enabled services, use the normalized, causally consistent
browser replica described below.

The intended application experience is:

```ts
const todos = Todos.use();
const commands = useCommands();
await commands.todo.create({ title });
```

Reads populate the replica on demand. Every UI consumer reads that same
replica. Generated optimistic command effects update it synchronously, and
server-issued record/index clocks reconcile the authoritative result without
application-authored cache policies.

## Install

```bash
npm install @hops-ops/distributed
```

The package is ESM-only and requires Node 20 or newer for server-side use. It
also runs in modern browsers. It has no runtime dependencies; Svelte 5 is an
optional peer used only by the `/sveltekit` entry points. GraphQL documents are
plain strings (generated artifacts carry them), so no GraphQL library is
needed.

## Generate the client surface

The service, not the browser, owns authorization and GraphQL semantics:

```bash
distributed client-manifest > target/distributed-client.json

distributed client \
  --manifest target/distributed-client.json \
  --role user \
  --documents 'src/**/*.graphql' \
  --out src/lib/generated/distributed
```

Use `--surface <name>` for a named application surface. CI can append `--check`
to validate that committed artifacts are current without rewriting them.

A co-located route document can opt into SSR and live continuation:

Row-filtered `@live` queries remain subscribed using authorized replacement
snapshots; cursor-capable queries retain resumable delivery. Neither requires
application polling. The v5 wire protocol uses `live.mode` (`snapshot` or
`resumable`), replacing `live.supported`; upgrade client and server together.
See [live query delivery](../docs/live-query-delivery.md).

```graphql
query Todos @load @live {
  todos(order_by: [{ status: asc }, { todo_id: asc }]) {
    todo_id
    title
    status
  }
}
```

Generation validates the document against the selected role/application,
injects wire-only identity and revision fields, and emits:

- an exact typed operation and optional live companion;
- normalization, identity, relationship, filter, order, and pagination plans;
- the closed variable codec used before cache lookup or transport;
- framework-neutral island metadata plus an inspectable SvelteKit boundary plan;
- an SSR-safe SvelteKit wrapper with static operation bindings and tree-local
  client/command access;
- a nested command tree with input defaults, optimistic effects, and causal
  confirmation contracts;
- an exact schema, protocol, and client-surface binding.

Unsupported or unprovable behavior fails during generation. The runtime does
not parse GraphQL documents, guess cache keys, or infer mutation effects.

## SvelteKit

Install Svelte and describe each generated authorization surface once:

```bash
npm install svelte
```

```js
// distributed.config.js
const serviceManifestArgs = [
  'client-manifest',
  '--manifest-path',
  '../service/Cargo.toml',
  '--package',
  'service'
];

export const distributedClients = [
  {
    module: '$distributed',
    manifest: { args: serviceManifestArgs },
    surface: 'e2e-ui',
    documents: [
      'src/routes/(app)/**/*.graphql',
      'src/lib/components/**/*.graphql'
    ],
    out: 'src/lib/generated/distributed'
  },
  {
    module: '$distributed/admin',
    manifest: {
      args: [
        ...serviceManifestArgs,
        '--entrypoint',
        'service::distributed_admin_client_surface'
      ]
    },
    surface: 'e2e-ui-admin',
    documents: ['src/routes/admin/**/*.graphql'],
    out: 'src/lib/generated/distributed-admin'
  }
];

export const distributedViteOptions = {
  clients: distributedClients
};
```

The common and elevated document sets must not overlap. The route group above
keeps ordinary application documents out of the admin tree; each trust boundary
has its own Rust manifest entrypoint, generated directory, virtual module, and
request-local replica. A single-surface application can omit the second entry.

A component can own a sibling `Component.graphql` island. The adapter walks
static Svelte imports and promotes `@load` work to the nearest page/layout.
Route-local `+page.graphql` and `+layout.graphql` remain first-class. When a
surface needs its own authorization-specific copy, use a qualified route
document such as `+layout.public.graphql`; it still belongs to that layout.

Put stable values in GraphQL itself:

```graphql
query ChatMessages(
  $limit: Int! = 25
  $room: String! = "lobby"
) @load @live {
  chat_messages(where: { room_id: { _eq: $room } }, limit: $limit) { message_id body }
}
```

The generated variable properties are optional, while the compiler-owned codec
canonicalizes the defaults before cache identity, SSR, live continuation, or
transport. An explicit `ChatMessages.use({ limit: 50 })` overrides them;
`ChatMessages.use()` uses the exact defaults.

### Windows: a live head plus older pages

A list operation marked `@window` pages by keyset instead of offset:

```graphql
query ChatMessages($limit: Int! = 25) @load @live @window {
  chat_messages(
    where: { room_id: { _eq: "lobby" } }
    limit: $limit
    order_by: [{ created_at: desc }, { message_id: desc }]
  ) { message_id body created_at }
}
```

```ts
const lobby = ChatMessages.useWindow(); // or useWindow(variables, { pageSize })
$lobby.rows; // newest first: the live head, then every loaded page, once each
$lobby.hasMore; // rows exist after the last one
await lobby.fetchMore(); // never rejects; see $lobby.fetchMoreError
```

The compiler requires `limit: $variable`, no `offset`, and a literal
`order_by` of `asc`/`desc` columns that are non-null strings or numbers. The
keyset is those columns followed by any primary-key column not listed
(ascending, as the server breaks ties), so every row has a unique position.
For each it adds a nullable `$cursor_<column>` variable and ANDs the rows after
the cursor into `where`; row policies and the caller's filter still apply. An
omitted cursor adds no predicate (a `null` comparison operand never does), so
the document with no cursor is the head page SSR loads.

The head keeps the caller's variables, so a window over SSR data mounts with
no request, and it alone is `@live`. Retained pages are ordinary non-live
operations; because each starts after a row's values, head arrivals never move
or stale them. The first `fetchMore()` starts after the head's newest server
row and asks for the rest of the head plus one page, so the head can take
`pageSize - 1` arrivals before the rows it dropped are in no page; at that
point the window drops its pages rather than show a gap, and `fetchMore()`
starts again. A page shorter than its limit is the end. Rows compare like the
server orders them (strings by UTF-8 bytes on both SQLite and Postgres), and
`pending.has(row)` covers every page.

Same-name route parameters are inferred. For external values, add one bounded
sidecar beside the document rather than putting screen behavior in
`distributed.config.js`:

```js
// SearchResults.graphql.bindings.js
import {
  defineGraphqlIslandBindings,
  forwardedProp,
  searchParam,
  sessionClaim
} from '@hops-ops/distributed/sveltekit';

export default defineGraphqlIslandBindings({
  query: searchParam('q', 'String'),
  offset: searchParam('offset', 'Int'),
  viewerId: sessionClaim('user', 'id'),
  filters: forwardedProp('filters')
});
```

The helper rejects unsafe shapes, generation checks the keys against the
operation, and the same binding is reused by SSR, hover prefetch, navigation,
hydration, and live work. Resolution precedence is explicit call variables,
then sidecar/route sources, then GraphQL defaults. A non-null variable without
any of those sources fails generation before transport. Central `boundaries`
registrations remain an explicit-placement escape hatch and cannot be combined
with a sidecar for the same operation.

Search bindings require an explicit built-in GraphQL scalar: `String`, `ID`,
`Int`, `Float`, or `Boolean`. Generation and runtime registration reject a
scalar or list shape that differs from the operation variable. For example,
`$offset: Int! = 0` with `searchParam('offset', 'Int')` resolves `?offset=20`
to the number `20`; an absent parameter retains the GraphQL default `0`.
`searchParam('id', 'ID', 'all')` binds repeated parameters to an `[ID!]` list
in URL order. Default `first` mode selects the first repeated value. Absent
parameters are omitted in both modes; nullable omission and required-variable
errors follow the operation codec. An empty string is a present value.

Int and Float use strict decimal syntax, with no trimming, partial parsing,
hexadecimal, or leading plus/zeroes. Float additionally accepts a fraction
and/or exponent. Boolean accepts only `true` and `false`; String and ID retain
decoded URL text. Invalid values fail before transport, and errors omit their
contents. The operation codec still enforces Int's signed 32-bit range, list
limits, defaults, and canonical identity. JSON, enum and custom-scalar decoding
are not inferred from URL text.

This is a breaking binding/adapter-plan v2 change: migrate `searchParam('q')`
to `searchParam('q', 'String')`, and the old second `all` argument to the third
argument after the scalar. Raw `search_param` sources must also include
`scalar`. Regenerate all boundary plans together with the runtime; v1 plans
and hydration fingerprints cannot be reused. Missing multi-value parameters
now preserve GraphQL defaults instead of producing an empty list.

The application lifecycle runs the client compiler before Vite starts and after
declared GraphQL, binding, or Svelte ownership inputs change. Vite consumes the
active immutable client tree and reloads its virtual modules only after atomic
activation:

```ts
// vite.config.ts
import { sveltekit } from '@sveltejs/kit/vite';
import {
  distributedGraphqlProxy,
  distributedSvelteKit
} from '@hops-ops/distributed/sveltekit/vite';
import { defineConfig } from 'vite';
import { distributedViteOptions } from './distributed.config.js';

export default defineConfig({
  plugins: [distributedSvelteKit(distributedViteOptions), sveltekit()],
  server: {
    proxy: distributedGraphqlProxy('http://127.0.0.1:8791')
  }
});
```

Give SvelteKit’s language tools the identical aliases:

```js
// svelte.config.js
import {
  distributedSvelteKitAliases
} from '@hops-ops/distributed/sveltekit/vite';
import {
  distributedClients,
  distributedViteOptions
} from './distributed.config.js';

export default {
  kit: {
    alias: distributedSvelteKitAliases({
      cwd: distributedViteOptions.cwd,
      clients: distributedClients
    })
  }
};
```

The Vite plugin and aliases consume lifecycle-owned generated clients. Run them
through `distributed dev` or `distributed build`; direct Vite execution fails
closed rather than compiling or reading a second source-tree copy.

Create one request-local server replica in the root layout:

```ts
// src/routes/+layout.server.ts
import {
  createDistributedSvelteKitServer
} from '@hops-ops/distributed/sveltekit';
import {
  DISTRIBUTED_BOUNDARY_OPERATIONS
} from '$distributed';

const distributed = createDistributedSvelteKitServer({
  boundaries: DISTRIBUTED_BOUNDARY_OPERATIONS,
  getSession: ({ locals }) => locals.auth(),
  getRole: (session) => roleFromSession(session)
});

export const load = distributed.load;
```

A GraphQL answer with a non-2xx status is not a result: the transport rejects
with a `GraphqlHttpError` whose `status` is the HTTP status and `code` its
class (`UNAUTHENTICATED` 401, `FORBIDDEN` 403, `RATE_LIMITED` 429,
`UNAVAILABLE` 5xx, `HTTP_ERROR` otherwise). A replica query reports it with
that `extensions.code` and the `extensions.status`; a WebSocket closed 4401 or
4403 reports the same codes. A request that got no answer at all, because `fetch`
itself rejected with a `TypeError`, rejects with a `GraphqlNetworkError`, whose
`cause` is that error. Anything else that a `fetch` of your own throws arrives as
it was thrown. Redirects are followed, except while an
[offline store](#offline-use) is open.

When the API refuses the request's credential (401), `load` renews it if you
pass `renew(event)`, the server-side counterpart of the browser session
source's `renew()`: called once per request however many islands were refused,
then each refused query is sent once more with the credential `getSession`
now returns. Renew into the event (its cookies and `locals`), never module
state: the session is the request's. If renewal fails or the renewed
credential is refused again, `load` rejects with a 401 `GraphqlHttpError`:

```ts
import { redirect } from '@sveltejs/kit';
import { GraphqlHttpError } from '@hops-ops/distributed';

const distributed = createDistributedSvelteKitServer({
  boundaries: DISTRIBUTED_BOUNDARY_OPERATIONS,
  getSession: ({ locals }) => locals.auth(),
  getRole: (session) => roleFromSession(session),
  // Refresh with the request's refresh token; write the new session to the
  // event so `getSession` returns it and the browser receives it.
  renew: (event) => refreshSession(event)
});

export const load = async (event) => {
  try {
    return await distributed.load(event);
  } catch (error) {
    if (error instanceof GraphqlHttpError && error.status === 401) {
      redirect(303, `/login?next=${encodeURIComponent(event.url.pathname)}`);
    }
    throw error;
  }
};
```

The page data carries the renewed credential, so the browser continues with
it. When islands were answered under the old credential before the renewal,
the load drops them and reads every island again under the renewed one: the
hydration never mixes two authorizations. Other refusals (403, 5xx) stay island failures in `gqlError`.

The browser layout installs one client in Svelte context for the current
authorization lifecycle. The generated module retains no client singleton:

```ts
// src/routes/+layout.svelte
import { browser } from '$app/environment';
import { page } from '$app/state';
import {
  createPageDataSessionSource
} from '@hops-ops/distributed/sveltekit';
import {
  DISTRIBUTED_BOUNDARY_OPERATIONS,
  provideDistributed
} from '$distributed';

let { data, children } = $props();
const pageData = createPageDataSessionSource(data);

const client = provideDistributed({
  boundaries: DISTRIBUTED_BOUNDARY_OPERATIONS,
  browser,
  session: pageData.session,
  ...(data.distributed !== undefined &&
  data.distributedAuthority !== undefined
    ? {
        hydration: data.distributed,
        authority: data.distributedAuthority
      }
    : {})
});

$effect(() => pageData.set(data));

$effect(() => {
  const retained = client.retainLocation(
    { id: 'active-page', pathname: page.url.pathname, kind: 'page' },
    {
      search: page.url.searchParams,
      session: data.session,
      props: data
    }
  );
  return () => retained.release();
});

// A delegated link-hover handler can warm any generated target without an
// operation-name switch or a second variable map.
await client.prefetchLocation(target.pathname, {
  search: target.searchParams,
  session: data.session,
  props: data
});
```

### Optional lazy command loading

For read-heavy applications, switch the root layout's generated provider import:

```ts
import { provideDistributedLazy as provideDistributed } from '$distributed';
```

Use the same provider options and `useCommands()` methods. The lazy provider
registers the generated surface authority immediately after hydration, and imports
one shared command runtime and its definitions on the first command. Queries,
SSR, hydration, and route prefetch keep their existing behavior. The default
`provideDistributed` and framework-neutral `createCommands` remain eager.

The rules that filter, order and place predicted rows in lists arrive with that
command code; until then every list is shown as the server confirmed it.

To load command code before an interaction, call
`await client.preloadCommands()` when opening an editor or focusing an editing
control. This imports code without sending a command. The first cold command
waits for this import before optimistic feedback can appear. A failed import
rejects the command, with nothing shown or sent, and the next call imports
again; Chromium answers that with the same failure until the page reloads.
Imports never replay commands. Pending receipts and status recovery remain owned
by the shared client across route changes. On controlled reload, an existing
`reload.recoverPendingCommands` callback runs after lazy command code is ready;
applications still own that callback's recovery policy.

Regenerate the client with the matching CLI/runtime release to obtain
`provideDistributedLazy` and `createLazyCommands`. Framework-neutral consumers
can use `createLazyCommands` from the generated `lazy-commands.js` module and
call its `preload()` method. Directly importing `COMMANDS`, command artifacts,
`createCommands`, or command-dependent pure functions elsewhere in the browser
can keep those definitions eager. Verify the production bundle for your app.

Route components import only their generated surface. Static operation wrappers
resolve the nearest tree-local client when used:

```ts
// src/routes/todos/+page.svelte
import { Todos, useCommands } from '$distributed';

const todos = Todos.use(); // generated @live attaches automatically
const commands = useCommands();

const call = commands.todo.create({ title: 'Ship it' });
call.input.todo_id; // generated now, before the server answers
await call;
// $todos.data, $todos.status, $todos.pending.has(row)
```

When the Rust command declaration supplies a `uuid_v7()`, `ulid()` or `now()`
input default, generation makes that field optional and the runtime fills it
exactly once. A call returns a promise of its receipt that also carries its
`commandId` and the `input` it sends, defaults included, synchronously. The lazy
command catalog carries the defaults too, so this holds before the command
module loads. Components do not generate IDs or maintain optimistic/cache
recipes.

`now()` is unix milliseconds as a decimal string. The client value previews
the optimistic row; the server always replaces it with its own host clock
before decoding the input, so a client clock never becomes a stored ordering
key. Retries of one command id keep their idempotency: the ledger hashes the
submitted input, not the stamp.

`$query.pending` is the set of provisional rows in the current snapshot: rows
that exist only as an unsettled command's preview, because the server has not
returned them yet (a create in flight). Commands on such a row would fail, so a
page marks and disables it. A command that edits a row the server already
returned shows its preview but never makes the row pending.
`pending.has(row)` takes an object from the same snapshot's `data`;
`pending.size` counts them. A row leaves the set as soon as the server row
reaches the replica (by a live frame or a refetch), or when the command fails
and its preview is rolled back. A typed result never contains a partially shaped object: an object
missing a selected field is absent and the snapshot is incomplete.

`@load` results are normalized on the server, dehydrated, and restored in the
browser without a duplicate first request. Hydration cannot authorize itself:
the server sends a separate authority value, and the adapter requires both
values to match. Credential changes abort old HTTP and live work. Without fresh
server evidence, they also discard the old generation. A refreshed credential
received together with a new authorized seed for the exact active scope can
keep the warm replica and pending optimism. The seed proves authorization;
its data does not overwrite newer local command results or freshness floors.
`createPageDataSessionSource`
provides that transfer automatically; custom session sources can supply
`getHydration()` alongside `getAuth()`. Never derive this authority from a JWT
or reuse an old transfer. Logout, changed scopes, and invalid hydration still
purge the generation.

The sample auth refresh endpoint returns an authorized seed for the current
route before invalidating SvelteKit page data. Follow-up data loads and ordinary
SPA navigation execute their bounded server selections too: those requests can
rotate credentials independently and need their own fresh authority. Routes
without selections still do no GraphQL work. See
[session refresh continuity](../docs/design/session-refresh-continuity.md).

Confirmed records and indexes under an active scope stay until auth/scope
change, stale+revalidate, or a newer authoritative write. Same-scope soft
navigation merges a route SSR seed into the warm client and does **not** wipe
keys the seed omitted (a page dehydrate is only the subset for that route).

#### Cookie sessions

A session cookie that scripts cannot read gives every user the same (empty)
credential, so the client cannot see that another user signed in. When that can
happen without a full page load, here or in another tab, do one of these:

- Name the user in the page data (`session.user.id`). `pageData.set(data)`
  with another user, or none, is then enough.
- Call `client.invalidateAuthorization()` once the cookie has changed, after a
  sign-in as well as after a sign-out.

Both drop the data of the user before, ignore what is still on its way to them,
close the open WebSockets and read again on a new one. The last matters because
a server that takes the user from the upgrade request keeps that user until the
socket closes. Bearer tokens need neither: a new token is a new credential.

#### A session source that fails

When `getAuth` rejects, the client drops what is on screen, tells `onAuthError`,
and fails requests with that error. It asks again after a delay that grows from
1 s to 30 s, and at once when the source notifies its subscribers or you call
`client.invalidateAuthorization()`. When it rejects while a refused request (401)
is being renewed, that request fails with `UNAUTHENTICATED`.

Use a separate generated surface and replica for elevated routes. A normal
client cannot import or mix admin artifacts. Configure it as a separate virtual
module such as `$distributed/admin` and provide it only in the elevated layout.

### Game zones in SvelteKit

`distributed_game` zones get three pieces; the canvas, render loop and
entity drawing stay outside Svelte, and game state is never server-rendered.
Svelte 5.7+ is required (`svelte/reactivity`). A runnable example is
[`examples/game/sveltekit`](../examples/game/sveltekit); it also reads the
players' settled progress from a Distributed service's SQL read model with
generated `@load @live` GraphQL (`clients` next to `games`, under
`distributed dev|build`).

**1. Generated game clients from the Vite plugin.** Add `games` to the same
plugin. Each surface runs `distributed game-manifest` → `game-client` →
`game-wasm` (the `#[predict]` step and `#[game_pure]` functions) when Vite
starts, when the zone's Rust sources change (a full reload follows only if
an output changed), and once per `vite build`. In `vite dev` a failing run
(a Rust compile error, say) is logged and shown in the error overlay — also
to overlays opened later — and the server keeps serving the last generated
client until the next change succeeds; `vite build` (and `build --watch`)
fails instead; Vite emits the WebAssembly as
an asset through the generated `new URL('./wasm/<surface>.wasm',
import.meta.url)`. Game surfaces are not lifecycle outputs, so a games-only
app runs under plain `vite dev` / `vite build`; GraphQL `clients` still need
`distributed dev` / `distributed build`.

```js
// distributed.config.js
export const distributedViteOptions = {
  games: [{
    manifest: {
      args: ['game-manifest', '--manifest-path', '../game/Cargo.toml',
        '--entrypoint', 'my_game::pit::game_surface']
    },
    out: 'src/lib/generated/pit',
    watch: ['../game-sim'] // extra crates whose changes regenerate (optional)
    // wasm: 'auto' (default) | false | { manifestPath }
    // importExtension: 'ts' (default) | 'js' | 'none'
  }]
};
// vite.config.ts: plugins: [distributedSvelteKit(distributedViteOptions), sveltekit()]
```

Generated game clients are build outputs, like the GraphQL clients: gitignore
the whole `out` directory (TypeScript and `wasm/`) and never commit it, so it
cannot drift from the Rust surface. Anything that type-checks before Vite
runs (`svelte-check`, `tsc`) generates first with
`generateDistributedGames(distributedViteOptions)` from
`@hops-ops/distributed/sveltekit/vite` (the full pipeline once), e.g. a
`scripts/games.mjs` run by your `check` script. `checkDistributedGames`
(`game-client --check`, never writes) after a generation verifies it is
deterministic. `command` / `commandArgs` choose the CLI (default
`distributed`); under `distributed dev|build` the lifecycle's own executable
runs instead.

Outside SvelteKit, any Vite app uses `@hops-ops/distributed/game/vite`:
`distributedGames({ cwd, command, commandArgs, games })` is the same
games-only plugin, with `generateDistributedGames` / `checkDistributedGames`
taking the same options:

```ts
// vite.config.ts
import { distributedGames } from '@hops-ops/distributed/game/vite';
export default defineConfig({ plugins: [distributedGames({ games: [/* … */] })] });
```

**2. Session-bound tickets** (`@hops-ops/distributed/sveltekit/game/server`,
server-only). The route mints the zone server's HS256 admission ticket
(PROTOCOL.md §8) with WebCrypto, so the shared secret stays on the SvelteKit
server and no extra admission service is needed:

```ts
// src/lib/server/game.ts
import { env } from '$env/dynamic/private';
import { createGameTicketHandler } from '@hops-ops/distributed/sveltekit/game/server';

export const tickets = createGameTicketHandler({
  secret: () => env.GAME_TICKET_SECRET,          // the zone servers' TicketKey (>= 32 bytes)
  getSession: (event) => event.locals.auth(),    // the same session source as GraphQL
  zone: ({ principal, requested }) => zoneFor(principal) // decided here, never by the body
});
// src/routes/api/game/ticket/+server.ts
export const POST = tickets;
// a +page.server.ts load: const { zone, principal } = await tickets.resolve(event)
```

The principal is `session.user.id` (override with `principal(session)`;
`name(session)` sets the ticket's display name). The handler answers 403
unless the `Origin` is the app's own (`allowedOrigins` adds more) and
`Sec-Fetch-Site`, when sent, is `same-origin`; 401 without a session; 429
over the per-principal limit (default 10 per minute, in memory;
`rateLimit: { max, windowMs }`, a custom `{ take(key, now) }` returning a
boolean or a promise of one, or `false`); 400 for any body field other than
`zone` / `role` (so a body cannot name the principal, an owner or a reward);
409 with the server's zone when the requested zone differs; 403 when `zone`
returns nothing; 503 without a valid secret. Every response is
`cache-control: no-store`. Tickets live 60 s by default (`ttlSeconds` ≤ 300)
and are single use on the zone server.
`mintGameTicket({ secret, principal, zone, role, name, extensions })` signs one directly.

Extension claims (match id, team, party) come from the server-side
`claims({ principal, zone, role, session, event })` callback — never from the
body — and are signed under the ticket's `ext`; the zone server admits them
only against its declared `TicketExtension` schema
(`AdmissionConfig::with_ticket_extensions`). Names that look like identity,
rewards or economy values (`TRUSTED_FIELD_DENYLIST`, the same list as the
Rust derives) and objects over 2 KiB are refused with 400 `invalid_claims`.

The default limiter counts per process, so N instances behind a load
balancer allow N× the budget. Share it through Redis (or any store that runs
Redis Lua) with `createRedisGameTicketRateLimiter`. It imports no Redis
package: pass your connected node-redis client (`sendCommand`) or ioredis
client (`call`), or `eval(script, keys, args)` for anything else (cluster
clients, a pooled wrapper):

```ts
import { createClient } from 'redis';
import {
  createGameTicketHandler,
  createRedisGameTicketRateLimiter
} from '@hops-ops/distributed/sveltekit/game/server';

const redis = await createClient({ url: env.REDIS_URL }).connect();
export const tickets = createGameTicketHandler({
  // …
  rateLimit: createRedisGameTicketRateLimiter({
    client: redis,
    prefix: 'mygame:ticket:',  // default 'distributed:game-ticket:' + principal
    limit: 10,
    windowMs: 60_000,
    timeoutMs: 1_000,          // slower store calls count as errors (default)
    onUnavailable: 'closed',   // default; 'open' = no limit while the store is down
    onError: (error) => log.warn({ error }, 'ticket limiter store')
  })
});
```

One atomic `EVAL` (`GAME_TICKET_RATE_LIMIT_SCRIPT`) keeps a sliding-window
log per principal in a sorted set: it drops entries older than the window,
refuses when `limit` remain, else adds one, and expires the key with the
window. Refused requests are not counted, matching the in-memory limiter.
The timestamp is the instance clock, so keep instances NTP-synchronized.

**Store unreachable:** a store error, a timeout or an unexpected reply makes
the limiter reject, and the handler answers **503 `rate_limit_unavailable`**
(fail closed — ticket issuance stops rather than run unlimited; the message
carries no store details, which go to `onError`). `onUnavailable: 'open'`
admits instead. The same applies to any custom limiter: a `take` that
throws or rejects is a 503, never an allow.

**3. Runes state for the UI around the game**
(`@hops-ops/distributed/sveltekit/game`, browser-safe):

```svelte
<script lang="ts">
  import { gameTicketSource, useGame } from '@hops-ops/distributed/sveltekit/game';
  import { createPitClient, EVENTS } from '$lib/generated/pit/index.ts';
  let { data } = $props();
  const game = useGame(
    () => createPitClient({ url: (z) => `${data.zonesUrl}/zones/${z}`, ticket: gameTicketSource() }),
    { zone: () => data.zone, events: EVENTS }
  );
  const profile = game.latest('profile');          // typed by the generated EVENTS
  const kills = game.events('kill', { limit: 10 }); // newest first
  $effect(() => game.client && startRenderLoop(canvas, game.client)); // your rAF loop
</script>
<p>{game.status} · {game.zone} · {game.rttMs ?? '–'} ms · {game.predictionReady ? 'predicted' : '…'}</p>
<p>XP {profile.current?.xp ?? 0} · last kills {kills.items.length}</p>
```

`useGame` builds the client on mount (browser only, nothing during SSR),
joins the zone and closes it on destroy, which includes navigation.
`createGameState(source | factory, { events })` is the same state without the
lifecycle (`connect(zone)`, `dispose()`). Getters — `status`, `connected`,
`zone` (follows handoffs), `rttMs`, `jitterMs`, `predictionReady`, `error`,
`client`, `source` — and `latest(name).current` / `events(name).items` are
reactive through `createSubscriber`: an unchanged value does not re-run
effects. `on(name, handler)` subscribes a callback (e.g. to set the
controlled entity from a `hello`). `gameTicketSource({ endpoint })` POSTs
`{ zone, role }` to the ticket route with the session cookie.

## Framework-neutral replica

Other frameworks can bind the same core directly:

```ts
import {
  createDistributedReplica,
  createReplicaGraphqlTransport
} from '@hops-ops/distributed/replica';
import { Operation_Todos } from './generated/distributed/index.js';

const transport = createReplicaGraphqlTransport({
  getUrl: () => '/graphql',
  getAuth: () => ({ accessToken: session.accessToken })
});
const replica = createDistributedReplica({ transport });
const todos = replica.watch(Operation_Todos, {}, { live: true });

const unsubscribe = todos.subscribe((snapshot) => {
  render(snapshot.data, snapshot.status);
});
```

`watch()` reads synchronously, fetches only missing or stale projections,
deduplicates work, and optionally maintains the generated live operation.
`read()` is side-effect-free: it registers and retains nothing.
`dehydrate()` serializes the confirmed state of the operations that are
watched or held with `retainOperation(artifact, variables)` (which returns
the release function), so a server render keeps its watches, or holds what it
read, until it has taken the transfer. `hydrate()` restores it without
exposing a public storage schema.

When the last watch or hold of an operation goes, its cached result and
protocol state stay for `retentionGraceMs` (30 seconds by default), so a
remount renders from the cache. After that they are collected, together with
the records no other operation or pending command still reaches. A live
stream that fails or loses its connection is reopened by the replica with a
jittered backoff, resuming from its cursors. A lost connection keeps the data
and adds no error: the query's `live` is `reconnecting`, and
`useDistributedLiveConnection()` is one store for an app-wide notice. Cold `hydrate` seeds an empty
client; warm same-scope `hydrate` merges so soft navigation cannot discard
confirmed session data the next boundary did not re-dehydrate. Layout
retention survives child navigation, page retention is replaced on page exit,
and exact layout/page duplicates share one replica watch until the final owner
releases it.

The replica stores normalized records and exact argument-sensitive indexes,
not GraphQL response blobs. Generated selection metadata reconstructs each
operation result from that shared state, so a detail read, list read, live
frame, or optimistic command can update every affected view in one transaction.

## Commands and optimistic UI

Generated `createCommands` binds the service-owned command artifacts to the
same replica and GraphQL transport. A command call:

1. fixes its command id and fills generated `uuid_v7()`, `ulid()` and
   `now()` defaults exactly once, returning both synchronously on the call;
2. validates and freezes its typed input;
3. applies the generated optimistic effect transaction (the command's known
   event values through the projection's mutation program — works for
   **Eventual and Direct** when fields are known);
4. dispatches the exact compiler-owned mutation;
5. keeps ambiguous commits recoverable by command ID;
6. confirms or rejects only its own optimistic layer;
7. retires the layer on the path that placement allows:
   - **Eventual** — wait for projection obligations (event handler ran
     async; there is no authoritative row on the command response);
   - **Atomic / Direct** — normalize the **returned** row
     (`confirmDirectProjection`) before the call settles. The server waited in
     the command handler because it could; an event handler cannot.

An Eventual command may be terminal `succeeded` at a cell boundary while its
status envelope already carries every exact projection observation. Those
observations settle `receipt.projected` because they prove delivery of the
projection obligation; they do not retire the accepted optimistic layer. The
layer is retired only by a matching canonical query or live frame, so an
`@load` operation does not need to become `@live` merely to complete a causal
wait. A later query or navigation can still supply that canonical frame.

### Lists after proof: membership holds

A frame that proves an Eventual command shows that the row's read model has
it. A list built by another projector may still lag. When the proof retires the
layer, the replica keeps a **membership hold**. The hold keeps the row in the
lists the command put it in, so the row does not vanish and come back. A
hold:

- adds list membership only. Row fields always come from the confirmed cache,
  and every server snapshot is applied. The hold inserts the row, where its
  confirmed fields sort it, into a complete, locally maintained list (a
  complete list, or the first page of an offset list) that lacks it.
- holds only what the command did. At proof, that means the lists the
  optimistic view showed the row in and the server's list did not. For a list
  loaded later, the row is held only if the command created it, or if its
  fields before the command did not belong to that list. Updating a row that
  was already listed takes no hold. A row whose confirmed fields no longer
  match a list's filter is not placed in that list.
- is released per list when a snapshot of that list includes the row, or when
  the snapshot reports that the list's projector observed the command. In the
  second case the list's omission is authoritative.
- ends for every list when the server tombstones the row, on purge, on cold
  hydration, or `MEMBERSHIP_HOLD_MS` (30 s) after proof, whichever comes
  first.

Some lists never produce a snapshot that can release a hold:

- lists under row-filtered authorization, whose index positions are not
  comparable;
- snapshot-only or HTTP-only lists that report no observation of the command.

These lists keep the row until the 30 s bound. A list that would need
revalidation to insert a row (a later offset page, a cursor window) is never
held. Diagnostics report `memberships.held` (rows held for proven commands)
and `memberships.fenced` (list memberships shown only through a hold).

Applications do not provide list targets, merge functions, mutation update
callbacks, board simulators, or invalidation maps. If the compiler cannot prove
safe maintenance, the generated plan marks the affected projection stale and
the replica performs one deduplicated revalidation.

Callers may bound their own causal wait without inventing a rollback:

```ts
const receipt = await commands.todo.create(
  { title: 'Ship it' },
  { signal: AbortSignal.timeout(5_000) }
);
await receipt.projected;
```

Before the answer the signal ends the command: one that was not sent yet does not run, and
ends with `REPLICA_COMMAND_ABORTED`. **One that is on its way may run all the same**, and
ends with `REPLICA_COMMAND_TRANSPORT_AMBIGUOUS`. So code that lets a timeout pass has to
expect both. After finite acceptance the signal rejects only that caller's
`receipt.projected` wait; the optimistic layer and internal causal tracking remain
active, and `receipt.status()` stays available.

**What the code of a failure says.**

- *It did not run*, for no attempt of it was sent, or the server has refused each before
  it ran: `REPLICA_COMMAND_ABORTED`, `REPLICA_COMMAND_SCOPE_INVALIDATED`,
  `REPLICA_COMMAND_AUTHORITY_UNAVAILABLE`, `REPLICA_COMMAND_RELOADING`,
  `REPLICA_COMMAND_QUEUE_FULL`, `REPLICA_COMMAND_INPUT_INVALID` and
  `REPLICA_COMMAND_ID_IN_USE`. The last one speaks of this call only: what was issued
  under the same id before may still run, or has run, also if that ended with
  `REPLICA_COMMAND_TRANSPORT_AMBIGUOUS`.
- *The server has answered*: `REPLICA_COMMAND_REJECTED` if it had no effect, and
  `REPLICA_COMMAND_PROJECTION_FAILED` if it ran and its projection failed.
- *It may have run*: `REPLICA_COMMAND_TRANSPORT_AMBIGUOUS`, and
  `REPLICA_COMMAND_PROTOCOL_INVALID` if the client cannot read the answer. An offline
  store goes on with one that ends with `REPLICA_COMMAND_OUTCOME_PENDING`.
  `REPLICA_COMMAND_DISPOSED`, for the end of the runtime, says neither.

| While a command is on its way | it ends with |
| --- | --- |
| its signal aborts | `REPLICA_COMMAND_TRANSPORT_AMBIGUOUS` |
| the page is told of another token, also of a renewed one (`invalidateAuthorization()`) | `REPLICA_COMMAND_TRANSPORT_AMBIGUOUS` |
| the page hears that another user is signed in, or the same one in another organization | `REPLICA_COMMAND_TRANSPORT_AMBIGUOUS` |
| its user gets other rights | its answer: if the server refuses it for them it is sent once more, under its id |
| the cookie becomes another user's, or is for another organization, before it arrives | `REPLICA_COMMAND_SCOPE_INVALIDATED`: the server refuses it, and it does not run |

One that an [offline store](#offline-use) keeps is not lost in any of these cases. It goes
on with another token or other rights, and its caller gets the answer. In the other three
cases its caller gets `REPLICA_COMMAND_OUTCOME_PENDING`: after a signal it goes on, and
in the session of somebody else it waits until its own user is back.

**In which order they run.** A command waits for every command that this page issued
before it, that has not ended, and that changes a row which it changes too. That holds for
each attempt to send it, with an offline store or without one. Once a command has ended
with `REPLICA_COMMAND_TRANSPORT_AMBIGUOUS` nothing waits for it any more, and if its
request still arrives it may run after the next one.

While an [offline store](#offline-use) is open a command that finds no network is
kept and sent later: see [Commands without a network](#commands-without-a-network).

## Offline use

The replica is memory-only: nothing is written to browser storage. An
application can opt in to keep a copy, so that a page that was open before can
be opened again without a network and shows what its user last saw, and to keep
the [commands](#commands-without-a-network) that are issued meanwhile. In the
layout that provides the client:

```svelte
<script lang="ts">
  import { openOffline, type OfflineState } from '@hops-ops/distributed/offline';

  const client = provideDistributed({ /* as before */ });
  // The id the server knows. Without a network the page has no session, so your
  // sign-in puts the id here, and your sign-out removes it.
  const user = $derived(data.session?.user.id ?? localStorage.getItem('signed-in'));
  let offline = $state.raw<OfflineState>();

  $effect(() => {
    const copy = openOffline(client.replica, {
      user,                                  // who may see it; null: nobody
      models: ['todos'],                     // the tables that may be stored
      lifetimeMs: 7 * 24 * 60 * 60 * 1000    // how long after the last answer
    });
    const stop = copy.subscribe((state) => (offline = state));
    return () => {
      stop();
      copy.destroy();
    };
  });
</script>

{#if offline?.unconfirmed}
  <p role="status">You are seeing a copy from your last visit.</p>
{/if}
```

The effect that opens the store must not read its state, as `offline?.unconfirmed`:
each change of it would end the store and open another one, and the copy would come
and go. (What is asked of the server would stay on the schedule below, which outlives
the store, but each store that opens begins every live query anew, on a new socket.)

There is no default for any of the three. What they mean:

- **Models.** A query is stored only if every table it reads, at any depth, is
  listed (by its name in `#[table("…")]`). One nested relation to another table
  keeps the whole query off the disk. A filter or a row policy that looks at
  another table does not count as reading it: only the rows the query shows are
  stored, with the variables it was called with. Access that lives in rows, such
  as a membership table, is not part of the rights the copy is kept under: rows
  the server has since withdrawn stay in other stored queries until those are
  answered again or the lifetime ends, so choose `models` and `lifetimeMs` with
  that in mind.
- **User.** Name the user by the id the server knows: the session's `x-user-id`,
  with OIDC the access token's `sub` or configured claim. (`replica.scope?.user`
  shows it; the id an authentication library hands out may be another one.) What
  you name decides one thing: this page may show the copy only if it is that
  user's. Whose it is, only the server decides: every answer names the user of
  its session. If that is another one than `user`, the store of the page turns
  off (`user-mismatch`), and the copy is the other user's from then on, without
  the rows it had (but not by an answer the page asked for before the store had
  looked at the disk). An answer that names nobody is shown and not stored. An
  answer also names the organization that its user is in, if the server knows of one,
  and the same user in another organization is as another user (see below). The
  id must be one person's among all who can sign in at this origin. If it is
  unique only within a tenant, put the tenant into `name`: each name has a copy
  of its own. With `null` the store of the page is off (`no-user`), and the copy
  stays where it is: only `signOut()` deletes it.
- **Lifetime.** Each query is shown until `lifetimeMs` after the last request for
  that very query that the server answered was sent, and then deleted. A live
  query counts from when its stream was opened, and is asked for again after
  half a lifetime. Neither reading it offline nor an answer to another query
  extends this. The time is that of the device's clock: whoever sets it back
  keeps the copy that much longer.

**The GraphQL URL has to answer by itself, without a redirect.** While the store is
open no redirect is followed. One counts as a refusal (401): nothing of the copy is
shown, the copy is deleted, the store is off, and the error says that the URL
redirected. The reason is that a proxy may answer an ended session with a redirect
to the sign-in page of another origin, and a browser reports a request that
followed one there just as if there were no network, which would put the copy on the
screen. Nor does it say where a redirect leads, so a harmless one counts too (http
to https, a trailing slash, a 307 or 308 of a load balancer): configure the URL that
it leads to. Without a store, and once it is closed, redirects are followed as by
any `fetch`.

**When the copy is on the screen.** A query shows it once a request for it was
lost for want of a network (a `GraphqlNetworkError`), and until the server answers
anything at all to this page: a query, a frame of a live query, a command, also
with an error such as a 503, or with a 401 after which a token is renewed. As soon
as the status arrives nothing of the copy stays on the screen. A query that it was
shown for shows its error until its own answer is there. It shows the copy again
once it was lost twice in a row with nothing answered in between, so the copy does
not come and go where some requests are lost and others answered. As long as the
first request for a query is on its
way, however slow the network is, nothing of the copy is shown for it. Queries
share rows, so a row of the copy that is there for one query shows in every other
that reads it, as `stale`. "To this page" means to this client object: an answer to
another client on the same page does not take this client's copy off the screen.

A missing network is a `TypeError` with which `fetch` rejects, or with which the
body of an answer breaks off. A request that ends in any other way without an
answer, as by a timeout of your own `fetch`, says nothing about the network: the
copy is neither shown for it nor taken off the screen. A transport of your own has
to tell of answers (`onAnswer`), or `openOffline` throws.

**When the page asks again.** Each query that got no answer has a schedule of its
own: it is asked for after pauses of 2, 4, 8, 16 and 32 seconds, and then of a minute.
Each pause is shorter by up to a half, at random, so that pages that lost the server
together do not all come back at once. The schedule ends with the answer to this very
query, and begins again when the browser says that the network is back (`online`).
Nothing else has the query asked for sooner: not that the copy came or went, that its
rows changed, that another query was lost or answered, that the page left it and
shows it again, as where it has another view for `unconfirmed`, or that `openOffline`
was called again for the same credential. Only `refresh()` asks
at once, as ever, and a live query is also read over HTTP each time its stream opens
again after it was lost.

While its stream goes on being answered, a live query costs what it does without a
store, but for a new stream as a store opens, and a request and a new stream in half a
lifetime that renew its date. If a request for it is lost after the last frame, it is
asked for on the schedule too, so soon about once a minute, for as long as its stream
has nothing to say. And if the server answers the request for the date with nothing
that can be stored, or not at all, that one is repeated on the schedule, without
another new stream.

**What the store cannot tell.** These are limits, not settings:

- A server that sends a status and then never ends the body has answered, so the page
  shows nothing, not the copy either, for as long as your `fetch` lets the request run.
- A `TypeError` of `fetch` that has nothing to do with the network, as for a header
  value that cannot be sent, shows the copy.
- When somebody stops the loading of the page (the stop button, `window.stop()`), the
  browser rejects what is under way as if there were no network, and tells the page
  nothing else: the user's own copy is on the screen, marked `unconfirmed`, until the
  next answer, which is some two seconds and as long as one request takes.
- WebKit rejects every request while the page is being left, so for 30 seconds from
  `beforeunload` on a missing network is not believed, in any browser. If the network
  goes just then and the page stays, as after a download, the copy comes up to about
  a minute late; and if the next page takes longer than 30 seconds in WebKit, the
  user's own copy is on the screen, marked `unconfirmed`, until it is there.
  A store that is opened after `beforeunload` does not know that the page is being
  left, so in WebKit it may show that copy at once.
- A body that the server ends early on purpose, or whose compression is corrupt,
  counts as a missing network.
- If HTTP requests are lost while a live query goes on being answered, the copy is
  shown from the first loss to the next message, and later only while the stream is
  silent for more than a minute or so. Each query that is not live is asked for
  once a minute all the while.
- When a server that was down is back, the browser does not say so. A query is then
  asked for up to a minute later, and shows its error from the first answer to
  another query until its own. A list that was lost, and that a new row in the answer
  to another query has made incomplete since, stays so until then as well. To ask for
  all of them as soon as something is answered would be to ask without end where some
  requests are lost and others answered. Call `refresh()` if your application knows
  that the server is back.
- What the store knows of a query that the page has left stays until the query's next
  turn, so for a minute at most. For as long `unconfirmed` may be true though nothing
  on the screen is of the copy any more, and a page that shows the query again waits
  for that turn, as if it had never left. Only its error is forgotten after 30 seconds:
  then the status is `loading` until the turn, unless the copy has the query. The
  schedule stays for five minutes more: a page that shows the query again by then asks
  for it at once, and if that is lost too, goes on with the longer pauses.
- A store that is opened in place of another at once, as an effect does that runs again,
  goes on showing the copy. If it is opened later than that, be it a moment, the page
  was one without a store meanwhile, and a query that was lost before shows the copy
  after its next turn, so up to a minute later, or after `refresh()`.
- A query that was lost once, and then gets a 503 or an answer of no use, is still
  asked for once a minute, and so is every query of a page whose session the server has
  not named yet. Any other is asked for only as without a store: when the page shows it
  anew, or when rows that it reads change. They do when the copy of another query comes
  or goes, and how often that is, the schedule of the other query bounds.
- The store asks as often on a hidden page as on a visible one, and each `online`
  event has every query without an answer asked for at once. With 50 of them that is
  at most 300 requests in the first minute, and from 50 to 100 a minute after that.
- A WebSocket that is refused with a 401 as it opens looks like a lost one, and is no
  answer until the next HTTP request; and what a service worker, a proxy or the
  sign-in page of a wireless network answers counts as the word of the server.
- As the store opens, queries that ended in a server error (a 503), or that read
  tables which are not listed, are asked for again too; and whoever listens on
  `transport.onAnswer`, an offline store or not, has redirects refused.
- Queries share lists too: a stored query is not `complete` beside a newer one whose
  list has a row that the older one knows nothing of.
- After a token has changed on a page, nothing of the copy is shown there until the
  server has answered to the new one, for only the server knows whose that is.

**What you have to be trusted with.** Without a network your word is all there
is. Nobody checks that `user` is the person who sits there: if you name ada, the
page shows ada's copy, whoever signed in last. So remember the user's id only for
as long as they are signed in, and forget it when they sign out. And a browser does
not say why a request got no answer: a dead server, a blocker or a missing CORS
header look like a missing network, and the page then shows the copy of the user
you named. If your application cannot vouch for its user without the server, do not
use this.

**Signing out.** `copy.signOut()` deletes the copy, whoever's it is, and ends the
store in every open page, for good: a page stores again only once it calls
`openOffline` again. End the session at the server first: nothing that a page was
told before `signOut()` brings the copy back, however slow that page is, but an
answer to a later request of a page that opens a store does, for the user is then
signed in as far as the server knows. That goes for a bearer token too: one that
the server still accepts after `signOut()` is a signed-in user, so revoke it at
sign-out, or stop handing it out in `getAuth`. A copy that a later version of the
application has saved is deleted too, and so are the user's commands in there.
`signOut()` rejects if the copy
could not be deleted, for example because the disk is full. Then all of it is still
there: say so, and try again. Under several `name`s each copy is signed out of by
itself. The commands that the user issued and that were not answered yet are deleted
with the copy, and each of them is [reported](#commands-without-a-network).

**Another user.** If the user can change without a page load, call `openOffline`
again when requests carry the new credential. With a session cookie the client
cannot see that change: tell it, as [Cookie sessions](#cookie-sessions) says, by
the user in the page data or by `client.invalidateAuthorization()` once the
cookie has changed. That ends the session of the user before on this page, and
closes its live WebSockets. A page that is not told keeps its socket, for the
server does not close one when the cookie's session ends, and goes on showing
the rows of the user before. The store saves nothing of such rows as the next
user's: the server names whose they are, and the store turns off
(`user-mismatch`). Nor does an old socket count for the store: when it opens, and
when it finds that the copy has become another's, the live queries of the page
begin anew on a new socket, in the session as it is then.

**Another organization of the same user** is another session too, where the server
knows of it: by `x-org-id` (from an OIDC token `org_id`) and by the claims in
`OidcConfig::principal_tenant_claims`. The copy is the other organization's from its
first answer on, without the rows it had, and a store that was open turns off
(`user-mismatch`). The `user` that you name is the same one then, so nothing opens the
store again by itself: load the page anew, or call `client.invalidateAuthorization()`
and then `openOffline` once requests carry the new credential. Without a network only
the copy says which organization it is, so a page that is opened then shows the last one,
until the server answers. An application that knows the organization can put it into
`name`: then each has a copy of its own.

**Several applications on one origin** need a `name` each. Under one name the
one that saved last has the copy, and the other's store is off (`replaced`).

While `unconfirmed` is true no server has confirmed the copy. A query that shows
anything of the copy, be it one column, is `complete` and `stale`, and its
`status` is `error` once the request failed, so show data by `complete`, not by
`status`. A query that was never loaded, or is not stored, is not `complete`; do
not show its list as empty. A command's prediction may be computed from a row of the
copy until the server has answered to the page. Then it is computed from what the
server said: of a row that only the copy has such a command shows nothing any more
until it is answered. A prediction is itself never stored.

The first answer under the same scope confirms the copy, and takes it off the
screen as any answer does. When the server
refuses the credential (401 or 403, and 4401 or 4403 as the code with which it closes
a WebSocket) or the user its role (the code `FORBIDDEN`), at
any time, the copy is deleted and `offline` is off. A transport of your own says so by
rejecting with a `GraphqlHttpError` or a `GraphqlWsError` (one that is `retryable` is no
refusal: the credential was renewed meanwhile). An expired token that is
renewed is no refusal; one that cannot be renewed is, also if the identity
provider could not be reached, and whatever was sent with it: a query, a live
query or a command. It counts only while that credential is in use. A 403 for a
single command is no refusal. A 403 of a proxy on the way looks like one, and so
does a redirect to a sign-in page. A provider that keeps renewing a token which the
service keeps refusing never comes to a refusal: the copy stays on the disk, but
each 401 takes it off the screen as it arrives. A renewed cookie that looks the same to the
client as the one before is not seen as new: the refusal of the old one deletes the
copy. An answer under other rights of the same user (`scope-changed`),
another schema (`schema-changed`) or fewer `models` (`models-changed`) deletes the
copy too, and a new one begins. Until that answer comes nothing is shown of a copy
of another schema, or of a table that is not listed any more.

Only confirmed rows are stored, never a command's prediction. Every tab saves
what it sees; of two that save one query the last one stays, and of all queries
the 100 that were saved last. A page stores the answers to requests that it sent
after it had looked at the disk, so its first requests wait for that, at most a
tenth of a second. What is on the screen without such an answer, because the
server rendered it, its rows came with other queries, the disk was slow, or
`openOffline` was called later, is asked for once more after some two seconds
(and at once if its request had been lost before there was a store):
nobody could say how old it is, for the page may itself come from a cache. The
page hears nothing of that request, not even if it fails; it is then sent again,
on the schedule above. Where the browser cannot
store (no IndexedDB or BroadcastChannel, a private window, a full disk),
`offline.status` is `off`, `reason` and `error` say why, and the application goes
on without. What was stored before stays there until its lifetime ends.

What the application has to bring:

- a service worker that serves the page itself without a network. Let it cache
  the scripts and a shell without user data. A server-rendered page holds rows,
  which in a service worker's cache are outside all of these rules. It must let
  the requests of the client fail: one that it answers by itself, with a 503 for
  example, looks like a server that was reached;
- the user's id without a network, for example remembered at sign-in and
  forgotten at sign-out;
- a `getAuth` that resolves without a network. One that rejects closes the
  authorization, and with it the copy on the screen.

**The copy is not encrypted.** Everyone who can use the browser profile or read
its files can read it, and so can every script of the same origin, which can
change it as well: the change is shown, as `unconfirmed`, until the server
answers. The copy of a user who never comes back stays on the disk until a page
of the application opens there again. Deleting is not erasing: the browser may
keep deleted rows in its files until it compacts them. A row the server deleted
while the page was closed is shown, `stale`, until an answer says so. Do not list
tables that must never be found on a shared computer.

### Commands without a network

While the store is open an application issues commands, and reads their outcome, as
ever. A command whose projections touch only listed `models` is written to the
store's database before it is sent: its id, its name, and its input with everything
that was generated for it, not the request. It stays there until the server has
recorded an answer.

```ts
try {
  // Without a network the prediction is on the screen, and this waits.
  await commands.todo.create({ title: 'Ship it' });
} catch (error) {
  // The server has rejected it, or nobody will learn what became of it.
}
```

- **The prediction stays on the screen**, also after the page was loaded again: each
  kept command is prepared anew, from its input, under its own id. Its caller is gone
  then, so a failure that nobody waits for is reported as an unhandled error
  (`reportError`, the `error` event of the window): a `ReplicaCommandRuntimeError`
  with the `commandId` and the code that the caller would have got.
- **They are sent one at a time, in the order of issue**, whatever rows they change,
  all tabs together, and also if the page opens another store among them. (Two tabs
  have an order between them once the disk has the first command.) The server runs a
  command id once and repeats its answer, so one whose answer was lost is sent again
  and takes effect once.
- **A page's commands on one row run in the order of issue**, kept or not. Whether a
  store is being opened, is replaced, has ended or has a slow disk changes where a command
  is written, never its place in that order. (One that was sent while there was no store,
  and is prepared again for other rights, is not written if the disk has a later one by
  then: it goes as without a store.) What a store finds on the disk from before, of
  an earlier visit or another tab, goes in front of all that the page has issued on that
  row, as soon as the page has read it. The one exception is a command that was sent before
  that: what was on the disk may run after it.
- **Only an answer that the server has recorded ends one.** No network, a 401, a 503,
  a command that is still being run and anything the client does not recognise pause
  the queue: 2, 4, 8, 16 and 32 seconds, and then a minute, each shorter by up to a
  half at random. Only `online` and a recorded answer begin the pauses again. Between
  two of them a page sends at most one command in vain, and two questions about it.
- **A rejected command** loses its prediction, and its caller gets
  `REPLICA_COMMAND_REJECTED`, as with a network.
- **A command that the server will not take stays, for its user to decide**: its input
  does not fit the contract of a new version, there is no such command any more, or
  the user lacks the role. Its prediction is removed, the others go past it, and its
  caller gets `REPLICA_COMMAND_REJECTED`, or `REPLICA_COMMAND_TRANSPORT_AMBIGUOUS` if
  an earlier attempt may have reached the server. The same is reported each time a
  page opens the store. To issue a command with its `commandId` replaces it, as the
  last of the queue. Who hears `REPLICA_COMMAND_REJECTED` may do that at once, or load
  the page anew: the disk has it as refused by then. Where there are no locks (below)
  the code is always the other one, for another tab may have sent it at the same time.
- **The id of a command that still waits is taken.** To issue another one under it ends
  with `REPLICA_COMMAND_ID_IN_USE`, and changes nothing. That also happens to an
  application that remembers an id and issues the command again after the page was
  loaded anew: the store has done so already.
- **At most 256 wait**, those of all tabs together, for a user in one organization. The
  next one ends with `REPLICA_COMMAND_QUEUE_FULL` and was never kept. Its prediction is
  shown for a moment, until the disk has said so. One that its user has to decide on does
  not count.
- **If the server cannot say what became of one** it is not sent again. It ends with
  `REPLICA_COMMAND_TRANSPORT_AMBIGUOUS`, which is meant as it says: it may have run. The
  queries on its tables are asked for again. If it was sent more than 30 days ago, what
  they show is what happened. But if the server has another command under its id
  (`COMMAND_ID_REUSE`: it was sent under an earlier contract) it does not say whether
  that is over, and it may still run after that.
- **A signal** (`AbortSignal.timeout(5_000)`) takes back a command that was never
  sent: at once, as long as the disk was not given it, whatever has become of the rights,
  the token or the store meanwhile. It ends with `REPLICA_COMMAND_ABORTED`. One that is
  kept, and may have reached the server, goes on, and its caller gets
  `REPLICA_COMMAND_OUTCOME_PENDING`. So does a caller whose store ends first
  (`copy.destroy()`): the command stays for the next store.
- **A disk that says nothing for 30 seconds has failed**: the store is off
  (`storage-failed`), and whoever waits is told, also after a signal or `destroy()`.
  The code is `REPLICA_COMMAND_OUTCOME_PENDING` if the disk may have the command. A store
  that was opened in the place of such a one waits 30 seconds of its own.
- **If the disk fails, or cannot be opened, what it holds from before may run after what
  is issued now**, and undo it. Commands are not refused because a disk has failed: they
  are sent as without a store. What the disk has is sent on a later visit, when it can be
  read again. Only what this page knows to be there is not overtaken: as long as no store
  of the page sends that, a command on the same row ends with `REPLICA_COMMAND_ABORTED`.
  A store that is being opened may find it, so there it waits.
- **A command that is not kept never waits for the disk**, but for a kept one before it on
  its row.

**Whose commands these are.** A command belongs to the session it was issued in: to the
user that the server had named to the page, or under whom it has the copy, and to the
organization they were in. If the server had named nobody yet it belongs to the user the
store was opened for, in the organization that the first answer names. That is noted with
the call, and holds whatever the command waits for: the store, the disk, a credential,
another attempt or its turn. It is never sent in another session: there one that is not
on the disk ends as it does without a store, with `REPLICA_COMMAND_SCOPE_INVALIDATED`, or
with `REPLICA_COMMAND_AUTHORITY_UNAVAILABLE` if nobody had been named, or with
`REPLICA_COMMAND_TRANSPORT_AMBIGUOUS` if it was sent before.

**Declare what tells your organizations apart.** To the client an organization is what
`x-org-id` and `OidcConfig::principal_tenant_claims` name, and nothing else. One that only
a row policy or a preset goes by it takes for one of the user's rights. **A command that
was kept in such an organization does run in the next one**, unless
`principal_tenant_claims` declares its claim.

- *Another user* neither sees nor sends it. It waits on the disk until its own user
  opens the store again. Before a command is sent that has waited, the page asks the
  server in whose session it is, for a browser sends its cookie by itself; if it is
  another one the command stays, and the page begins anew. And should the cookie change
  while it is on its way, the server refuses it: every command names the session it is
  for (see [Protocol and security boundaries](#protocol-and-security-boundaries)).
- *The same user with other rights* is no other user: the page takes the rights that
  the server names, prepares its commands again and sends them. Whether they may still
  run the server decides. **So a command runs under the rights that its user has when it
  arrives, possibly days later, and not under those they had when they issued it.** A
  handler whose effect depends on the role may do more than they meant: one that deletes
  a member's own rows, and for an owner everybody's, should take what it is to delete as
  input.
- *A deployment* leaves commands as they are, unless it changes
  `DISTRIBUTED_CLIENT_PROTOCOL_VERSION`. That is part of what an organization is known by,
  so those that were kept in one are stranded then (see the limits). Should a later version
  of the server refuse one for its contract, a command that is not kept ends with
  `REPLICA_COMMAND_PROTOCOL_INVALID`, and the page goes on showing its rows.
- *The same user in another organization* is as another user: what was issued in one is
  neither shown nor sent in the other, and goes on once they are back.
- *A refusal* of the session deletes the copy and keeps the commands, for the same
  user may sign in again.
- *`signOut()`* deletes the commands of the user whom the store names, in every
  organization, and reports each, also one that was refused, unless this page has told of
  that: `REPLICA_COMMAND_ABORTED` if it was never sent,
  `REPLICA_COMMAND_TRANSPORT_AMBIGUOUS` if it may have arrived. Who waits for one on this
  page gets that as its outcome; on another page it is always the latter. To warn of that
  is up to the application: it knows which of its commands still wait.
- *A store that has ended*, by any of these, by `copy.destroy()` or because another one
  was opened, sends nothing any more. A command that was not on the disk yet ends with
  `REPLICA_COMMAND_ABORTED`: it did not run. But if the disk has failed, what it does not
  have is sent as without a store. So is what is issued after the end of a store, and while
  `user` is `null`, unless it changes a row that a command which was left there changes too.

**Several tabs.** One tab sends at a time, by a lock of the browser
(`navigator.locks`), and tells the others. Where there are no locks (a page that is not
a secure context) every tab sends the first command of the queue. The server still
runs each once and in order; it is only asked more often.

Limits:

- A command on a table that is not listed, or whose generated client has no status
  query, is sent as without a store, and refused
  (`REPLICA_COMMAND_AUTHORITY_UNAVAILABLE`) before the server has answered to this
  page. So are all commands if the server names no user. Behind a kept command on the
  same row it waits for as long as that does, also for a network. If the store ends first
  it ends with `REPLICA_COMMAND_ABORTED`, for the kept one is then still to be sent.
  **If the page is closed or loaded anew while it waits, it is lost, and nobody is told**:
  it is not on the disk. The kept one before it is sent all the same.
- Nor do other tabs know of it. If a page issues one that is not kept, and then one on the
  same row that is, another tab may find the latter on the disk and send it first. Two tabs
  without a store race in the same way.
- With [lazy commands](#optional-lazy-command-loading) a command is on the disk only once
  their code is there, which the store has loaded as it opens. If the page is closed before
  that, the command is lost. If the store ends before that, or the page knows its user no
  more, the command does not run, and its caller hears so (`REPLICA_COMMAND_ABORTED` or
  `REPLICA_COMMAND_SCOPE_INVALIDATED`). A page knows nobody once the server has refused the
  session, once it was given another token, also a renewed one, and once another store is
  opened over nothing but a copy, until the next answer or the copy names them.
- **A request that never ends holds up every kept command**, on all rows and in all tabs,
  for one is sent at a time and the client sets it no limit: an answer that came after ten
  minutes held them up for ten minutes. A `fetch` of your own that gives up after some time
  ends that. The command is then sent again, as after any answer that was lost.
- A page that has just begun knows nobody. Until its first request is answered, or is
  lost and the copy shown, a command ends with `REPLICA_COMMAND_AUTHORITY_UNAVAILABLE`,
  as without a store. (While the store is still opening it waits for that first, and the
  answer may be there by then.) So does a page whose credential has changed (another token)
  until it has an answer under the new one: it shows nothing of the copy and takes no command,
  for only the server can say whose the new one is. What it had kept stays on the disk.
  Its queries ask for that answer, on their schedule also after a 503. A page that
  shows no query asks nobody.
- A long queue costs more than it has commands, for each has a prediction over those
  before it. With 256 waiting, one more takes some 5 ms of the page's time where the
  lists have 20 rows, and 20 ms where they have 1,000; to open such a page again takes
  half a second, and three to four (measured in Node on a laptop that was busy).
- A server from before commands named their session ignores that. Then a cookie that
  changes while a command is on its way still has it run for another user. So deploy the
  server first.
- What else a handler goes by than the user and the organization may have changed since
  the command was issued, and nobody notices.
- Another `protocol_token_key`, other `principal_tenant_claims`, or another
  `DISTRIBUTED_CLIENT_PROTOCOL_VERSION`, make every session that has an organization another
  one. Its copy is fetched again, but the commands that were kept before are stranded: they
  stay on the disk until `signOut()`, neither shown nor sent. The application can tell:
  `elsewhere` in the state of the store counts the commands of its `user` that are kept in
  another organization, or in what was one before such a change.
- So is a command that was kept while a server from before organizations were named
  answered the page, as soon as a newer one names an organization. The client cannot tell
  that from a user who had no organization then and has one now, so it does not send it.
  If servers are taken back to such a version, commands of an organization wait until the
  newer one is there again.
- If only the refusal of a command tells the page that its user has other rights, the copy
  on the disk keeps the rows of the earlier ones until a query is answered. A visit without
  a network before that shows them, marked `unconfirmed`.
- `lifetimeMs` is that of rows. Commands of a user who never comes back stay on the
  disk, as readable there as the copy is.
- While a long queue is sent, a query that an answer leaves in doubt is asked for once a
  minute, and once more at the end.
- If all pages end within the moment in which an answer arrives, the next visit without a
  network may show the command as still pending, never the old value without it. But the
  copy of a query has the effect of a command only once a page that shows this query has
  seen it. If no page does, or the pages end before the server has projected a command
  that it projects later than it answers (`Eventual`), the next such visit shows neither.
- A command that the server answers with an error of its own (a 500) for ever holds up
  those after it. Nothing but `signOut()` discards one.
- After a deployment a page of the version before keeps its commands until a page of
  the new version is open. What a caller on the old page still waits for may stay on
  the disk until that page is closed and another one is loaded.
- A tab that is closed leaves its commands to another open one. A tab that crashes tells
  nobody: the other sends them once it is shown again, issues one itself or is loaded.

## Diagnostics

Diagnostics are opt-in:

```ts
import {
  createReplicaDiagnostics
} from '@hops-ops/distributed/diagnostics';

const diagnostics = createReplicaDiagnostics();
const replica = createDistributedReplica({ transport, diagnostics });
const commands = createCommands(replica, transport, { diagnostics });
```

Snapshots explain operation artifacts, normalized records, index coverage,
optimistic layers, causal receipts, revalidation, response fences, and garbage
collection. Defaults pseudonymize identities and omit values, arguments,
credentials, trusted presets, raw command inputs, and cache scope. Revealing
additional development detail requires an in-process capability plus an
explicit redactor.

## Game zones

`@hops-ops/distributed/game` speaks the `distributed_game` binary protocol
(golden-tested against the Rust fixtures). In SvelteKit, see
[game zones in SvelteKit](#game-zones-in-sveltekit) for session tickets,
Vite-generated clients and runes state. The app supplies tickets — a
function, so a fresh single-use ticket is fetched whenever a reconnect token
can no longer be used — and a pure `predict` for its own entity. With a
[generated client](#generated-game-clients) that `predict` is the zone's
own Rust step compiled to WebAssembly; the hand-written form below is the
low-level API.

```ts
import { GameClient, InputPacer } from '@hops-ops/distributed/game';

const game = new GameClient<{ dx: number; dy: number }>({
  url: (zone) => `wss://game.example/zones/${zone}`,
  ticket: ({ zoneId, role }) => api.mintZoneTicket(zoneId, role),
  prediction: {
    encodeInput: ({ dx, dy }) => new Uint8Array([dx & 0xff, dy & 0xff]),
    predict: (s, i, dt) => ({ x: s.x + i.dx * 10 * dt / 1000, y: s.y + i.dy * 10 * dt / 1000 }),
    // `snapAbove`: a larger error (a respawn, a teleport) cuts instead of sliding.
    corrections: { avatar: { x: { mode: 'ease', durationMs: 120, snapAbove: 2 }, hp: { mode: 'replace' } } }
  }
});
await game.connect('room-1');
game.on('event', (zone, e) => { /* e.g. announce the controlled entity */ });
game.setControlledEntity(myEntityId);
// One input per server tick, whatever the display refresh rate.
const pacer = new InputPacer({
  tickRate: () => game.authority?.connection.welcome?.tickRate,
  waiting: () => game.waitingInputs,
});
requestAnimationFrame(function frame(now) {
  pacer.update(now, (dtMs) => game.sendInput(readStick(), dtMs));
  draw(game.render());
  requestAnimationFrame(frame);
});
```

`render()` merges the authoritative zone and observed neighbours (`observe`;
`watchZones(game, around)` keeps the zones `around(authority)` observed
across handoffs, lets go of closed ones and retries them every 3 s — zones
hosted as celld objects treat observers as passive watchers that never wake
a sleeping zone, which refuses them with `GameErrorCode.ASLEEP`; unless
they are *near*: `watch.setNear(zones)` / `game.setNear(zone, near)` /
`observe(zone, { near: true })` tell the zone without reconnecting, and a
near watcher whose ticket grants `wake` — `mintGameTicket({ wake })`, the
ticket handler's server-side `wake(context)` — wakes the zone and keeps it
awake; a sleeping zone that becomes near is retried at once)
sampled at `serverNow − interpolationDelay`, with the controlled entity at
its predicted state. The delay is **adaptive** per zone by default
(`AdaptiveDelay`: `rtt / 2 + 2 patch intervals + 2 × jitter`, clamped to
`[2 patches, 800 ms]`, slewed ≤ 25 ms per 100 ms; tune with
`adaptiveDelay: { minMs, maxMs, slewMs, patchIntervals, jitterFactor }`,
inspect with `client.adaptiveDelay(zone)`): the clock estimates the
server's *present*, so a fixed delay below the one-way latency would ask
for states not yet received. A fixed `interpolationDelayMs: 100` (or a
function of the zone) is still accepted. `client.setPredictionEnabled(false)`
renders the controlled entity like any other (interpolated, one RTT behind
the keys) while inputs keep being recorded, so switching back is seamless. Reconciliation rebases on
every Delta's `ack_seq`; per-field `ease`, `snap` or `replace` resolves the
divergence.

A Handoff connects to the destination with the transfer ticket, follows
redirects and keeps drawing the source while the new room loads. If the
target refuses or misses the Welcome timeout, native servers support
returning the ticket to the source. If that also fails, the SDK requests a
fresh ticket. Set `handoffRecovery: 'rejoin-source'` on celld clients.
Only the destination can redeem a celld transfer, so the SDK asks the app
for fresh source admission immediately on failure. This follows normal join
rules. A fresh join does not restore the carried payload or establish
whether a timed-out destination consumed it.

With `prediction.handoffFrame`, return the pose in the next zone's local
coordinates. Returning `undefined` holds the avatar still for that passage.
The default starts from the last drawn pose when available. Set
`prediction.handoffPose: 'predicted'` to start at the latest simulation
step even during a long frame. For zones with a common orientation and
scale, use `prediction.handoffPose: 'interpolated'`. It translates the
simulation endpoint, continues drawing the current step and corrections
on the same clock, and interpolates new inputs in transit. Disabling
`smoothSteps` makes this equivalent to `'predicted'`. Read
`client.predicted()` for the simulation pose throughout the crossing.

At Welcome the client sends retained
inputs after the source's `ack_seq`, followed by those sampled in transit,
before notifying authority listeners. This works across successive
handoffs without calling `render()`. A new avatar replays the remaining
inputs when bound, then eases from the pose shown during the crossing.

Set `prediction.maxPending` (default 256) to the host's `input_capacity`.
It limits how many unacknowledged inputs the client runs ahead of the
room, in a room and across a handoff. At the limit `sendInput` neither
sends nor predicts: the player stands still until the room catches up,
instead of going where the room will never follow and being thrown back.
Keep the server's `AdmissionConfig::input_rate` above the rate of your
inputs: what that limit drops never runs. A `Predictor` used
without `GameClient` has no limit: its caller must stop recording there.

`client.on('handoffMetrics', callback)` reports each target or return
attempt. The route (`from`, `to`) names the original crossing. The
`stage` distinguishes the two directions. `welcomeMs` measures time to
admission when available, and `durationMs` measures time to the first
Delta (`complete`), a subsequent transfer before that Delta (`forwarded`),
or failure (`failed`, with a reason). Both times use the local scheduler.
`replayedInputs` counts commands resent or flushed at Welcome.

A zone that restarted, moved or fell asleep under its players closes with
`GameCloseCode.RESTARTED` (4012; celld itself says 1012 when a node stops or
crashes): the connection rejoins at once with a fresh ticket. After any other
close it presents its reconnect token first. `REFUSED` (4008) follows an
Error or Kick, which says why.

`Kick(RELOAD)` and handshake
`VERSION_MISMATCH` emit `reloadRequired`; supply `reloadContent` (or call
`connection.resumeAfterReload(version)`) to rejoin with the new content.
`client.contentVersion` follows the reload, so later handoff targets and
observers present the new version; a client that patches content live
(e.g. on a `resume` with a new version) calls `client.setContentVersion(v)`.
`encodeInput(input, ctx)` receives the interpolation delay and view tick for
server-side lag compensation (`replica.interpolationDelayMs`,
`client.inputContext()`).
`connection.stats` exposes cumulative bytes/messages in and out (Delta bytes
separately) for bandwidth HUDs.

### Preparing a destination

`@hops-ops/distributed/game/preparation` works in a worker or on the main
thread. Importing it starts no workers and opens no databases. A game chooses
the prediction region, the key and the validity of the generated data.

```ts
import { PreparationPool, preparationWorker } from '@hops-ops/distributed/game/preparation';

type Job = { seed: number; x: number; y: number };
const jobs = new PreparationPool<Job, Float32Array>({
  size: 2, reserveWorkers: 1, maxSpeculativeRunning: 1, maxPrepared: 9,
  createWorker: () => preparationWorker<Job, Float32Array>(
    new Worker(new URL('./terrain-worker.ts', import.meta.url), { type: 'module' }),
    heights => heights
  )
});
const job = { seed: 7, x: 23, y: -6 };
const key = JSON.stringify([job.seed, job.x, job.y]);
jobs.prepare(key, [{ key, job }]);
const heights = await jobs.run(job, { key, priority: () => 0 });
jobs.dispose();
```

The worker replies once per job. Return `undefined` from the receiver for
progress messages. `run` promotes a prediction or joins a matching request.
Foreground work takes precedence and lower priority numbers run first.
Use immutable results when sharing a key. For synchronous rendering,
`takePrepared(key)` consumes only a completed result. Changing targets or
calling `clearPreparation()` cancels unclaimed predictions. Individual
cancelled requests reject with `PreparationCancelledError`. A single
speculative lane with no foreground work needs `reserveWorkers: 0`.

For persistence, `PersistentPureCache` takes a generator identity, canonical
input string, fixed slot count, byte limit and game-specific codec. Give each
format a separate database and store. Hash the same WASM bytes used to
generate the values. Unknown identity, collisions, corruption, storage denial
and expired deadlines fall back to the supplied generator. Only cache
deterministic output. See the [Mob Pit worker](../examples/game/client/src/mobpit/room-worker.ts).

### Measuring playable arrivals

`PlayableArrival` from `@hops-ops/distributed/game` records game-defined
gates separately from network handoff metrics. Start an attempt with
`begin(kind, destination)` and pass that ID to every `setReady(id, gate, ready)`
and `rendered(id)` call. Report a frame only after the destination was drawn.
A later attempt invalidates old callbacks. Gates can be revoked before the
first playable frame. `snapshot()` reports the gate timestamps and elapsed
`firstPlayableMs` on the same monotonic clock. The tracker never blocks input.

### Generated game clients

Rather than writing `encodeInput`, field names, event ids, correction
tables or the prediction step by hand, generate them from the zone's Rust
definitions: `distributed game-manifest` + `distributed game-client`
(see the [`distributed_game` README](../distributed_game/README.md#generated-clients))
write a typed module per zone that wraps this `GameClient` —
`createArenaClient(options)`, `playerFields(entity)`, `encodeInput`,
`sanitizeInput`, typed `on('hello', …)`. It builds on the SDK's typed
payload codec (`encodePayload`, `decodePayload`, `sanitizePayload`,
`WireType`) and helpers (`onGameEvent`, `decodeGameEvent`, `fieldNumber`,
`mergeCorrections`), which hand-written code may use directly.

**Prediction from WebAssembly.** When the zone declares its step with
`#[predict]`, `distributed game-wasm` compiles it to
`<generated>/wasm/<surface>.wasm` and the generated `create<Name>Client`
predicts with it by default (`prediction: false` turns prediction off, a
`predict` in `prediction` replaces it, `wasm` overrides where the module
is loaded from). The client exposes the step as `prediction`:

```ts
const grid = createGridClient({ url, ticket });            // loads wasm/grid.wasm
await grid.prediction?.ready;                              // instantiated
grid.prediction?.setContext({ seed, cx: 3, cy: -2 });      // steps with a context
```

Underneath, `createWasmPrediction({ source, exportName, state, context,
encodeInput })` wraps a `PredictModule` (`loadPredictModule(source)`:
URL, `file:` URL in Node, bytes, `Response` or compiled module; one
instance per URL) as a `PredictFn`. The ABI is binary: the controlled
entity's predicted fields (`PredictStateLayout`, binary32 floats), the
input payload and the context are written into the module's scratch
buffer and the next state is read back — no JSON, no allocation across the
boundary. Until the module is ready (and, for steps with a context, until
`setContext`), `predict` leaves the state unchanged; the next
reconciliation replays every pending input through the step. Cost
(Node 24 / Chrome 156, Apple silicon): ~0.8–1.2 µs per predicted step, ~8–12 µs
for a reconciliation replaying 10 pending inputs — well under 0.1 % of a
33 ms frame at 30 Hz. Bundlers emit the module as an asset through
`new URL('./wasm/<surface>.wasm', import.meta.url)` (Vite does out of the
box); with `--import-extension js` copy `wasm/` next to the emitted
JavaScript.

**Shared logic and data.** Pure functions the zone declares with
`#[game_pure]` are compiled into the same module; the generated
`create<Name>Pures()` returns one typed, synchronous wrapper per function
(plus `ready`, `loaded()`, `module()`) and shares the instance the
prediction already loaded:

```ts
const pures = createGridPures();
await pures.ready;
const cell = pures.gridCell({ seed, cx: 3, cy: -2 }); // the server's own world generation
```

Underneath, `createWasmPures(source, specs)` calls
`PredictModule.call(exportName, argBytes)` (`dg_pure_<fn>`, payload codec in
and out; calls before `ready` throw). Static data the zone exports with
`GameSurface::constant` arrives as generated constants (`constants.ts`), and
records it serves (e.g. a content pack over HTTP) get generated
`decode<Record>` / `encode<Record>` functions over `decodeValue` /
`encodeValue`.

## Protocol and security boundaries

Every accepted artifact and response is protocol v1 and carries an exact
schema/client-surface binding. Every response is also bound to a server-issued
cache scope, operation ID, and trusted-preset inventory; any supplied record
clocks or index vector are bound to that same scope. It also names the user the
scope was issued to (`extensions.distributed.user`, in the client
`replica.scope?.user`): the session's own `x-user-id`, unhashed, to that session
only, and so in the page a server renders for it; absent when nobody is signed
in. Beside it stands the tenant that this user acts in (`extensions.distributed.tenant`,
`replica.scope?.tenant`), if the session has one: a keyed hash of its organization
(`x-org-id`) and of the claims in `OidcConfig::principal_tenant_claims`, which says
nothing of their values. Unlike the cache scope, the two stay as they are when the rights
of the user or the schema change, so by them a client knows a session again.
Missing, malformed,
stale-schema, or cross-surface evidence fails closed. An exact authorized
payload without a safely comparable index vector may render, but it cannot
advance index clocks/vectors, observations, live resume, or optimistic
confirmation. Independently valid record clocks remain usable.

Every command names the cache scope it was prepared under
(`extensions.distributed.cacheScope` of the request). A server that receives it in
another session, for the cookie is another user's by now, refuses it with
`SESSION_CHANGED` before it runs or repeats anything. The page takes the session that
the answer names, and lets go of what it had under the one before. If that is the same
user in the same tenant, with other rights, the command is prepared again, and sent once
more under its id: the server decides by the rights that are there. In any other case the
call rejects with `REPLICA_COMMAND_SCOPE_INVALIDATED`, or, if an earlier attempt may have
arrived, with `REPLICA_COMMAND_TRANSPORT_AMBIGUOUS`, and its prediction is removed; a
command that an offline store keeps stays there for its user in that tenant.

OIDC credentials authorize transport requests; decoded client claims never
create cache authority, and neither does a stored [offline copy](#offline-use).
GraphQL remains the API and command proxy layer, while the service's SQL read
models remain authoritative.

Normative architecture and API decisions live in the Distributed GitKB,
including `specs/query-layer/v1/cache-engine`. They are intentionally not
duplicated as decision documents in this package.

### Deploying a change of scope

A cache scope covers the schema, the authorization rules, how the service reads a
session, and what the rules take from it. A version that changes one of them gives
every session another scope. While it is rolled out, old and new servers answer the
same page, and it never mixes rows of two scopes:

- The first answer with the new scope empties the page, which asks once for
  everything on screen.
- From then on the page stays with the new servers. It leaves an answer in the
  scope it came from, for as long as one of its requests was answered in the new
  scope within the last 30 s, and asks again after 1, 2, 4, 8, 16 and then 30 s.
  Meanwhile the query shows what it has, or `fetching`. A live query is
  `reconnecting` until its socket reaches a new server.
- With nine queries on screen and servers answering at random, half of the pages
  had everything after 4 s and 22 requests, and the slowest of 400 after 107 s and
  58 requests. A page whose requests and sockets always reach different versions
  shows all its rows, hears of no change, and sends about three requests a minute
  and opens as many streams until the rollout ends.
- If you take the version back, pages follow half a minute after the last answer
  of the new servers, or up to half a minute later.
- A command that reaches a server of the other version may be refused or end with
  `REPLICA_COMMAND_PROTOCOL_INVALID`, and the page may change its scope for it. One
  that is [kept](#commands-without-a-network) is sent again, with growing pauses,
  until it is answered by a server that agrees with the page.
- None of this delays another user. An answer for somebody else, for nobody, or for
  the same user in another organization, is used at once, and so is the first one
  after `client.invalidateAuthorization()`. An answer that names no organization may
  come from an older server. If the page was in that scope before, it goes back to it
  only as it does when you take a version back.

**The release that brings commands without a network gives every session another
scope**, as scopes cover the organization and the e-mail from then on, also of a
session that has none. Finish the servers before you serve the new client: a
command that it keeps while an old server answers is stranded if its user has an
organization (see [the limits](#commands-without-a-network)). Pages that loaded a client
from before this section do not do what it says. With two queries on screen, or a live
one, they ask without a pause until the last old server is gone. So serve a client that
does first, or keep the rollout short.

A service built with the `gateway` feature refuses a request that names another
scope. The page then asks again without naming one, so there is nothing to do.

A change of the schema is different: a loaded page was generated for the old one
and cannot use the answers of the new one. It shows an error until it is loaded
again.

## Public entry points

- `@hops-ops/distributed` — GraphQL HTTP/WebSocket, auth, and protocol
  primitives.
- `@hops-ops/distributed/replica` — replica, GraphQL transport, generated
  command runtime, and query-plan helpers.
- `@hops-ops/distributed/replica/lazy` — `createLazyReplicaCommandRuntime`
  only, so a client that loads commands on demand (the generated lazy
  `commands.ts`) keeps eager command exports out of its first import graph.
- `@hops-ops/distributed/offline` — `openOffline`, the opt-in stored copy and
  kept commands for [offline use](#offline-use).
- `@hops-ops/distributed/diagnostics` — redacted support snapshots and artifact
  inspection.
- `@hops-ops/distributed/sveltekit` — Svelte stores, island SSR composition,
  hydration, auth lifecycle, and tree-local generated bindings.
- `@hops-ops/distributed/sveltekit/vite` — public Vite plugin (GraphQL
  clients and `games` surfaces), virtual module aliases, GraphQL
  HTTP/WebSocket proxy helpers, `generateDistributedGames` /
  `checkDistributedGames`.
- `@hops-ops/distributed/sveltekit/game` — runes state for the UI around a
  game zone (`useGame`, `createGameState`) and `gameTicketSource`.
- `@hops-ops/distributed/sveltekit/game/server` — server-only
  `createGameTicketHandler` and `mintGameTicket` (session-bound zone tickets).
- `@hops-ops/distributed/game` — binary `distributed_game` zone protocol
  client: codec, `GameConnection` (handshake, reconnect, clock sync),
  interpolating `EntityReplica`, `Predictor` reconciliation (with
  `createWasmPrediction` for steps compiled from Rust, and `createWasmPures`
  for pure functions compiled alongside them) and the multi-zone
  `GameClient` with handoff, `AdaptiveDelay` and `InputPacer`.
  See `distributed_game/PROTOCOL.md`.

All other subpaths are private and blocked by the package export map.

## Pre-release clean break

The earlier pilot API and its browser cache format are intentionally unsupported.
There is no `QueryCache`, `CacheTarget`, `ListMergeSpec`, `target/at/by`
addressing, manual cache-policy map, resource wrapper, document store, legacy
command pipeline, or package-owned codegen executable.

To move an existing pilot application:

1. rerun `distributed client` and import its operation/command artifacts;
2. compose one replica through the framework adapter or core transport;
3. remove handwritten cache targets, merge/update callbacks, and invalidation
   policies;
4. discard prior browser cache and SSR payloads rather than migrating them.

Only protocol-v1 generated artifacts and server envelopes are accepted.

## Verification and release

```bash
npm ci
npm run quality
npm run release:dry-run
```

`quality` typechecks generated consumers, runs behavior and adapter suites,
packs and installs the real tarball into clean consumers, verifies bundle
boundaries, and runs `publint`. `release:dry-run` exercises npm's publish
payload without publishing.

Version tags (`vX.Y.Z`) publish with npm provenance through GitHub Actions
trusted publishing. The package currently uses `UNLICENSED` because the
repository has no top-level license file; changing that is an explicit
maintainer decision.
