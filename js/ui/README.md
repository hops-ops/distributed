# `@hops-ops/distributed-ui`

Client-only Svelte 5 components for Skool/Circle-style community apps and
`distributed_game` menus, powered by Distributed sessions, commands, and live
read models.

The package ships no server runtime. Hosts supply a [`UiClient`](./src/runtime/types.ts)
binding: session, command execution, live events, and read-model refresh.
Adapters for the causal replica live in the root export
(`createReplicaUiClient`). Tests and demos can use `createMemoryUiClient`.

## Source

The [domain packages](../../domains/README.md) own the Svelte views and their state types. The compatibility build assembles them into `src/domains/` during install, check and build. Edit each domain’s `js/src/` directory. The shared runtime stays in `src/runtime/`.

## Install

```bash
npm install @hops-ops/distributed-ui svelte
```

Import a domain subpath so unused surfaces stay out of the bundle:

```ts
import { PresenceDot, OnlineRoster } from '@hops-ops/distributed-ui/presence';
import { PartyRoster, TradeWindow } from '@hops-ops/distributed-ui/game';
import '@hops-ops/distributed-ui/styles.css';
```

Subpaths: `.`, `./presence`, `./notifications`, `./social`, `./learning`,
`./community`, `./engagement`, `./access`, `./game`.

## Optimistic commands

Every mutating component generates an idempotent command id, applies the
preview immediately, and rolls the preview back when the command is rejected
or fails. Duplicate live events are ignored. `history_gap` and reconnects
refresh the confirmed read model.

## Host bindings

```ts
import { provideDistributedUi, createReplicaUiClient } from '@hops-ops/distributed-ui';

provideDistributedUi(
  createReplicaUiClient({
    session: () => ({ userId, displayName, role, tenantId, status: 'authenticated' }),
    replica: client.replica,
    execute: async (request) => {
      // Dispatch the matching generated command with request.commandId.
      return { status: 'succeeded', commandId: request.commandId };
    }
  })
);
```

Components also accept a `client` prop when context is not available.
