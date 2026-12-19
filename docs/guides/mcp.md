# MCP server

`distributed_mcp` exposes a **curated** set of commands, queries and read
models as a [Model Context Protocol](https://modelcontextprotocol.io)
server. Applications register each tool and resource. The crate never walks
the `Service` inventory and publishes every command.

## Register a surface

```rust,ignore
use distributed_mcp::{
    BearerApiKeyAuthenticator, CommandTool, InputSchema, McpServer, QueryFn, QueryTool,
    ReadModelResource,
};

let server = McpServer::builder("todos")
    .authenticator(
        BearerApiKeyAuthenticator::new()
            .rbac_bearer("alice-token", "alice", ["user"])?,
    )
    .command_host(service)
    .command(
        CommandTool::new("todo_create", "todo.create")
            .description("Create a todo")
            .input_schema(InputSchema::object())
            .require(["user"]),
    )
    .query(
        QueryTool::new("todos_list", QueryFn(|_args, _principal| async move {
            Ok(serde_json::json!({ "todos": [] }))
        }))
        .require(["user"]),
    )
    .resource(
        ReadModelResource::new("todos", "distributed://todos/{todo_id}", handler)
            .require(["user"]),
    )
    .build()?;
```

Each entry carries a name, description, JSON Schema (`InputSchema::from_value`
or `InputSchema::of::<T>()` with the `schemars` feature) and the
permission/scope list the caller must hold. `tools/call` checks `arguments`
against that schema (`type`, `required`, `properties`, `additionalProperties`,
`items`, `enum`) before the handler runs.

## Principals and permission gating

[`McpPrincipal`] is the authenticated caller. Built-in adapters:

| Adapter | Use |
|---|---|
| `RbacPrincipal` | `distributed` RBAC: subject + roles on the command `Session` |
| `FrameworkPrincipal` | A verified `Session` and `VerifiedPrincipal`. Keeps organization and row-policy claims. MCP scopes are an extra curation filter. |
| `MachineUserPrincipal` | Machine-user id + entitlements/scopes. Call `with_roles` to assert `distributed` command roles. |
| `BearerApiKeyAuthenticator` | `Authorization: Bearer`, `Authorization: ApiKey`, or `X-Api-Key` |

A permission matches a role **or** a scope. `tools/list` and
`resources/list` omit entries the principal cannot use. `tools/call` and
`resources/read` run the same check again and return JSON-RPC `-32003`
(`forbidden`) when it fails. Missing or unknown credentials fail closed
(`-32001` / HTTP 401).

Command tools dispatch through `distributed::command_dispatch::CommandHost`
with the principal's `Session` and `VerifiedPrincipal`. Pass `commandId` next
to `arguments` on `tools/call` so a retry of the same logical command replays
the ledger receipt. The ledger scopes that ID to the authenticated principal.
When `commandId` is omitted, the server generates a fresh UUIDv7.
`McpServerBuilder::command_from_service` takes the input schema and roles
from the service's typed command contract.
`McpServerBuilder::command_matching_service` rejects a caller-supplied
schema that does not match that contract. Query tools and resources call
the handlers the application registered. With the `graphql` feature,
`GraphqlQuery` and `GraphqlResource` run through `GraphqlEngine`, so role
grants and row policies match a GraphQL query by the same session.
`McpServerBuilder::graphql_commands` sends curated command tools through
that same engine, so eventual commands receive the protocol authority
GraphQL mutations already use.

## Protocol and transports

JSON-RPC 2.0 methods: `initialize`, `notifications/initialized`, `ping`,
`tools/list`, `tools/call`, `resources/list`, `resources/read`.

- **Streamable HTTP** (feature `http`): `distributed_mcp::mcp_router(server)`
  serves `POST /mcp` on axum. Identity comes from `Authorization` or
  `X-Api-Key`. A request that sends `Origin` is accepted only when that
  value is in `McpServerBuilder::allowed_origins`; native clients omit the
  header. `GET /mcp` is 405 (no standalone SSE stream).
- **Stdio**: `server.serve_stdio(principal).await` for a local CLI or agent.
  The process owner configures the principal.

`tests/e2e-ui` mounts this HTTP transport at `POST /mcp` on the public
gateway. The suite signs in with the same OIDC bearer as GraphQL, then
checks permission-scoped tool discovery, command dispatch and replay,
grant revocation, and owner-filtered todo reads. Mob Pit opts in one
viewer-scoped read (`xpMyRank`) and leaves administrative operations off
the catalog.

## Tests

```bash
cargo test -p distributed_mcp --all-features
```

[`McpPrincipal`]: ../../distributed_mcp/src/principal.rs
