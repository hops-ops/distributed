# Local game diagnostics

Run from the Distributed repository root with Node.js 24.2+ and npm. On a fresh
checkout, install the SDK dependencies once with `npm ci --prefix js`. The
example uses the real binary client and a scripted, in-memory pair of rooms.
It needs no live server, account or player save.

```sh
npm run build --prefix js
node --test js/game-tools/*.test.mjs
node js/game-tools/mobpit.mjs describe
node js/game-tools/mobpit.mjs play '{"scenario":"mobpit"}'
node js/game-tools/mobpit.mjs record '{"scenario":"mobpit"}'
node js/game-tools/mobpit.mjs record '{"scenario":"mobpit-altered"}'
```

Each command prints one JSON result. Use the two returned `run` handles as
`A` and `B` below. The deliberate difference is `x` changing from 5 to 6
at tick 2 of the first transfer to `pit.1.0`. An unsuccessful verdict
(including this difference) exits with code 1. Try `mobpit-fail` to drop an
input or `mobpit-missing` to omit a required observation.

```sh
node js/game-tools/mobpit.mjs inspect '{"run":"A"}'
node js/game-tools/mobpit.mjs diff '{"run":"A","other":"B"}'
```

For MCP over stdio start `node js/game-tools/mobpit.mjs --mcp` from the same
directory. Configure the same report store in both processes. The MCP tools
use the prefix `game.` and the same argument objects as the CLI.

| Operation | Arguments | Result |
| --- | --- | --- |
| describe | optional scenario | Registered descriptors |
| check | scenario | Validate the descriptor before creating a fixture |
| play | scenario | Fresh run with per-check verdicts |
| record | scenario | Fresh run plus a local report handle |
| inspect | run | Transfer attempts with room-local ticks and acknowledgements |
| replay | run | Compatible recorded observations without running the game again |
| diff | run, other | First differing field of compatible recordings |
| profile | run | Recent samples, evictions and missing measurements |
| capture | run | Driver checkpoint, numeric in this example |

## Register a game

Follow [register](mobpit.mjs) to build `registry([{ scenario, driver }])` and
pass it to `main` from [cli.mjs](cli.mjs). Register trusted local code.
Callers can select names and handles only. The version 1 descriptor declares
a GameSurface name, schema 3 and protocol 1, a driver and fixture, roles,
ordered steps, checks and a timeout of up to 300,000 ms.

- `driver.run({root, signal, step, record, fixture})` uses the temporary root,
  observes cancellation, calls `step(action)` in order and releases resources
  in `finally`. The runner removes the root. Return a `checks` object keyed by
  check ID. Booleans report observations. Explicit `'skipped'`, missing or
  invalid observations report reasons. Every required check must pass.
  An optional false observation also fails the run.
- `driver.project(result, record)` selects safe trace, samples and capture
  fields. For recordings include `recordTrace(driver.meta(fixture), fields, rows)`.
  Replay verifies build, schema, content, config, initial state, seed and fault
  schedule. Use public aliases and exclude tickets, raw frames and private data.

## Bounds and cleanup

[SampleWindow](trace.mjs) defaults to 5 seconds and 65,536 serialized bytes.
Unavailable instruments read as `null`. A recording admits 4,096 observations,
64 registered scalar fields and 256 scheduled faults. The saved report limit
is 8 MiB. The doorway uses a manual clock and skips screenshots. Run a fresh
fixture to verify new behavior.

Reports persist in `~/.local/state/distributed/game-tools` or the private
directory set by `DGT_STORE`. Remove individual `<run>.json` files after review.
For disposable sessions set `DGT_STORE` to a fresh directory with permissions
0700 and remove that directory when finished.
