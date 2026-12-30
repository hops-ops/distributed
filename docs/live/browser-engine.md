# Can the live engine run in the browser

A feasibility study at `05544aeb6`, 2026-12-30. The plan is to compile the Rust
live-query engine to WebAssembly, run it in the browser client, delete the
TypeScript that does the same job, and make offline use work again. This report
measures whether that fits and says how to cut the work.

Each finding says how it is known: **measured** (a command below prints it),
**read** (in the code or its history) or **inferred** (neither; check it before
relying on it).

## Short answer

- **It fits.** The part a browser needs is the row filter, the ordering and the
  page rules. That is 44,316 bytes of WebAssembly, 17 KB as brotli. It agrees
  with SQL on every case of the shared corpus and decides a row faster than the
  TypeScript does.
- **Do not ship the router.** `src/graphql/live_engine.rs` finds which of a
  million waiting reads a changed row can alter. It more than triples the
  module, and a page has a few dozen lists: testing a row against each costs a
  few microseconds.
- **The engine cannot replace the TypeScript yet.** It has no `order_by`, no
  pages and no client `where`. The origin needs the first two as well, for
  difference frames.
- **The budget has 675 bytes left.** A `.wasm` file is not counted, but the 2 KB
  of JavaScript that calls it is. Something must leave the main bundle first.
  The cheapest thing to move is the filter and list code itself: it only runs
  while a command is pending, and commands already load as a separate chunk.
- **WebAssembly is not needed for difference frames or for offline use.** Both
  can be built and shipped on the TypeScript that exists. That makes it the
  last step, and the one that can be dropped.
- **It makes the download larger, not smaller**: about 9 to 13 KB more as brotli.
  The budget test shows a saving only because it does not count the `.wasm` file.

## 1. What the browser client does today

The client keeps a *replica*: a normalized cache of rows, plus one ordered list
of row keys per query (an *index*). The server sends whole results. A command
puts an *optimistic layer* (its predicted row changes) on top until the server
proves the command's effect.

**What the server sends** (read, `tests/fixtures/protocol-envelope-v1.json`).
Every live frame is the complete result, plus for each row an opaque key, an
incarnation and a revision; for the whole read its positions; the ids of the
commands it includes; and the scope it was authorized for. There are no
differences.

**What the client works out itself** (read). While a layer is pending, the
replica applies the predicted changes to the confirmed rows and then decides,
for every affected list, one of three things: write this new order, unchanged,
or *stale* (only the server knows; ask it again). With no pending layer and no
recently confirmed command it decides nothing, because a full result already
says what is in the list and where.

**What is in the bundle** (measured, entry `js/src/sveltekit/index.ts`, the one
with the budget):

| Part | Unminified | Minified | Duplicates |
|---|---:|---:|---|
| `js/src/replica/query-plan/`: filter, order, page rules | 39,828 | 20,124 | `src/graphql/filter.rs` and the SQL compiler |
| `js/src/replica/index-maintenance/`: list decisions | 35,992 | 17,066 | nothing yet; the origin needs the same rules for `limit` and `order_by` |
| `js/src/replica/projection-delta/`: predicts what a command changes | 36,527 | 17,798 | `src/graphql/projection_delta/` |
| Replica, cache, identity, optimistic layers | 337,124 | 148,763 | |
| SvelteKit adapter, transport, protocol | 147,042 | 74,979 | |
| Svelte itself | 121,605 | 40,947 | |
| Added by esbuild | 6,207 | 1,071 | |
| **Whole bundle** | **724,325** | **320,748** | |

As brotli the minified bundle is 81,121 bytes.

**WebAssembly today** (read). The client package contains none. It loads modules
that belong to the application: pure functions built with `wasm-pack`, which
exchange JSON text and are used by predictions
(`js/src/replica/projection-delta/wasm-pure.ts`), and game modules with a plain C
interface (`js/src/game/wasm-prediction.ts`). `wasm-pack` is a tool of the CLI
now, no longer a peer dependency of the package.

## 2. Does the engine compile, and how big is it

`tests/live-engine-wasm/` compiles the framework's own `src/graphql/filter.rs`,
`src/graphql/live_engine.rs` and table metadata for `wasm32-unknown-unknown`. It
imports nothing from the page.

### What does not compile, and why

- **The `graphql` feature as a whole** (measured): `mio`, the socket library
  under tokio, has no browser version. The feature also brings a web server, an
  HTTP client and token verification (read).
- **The engine file is clean** (measured: it compiles unchanged). It has no
  threads, no clock, no tokio and no database types. Those are in
  `src/graphql/subscribe.rs`.
- **One seam leaks** (read). The engine takes `BindValue`, `parse_claim` and the
  result evidence from `src/graphql/compile/`, and that module also imports
  `async_graphql::Value` and the request session. The spike copies those few
  types. The real work has to move them to where both sides can use them.

### Sizes

All measured. `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`,
`panic = "abort"`, no debug information, then `wasm-opt -Oz` (version 117).

| What is in it | Arguments as | rustc | after `wasm-opt` | gzip | brotli |
|---|---|---:|---:|---:|---:|
| Filter | binary | 41,453 | 38,995 | 17,641 | 15,291 |
| **Filter + lists** | **binary** | **47,045** | **44,316** | **19,992** | **17,234** |
| Filter + router | binary | 150,486 | 143,313 | 68,218 | 59,156 |
| Filter + router + lists | binary | 155,331 | 148,031 | 70,380 | 60,815 |
| Filter | JSON | 157,832 | 149,225 | 61,987 | 53,311 |
| Filter + router | JSON | 265,349 | 252,263 | 111,555 | 94,751 |
| Filter + router + lists | JSON | 270,543 | 257,169 | 113,573 | 96,277 |

*Lists* is a 136-line prototype of `order_by` and first pages, written for this
study so that the size covers what the TypeScript does for one table. It has no
relationships, no offsets and no memory of confirmed commands. A full port of
`js/src/replica/index-maintenance/engine.ts` (1,356 lines) will be larger; I
expect tens of kilobytes before compression, not hundreds (inferred).

Optimising for speed does not pay: filter + lists is 46,057 bytes at `s` and
60,549 at `3`.

### What the bytes are

Measured with `twiggy`, before `wasm-opt`:

| Source | Filter + lists, binary | All, JSON |
|---|---:|---:|
| Reading JSON (`serde`, `serde_json`, derived code) | 0 | 90,070 |
| `live_engine.rs` and the generic code it creates | 0 | 47,569 |
| Constant data | 3,253 | 36,123 |
| Decoding arguments | 17,684 | 20,914 |
| Number and text formatting and parsing | 3,289 | 18,758 |
| `BTreeMap` and sorting | 2,864 | 22,645 |
| Allocator | 8,469 | 9,071 |
| **`filter.rs` itself** | **3,275** | **5,252** |
| **Lists** | **2,897** | **3,211** |
| Rest of the standard library | 9,183 | 35,883 |

- The rules are 6 KB. Everything else is getting values in and out.
- **`serde_json` is the one dependency worth cutting**: reading JSON costs about
  110,000 bytes. The replacement is a 163-line binary reader
  (`tests/live-engine-wasm/src/compact.rs`). Only the parser and the derives go;
  its `Value` type stays, because the filter evaluates it.
- `regex` and `chrono` are not in it at all. Patterns (`like`) and most
  timestamp comparisons are answered "undecided".
- Text formatting is already small. The nightly standard library without panic
  messages could save a few kilobytes more (inferred, not built).

### The budget

Read and measured, `js/tests/browser-bundle.test.mjs`. It bundles
`js/src/sveltekit/index.ts` with esbuild, **unminified**, Svelte included, and
requires `outputFiles[0]` to be under 725,000 bytes. Today it is 724,325, so
**675 bytes** are free.

| How the module is attached | Counted |
|---|---|
| `new URL('./engine.wasm', import.meta.url)`, as the games do | No. The file is not even looked at |
| `import` without a loader | The build fails |
| `import` with the `binary` loader | Yes: 59,207 bytes, as text inside the JavaScript |
| The JavaScript that calls it | Yes: 2,307 bytes by hand, 8,094 from `wasm-bindgen` |

With the `file` loader the `.wasm` file becomes `outputFiles[0]`, so the test
would measure the wrong file without failing. If the module ships, the test
should name the file it checks and get a second limit for the `.wasm` file.

What leaving would free (measured by emptying the modules):

| Main bundle | Unminified | Room | Minified, brotli |
|---|---:|---:|---:|
| Today | 724,325 | 675 | 81,121 |
| Without `query-plan` | 684,467 | 40,533 | 76,628 |
| Without `query-plan` and `index-maintenance` | 648,097 | 76,903 | 72,471 |

What a visitor downloads, as brotli, against 81,121 bytes today:

- if both leave: 72,471 + 539 (the loader) + 17,234 = **90,244**;
- if only `query-plan` leaves: 76,628 + 539 + 17,234 = **94,401**.

The truth will lie between, because part of `index-maintenance` stays in
TypeScript (see section 6), and above it by whatever the full port adds.

### Speed and agreement

- **Agreement** (measured). Every variant gives the expected answer (yes, no or
  undecided) for all 286 cases of
  `tests/fixtures/client-query-plan-corpus.json`: 2,574 row decisions and 281
  ordered pages. Those expectations are also held against SQLite, Postgres and
  the TypeScript. The list prototype was also compared with filtering and
  sorting from scratch after each of 5,000 random edits of a five-row page: it
  was right whenever it answered, and asked for the server 690 times.
- **Speed** (measured in node, not in a browser, on a machine with a load of
  70 to 110 on 18 cores; the best of 50 rounds, and the lowest of about ten
  runs):

| | Time |
|---|---:|
| Decide one row, WebAssembly, passing the row included | 1.8 us |
| Decide one row, TypeScript | 7.1 us |
| Move one row in a list of 1,000 | 34 us |
| Route one change past 100 waiting reads (JSON) | 4.8 us |

  In every run the TypeScript was slower, by 3 to 10 times. Neither is slow
  enough to notice. Speed is not a reason to choose.

### If the interfaces change

Pull request #599 rewrites the engine and extends the filter. With its
`filter.rs` and table metadata, filter + lists is 44,708 bytes (17,464 brotli)
and still passes the corpus (measured). So nothing here depends on which of the
two lands. The router's size would change; the advice not to ship it would not.
#599 also translates a client `where` into the engine's filter, but from
`async_graphql::Value`: a browser needs the same translation from plain JSON.

## 3. What the server has to send

**The row policy already arrives** (read). For each table the generated client
holds one of `unrestricted`, `predicate` or `server_only`:

- A policy is exported as a `predicate` only when every table and column in it
  is visible to that role (`src/graphql/surface/application.rs`). It names
  claims; it never contains their values.
- The values arrive with each response as *trusted presets*, inside the scope
  the server signed.
- The compiler adds the columns that the policy, `where` and `order_by` read to
  the query as hidden fields (`distributed_cli/src/client_compiler/graphql/query_plan.rs`),
  so the browser can evaluate them. It can only add columns the role may read.

Nothing new is needed here. The browser may run a policy only over rows the
server chose to send it, or that the user's own command creates.

**What must stay on the server** (read): policies that reach through another
table, policies that name a hidden column or a claim that is not exported, and
`like`, JSON and timestamp comparisons. For those the browser already answers
"undecided", and the list waits for the server.

**What is missing is the difference frame.** Proposed content:

| Field | Why |
|---|---|
| The frame it applies to, and its own number, counted per subscription | A lost or repeated frame must be noticed. **It must not be a table position**: a number that moves with other people's rows reveals their activity. That is why a read with a row policy gets no cursors today |
| Changed rows: model, key fields, revision, and the selected columns that changed | The replica stores rows by key and refuses older revisions |
| Per list, in order: remove at place *n*, insert key at place *n* | **The server decides membership and order**, so the browser runs no filter to apply a frame, and `server_only` policies need no special case |
| The command ids the frame includes | Without them an optimistic layer never retires |
| `reset`, with a complete result | First frame, after a reconnect, and whenever the server cannot tell |

Rules that go with it:

- A row that leaves is only "removed from your list". Whether it was deleted,
  reassigned or hidden must not be sent.
- A row that enters brings all its selected columns; a row that stays brings
  only the changed ones. Column permissions apply to every entry.
- A change to rows the reader may not see sends nothing, not even an empty
  frame.
- Numbers built from a stored row must equal what SQL returns. Postgres `jsonb`
  returns a float from 1e16 up as an integer, and timestamps are spelled
  differently (`tasks/incremental-live-6`). Otherwise an offline copy differs
  from the server by one spelling and is never byte-equal.
- The first version should send a complete result after every reconnect. Resuming
  differences needs history on the server and is a separate decision.

## 4. Offline use

### What was there

Commit `18d46c4ba` (2026-11-25) removed 1,132 lines under an owner decision, not
because of a defect. They were 22,184 bytes of the bundle (measured), so they do
not fit in the main bundle today either.

- **Stored replica**: IndexedDB, confirmed rows only, off unless a model was
  marked safe to store, one entry per user scope.
- **Command queue**: the exact request was stored before it was sent, sent again
  in order with its original command id, and removed when the server answered.
  The server's command ledger makes a repeat harmless: it returns the first
  answer.

### What was unfinished

All read in the code before that commit.

| Gap | Effect |
|---|---|
| Nothing outside the tests called it | No application had offline use |
| Loading the stored replica needed the scope from a server response | **A page opened offline showed nothing** |
| Predicted changes were not restored after a reload | Queued edits vanished from the screen until they were sent |
| Any answer it did not recognise was final | **A 401 from an expired sign-in deleted the queued command** |
| `in_progress` and `expired` counted as accepted | A command could leave the queue before its outcome was known |
| The key included the schema hash | After a deployment, queued commands were neither sent nor reported |
| No coordination between tabs | Two tabs could number and send commands out of order |

Two server facts matter for a new design (read, `src/command_ledger/record.rs`):

- A receipt older than 30 days becomes a marker that answers `expired`. The
  command does not run twice, but its result is gone.
- The same command id with a changed contract is a *conflict*. After a
  deployment that changes a command, resending an attempt that did reach the
  server is refused, so its status must be asked first.

### Smallest design that works

One database per application and signed-in user, with two stores: `replica` and
`commands`.

1. **One writer.** A browser lock (`navigator.locks`) elects the tab that saves
   and sends. The others read, and hand it their commands through the database.
2. **Save** the confirmed rows and lists shortly after they change, with their
   scope. Predicted changes are not saved; they are computed again.
3. **Open offline.** The application says who is signed in; the copy opens only
   for the same user and before a limit it was saved with. The first server
   response confirms the scope or deletes the copy. Signing out deletes both
   stores. This is the one new trust decision (see the risks).
4. **Queue** the command's id, name and input, not the request. At start, prepare
   each again under its own id. That restores the prediction and survives a
   deployment. An input the new contract refuses stays, marked as needing the
   user.
5. **Send** one at a time, in order. Ask for the status first if it may have been
   sent before. Remove a command only for an answer the server recorded. No
   network, 401 or an unknown answer pauses the queue; nothing is dropped in
   silence.
6. **Converge.** When the queue is empty, every open list takes a complete
   result. A rejected command's prediction is removed and the application is
   told.

Offline covers what the user has already looked at. A list that was never loaded
is reported as unavailable, not as empty.

The code belongs in its own entry point (`@hops-ops/distributed/offline`), so
applications that do not use it pay nothing for it.

### How to test it

*Converged* means: no command queued, no prediction pending, and for every open
query the canonical JSON the replica returns equals, byte for byte, a fresh
query's answer. The same must hold after closing the page and opening the copy.

- **Model test**, `js/tests/`, next to `js/tests/cache-engine-random.test.mjs`:
  several clients, a small in-memory server with a command ledger, and a fake
  IndexedDB. A seed chooses edits, disconnects, lost answers, reloads, a second
  tab, an expired sign-in, a rejected command and a changed contract. It checks
  convergence, that each command took effect at most once, in each client's
  order, and that no command disappeared unreported. Fast enough for every pull
  request.
- **The same scenarios against the real server**, a few seeds: the test starts a
  Rust server as `js/tests/game-e2e.test.mjs` does. This finds the differences a
  model server hides, above all in number and timestamp spelling.

`tests/graphql/graphql_live_oracle/` stays the judge of the server's frames. The
order in which clients reconnect changes which edit wins; it must not change
that everyone ends equal to the server.

## 5. Keep the TypeScript, or compile the Rust

| | Keep the TypeScript | WebAssembly |
|---|---|---|
| Download (brotli) | 81,121 | 90,244 to 94,401 (+11 to 16%), plus the rest of the port |
| Main bundle, as the budget counts | 724,325, or about 648,000 with the rules loaded with commands (step 1) | The same after step 1 |
| Filter and order agree with SQL | Proven today: 286 cases, four implementations | Same proof, and one implementation less |
| List rules agree | **No shared test today** | One implementation, still needs the test |
| A new filter rule | Written twice, plus a corpus case | Written once |
| Start | Immediate | Loaded first; until then, "ask the server" |
| Deployment | Nothing | Bundlers must ship the file; a strict content security policy needs `wasm-unsafe-eval` |
| Debugging | Ordinary | Harder |

**The cost of a disagreement is smaller than it looks.** With difference frames
the server decides membership. The browser's own rules only place the user's own
pending edits. A mistake shows a row in the wrong place until the server
answers. It is never saved, and it cannot reveal anything. Offline, it lasts
until the next connection.

**I would choose WebAssembly, by a narrow margin, and do it last.** The origin
has to get list rules in Rust anyway, so the TypeScript would be a second copy of
1,356 difficult lines that no shared test covers. The filter half is not the
argument: that duplication is already under control. Smaller size and speed are
not arguments either.

**What would change my mind:**

- The shared list corpus (step 2) passes on the TypeScript with few fixes, and
  the origin's list rules end up shaped for SQL refills and not for a browser.
  Then there is nothing to share.
- An application needs a content security policy without WebAssembly.
- The full port passes about 40 KB of brotli.

Either way the corpus comes first. It is the proof in one case and the
acceptance test in the other.

## 6. The work, one pull request per step

| # | Step | Waits for |
|---|---|---|
| 1 | Load the filter and list rules with the command chunk. Frees up to 76,000 budgeted bytes and gives WebAssembly a place to load | Nothing |
| 2 | Shared list corpus: a query, a list, a row change, and the list SQL gives or "ask the server". Generated in Rust, held against the TypeScript | Nothing |
| 3 | Offline: stored replica and opening it offline, as its own entry point | The owner's answer on trust (risk 1) |
| 4 | Offline: command queue, with the model test | 3 |
| 5 | Difference frame in the protocol, with a fixture written by Rust | `tasks/incremental-live-6` |
| 6 | The replica applies difference frames | 1 and 5 |
| 7 | Convergence test against the real server, with difference frames | 4 and 6 |
| 8 | Filter, engine and their value types compile without the `graphql` feature; CI builds them for `wasm32` | #599 and #609, which change the same files |
| 9 | List rules in Rust, used by the origin, held to the corpus from step 2 | 2, 8 and `tasks/incremental-live-6` |
| 10 | The browser uses them; delete `query-plan` and the list placement in `index-maintenance`; a size limit for the `.wasm` file | 1 and 9 |

Steps 1, 2 and 3 can start now, side by side. Offline use (3, 4) does not need
the server work: it runs on whole results. Step 10 can be dropped without losing
anything a user sees.

Step 1 is read, not tried: with no pending command the list code decides
nothing, but it also registers every query when it opens, and that has to be
done late when the chunk arrives.

What stays in TypeScript after step 10: the row cache, optimistic layers,
relationships between rows, and the 30-second memory of confirmed commands.

### Risks

1. **Opening stored data before the server has confirmed who is asking.** Today
   the client forbids it on purpose: "State never authorizes its own scope"
   (`js/src/client.ts`). Offline use needs an exception, and private rows end up
   on the disk of a possibly shared computer. The owner should decide what counts
   as signed in while offline, how long a copy lives, and whether storing is
   opt-in per table as before.
2. **List rules have two authors and no common test.** Windows on the origin and
   placement in the browser are about to be written separately. If step 2 comes
   late, WebAssembly means a rewrite and TypeScript means drift.
3. **Loading WebAssembly in real applications.** It starts asynchronously while
   the replica is synchronous. Chrome refused to compile more than 4 KB
   synchronously on the main thread until 2023 ([raised to 8 MB][sync]). Vite's
   dependency pre-bundling and content security policies also need checking.
   "Undecided until loaded" is a safe answer online, but not for a page opened
   offline: there the module must be in the offline cache too.

[sync]: https://chromium.googlesource.com/chromium/src/+/d1a1a8fdd9b28feaf5d3accc0578092444a1083e

### Not measured

- Anything in a real browser: start time, memory, phones, Safari.
- The size of a complete port of the list rules, and of the code that applies
  difference frames.
- How large difference frames are: they do not exist yet.
- A standard library built without panic messages (needs a nightly toolchain).
- Whether step 1 costs a visible delay on the first command.

## Reproduce

```bash
# Sizes (needs the wasm32-unknown-unknown target, wasm-opt and brotli;
# pass other levels as arguments: sizes.sh s 3)
CARGO_BUILD_JOBS=4 tests/live-engine-wasm/sizes.sh

# Agreement and speed, for any of the built variants
(cd js && npm ci && npm run build)
node tests/live-engine-wasm/check.mjs target/live-engine-wasm/sizes/compact-lists-z.wasm
node tests/live-engine-wasm/check.mjs target/live-engine-wasm/sizes/json-all-z.wasm

# The bundle, and the bundle without the rules
node tests/live-engine-wasm/bundle.mjs
node tests/live-engine-wasm/bundle.mjs js src/sveltekit/index.ts 'replica/query-plan/'
node tests/live-engine-wasm/bundle.mjs js src/sveltekit/index.ts 'replica/(query-plan|index-maintenance)/'
node tests/live-engine-wasm/bundle.mjs tests/live-engine-wasm loader.mjs

# The removed offline code: the replica/persistence/ line
mkdir -p target/before && git archive 18d46c4ba^ js/src | tar -x -C target/before
node tests/live-engine-wasm/bundle.mjs target/before/js src/replica/persistence/idb.ts

# Why the whole feature does not compile
cargo check --lib --no-default-features --features graphql --target wasm32-unknown-unknown

# What the bytes are
cargo install twiggy --root target/tools
target/tools/bin/twiggy top -n 60 target/live-engine-wasm/sizes/compact-lists-z.linked.wasm
```

Three numbers come from throwaway code that is not on the branch:

- `wasm-bindgen`'s 8,094 bytes: version 0.2.130, `--target web`, for one struct
  with four methods that take bytes, bundled by the same esbuild.
- The "how the module is attached" table: a one-line file per row, bundled with
  `outdir` set.
- The #599 build: the same crate with `src/graphql/filter.rs`, `src/table/` and
  `src/read_model/change.rs` from `9b8c9cece`.

The groups in "What the bytes are" add up `twiggy`'s function names by crate and
module, so a function shared by two groups is counted in one of them.
