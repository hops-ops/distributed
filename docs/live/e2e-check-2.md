# Application check with differences, at `17876d3e3`

The check of [2026-12-30](e2e-check.md) again, on 2026-12-31: does an
application still behave the same now that the live engine under it has been
replaced? Since `91320f3fa` the branch gained routing for relationships,
aggregates and client filters, the durable change feed, shared statements, list
rules, session boundaries and difference frames. The JS client and the
[`e2e-ui`](../../tests/e2e-ui/README.md) application were run unmodified;
nothing under `tests/e2e-ui` has changed since that check.

## Result

No test of the application failed, and no regression was found in what it
shows. The three tests that failed on 2026-12-30 passed. Two things on this
branch are new and small: the old two-user script cannot read the new frames,
and a gateway log line calls a normal event a failure (see below).

| Suite | Backend | Result |
|---|---|---|
| `js/`: `npm test` | none | 1406 passed, 0 failed, 2 skipped (they need a zone server and Redis) |
| `js/`: `npm run check`, `pack:smoke`, `publint` | none | passed |
| `e2e-ui`: `npm run test:browser`, no retries | Postgres, Zitadel | 21 of 21 |
| The same with `GATEWAY_DELIVERY=all` | Postgres, Zitadel | 21 of 21 |
| `graphql_unique_key_live::projected_candidate_keys_reach_chromium_over_http_and_websocket` | SQLite | passed |
| `e2e-ui`: `make test-production-reload` | SQLite | passed |
| `e2e-ui`: `make test-domain test-suite ui-test` | SQLite | 42, 14 and 12 passed |
| `e2e-ui`: `npm run test:lifecycle-reload` | Postgres, Zitadel | passed, cleanup included, in 2 min 40 s |
| `tests/e2e-ui/gateway/run.mjs`, delivery `none` and `all` | SQLite | passed, twice |
| The same with `GATEWAY_LAYOUT_TESTS=1` | SQLite | 2 of 2 layout tests in both modes |
| [`two-users.mjs`](e2e-check/two-users.mjs), default delivery | Postgres, Zitadel | 4 of its checks failed: the script, not the application |
| The same with `GATEWAY_DELIVERY=all` | Postgres, Zitadel | all 34 checks passed |
| [`frames.mjs`](e2e-check/frames.mjs), new, default delivery | Postgres, Zitadel | first run 1 check failed (a fresh page load timed out), second run all 164 passed |
| The same with `GATEWAY_DELIVERY=all` | Postgres, Zitadel | all 164 checks passed |

Nothing failed in the browser suites, so nothing had to be run at an older
commit for them. That the layout test passed says little: its race with the
token renewal is still there.

## Two users at once

Alice, Bob, a guest and the admin. In this application only the lobby is
`@live`; `/todos` and `/blob` are read once and get no live frame. So, as
before, Alice's and Bob's lobby pages also held raw `todos` and `blob_games`
subscriptions with the credential their application sent, each of them twice:
once as any client asks, and once asking for differences.

- Each todo and game that one user added or changed reached that user's
  subscriptions. The other user and the guest got no frame at all.
- A todo of Alice's that the admin archived reached Alice and sent the others
  nothing.
- After every change, each subscription's result put together from differences
  was equal to the complete one beside it.
- After every change, the pages showed what a fresh load showed: the lobby for
  all three, and `/todos`, `/blob` and `/admin` for whoever acted there. The
  one exception is the fresh load described below.
- Every difference fitted. No subscription ended or was opened again, no socket
  closed, no client reported `differences-refused`, and the consoles were empty.
- Private changes arrived within about 70 ms of the commit, lobby messages
  after 0.14 to 0.65 s (first default run, commit times read by polling the
  change table every 50 ms).

### What the frames were, in bytes

With the default delivery each subscription that asked for differences got one
complete frame and then only differences. With `GATEWAY_DELIVERY=all` every
frame was complete, as [the contract](../live-query-delivery.md) says of a
gateway that shares reads. The report of 2026-12-30 recorded no sizes; the
complete column is what a client without differences is sent today.

| Change | Who gets a frame | Difference | Complete |
|---|---|---|---|
| lobby message (25 rows shown) | each of the three | 1,635 to 1,641 | 19,901 to 20,019 |
| add a todo | its owner (12, then 18 rows) | 487 | 4,902, then 6,736 |
| complete it | its owner | 247 to 248 | 4,907, then 6,741 |
| reopen it | its owner | 241 to 242 | 4,902, then 6,736 |
| start a game | its owner | 1,275 | 6,763, then 7,883 |
| move in it | its owner | 718 | 6,768, then 7,888 |

The todo rows are Alice's, in both default runs. The application's own `/todos`
page has no live frames: adding a todo there costs it 13 to 22 KB of HTTP
answers in 4 to 6 requests, and completing or reopening one 10 to 17 KB in 3 to
5. The command and every look at its status take 3.4 to 3.7 KB each.

## A quiet page

Alice's `/chat`, Alice's `/todos` and a guest's `/chat` were left alone for 120
seconds, in both delivery modes. None sent or received a live frame, opened or
closed a socket, or made a GraphQL request. Each asked
`/__distributed/lifecycle` once a second, 118 or 119 times. That is the
development host's reload check.

In the production build of the gateway fixture the same request is answered 404
once a second, for as long as the page is open, and the browser prints an error
for each. `js/src/sveltekit/lifecycle.ts` is the same at `91320f3fa` and at
`13703f12`, so this is not new.

## A frame that does not fit

The gateway fixture sends the page an old frame again. A listener beside the
unmodified fixture showed that the client ended the subscription there, as it
should. The same was done by hand to the production build on SQLite, twice in
one page:

| | The client | The page |
|---|---|---|
| first old frame | ended the subscription, opened it again asking for differences, got a complete frame after 0.7 s | kept its messages, "reconnecting", no error |
| second old frame | the same without asking for differences, one `differences-refused` | the same |
| next message | came as a complete frame | showed it |

At each reopening the client subscribed twice, 7 and 470 ms apart, and ended
the first. It did not repeat. Whether it did so before was not checked.

## What failed, and what is new

- **New: `two-users.mjs` cannot read a difference.** Its four failed checks say
  "bob's live frame carries the message", and the same for the guest and for
  Alice. They look for the text in `data.chat_messages`, and a difference has
  `data: null`. In the same run the pages showed the message without a
  navigation or an HTTP query. With delivery `all`, where frames are complete,
  the checks pass. `frames.mjs` applies the differences with the client's own
  code instead. `two-users.mjs` has done the same since, and was not run again.
- **New: a gateway log line.** With delivery `all`, each fresh load of the lobby
  beside an open one logged
  `WARN shared live upstream failed reason="upstream no longer owned"`, nine
  times in one run. No client lost its subscription. From the code, not from a
  test, it is the normal move of a second viewer from a read of its own to the
  shared one, which ends its own. The warning came with `c51a89c56`, after
  `91320f3fa`.
- **Not new: a page can be empty without saying why.** In the first run of
  `frames.mjs` the live `/todos` page was right and the fresh load beside it
  showed no todo. The database was stalled: connections were waited for up to
  10.6 s, and the limit for a query is 5 s. The same was reproduced by locking
  the table. The API answers `statement timeout`, but the server render passes
  the page `gqlError: null`, and when the browser's own read times out too, the
  page says "Nothing open", and did so for the 15 s it was watched. The SvelteKit
  loader given that answer returns `gqlError: null` at `91320f3fa` and at
  `13703f12` as well.

Something else that can mislead: the gateway fixture waits for two frames with
`data.chat_messages`. It gets them only because its lobby is empty. The first
message then has nothing in common with the last result, so it comes complete.
With one message already there it would come as a difference, which the fixture
does not count.

The server printed no protocol error. It warned of slow statements and of slow
connections to the pool, also while nobody used it. The load average was 11 to
66, and a single `fdatasync` in the database container took up to 2.7 s. Times
from this check say nothing about the branch.

## Run it again

As described in [the first report](e2e-check.md#run-it-again), with
`npm ci && npm run build` in `js/` first. Then, beside the running stack:

```sh
node docs/live/e2e-check/frames.mjs
IDLE_SECONDS=120 node docs/live/e2e-check/frames.mjs
```

The first exits 0 when every check passed. Both write what they saw to
`target/frames/`. No product or test file was changed for this check. The
environment set was `COMPOSE_PROJECT_NAME`, `DOCKER_HOST`, the variables of the
CI job, and `--trace retain-on-failure` for the browser suite, because without
retries it keeps no trace.
