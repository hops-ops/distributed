# Distributed domain SDK

Build the Svelte client for one domain with the framework's UI runtime,
type declarations and default stylesheet. The consuming application chooses
the views, authenticated client and allowed operations.

## Package layout

Place the client in a directory such as `web/` with a `package.json`,
a TypeScript configuration and a flat `src/` containing `index.ts` and your
TypeScript and Svelte files. Place optional named operations in a sibling
`graphql/` directory. Pin the SDK as a development dependency at the exact
framework version. Declare Svelte as a peer dependency and supply
`@sveltejs/package`, Svelte and TypeScript during the build.

Use Node 24 or later. In the client directory run the following as the
package's build script.

```sh
node --input-type=module -e "import { build } from '@hops-ops/distributed-domain-sdk'; await build()"
```

Import shared helpers with paths such as `#ui/auth.js` and `#ui/bind.js`.
The builder rewrites these imports into the packaged runtime. Import other
domains through declared package dependencies and their public exports.
Build only trusted source packages.

The output lives in `dist/`. Its entry point re-exports your client,
`provideDistributedUi` and a sorted list of available document filenames
without extensions. Expose the files your host can use in the npm export
map and the domain's `distributed.toml`. A minimal npm example follows.

```json
{
  "type": "module",
  "files": ["dist"],
  "exports": {
    ".": { "types": "./dist/index.d.ts", "default": "./dist/index.js" },
    "./styles.css": "./dist/styles.css",
    "./graphql/*.graphql": "./dist/graphql/*.graphql"
  }
}
```

The host selects documents through `distributed add`. Its own authorized
GraphQL manifest determines the generated client. The SDK supplies no
session, command service, database, navigation or domain data.

## Local verification

Run `npm ci` and `npm run quality` here. The smoke test packs the SDK,
builds a sample member from that tarball and checks its own packed exports,
Svelte component, TypeScript declarations, query and stylesheet.

## Packages with only GraphQL operations

Use `await build({ documentsOnly: true })` when the package exports the
document list and `./graphql/*.graphql` without views. This mode requires
at least one document and emits neither Svelte components nor UI bindings.
Use `await checkPackage()` after either build mode to resolve the public
exports and compare every installed operation with its source. Pin the
SDK version in devDependencies and declare cross-domain imports as normal
npm dependencies. Only the host compiles the selected operations into its
authorized client.

## Package stories and the workbench

With esbuild installed in the npm member, `distributed package preview .`
from the package root builds the client and starts the loopback preview.
`distributed package workbench` opens the same shell. From this repository,
with no path, it loads the sample inbox in `examples/domain-inbox`.
Place an authored catalog in `preview/stories.mjs` in that npm member.
Export a `title` and a `stories` array with a stable `id`, visible `name`,
Svelte `component` and optional `props` and `description`. Import the
package components through their public exports. Without stories, the CLI
preview browses the declared GraphQL contract.

Use `startPreview({ port: 0 })` from
`@hops-ops/distributed-domain-sdk/preview` in headless tests and call
`close()` when finished. Give the npm member a `test:preview` script to
include those tests in `distributed package test`.

A live story sets `live: true`. A package's `preview/host.mjs` exports
`startHost()`, returning `request(path, body)` and a `close()` function.
For the workbench, also return `workbench` with `catalog()`, `control()`,
`execute()`, `read()` and `subscribe()`. Component stories then receive a
real `UiClient` from that host: seeded reads, commands, optimistic updates
and live snapshots. Drive the packaged components through this host rather
than mocking the views.
The SDK limits those requests to the preview's origin. The optional
`describe()` supplies read-model schemas, projections, aggregates and events
for the walkthrough. A host can include a `sourceFiles` map keyed by
package-relative path. Use those keys in `readModelSource` for a shared Rust
file or `source` on individual models. Aggregates use `source`. Projections
use `source` and `mutation`. Include
compiled projection `triggers` and their read-model operations to show how
each event updates a model. Provide `database.dialect` and `database.tables`
with each table's name, model and catalog SQL statements to display the
schema the preview created. Use `runPreviewOperation()` from `./preview/client`
to trace the story's actual GraphQL requests in the inspector.

For a package that has a Rust catalog and no story host, provide
`rust/examples/<package>_architecture.rs`. Call
`distributed_domain_support::preview::describe` with the read models,
their source path and the package's compiled projection descriptors. Print
the returned JSON. The CLI finds aggregate, event and saga declarations in
the package's Rust source. The SDK uses the exported DDL to create an empty
SQLite schema and displays the table and index definitions SQLite records.

A local package host can provide a `preview.json` workflow and point
`DISTRIBUTED_PREVIEW_RUNNER` at its Rust preview executable. The workflow
selects a bundled GraphQL document and supplies the action and read-result
labels. Use `preview/workflow-view.svelte` to adapt projected rows to the
package's Svelte components. Install `jose` alongside the JS preview tools
to sign the loopback host's demo session. The playground uses the host's
read-only endpoint.

Workflow definitions can include additional live `scenarios`. Each has
its own ID and its own local host session, with optional additional
read documents and named command actions. The preview groups live
workflows separately from GraphQL operations and reads each scenario's
mounted projections and database catalog in the walkthrough.

## License

The SDK and the UI bindings and styles it bundles are covered by the [MIT license](LICENSE).
