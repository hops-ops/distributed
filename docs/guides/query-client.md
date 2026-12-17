# Generated queries for ordinary GraphQL responses

Use `@hops-ops/distributed/query` with a generated role query and an endpoint
that returns ordinary GraphQL data, including a service that
[borrows an application transaction](transactional-graphql.md). Start with
one request. Add a client for sharing results or the SvelteKit loader for
server rendering. Neither entry starts a WebSocket or a command runtime.

## One request

Generate a role client as in the [transaction example](transactional-graphql.md#client-and-replica-adoption).
Use the generated operation descriptor, also available as `Projects.artifact`
on the SvelteKit wrapper.

```ts
import { createQueryTransport, executeQuery } from '@hops-ops/distributed/query';
import { Operation_Projects } from './client/index.js';

const transport = createQueryTransport({ url: '/graphql', fetch });
const projects = await executeQuery(transport, Operation_Projects, {});
```

Pass an optional fourth argument for an abort signal. The HTTP adapter
accepts a `getAuth` callback. A custom transport receives the document,
canonical variables, request extensions and signal. Forward the role and
schema selector in the extensions, honor cancellation, and reject failed
transport requests. The server still has to authorize every read.

The client checks input variables against the generated codec and selects
the public result, including nested aliases. The compiler can add identity
columns to the wire document. Those fields stay out of the returned object
and the SSR transfer. Use one relational root per operation. GraphQL errors
reject with `QueryError`, HTTP failures with `GraphqlHttpError`. Partial
responses never populate the cache.

## Shared reads

```ts
import { createQueryClient } from '@hops-ops/distributed/query';

const client = createQueryClient({
  transport,
  scope: viewer.authorizationGeneration,
  staleTimeMs: 30_000,
  retentionMs: 60_000
});
await client.prefetch(Operation_Projects, {});
const projects = client.watch(Operation_Projects, {});
const stop = projects.subscribe(({ data, loading, error }) => {
  render({ data, loading, error });
});
```

Create one client per authorization generation. The application supplies
a public, opaque scope identifying the account, tenant, effective grants
and credential generation. Use a separate client per endpoint. On a role
change, tenant switch or logout, call `client.dispose()` before changing
credentials and construct a fresh client. Disposal clears subscribers'
data and aborts pending requests. Never share a server client between users.

- `query`, `prefetch` and subscribers share work for the same schema, role,
  operation and canonical variables. A watch starts on subscription.
- Results stay fresh for 30 seconds by default. A new read or subscription
  revalidates stale data. A watch keeps its previous data during refresh
  and clears it on failure. Call `projects.refresh()` to force a read.
- Call `stop()` when leaving the view. Unused results expire after 60 seconds
  by default. In-flight work can finish for other consumers.
- After a committed write, or on an application event, call
  `client.invalidate(Operation_Projects)`. This drops all variable variants,
  cancels pending work and refetches active views. Pass variables to target
  one result, or call `client.invalidate()` to invalidate everything.

## SvelteKit islands

Mark the operation `@load` and use the generated boundary list for the
ordinary role client. In a server layout, prepare a request-local transport
using the authenticated request's fetch. The example assumes a same-origin
endpoint using the current session cookie.

```ts
import { createQueryTransport } from '@hops-ops/distributed/query';
import { createQueryLoad } from '@hops-ops/distributed/query/sveltekit';
import { DISTRIBUTED_BOUNDARY_OPERATIONS } from '$distributed';
import type { LayoutServerLoad } from './$types';

export const load: LayoutServerLoad = createQueryLoad({
  boundaries: DISTRIBUTED_BOUNDARY_OPERATIONS,
  async prepare(event) {
    const viewer = await event.locals.requireViewer();
    return {
      session: { id: viewer.id },
      scope: viewer.authorizationGeneration,
      transport: createQueryTransport({ url: '/graphql', fetch: event.fetch })
    };
  }
});
```

The loader selects the active layout and page islands, resolves bindings
and deduplicates identical reads. Up to eight run concurrently by default
(`maxConcurrency` accepts 1–32). A failed read rejects the load and aborts
its peers. The returned `queries` seed contains public results and keys
that include the bound variables. Only bind browser-visible values. Keep
credentials in the transport and private claims on the server.

Construct a client per component tree during render and hydration. Use
the current viewer's scope from trusted page data independently of the seed.

```ts
const client = createQueryClient({
  scope: data.viewer.authorizationGeneration,
  seed: data.queries,
  transport: createQueryTransport({ url: '/graphql', fetch })
});
const projects = client.watch(Projects.artifact, {});
```

Use `$projects.data` in a component. For a parameterized island,
`watchQueryIsland(client, boundary, { params, search, session, props })`
from the loader entry resolves the same binding as the server. Recreate
the store when its inputs change. Only matching cold clients accept a
seed, and the first fresh subscription reuses it synchronously. Keep a
client for same-scope navigation if desired. A new server transfer can
initialize a fresh client. It cannot overwrite an existing client's data.

## Consistency

Each cache entry is a complete query result. Changes to one query never
rewrite rows of another. The application owns invalidation and permission
changes. Only return results safe to publish after the transaction completes.
For automatic `@live`, cross-query reconciliation, resumable subscriptions,
or optimistic commands, use the [causal replica](../../js/README.md)
with a protocol-enabled endpoint. It continues to require server evidence.
