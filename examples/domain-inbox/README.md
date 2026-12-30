# Sample inbox domain package

A complete domain package for the Distributed workbench: Rust commands and
read model, GraphQL documents, Svelte components, and a fixture host that
implements the `UiClient` contract.

## Open the workbench

From the repository root, after installing the JS member:

```bash
cd examples/domain-inbox/web
npm install
cd ../../..
cargo run -p distributed_cli --bin distributed -- package workbench
```

The workbench opens the Inbox story with seeded messages. Switch scenario,
actor, theme, viewport and connection from the toolbar. Mark a message read
to see the optimistic update, then the inspector records the command. The
**Incoming delivery** scenario pushes a live snapshot after a short delay.

**Seeded fixtures** is the default host. **Live runtime** starts
`inbox-preview`, the same domain on SQLite, and reads that service.

## Package commands

```bash
distributed package inspect examples/domain-inbox
distributed package preview examples/domain-inbox
cargo test -p distributed_domain_inbox --lib
```
