# Application check with row routing, at `91320f3fa`

Does an application still behave the same when live queries become
incremental? The JS client and the [`e2e-ui`](../../tests/e2e-ui/README.md)
application were run unmodified on the integration branch after #584, #586,
#592 and #596, on 2026-12-30. The branch changes nothing under `js/`,
`tests/e2e-ui`, `tests/gateway-auth`, `distributed_cli` or
`distributed_macros` compared with its merge base `47cc7f97b`.

## Result

No regression was found. Three runs failed a test; none of the failures comes
from the branch (see below).

| Suite | Backend | Result |
|---|---|---|
| `js/`: `npm test` | none | 979 passed, 0 failed, 2 skipped (they need a zone server and Redis) |
| `js/`: `npm run check`, `pack:smoke`, `publint` | none | passed |
| `e2e-ui`: `npm run test:browser`, no retries | Postgres, Zitadel | 21 of 21 |
| The same with `GATEWAY_DELIVERY=all` | Postgres, Zitadel | 20 of 21 |
| `graphql_unique_key_live::projected_candidate_keys_reach_chromium_over_http_and_websocket` | SQLite | passed |
| `e2e-ui`: `make test-production-reload` | SQLite | passed |
| `e2e-ui`: `make test-domain test-suite ui-test` | SQLite | 42, 14 and 12 passed |
| `e2e-ui`: `npm run test:lifecycle-reload` | Postgres, Zitadel | every transition passed, the cleanup timed out |
| `tests/e2e-ui/gateway/run.mjs`, delivery `none` and `all` | SQLite | passed |
| The same with `GATEWAY_LAYOUT_TESTS=1` | SQLite | 1 of 2 layout tests failed in `none`, which ended the run |

## Two users at once

Alice, Bob and a guest in three browser sessions, first with the default
delivery and then with `GATEWAY_DELIVERY=all`. Alice's and Bob's pages also
held raw `todos` and `blob_games` subscriptions, whose row policy is
`owner_id = x-user-id`, opened with the credential their application sent:

- A lobby message appeared for the other two without a navigation or an HTTP
  query, and turned "Delivered" for its author.
- A todo or a game one user changed appeared in that user's subscription. The
  other user's subscription got no frame at all, and no frame ever held
  another owner's row.
- A todo of Alice's that the admin archived changed in Alice's subscription
  and sent Bob nothing.
- Booleans were `true` and `false`, and no frame repeated the one before it.

## The failures

- **`GATEWAY_LAYOUT_TESTS=1`, "layout island survives child navigation".** The
  test counts one chat subscription and saw two. The fixture's access tokens
  live 65 seconds and the UI renews them 60 seconds before they expire, so the
  credential changes 5 seconds after sign-in. When that falls between opening
  the lobby and following the link, the client reopens its subscription with
  the new credential, as it should. The same happens with a backend built from
  the merge base. CI does not set this variable.
- **`GATEWAY_DELIVERY=all`, "sending preserves the rendered log".** The message
  has to be seen within 300 ms of the click. The trace shows it on the page
  before the held command was sent, but on the loaded machine the first look
  took longer than the 300 ms.
- **`test:lifecycle-reload`, restoring the sources.** The last rebuild has 300
  seconds and took about 11 minutes; then the original generation was active
  again. In CI on `main` this test's application rebuilds take 23 to 35
  seconds.

The machine's load average was 55 to 145 during the check, and Postgres
commits took up to 6 seconds. Times from it say nothing about the branch.

## Run it again

Follow the `browser` job of `.github/workflows/integration-e2e-ui.yaml` and
the `application` job of `integration-gateway.yaml`. On a shared machine set
`COMPOSE_PROJECT_NAME`, or the containers land in a project called `docker`;
the stack needs the ports 5433, 18080, 8791 and 5180.

The two-user check is [`e2e-check/two-users.mjs`](e2e-check/two-users.mjs).
With the `browser` job's stack running and the browser suite run once (it
leaves the admin session the script reuses):

```sh
(cd js && npm ci && npm run build)   # the script follows differences as the client does
node docs/live/e2e-check/two-users.mjs
```

It exits 0 when every check passed and writes each user's frames and
screenshots to `target/two-users/`. The copy here has its paths changed from
the one that ran, and was not run again after the move.
