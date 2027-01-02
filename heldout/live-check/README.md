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
| `--worker DIR` | put the Worker gateway beside the others. `DIR` is the repository's `tests/gateway-worker` as an absolute path, after `npm ci` and `worker-build --dev` there. It holds few reads, so one user of each role is there |
| `--old-writer yes` | give the old version a second process too. It does not follow what that commits, so this fails |
| `SKIP_BUILD=1`, `NEW=binary`, `OLD=worktree` | environment: another subject, such as one with a planted fault |

A seed with findings keeps its databases, logs and `story.json` in
`target/heldout-runs/<seed>/`. `results.py LOG...` adds up logs, `differs.py
FOLDER` says where answers differ, and `story.py FOLDER [N]` shows one finding.

## What is compared

Each user has a connection to the old origin, the new origin and a native
gateway in front of the new one (and with `--worker` some to a Worker gateway),
and asks the four queries of their role there, at the new version with and
without differences. After each commit, or burst of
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

A JSON `null` in a required `Json` column is generated. GraphQL then has no value
for a field that must have one. Every answer leaves the field out, with an error
beside the data, but for the live frames of the old version, which say nothing of
it. An answer of more than 40,000 bytes may not fit a frame of the Worker, with the
evidence of its rows beside it, and then the read ends (`outgrown` counts them). `WORKER_LIMITS`
in the environment gives it other limits than 64 KiB a frame.

Infinite and NaN floats are not generated; both versions answer them alike.

Not compared: the evidence beside the data (`records`, revisions, cursors) and
subscribing with a cursor of an earlier frame; command and external roots; what an
old client library does with a frame. Where rows have revisions (`--projected yes`), a
write to a column that is hidden from the user sends a frame with the same data
and a new revision, at both versions.

## What executes

```sh
./heldout/live-check/check.sh --wakes yes --seeds 20 --commits 120
python3 heldout/live-check/wakes.py target/heldout-runs/<seed>
```

A frame that comes late or early can only tell of a commit if the commit made the
engine do something. So this looks at that, without a clock: the database driver
says each statement that it executes, and the application hands them on
(`SUBJECT_STATEMENTS`, `subject/src/statements.rs`). One user of each role opens ten
queries. After each commit, every read that executed needs one of the reasons that
`docs/live-query-delivery.md` names, which `checker/src/wakes.rs` finds from the
rows, the policies and the query alone. `pairs` counts the pairs of a commit and a
read for each reason, and how many of them executed. `closed` is for none of the
reasons and `aside` for a commit to tables that the query does not read: of both, one
that executes is a finding, and `wakes.py` shows it.
An execution later than `--quiet` (at least 110 ms after the commit's answer) is put down to
the commit after it. On a busy machine repeat a seed with findings with `--quiet 1500`.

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
| `--rest 110,212` | how long it is quiet, in ms. 102 ms apart, so that a trial begins anywhere between two ticks |
| `--via gateway`, `--via worker --worker DIR`, `--version old` | a user behind a native gateway or the Worker one; the old version |
| `--cache yes`, `--probes query,join` | with `--via gateway`: it keeps the answers to queries; and what is timed is a query, or one more subscription until its first frame |
| `--peers N` | so many others of the same role with the same live reads; the denied rows belong to the first |
| `--writer second` | the user's own commits come from another process |
| `--cases new-claimed,...` | the latency of commits that let a row into what the user sees; nothing is denied |

`latency.py name=trials.jsonl ...` prints the time from commit to frame for
several versions side by side. With `--answered` it counts from the answer of
the commit, which leaves out how long the disk took to write.

### A user who aims

`--timing N --attack NAME` has N trials of somebody who knows how the engine paces
itself and chooses their reads and the moment of their own commit accordingly
(`checker/src/attack.rs` says what each does).

| attack | |
| --- | --- |
| `many` | `--reads 32` reads of different SQL, each with ticks of its own, and the herald, a read that answers the user's own change at once. `--cases` names one case, also one of `AIMED` in `checker/src/stage.rs`. The case `paper` has 33 queries of different shapes |
| `edge`, `dear`, `yoke`, `pending` | one read and its tick; a dear read; reads with the same ticks; a new row that waits |
| `weight` | a commit of `--weight` denied rows, each of which the engine holds against each of `--reads` reads |
| `order` | which of two reads is first, after a hidden row below the one or the other |
| `validates` | no clock and no live read: what an origin with `gateway_versions` tells somebody who asks as a gateway does |
| `tells` | no clock: how many denied commits made the read execute, for each case and for queries at the edge of each budget. With `--keeper no` |

`--peers 1 --happenings denied,busy` compares a denied row that wakes the reads of its owner with one of another
table that wakes as many. `--gap 0,6` sets how long after it the user commits, in ms. `--others second` has the denied commits come from another process too, and
`--happenings announced,elsewhere` compares plain SQL that names only its table.

`guess.py label=trials.jsonl ...` says how well that user can do: by the signal of
the earlier versions, by the best of 14 numbers, and by a classifier that judges
only trials it has not seen. It needs numpy, scipy and scikit-learn. `attack.py` has
the tables of the earlier runs.

`evidence/` has the output of each run that was reported.
