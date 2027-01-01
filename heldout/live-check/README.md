# Held-out check of incremental live queries

From a seed, this makes an application (tables, relationships, row and column
permissions), its users, their live queries and a stream of commits. It runs
them on two versions of the framework as real servers, with real WebSocket
clients, and judges every frame by an evaluation of its own.

| crate | |
| --- | --- |
| `spec` | the description of an application and its commits; knows no framework |
| `subject` | the application under test, on the framework's public API. The same bytes are built against both versions |
| `checker` | generator, evaluator, clients and comparison. Does not depend on the framework |

## Run it

From the repository root, with the old version in a worktree of its own:

```sh
git worktree add --detach target/old 13703f12
./heldout/live-check/check.sh --seeds 5 --commits 30
```

A run prints its seeds, and `--seed N` repeats one.
The same seed, options and commit of the checker make the same application,
users, queries and commits. What a burst is coalesced into depends on timing.

| option | |
| --- | --- |
| `--size` | `tiny` (one table, one policy), `normal`, `large`, or a published application: `slack`, `todo` (see `checker/src/fixed.rs` for their source) |
| `--database postgres --container NAME` | a database per seed in that container of `postgres:18` (password `postgres`), which is reached at its own address. Start it with `-c jit=off`: PostgreSQL otherwise compiles a deeply nested statement for seconds, which ends reads of both versions by their timeout |
| `--commits N`, `--seeds N`, `--strict yes` | how much, and whether to stop at the first finding |
| `--patience S`, `--quiet MS` | how long a subscriber may take (20 s), and how long nothing may arrive before a commit counts as settled (300 ms). On a slow database a frame without new data may come later and is then held against the next commit: repeat the seed with more |
| `--projected yes` | let a projector write the tables: each commit is an external fact on a bus. Rows then have revisions, by which a difference changes a row in place (`patched` counts them), and most keys are text, as rows with a whole number in their key get no revision in an answer |
| `--open yes` | the first role may see every row; with `--projected yes` its live reads are `resumable` |
| `--old-writer yes` | give the old version a second process too. It does not follow what that commits, so this fails |
| `SKIP_BUILD=1`, `NEW=binary`, `OLD=worktree` | environment: another subject, such as one with a planted fault |

A seed with findings keeps its databases, logs and `story.json` in
`target/heldout-runs/<seed>/`. `results.py LOG...` adds up logs, `differs.py
FOLDER` says where answers differ, and `story.py FOLDER [N]` shows one finding.

## What is compared

Each user has a connection to the old origin, the new origin and a native
gateway in front of the new one, and asks the four queries of their role there,
at the new version with and without differences. After each commit, or burst of
up to six:

- everybody must come to hold what the evaluator says, and then hear nothing
  for the quiet time;
- each frame must equal the answer at one moment of the burst, and never go back;
- no frame may show a unique value of a cell outside what its user may see;
- who may see nothing of what was written must be sent nothing, and a query of
  theirs over HTTP must have the same status, headers and body as before.

Every five commits and at the end, all queries are asked anew over HTTP of all
three. Between commits, subscribers leave and come back. A quarter of the
commits are made by a second process.

The old version is judged by the same evaluation, except for four things that
later commits changed on purpose: on SQLite a Boolean was `1` or `0` and a null
`Bytea` was `""`; on PostgreSQL base64 had a line break after each 76 letters,
and a list of timestamps in a `where` failed.

Not generated, because the versions are known to differ there: a JSON `null` in a
required `Json` column. GraphQL then has no value for a field that must have one.
The old version's live frames leave the field out without an error, the new
origin's leave it out with one, and behind a new native gateway the live read ends
with `LIVE_RESET_REQUIRED` at each subscription while the user can see such a row.
Infinite and NaN floats are not generated either; both versions answer them alike.

Not compared: the evidence beside the data (`records`, revisions, cursors) and
subscribing with a cursor of an earlier frame; command and external roots; what an
old client library does with a frame. Where rows have revisions (`--projected yes`), a
write to a column that is hidden from the user sends a frame with the same data
and a new revision, at both versions.

## Timing

```sh
./heldout/live-check/check.sh --timing 200 --cases paged,worded
python3 heldout/live-check/timing.py -v target/heldout-runs/timing-*/trials.jsonl
```

A trial is quiet, then nothing, a commit to another table or a commit to rows
denied to the user, a delay of 0, 10, 40 or 110 ms, and a timed probe: a commit
that the user does see, until its frame arrives, or their query over HTTP. All of
it is drawn at random for each trial, so load hits all alike, and each trial has
the load in it. `timing.py` compares the three and says how small a shift it
would have found. Time a release build (`NEW=binary`).

Each case of `checker/src/stage.rs` is another position of a read towards what its
user may not see: `claimed`, `ranked`, `joined`, `paged`, `worded` and
`unindexed` by the policy of the table it lists; a row of their own that a `like`
beside the claim rejects (`mixed`), a comment that they may not read on a post of
theirs (`comment`), a membership, a row of a join table (`tagging`), the row that
one of theirs belongs to (`parent`) and a column they may not read of a row that
they see (`hidden`).

| option | |
| --- | --- |
| `--timing N` | trials of each case, happening, probe and delay |
| `--cases`, `--happenings`, `--probes frame,query`, `--delays` | which |
| `--rest 160,310` | how long it is quiet, in ms. A whole number of 150 ms apart, so that a trial begins anywhere between two ticks |
| `--via gateway`, `--version old` | a user behind a native gateway; the old version |
| `--peers N` | so many others of the same role with the same live reads; the denied rows belong to the first |
| `--writer second` | the user's own commits come from another process |
| `--cases new-claimed,...` | the latency of commits that let a row into what the user sees; nothing is denied |

`latency.py name=trials.jsonl ...` prints the time from commit to frame for
several versions side by side. With `--answered` it counts from the answer of
the commit, which leaves out how long the disk took to write.

### A user who aims

`--timing N --attack edge|many|dear|yoke|pending` has N trials of somebody who
knows how the engine paces itself, learns its ticks from their own frames and
chooses their reads and the moment of their own commit accordingly
(`checker/src/attack.rs`). `--reads`, `--weight` and `--body` say how many reads
they have, and how dear these are. `attack.py` says how often one probe tells
whether a commit came that they may not learn of, and how many probes make that
certain.
