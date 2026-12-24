# distributed_mcp

Expose a curated set of `distributed` commands, queries and read models as a
[Model Context Protocol](https://modelcontextprotocol.io) server.

Applications register the tools and resources they want MCP clients to see.
Nothing is auto-exported from the `Service` inventory. `tools/list` and
`resources/list` hide entries the authenticated principal cannot use;
`tools/call` and `resources/read` re-check the same permission before
dispatch.

See [docs/guides/mcp.md](../docs/guides/mcp.md).
