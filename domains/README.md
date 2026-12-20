# Sharing a domain

A domain owns a business capability. The [Commerce pilot](commerce/README.md) keeps the code for one capability together and produces separate Rust and npm packages. Hosts can use the server, the query documents, or the default Svelte views independently.

| Source | Domain responsibilities | Application responsibilities |
| --- | --- | --- |
| `rust/` | Aggregates and invariants, versioned events, projections, read models, default grants | Register commands and models, provide repositories, verified identity, workers and integrations |
| `graphql/` | Named operations with the fields and load or live behavior the views require | Select operations and resolve variables from the authorized session or page |
| `js/` | Optional typed components, styles and client adapters | Supply commands, handle errors, choose navigation and theme |
| `Makefile` | Check the documents against a reference Rust surface and test both packages | Recompile the selected documents against the host's actual grants and schema |

## What crosses the package boundary

Ship source GraphQL documents with the npm package. The application's normal build produces the typed operations, island plan and hydration bindings. A compiled reference client carries the pilot's schema fingerprint and role selection. Copying it into an application with different projections or grants can give the wrong contract.

A Svelte view should accept rows, callbacks and slots or snippets. It can then be used with a generated host client, replaced with application UI, or tested with sample data. Only the server can grant access. The browser can preview a pending selection while it waits for confirmation.

## Choosing the next domain

Use the same test for each candidate. Can two applications mount it without importing one another's roles, game rules or routes? Does every persisted fact have one command owner and a replayable read model?

| Candidate | Reusable behavior | Work before extraction |
| --- | --- | --- |
| Relationships | Friend requests, directional blocks and mutes | Reconcile legacy communication preferences into the relationship stream. Route subsequent writes to that owner. Games consume the policy for chat, voice and party invitations. |
| Notifications | Inbox, read status and preferences | Bind the inbox query to the authenticated recipient. Separate delivery adapters from the stored notification. |
| Commerce | Catalog, subscriptions and plan access | The toolkit billing modules and the pilot have separate event contracts. Choose a source of truth and verify replay or migration before switching an existing host. |
| Game economy | Inventory, wallet and trades | Keep item rules and reward policy with the game. Exercise retries and compensation in a two-player trade before offering a default UI. |

Prove a new domain in a host with real persistence. Exercise an authorized command, a denied command, replay, SSR, a live update in a second session and recovery after reconnect. Sample clients are useful for component development and cannot establish those behaviors.
