# Application and gateway check, at `05464d5f4` and `84826d8c7`

The check of [2026-12-30](e2e-check.md) and [2026-12-31](e2e-check-2.md) a third
time, on 2027-01-01. Since the second one the branch gained gateways that relay
differences, one shared live implementation for the native and the Worker
gateway, users with the same read sharing one execution, and the offline store
in the JS client. So this time the gateway suites were run as well, and the
application was also put behind a real Worker gateway. Applications and tests
are meant to need no change: none was made.

While it ran, the branch moved from `05464d5f4` to `84826d8c7`, which changes
which commits wake a live read and when it answers. Nothing changed in the
gateways, in `js/` or in `tests/e2e-ui`. The browser suite and the two-user
checks were run again there. The two are reported apart.

## Result

Partly passed, at both. No failure was traced to the branch, but the machine
was so loaded that a clean full run was the exception.

| | `05464d5f4` | `84826d8c7` |
|---|---|---|
| Browser suite, Postgres, default delivery | 21 of 21 in memory; 16 and 20 of 21 on the suite's container | **no clean full run**: at best 18 of 21 |
| Browser suite, Postgres, `GATEWAY_DELIVERY=all` | 21 of 21 in memory | 21 of 21 on the suite's container, after a run that failed at sign-in |
| Two-user checks, direct | 198 of 198 | 198 of 198, after a run with one failure |
| Two-user checks, native gateway | 198 of 198 | 198 of 198 |
| Gateway suites | all passed | not run |

Clients behind either gateway now get difference frames: 1,635 to 1,641 bytes
for one lobby message, where `13703f12` sent 20,008 to 20,022.

## At `84826d8c7`

### Browser suite, no retries

Each run that failed was repeated once. The repeats waited up to 20 minutes, or
later 5, for the load average to fall below 50.

| Database | Delivery | First run (load at its start) | Repeat |
|---|---|---|---|
| the suite's Postgres 16 | default | 5 passed, 4 failed, 12 did not run (109) | 16 passed, 5 failed (90) |
| the suite's Postgres 16 | `all` | 7 passed, 2 failed, 12 did not run (146) | **21 of 21** (41) |
| Postgres 18, data in memory | default | 11 passed, 10 failed (100) | 18 passed, 2 failed, 1 did not run (48) |
| Postgres 18, data in memory | `all` | 6 passed, 3 failed, 12 did not run (86) | 9 passed, 1 failed, 11 did not run (51) |
| the same, Alice's and the admin's tests with a saved session (`--no-deps`) | `all` | 12 of 12 (45) | |

With default delivery every test passed in at least one of these runs but one,
`blob.user.spec.ts:182`, and that one passed 24 of 24 alone (below).

The 27 failures are of three kinds:

- **Eleven could not sign in.** In each trace the login `POST` was answered 400
  after 12.0 to 12.8 s, the application's limit for Zitadel, or the start of the
  sign-in was answered 503, which from the code it does when Zitadel does not
  answer within 2.5 s. One synced write of 8 kB in Zitadel's database container took 0.9 to
  1.7 s.
- **Two got an empty page from the server.** `unauth.anon.spec.ts:28` and
  `chat.user.spec.ts:18`: "complete SSR hydration must avoid a mount fetch",
  expected 0, received 1. The page took 5,029 and 5,060 ms to render and came
  without rows, so the client fetched them. A query may take 5 s. The second
  report found the same and that it is not new.
- **Fourteen waited too long for an answer.** In the run with ten failures
  single requests took 2 to 26 s, and connections were waited for 2,779 times.
  Three of these tests, `chat.user.spec.ts:102` and `todos.user.spec.ts:124` and
  `:199`, fail in the same way at `13703f12` (below).

### One test looked like a regression

`blob.user.spec.ts:182`, "new game replaces a selected game", passed in all
seven runs that reached it at `05464d5f4`, and failed in the first three at
`84826d8c7`; it passed in the two after those. In two of the failures the new
board was not there within the second that the test allows: its query had no
answer yet. So both versions ran this test alone, 12 times in a row, in turns,
with a saved session on the Postgres in memory:

| In order | Passed | Load at the start | `SelectedBlobGame`, median | longest |
|---|---|---|---|---|
| `05464d5f4` | **10 of 12** | 77 | 44 ms | 1,018 ms |
| `84826d8c7` | 12 of 12 | 45 | 41 ms | 289 ms |
| `84826d8c7` | 12 of 12 | 40 | 28 ms | 268 ms |
| `05464d5f4` | **9 of 12** | 30 | 51 ms | 5,027 ms |

Three of the five failures at `05464d5f4` have the same line and message. So the
test fails without the new commits too. It was not run alone at `13703f12`.

### Two users, a guest and the admin

The committed scripts, unchanged, on the Postgres in memory:

| Setup | `two-users.mjs` | `frames.mjs` |
|---|---|---|
| direct (default delivery) | 34 of 34 | first 51 passed, 1 failed, then it gave up; repeated: 164 of 164 |
| native gateway (`all`) | 34 of 34 | 164 of 164 |

Before that, `two-users.mjs` stopped once and `frames.mjs` twice at the sign-in,
without a check. In the complete runs a private change reached its owner only,
the other user's socket and the guest's got no frame, and every page equalled a
fresh load.

In the run that gave up:

- "guest /chat shows what a fresh load shows" failed. The live page had its 25
  rows; the fresh load beside it was the empty one. Connections were waited for
  up to 27 s.
- "never: alice's todo is completed" was no lost frame. The command was in the
  ledger, `in_progress`, 56 s after it came, and the todo in the database was
  still open. In that minute `SELECT now()` took up to 5 s, and Zitadel, which
  has a database of its own, missed its deadlines too.

Frames, direct: a lobby message is a difference of 1,635 to 1,641 bytes,
complete 20,015 to 20,029 (the guest's 19,901 to 19,915). Behind the native
gateway 1,632 to 1,638; the lobby there had fewer than 25 rows, so its complete
frames, 4,345 to 5,755 bytes, do not compare.

## At `05464d5f4`

Every gateway suite passed. The browser suite passed 21 of 21 in each delivery
mode on a database in memory, but not on the first try everywhere:

- On the suite's own Postgres container it has no clean full run: 16 of 21, then
  20 of 21.
- On SQLite with `GATEWAY_DELIVERY=all` the first run failed at sign-in; the one
  run after it passed 21 of 21.

Three of the eight failures were reproduced at `13703f12` with the same error
text, and three are a 12-second limit that both versions have. The other two
were not seen at `13703f12`.

### Browser suite, `npm run test:browser`, no retries

| Database | Delivery | Result |
|---|---|---|
| the suite's Postgres 16 | default | **16 of 21**; the five alone, once: 5 of 5 |
| the same, empty database, two hours later | default | **20 of 21** |
| Postgres 18, data in memory | default | 21 of 21 |
| Postgres 18, data in memory | `all` | 21 of 21 |
| Postgres 18, data in memory | Worker gateway in front | 21 of 21 |
| SQLite | default | 21 of 21 |
| SQLite | `all` | **7 passed, 2 failed, 12 did not run**; again alone, once: 21 of 21 |
| `13703f12`, the suite's Postgres 16 | default | 21 of 21 |
| `13703f12`, SQLite | `all` | 21 of 21 |

### The rest of `e2e-ui` and `js/`

| Suite | Backend | Result |
|---|---|---|
| `js/`: `npm test` | none | 1883 passed, 0 failed, 2 skipped (they need a zone server and Redis) |
| `js/`: `npm run check`, `pack:smoke`, `publint` | none | passed |
| `graphql_unique_key_live::projected_candidate_keys_reach_chromium_over_http_and_websocket` | SQLite | passed |
| `make test-production-reload` | SQLite | passed |
| `make test-domain test-suite ui-test` | SQLite | 42, 14 and 12 passed |
| `npm run test:lifecycle-reload` | Postgres 18, Zitadel | passed, cleanup included, in 4 min 23 s |

### Gateway suites

| Command | Result |
|---|---|
| `node tests/e2e-ui/gateway/run.mjs`, delivery `none` and `all` | passed |
| the same with `GATEWAY_LAYOUT_TESTS=1` | 2 of 2 layout tests in both modes |
| the same with `GATEWAY_DEV=1` | failed with my leftover `e2e-ui.env`, passed without it (see below) |
| the same with `GATEWAY_DEV=1 GATEWAY_LIFECYCLE=1` | passed |
| `cargo test --manifest-path tests/gateway-native/Cargo.toml --locked` | 7 passed |
| its `cargo clippy … -D warnings` and `check_dependencies.py` | passed |
| `cargo test --manifest-path tests/gateway-portable/Cargo.toml --locked`, `check_dependencies.py` | 29 passed; passed |
| `tests/gateway-auth`: `npm test` | 8 of 8 cases |
| `cargo test --all-features --test gateway` | 47 passed, 1 ignored |
| `--features gateway,graphql,sqlite --test graphql graphql_identity::` | 30 passed |
| `--features gateway-graphql-native,sqlite`, the CI filter of `gateway`, `graphql`, `repositories` | 12, 264 and 2 passed, 6 ignored |
| `--features gateway --lib -- gateway:: graphql::difference::` | 45 passed |
| `--lib gateway::native::flight::tests`, `gateway::native::live::tests` | 2 and 12 passed |
| `--lib graphql::delivery::versions::tests`, `sqlite_direct_projection_and_ledger_replay_commit_atomically` | 2 (1 ignored) and 1 passed |
| `graphql_query_protocol::worker_ -- --ignored` (workerd) | 3 passed |
| `graphql_query_protocol::load::separate_origin_and_client_savings -- --ignored` | passed; 100 live clients: 1 origin subscription with shared live, 100 without, native and workerd |
| `GATEWAY_REVIEW=worker … sqlite::gateway_review::` | 21 passed |
| `--features graphql,sqlite,gateway --test core application_composition::` | 21 passed |
| `tests/gateway-worker`: Wasm check, clippy, `check_dependencies.py`, `proxy-runtime.mjs`, `run.mjs` | passed |
| `python3 tests/gateway-postgres/run.py` | passed, in 5 min 29 s |

### The failures

Eight tests failed at `05464d5f4`, in three runs.

**Five waited too long for a command, on the suite's Postgres.**

| Test | Error | At `13703f12` |
|---|---|---|
| `chat.user.spec.ts:77` post a lobby message | `.ch-status-footer` expected "Delivered", received "Sent", 20 s | not seen |
| `chat.user.spec.ts:102` load-earlier | test timeout 180 s; the Send button stayed disabled | **same failure** |
| `todos.user.spec.ts:124` create, complete, reopen, archive | `page.waitForResponse` timeout, 20 s | **same failure** |
| `todos.user.spec.ts:199` rendered cache while settling | `page.waitForResponse` timeout, 20 s | **same failure** |
| `todos.user.spec.ts:275` same generated order | `aria-busy` expected "false", received "true", 20 s | not seen |

Measured in those minutes: 199 slow `COMMIT`s, up to 4.5 s, and waits for a
pooled connection up to 14.9 s. Right after it, one `fdatasync` in the database
container took 244 ms. The same suite on a database in memory passed.

The plain run of `13703f12` on that Postgres passed, but with 30 slow commits,
so it is not a fair comparison. To make one, both versions ran the
`chromium-user` project against the Postgres in memory with a fixed delay on
every commit (`commit_delay=100000`, `commit_siblings=0`: about 110 ms for an
insert), in the order old, new, new, old:

| | Result | Time | Slow waits for a connection |
|---|---|---|---|
| `13703f12`, first | 12 of 12 | 131 s | 78 |
| `05464d5f4`, first | 12 of 12 | 253 s | 418 |
| `05464d5f4`, second | 12 of 12 | 154 s | 30 |
| `13703f12`, second | **9 of 12** | 506 s | 1353 |

The three failures at `13703f12` are the ones marked above. The runs of one
version differ more than the versions do, so this shows that the failures need
no change of this branch, and nothing about which version is faster. That the
other two have the same cause is inferred: they wait for the same thing.

**Three could not sign in.** `authenticate as admin` and `authenticate as
alice` (SQLite, `all`): "stayed on …/login?authRequest=… after Continue".
`unauth.anon.spec.ts:111` "credentials typed before the login page hydrates"
(second Postgres run): `page.waitForURL` timeout, 30 s. In all three traces the
login `POST` was answered 400 after 12.0 to 12.4 s. That is the application's
own limit for a call to Zitadel (`zitadel-session.ts`, 12 000 ms), and the file
is the same at `13703f12`. Zitadel logged `query failed … context canceled` at
the time. That Zitadel was slow because of the machine is inferred.

**Not a failure of the suite: `GATEWAY_DEV=1` with an `e2e-ui.env` present.**
`make up` writes that file, `distributed dev` reads it, and the fixture's own
sign-in is then refused: "Bearer rejected (audience/issuer/expiry)". CI never has
the file there. `13703f12` fails in the same way with it. The likely reason is
`OIDC_JWKS_URI`, which the file sets and the fixture does not.

### Two users, a guest and the admin

[`two-users.mjs`](e2e-check/two-users.mjs) and
[`frames.mjs`](e2e-check/frames.mjs), each user in a browser session of their
own:

| Setup | `two-users.mjs` | `frames.mjs` |
|---|---|---|
| direct (default delivery), Postgres 18 | 34 of 34 | 164 of 164 |
| native gateway (`all`), Postgres 18 | 34 of 34 | 164 of 164 |
| Worker gateway, Postgres 18 | 34 of 34 (changed copy) | 164 of 164 (changed copy) |
| native gateway (`all`), SQLite | not run | 164 of 164 (changed copy) |

That is 758 checks, none failed. In every setup:

- A lobby message reached the other two live.
- A todo, a game or a move reached its owner only. The other user's socket and
  the guest's got no frame at all. The same for a todo of Alice's that the admin
  archived.
- After every change the pages showed what a fresh load showed, and each result
  put together from differences was equal to the complete one.

**The changed copies.** The scripts answer a gateway's `ping` with a bare
`pong`. The Worker gateway sends its next frame only after a `pong` with the
same payload, so behind it the unchanged scripts got one frame and then stopped
(12 and 30 checks passed, then 9 failed in `frames.mjs`, then a timeout). The
supplied JS client echoes the payload, and [the contract](../gateway/worker.md)
asks for it. The copies echo it and wait for a game's row to change instead of
for any legal move. They are not committed.

That second wait is true at once, because a new game has legal moves. Behind the
native gateway the unchanged script therefore counted the move before its frame
came. The record of all frames shows it: 718 bytes to Alice at 86.5 s, and the
last frame of the other two before that.

### What the frames are behind a gateway

**Differences.** A client behind either gateway now gets one complete frame and
then differences, as it does directly. On 2026-12-31 every frame behind
`GATEWAY_DELIVERY=all` was complete.

One lobby message, 25 rows shown, bytes for each client:

| Setup | The application gets | Bytes | A client without differences |
|---|---|---|---|
| direct | difference | 1,635 to 1,641 | 20,033 to 20,047 |
| native gateway (`all`) | difference | 1,635 to 1,641 | 20,033 to 20,047 |
| Worker gateway | difference | 1,635 to 1,641 | 19,573 to 19,587 |
| `13703f12`, native gateway (`all`) | **complete** | 20,008 to 20,022 | 20,015 to 20,029 |

The guest's complete frames are 86 to 114 bytes smaller. The last row was
measured on SQLite, where the differences of `05464d5f4` have the same sizes.

Private changes, to their owner only:

| Change | Direct | Native | Worker |
|---|---|---|---|
| add a todo | 487 | 487 | 487 |
| complete it | 247 | 248 | 250 |
| start a game | 1,275 | 1,275 | 1,276 |
| move in it | 718 | 718 | 720 |

Complete, they were 4,930 to 14,220 bytes, and grew with the list.

### The application behind a Worker gateway

The Worker shares live reads only with an origin that speaks its delivery
control protocol. The application's own gateway removes that from public
answers, so a Worker in front of the unchanged host refuses subscriptions. This
is [documented](../gateway/live-sharing.md), not new. For this check a scratch
host served the application's engine without its gateway; the UI was the
unmodified production build. So the Worker rows above are not a setup the
application supports as it is.

Its coordinator counted 8 shared groups with 12 consumers, no reset and no
duplicate frame.

## Not new

- After an application restart the first command waits long on SQLite: 502 and
  501 polls, 50 ms apart, in the lifecycle proof; 511 and 467 at `13703f12`.
- The production UI asks for `/__distributed/lifecycle` once a second and gets
  404, as the second report says.

The warning `upstream no longer owned` from the second report did not appear in
any run with `all`.

## Not checked

- At `84826d8c7`: the gateway suites, the Worker gateway, SQLite, `js/` and the
  other suites of `e2e-ui`.
- At `13703f12`: the tests that failed only at `84826d8c7`.
- A clean full run with default delivery at `84826d8c7`. It needs a quiet machine.
- Kubernetes, and the whole set in CI. Node was 26, CI has 24.
- The offline store in a browser. The application does not turn it on; only the
  tests in `js/` ran.
- Whether two signed-in users of this application share one execution. The
  gateway suites test sharing; here only the Worker's counters were read.
- The two command failures at `05464d5f4` that were not seen at `13703f12`. What slowed the second
  delayed run of `13703f12` was not found either.
- A quiet page, and a frame that does not fit, which the second report covered.
- From `integration-gateway.yaml`: `rustfmt`, clippy and the Wasm check of
  `gateway-portable`, and `distributed_cli client_compiler`.
- Speed. The load average was 25 to 87 at `05464d5f4` and 26 to 175 at
  `84826d8c7`; the one time I looked, most of it came from other programs. Times
  from this check say nothing about the branch.

## Run it again

As in [the first report](e2e-check.md#run-it-again). Move `e2e-ui.env` away
before the gateway fixture with `GATEWAY_DEV=1`. No product or test file was
changed for this check: `git diff --stat 84826d8c7 -- tests js src` is empty. The
environment set was `COMPOSE_PROJECT_NAME`, `DOCKER_HOST`, `DATABASE_URL`,
`GATEWAY_DELIVERY`, `CARGO_BUILD_JOBS=4`, `CARGO_INCREMENTAL=0`, the variables
of the CI job, and `--trace retain-on-failure` for the browser suite.
