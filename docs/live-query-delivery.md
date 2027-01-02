# Live queries and authorization

`@live` keeps an authorized query current. Resuming missed projection changes is
a separate capability: a partition-wide cursor can reveal activity outside a
row-filtered result, even when the rows themselves are protected.

Every live response declares `extensions.distributed.live.mode`:

- `snapshot`: a fresh authorized replacement result, with `reset: true` and
  `cursors: []`. It carries no comparable index vector or projection observations.
  The client keeps listening and reconnects with a fresh query, not a resume token.
- `resumable`: a result with matching, nonempty index and cursor vectors. The
  usual resume validation, reset, replay and causal reconciliation rules apply.

A failed execution has no result and therefore no `live` metadata. It is sent
as the terminal failure frame described below. A result in which a field failed
has both: `errors` as a query would say them, and the live query goes on.

## Shared execution at the origin

A subscription has one root field; one with more is refused. Subscribers whose
live roots are the same read share one producer, whoever they are. A catalog
root is the same read when its role, response key, compiled SQL and every bind
(row policies and claim values included) match; an external root when its role,
root, arguments and session match. The first subscriber's frame is the
producer's first execution. A later one opens with a read of its own, and so
does everyone who presents resume cursors, the first subscriber too: what is
executed with something of one client is that client's alone, and so is its
failure. The producer starts from nothing that a client presented. So whoever
comes back with cursors to a read that nobody follows costs two executions, and
a third if something is committed between them, since neither then replays from
where the other ended. After that, each change that can alter the read executes
it once, and the frame goes to every subscriber, each with its own hash gate and
envelope.

So a row that a thousand signed-in users watch costs one execution, unless a
policy compares it with a claim in which they differ. What they share is the
result and what the store says of it: revisions, positions and the replay. No
token leaves its cache scope. Each subscriber's envelope names its own user, if
the session has one, and has the tokens of its own scope, issued once per frame
for all who have that scope (one person in two tabs, or anonymous clients with
the same claims) and kept only until each of these has come for the frame,
passed it over or left, and the cursors that a client presents are verified
under the cache scope of that client, in the read it opens with. Cursors of
somebody else reset the one who presents them and move nobody.

A subscriber whose cursors are not where a frame replays from (it joined
between frames, or skipped one while slow) catches up with one read of its
own, so replay stays exact. It also does when a frame's execution overlapped
its own last one, since either may be the newer, unless both show the same. The
producer keeps only the latest frame and waits for no subscriber, so a slow one
never holds the others back.

The gate sends a frame only when it shows something its subscriber's last one
did not: other data, another revision of a row in it, or another position of
its projections. What a frame replays (`observations`, records without a
`path`) and its `reset` say how the subscriber got there from its last frame.
They are not news by themselves: a second signal for a commit already shown
reads the same positions again, replays nothing and is silent.

At most `GraphqlEngineBuilder::live_concurrency` live executions (default
8) run at once per engine: first reads, refreshes and catch-ups together.
Reads that answer a change [at once](#when-a-live-read-executes) go first.
First reads, and those that execute at a tick, wait behind them; every eighth
execution is one of theirs, so they always advance. These two take turns, so a
crowd of new clients holds up no read that is open, and the other way round.
Within each of the three, whoever has waited longest is next.

Of the reads that wait, up to 32 with the same SQL execute as one statement,
each with its own binds and a result column of its own, in one snapshot. Large
reads are fewer to a statement: SQLite and PostgreSQL limit its binds, and
SQLite how often it reads from a table. What a read costs and how it fails
stays its own all the same:

- an execution ends when every subscriber that waits for it has left;
- a shared statement gets one `statement_timeout`, not one for each read;
- when it fails, each of its reads executes once more, alone (see [Failed live
  executions](#failed-live-executions));
- when the database takes more than 500ms for a statement (the wait for a
  connection does not count), one of its reads may be the reason. Half as many
  of them execute together the next time, and half of those after that, so a
  read that is always slow is alone after at most five statements, which the
  others in them wait for. A read that executed without others and was slow
  shares next with at most 15 that were too;
- unless most of the last eight statements were that slow: then the server is
  the reason, not a read, and more statements would make it slower. (Those of
  reads that already execute alone do not count.) A slow read stays unnoticed
  for as long as that lasts, and holds up those it executes with for no longer
  than `statement_timeout`;
- after any other statement each of its reads may share the next with twice as
  many. A read that was alone and is quick again has company after five.

PostgreSQL's JIT is off for each statement by which the engine reads, of a query
as of a live read, shared or not. It compiles a statement above an estimated cost.
Deeply nested reads, and many cheap ones together, are far above it, and it would
take seconds for what runs in milliseconds.

A change that singles no read out wakes a crowd: every read of a table or of
a row policy, or all there are when anything may have changed (a receiver
that lagged, or a follower of the change feed that started over). A crowd takes
turns: 4,096 of its reads are awake at a time, and the one that has waited
longest wakes when one of these executes, ends or has no use for the change. A
change that singles out a read whose turn has not come wakes it like any other.

When the last subscriber of a read leaves, its producer stops.
`GraphqlEngine::live_producer_count()` counts producers (distinct reads);
`GraphqlEngine::live_subscriber_count()` counts subscription streams.

### Which commits execute a live read

A commit publishes the rows it wrote (`ReadModelChange::rows`: each row's key
and its columns after the commit, or its deletion), and the engine wakes only
the reads those rows can alter. A read is a set of *scans*: its root list, each
nested relationship, each set it counts, the join table of a many-to-many
relationship, the rows that a list with an `offset` skips, and the rows a
relationship condition looks for. A row can alter a read in two ways: a scan of
the last result holds it, or its new version meets that scan's condition and
links. The condition is the row policy of the row's own table and the client's
`where`, for the read's claims and arguments. The link is the relationship: a
comment enters only a read that holds its post.

| form | a changed row wakes the read when |
| --- | --- |
| root list | the read holds the row, or it meets policy and `where` |
| the same with an `offset` | the same, and the read holds the rows before the page too: whichever of them goes moves it |
| has-many, belongs-to | the same, and the row's link names a row the read holds |
| many-to-many | the same for the target row; a join row wakes who holds its source |
| `<relationship>_aggregate` | the row is in a counted set, or enters one |
| relationship in a policy | the related row is one by which the read has a row, or it now leads to a row that the reader may see and did not |
| relationship in a `where` | the related row is one the condition found, or the reader may see it and it meets what the condition asks of it |

Values compared with `=` or `in` (claims, arguments and links) are taken from
the row and looked up, so a commit costs a few lookups however many
subscribers wait. Who may see a row that does not tell, [the database
says](#what-the-database-is-asked). A commit that writes only rows a subscriber
may not see never sends it a frame, and does not execute the read either, but
for [these exceptions](#what-the-time-of-a-frame-tells).

Clients do not decide what a commit costs. A changed row is looked up by what
the schema and the row policies say: the claims a policy compares, the columns
of a relationship, and one column that a client may compare with `=` or `in`. A
table so has at most one lookup for each column (and one for none), for each
way through a role's policy and each relationship that leads to it, however
many reads wait and whatever their `where` is. The rest of a `where` is
evaluated by the reads that were found, each for itself.

Nor does one read decide what the others wait for. What routing adds to a read
has a budget, and what does not fit is routed by table, which only wakes the
read more often:

| a live read | at most | past it |
| --- | --- | --- |
| rows it holds, shown, skipped, counted, joined or found | 4,096 | each change to the tables of the scans that did not fit wakes it |
| rows its statement returns beside the result | 4,096 a scan, 16,384 in all | the same; the database stops there and returns none of that scan's |
| rows looked at to find what a relationship of the client's `where` looks for by an index | 1,024 a condition | the same |
| scans it has beside the result | 64, and that of the rows its root list skips | the same |
| rows and keys it waits for | 8,192 | each change to the table wakes it |

When the database refuses the statement with what routing adds, or does not
finish it in time, the read executes the query alone and wakes for the next
change to its tables. It then tries the whole statement again.

SQLite refuses a statement that goes back to its own result after it has read from
1,000 tables and results. The engine knows from the text which ones would, so it
does not try: such a read always executes the query alone, and wakes for each
change to its tables. It takes many nested lists to get there. With a count below
each, 14 are routed by row and 15 are not. PostgreSQL has no such limit.

The rows before a page have a price. The statement of a root list with an `offset`
looks for them once more. If no index serves the order, that about doubles what it
takes, from an `offset` of 1 on: on PostgreSQL with 20,000 rows, 18.5ms against
10.2. And each read holds their keys for itself, also when others have the same
SQL: about 50 bytes for each, which makes 215KB for a page of one row at an
`offset` of 4,000, and 15.6KB at 0. Above 4,096 neither is paid, for these rows are
not asked for.

These reads execute for each change to a table, not to a row:

- A condition that asks that a related row is *not* there, in a policy or a
  `where`, for all tables of the relationship. A row can come to meet it by one
  that goes, and a change does not say what a row was.
- A `where` on a many-to-many relationship, for the join table.
- A policy that can be met in more than 64 ways, for the tables of its related rows
  and for each row of its own that its columns do not deny. Seven times `a or b`, all
  to be met, make 128.

  None of these three does if an index finds the rows that the condition looks
  for: one that begins with a column of the related table that the condition, or
  in a `where` the policy of that table, compares with `=`, and one that begins
  with the join table's target column.
- A scan past the budget above, for its own table. The read's other scans are
  still routed by row, and this one is again when its rows fit.
- A root list with an `offset` above 4,096, for its own table and for those of the
  related rows that its conditions ask for. An index as above spares these.
- A table whose primary key is neither text nor an integer.
- A read whose live mode is `resumable`: its frames carry the positions of its
  projections, which each commit to them moves.
- Any read, when the change does not say which rows it wrote: a projection
  rebuild, or changes missed by a receiver that lagged.

#### What the database is asked

A row policy says which rows a reader sees. Turned around, it says which readers
see a row. That is what the engine asks when a changed row does not tell, because
the policy

- asks for a related row, such as `rel("members",
  col("user_id").eq(claim("x-user-id")))`. Then a change to the related table is
  asked about as well as one to the table itself;
- compares with `like` or a JSON operator, or compares timestamps whose text
  orders differently from their instants (SQLite compares the one, Postgres the
  other) or that name no instant of their own (`now`, `today`, a time without a
  zone);
- reads a value that the change does not have: one above 1,024 bytes, to another
  process, or one that JSON cannot hold exactly (an infinite float, a JSON
  `null`).

Under the policy above, a new row of `members` is this question, and the reads of
posts whose `x-user-id` is in the answer wake:

```sql
SELECT DISTINCT posts.post_id, members.user_id
FROM posts JOIN members ON members.post_id = posts.post_id
WHERE members.member_id = 'the new one'
```

**One statement for a commit, whoever reads and however many.** It has a
subselect for each policy, in each way that leads through it to a table of the
commit, and only for policies that somebody reads under. Four are on their way at
a time. Commits that come meanwhile share the next, and each is answered by
itself.

| the policy of the read | statements for a commit to its table | to a related table |
| --- | --- | --- |
| none, or `=`, `in`, comparisons and `IS NULL` of the row's own columns | 0 | |
| the same with `like`, a JSON operator or an ambiguous timestamp | 1, or 0 if the rest denies the row to everybody | |
| asks for related rows | 1 | 1 |
| asks that a related row is not there | 0, or 1 if it compares no claim | 0 |

To these come the executions of the reads that wake. What a client asks in a
`where` is never in the question. The read decides it, when the row is one that its
reader may see.

**It is asked with the rights of the engine**, as row policies are checked, in a
read snapshot on the primary. It reads the tables of the policy: their keys, the
columns that tie them and those that the policy compares. No client gets any of
it, and neither its errors. It says which reads execute, and each does so with the
claims of its own reader. It is asked for each commit to these tables while anyone
reads under the policy, whoever may see the row. So the time that it takes tells
nobody whom the row is for.

A read that has the row does not wait for the answer. It wakes for what was
written to it. Nor does one that has another row by the same related one: a new post
in a group of which it has a post.

**Declare an index** on the column of a related table that leads back to the row:
`#[index]` on `post_id` of `members`. The policy needs it in every query. The
question does too, for a commit to `posts`, and so do the related rows that a live
read holds. Without it each looks through the whole table.

**A row that many may see takes longer**, as the answer names them all. For a post in
a group of 10,000 members it took 0.07 to 0.08 seconds, and of 60,000 about 0.44, in
a debug build. Only who does not have a post of the group yet waits for it.

**When there is no answer, whoever the row may concern wakes**, as if it was
written for all of them. No change is missed. That is so

- for more than 1,024 rows that are asked about for one policy in one statement;
- when these concern more than 65,536 users under one policy: a post in a group that
  has so many members. Put such a group in a claim and a column of the post, and
  nothing is asked;
- when the statement fails or does not end within `statement_timeout`, which
  counts from when it waits for a connection. It fails with more than 65,535
  values, on SQLite with more than 32,766: two for each row, key column and
  subselect.

The first two are up to those who write, and a query does not bring them about.
Whoever can keep the database so busy that statements do not end can bring about
the third.

A row that leads to more than 4,096 others, such as a membership in a group with so
many posts, is answered with whom it concerns, but not with which rows. Those
execute at their next tick.

### When a live read executes

**At once**, and then at most every 25ms while such changes keep coming, for a
change to a row that the reader certainly sees, unless a crowd wakes for it. By
the last result, that is

- a row that it shows or counts, whatever became of it;
- a row that it does not show but that leads to one of these: the membership by
  which the reader sees a post, or the row of a join table;
- a new row that meets its table's row policy for certain and, below another
  row, is tied to one of these. What its columns do not say, [the
  database](#what-the-database-is-asked) does, and that is waited for: about a
  millisecond, on a server that is not busy. A new membership shows at once what
  it leads to, up to 4,096 rows.

**At its next tick** for every other change that wakes it. There is one tick
every 102ms, and no change moves it. So such a change is answered after 0 to
102ms: 51ms on average, or 102ms if it is made as soon as the last one is
answered. However many come, the executions for them begin 100ms apart or more
(but for one that ends unfinished, see below). When a busy engine begins one more
than 2ms after its tick, the next one is late by the rest. Reads with the same SQL
have the same ticks, to execute together; others have others. The changes that
wait for one are those

- that no claim value singles reads out for, so that every read under the
  policy wakes: the role has no row policy, the policy admits the row to
  everyone or compares claims other than with `=`, or the change does not say
  which rows it wrote. Of the reads woken under a policy such as
  `level <= claim`, only those whose claims admit the row execute;
- to a table that wakes the read [as a whole](#which-commits-execute-a-live-read),
  as a condition does that asks that a related row is *not* there;
- to a row of which it is not known whether the reader may see it, because the
  policy compares a claim in another way than with `=` in a related row or with
  `like`, or the database did not answer;
- to a row of a join table or one that a `where` asks for, if it leads to nothing
  that the last result shows. So a new row of a join table shows what it leads to
  after a tick.

While the read waits for its tick, or executes at it, a change that is answered
at once still is, with all that was committed before it. The execution for the
tick then ends unfinished. There is one exception: a change that waits may have
taken a row from the reader that the last result shows, or that led to one.
Until it is answered the last result says nothing for certain, and every later
change waits with it.

#### What the time of a frame tells

A commit that changes nothing a subscriber may see sends them no frame. Whether
the time of their other frames can tell of it depends on what rejects the row.

**Nothing tells of a row that the reader may not see**, before the commit or after,
as long as the commit says which rows it wrote and their table is [routed by
row](#which-commits-execute-a-live-read). Such a row does not wake the read, so
nothing executes and nothing waits. It does not matter whether the row's own columns
and the reader's claims deny it (`owner_id = claim`) or [the
database](#what-the-database-is-asked) does, by a `like` or by the related rows
that the policy asks for. The same goes for a related row that leads to nothing the
reader may see, or only to rows that the result has already: a membership in a group
without posts, or a second way to the same post. (To one of the posts after the page
it does wake the read, which does not know them.) It holds for any order, for any
`limit` and `offset` as long as the page and the rows before it are within the 4,096
that a read holds in all, and for a `where` on the columns of the rows that the query
shows or of related ones.

A row that changes hands concerns both: who had it in their result, and who may
see it now.

**These commits do wake a read**, although its reader may see nothing of what they
wrote. They send no frame and move no tick, and a change that is answered at once is
answered as if they had not been. But the execution at the next tick shows whatever
is committed by then: also a change that another process made in the last 25ms and
that this one has not heard of, or one made between the tick and the moment the
statement begins. Such a change comes early, and so something else woke the read.
For somebody who waits for the changes of others that is a rare accident. Somebody
who makes changes of their own can bring it about: ticks come every 102ms, so their
times are soon learnt from such frames, and each subscription with other SQL has
other ticks and is another try at the same commit. Count on it that a client can
find out that one of these was made. Up to those who write the schema and the
policies are

- a policy that asks that a related row is *not* there. Each commit to its tables
  wakes the read, or with [an index](#which-commits-execute-a-live-read) each to a
  related row that names the reader. Give the row a column that says it;
- a policy that compares a claim with `like`, a JSON operator or a timestamp, or a
  related row's column with a claim in another way than with `=` or `in`
  (`rel("group", col("level").lte(claim("x-level")))`), for the rows that the rest
  of it does not deny;
- a policy that can be met in more than 64 ways, if it has related rows or a `like`;
- a table whose key is neither text nor an integer, and a `resumable` read: each
  commit to the tables wakes them;
- a commit that does not say which rows it wrote, such as a rebuild. Nor is it
  known which rows that took from the reader, so until the next tick a write to one
  of them is answered at once;
- a commit, or several within the time of a statement, for which the database [does
  not answer](#what-the-database-is-asked): of more than 1,024 rows, or for more
  than 65,536 users, under one policy.

**The client chooses these**, because it is the client who writes the query:

- a `where` on a many-to-many relationship, unless [an
  index](#which-commits-execute-a-live-read) finds the rows that it looks for. Each
  commit to the join table wakes the read, and so tells that somebody joined two
  rows. `#[index]` on the column that the policy of the related table compares, and
  on the join table's target column, ends that for as long as the reader's own rows
  are within the budget;
- a `where` that asks that a related row is *not* there, in the same way for all
  tables of the relationship. The same index ends it;
- a read or a scan past its [budget](#which-commits-execute-a-live-read), which
  each commit to its tables wakes: by a page that ends below the 4,096th row of
  their own, by more than 64 counts and conditions on related rows, by a statement
  that does not end in time or, on SQLite, by 15 nested counts;
- a database so busy that it does not say in time whom a row concerns. Whoever can
  do that by queries of their own learns of commits to the tables of their policy
  while it lasts. Bound what a client may ask for.

In the measurement `whoever_aims`, a client has 32 subscriptions that differ in
their `where` alone and makes one change through another process. That told them of
none of 100 commits that their policy denies, in the 95ms before it: by the row
itself, by `like`, or by a relationship without an index, and of none of 100
memberships of theirs that lead to nothing. Nor of any when they asked for folders
by the title of a paper.

The order of two frames hints at these other rows as well. Two reads of one client
that wait for the same tick execute in the order in which they were opened, if both
are in the queue when a thread is free. With more than one thread the first to come
there begins, and that leans on which of them was woken first. In
`the_order_of_real_frames` a comment that `like` hides, below one post or below the
other, moved the share of the first frames that were the first post's from 54 to 65
in 100, and in a second measurement from 44 to 64, both on a machine that was busy
with other work: a hint for a single commit, and more for many.

**A write to a row that the reader does see is no secret**, even if it changes
only a column that they may not read, or nothing. The engine does not know which
columns a commit changed. The read executes at once, which the time of the next
frame can tell, and if the frames carry [revisions](#differences), a frame comes
with the new one. If that matters, put these columns in a table of their own, with a
policy of its own.

**Work takes time from everybody.** Executions for others take turns among the
`live_concurrency`, connections and the processor, and a crowd of more than 4,096
that wakes for one change takes turns too. So the time of a frame says something of
how busy the server is, as that of any other answer does, but not with what. A
database goes on with a statement for a moment after its execution has ended
unfinished, and its connection is taken until then.

### How a commit reaches the engine

Every transaction of a repository that changes read models writes one entry to
the table `distributed_read_model_changes`: the rows it wrote, as JSON. The
entry commits with them, so the database says what changed, and nothing that
happens to the process afterwards can lose it.

The process that commits publishes the change to its own live reads at once.
Every process that listens (`read_model_changes()`) also follows the table and
publishes what it has not published itself: commits of other processes, and
its own whose acknowledgement was lost with the connection. A change is
published once, by whichever comes first; what one look at the table finds is
published as one change.

A follower looks every 25ms, so a commit made elsewhere, by a repository or in
plain SQL, is heard of about 13ms later on average. That costs Postgres about
a hundredth of a core per following process, whatever the rate of commits.
Nothing is sent through `NOTIFY`: Postgres runs the transactions that use it
one after the other.

- **Postgres.** A look finds every entry that has become visible since the
  last one, whatever its position, so a transaction that commits late is
  neither waited for nor passed over. Following takes one connection per
  process, beside the pool, and it needs a primary: a standby does not say
  which transactions still run.
- **SQLite.** A look is one read through the application's pool, so following
  works with a pool of one connection and with an exclusively locked file. An
  in-memory database belongs to one repository and is not followed.

Whenever a follower cannot prove that it has seen every entry since its last
look, it publishes an empty change: anything may have changed, so every live
read executes. That is so when it has just started, when entries were deleted
before it read them, and when it lost its connection, because a server that
crashed with `synchronous_commit = off`, or a standby that took over, may have
lost commits that live reads already show. It is also so for as long as it
cannot read the table, for want of a grant or because the server is a standby.
Empty changes in a row come 50ms apart, then 100ms, and so on up to one every
30 seconds: live reads are then at most that old. While the database cannot be
reached at all, nothing is published. Behind a pooler that moves a connection
to another server without closing it, a lost history is noticed only if the
new server has not caught up with the old one's transaction ids by the next
look; follow the server itself there.

#### What the table holds, and for how long

An entry repeats what the commit wrote: for each row its table, its key and
its columns, except values longer than 1,024 bytes. (A policy that compares
such a column is left to the database.) A rebuild, and whoever announces a
change by hand, names tables only. On these grounds:

- `SELECT` on `distributed_read_model_changes` shows the values of every read
  model, past the column grants and row-level security on the read models
  themselves. Grant it to the role that serves live reads, which needs it to
  follow, and to no role that people query with.
- The last 65,536 entries are kept, and on Postgres also those since the
  oldest transaction still writing began. So a value that was changed or
  deleted in a read model stays readable here until 65,536 later entries have
  come, however long that takes.
- A process that commits to read models deletes the oldest entries after every
  256th, not in the commit but after it, and a process that follows the table
  does every 10 seconds; 1,024 at a time. A role without `DELETE` on the table
  logs a warning and leaves it to the others. A table that only plain SQL
  writes and nobody follows is not pruned.

Plain SQL and migrations that change a read model write no entry by
themselves. Announce them in the same transaction, by table:

```sql
INSERT INTO distributed_read_model_changes (change) VALUES ('{"tables":["todos"]}');
```

## Differences

After its first frame, a subscription that asks for differences is sent only
what changed. The replica's live transport asks, with the request extension
`extensions.distributed.differences: true`, so no application code does. Any
other client gets complete frames, and so does one whose server does not know
the extension.

Each frame of such a subscription has a number: `live.frame` in a complete
frame, `difference.frame` in a difference. It counts the frames of that
subscription from 1 and nothing else, so it says nothing of other people's
rows. A difference applies to the frame before it. Its `data` is `null`, and
its `extensions.distributed` has only `protocolVersion` and `difference`:

| member | |
| --- | --- |
| `frame` | the number of this frame |
| `change` | what changed in the value of the root field, and in the revisions of its rows; absent when only the members below did |
| `records`, `indexes`, `observations` | those of the complete frame: the records without a `path`, the positions, and the commands whose effects the frame includes; absent when empty |

Everything else, the `user` too, is as in the last complete frame, except that
`live.cursors` is the `resume` of each index and `live.reset` is `false` in
`resumable` mode.

A change is one of three:

- `{ "value": .., "records": [..] }`: another value in this place, with the
  evidence of each row in it. A record's `path` starts at the value. The order
  of records says nothing, in a complete frame neither.
- `{ "fields": { "title": <change> }, "revision": ["1", "8"] }`: the same row.
  Its selected columns and relationships that changed, and its new incarnation
  and revision if they did. A JSON column is one value, sent whole whatever
  changed inside it.
- `{ "items": [[0, 17], [17, <change>], { "value": .. }, [18, 32]] }`: the same
  list. All of its items now, in order: `[place, count]` items of the last list
  as they were, `[place, change]` one that changed, or a new one.

A row that left a list is just not among the items. The difference does not say
whether it was deleted, changed or hidden. A row that enters has all its
selected columns, a row that stays only those that changed, and one that only
moved none. The server decides membership and order: the client applies no
filter. A row is known by its evidence in `snapshot.records`. One without it
(nothing wrote its revision) is known by its content, so when it changes it is
sent as a new one.

The server finds a difference between two answers that GraphQL resolved for
this subscriber, the ones that a client without differences would be sent. It
therefore holds nothing that the next complete frame would not, and a client
that applies it holds what that frame says. It saves bytes, not work: the server
resolves each answer as it does for a complete frame. A commit that leaves a
subscriber's result as it was sends it nothing.

A frame without `difference` is complete and replaces everything. The server
sends one first, so also after a reconnect; for an answer with errors, and after
it; when a resumable read could not replay; and when the two answers have
nothing in common. A subscriber that was too slow and missed some results gets
the difference between the last one it was sent and the newest.

A client that gets a number other than the next, or a difference that does not
fit its last result, shows nothing of it: a place the list does not have or that
was taken already, a member the object does not have, a change of another kind of
value. Nor does a difference fit that says anything besides what changed:
`errors`, `data`, another `protocolVersion`, or in `extensions.distributed` a
member that is not in the table above. And none fits an answer with errors, since it
cannot say what became of them. The browser and the gateways refuse
the same ones (`tests/fixtures/live-difference-corpus.json`), so a server that
gives a difference a new member needs clients that know it.

The client then ends the subscription and opens it again as after a lost connection
(below), which starts with a complete frame. If a difference does not fit then
either, the replica asks for complete frames for as long as the query is live,
and reports it once as the diagnostic event `differences-refused`. One that fits
in between forgets the one that did not.

Give each subscription an `id` of its own, as the replica does. A frame of one
that was ended may still be on its way, and a client that uses the `id` again at
once could take it for one of the new subscription.

To find differences the server keeps an outline of the last answer for each
subscriber that asked ([memory](live/memory.md)): a 64-bit hash of each value
with its place. Two values of one place with the same hash would hide a change,
and the client would go on showing the old value. The hashes are keyed anew in
each process, so nobody can look for such values, and by chance it happens, in a
result of a thousand values, to one change in 10^16. The next change of that
value repairs it, and so does any complete frame, as after a reconnect.

A gateway that [shares a live read](gateway/live-sharing.md) among its clients,
native or Worker, asks its origin for differences and passes them on to the clients
that asked. It finds none itself. To the origin it is a reader like any other: it
opens its upstream again after a difference that does not fit, and asks for complete
frames after the second one.

## Failed live executions

A live execution that fails (for example a storage error or statement timeout)
is made once more: its reads, one or many, go back to where they stood in the
queue, before all that came after them and still wait, and each executes alone. So no read ends for what another one did, nor for
one timeout. The second failure is the read's, and it ends every subscription
that waited for that execution: one, if the execution was its own (the read it
opens with, or a catch-up), and all that share the read, if it was the
producer's. An external read that its executor refuses (`BAD_REQUEST`,
`FORBIDDEN`) is not tried again, since it asks the same each time. Everything
else is: an error that a moment cures, such as no free connection, looks like
one that stays.

A read that always fails therefore costs the database more than one statement.
The producer executes it twice. Whoever presents cursors, valid or not, also has
an opening execution of their own, which is made twice too, while the producer
is at work. And a read that asks for the rows it is routed by with a statement
of their own tries its query without them each time that fails. What one
subscription to such a read costs:

| it presents | plain read: most measured / possible | routed by a statement of its own: most measured / possible |
| --- | ---: | ---: |
| no cursors | 2 / 2 | 4 / 4 |
| what is no cursor | 3 / 4 | 5 / 8 |
| a cursor of somebody else | 3 / 4 | 3 / 6 |

It is less than possible when the first two executions are one statement, or
when the client, told of its own failure, has left before the producer is done.

A read that has failed has no result. The server sends exactly one **failure
frame** and then completes the operation. The failure ends that subscription:
the server sends no more frames for it and never attaches a later execution's
metadata to the failure frame. A failure frame has:

- `data` that is `null` or absent;
- a nonempty `errors` array, where each entry is an object with a string
  `message`;
- a valid base `extensions.distributed` envelope (`protocolVersion`,
  `schemaHash`, `authorizationGeneration`, `cacheScope`, `operation`, `user`
  when the session names one, and `trustedPresets` when the surface has any),
  with no `snapshot`, `live` or `command`.

The client checks the envelope's binding, schema, operation and authorization
generation in the same way as for any other response. The failure frame then
works like an HTTP error response: it admits nothing. It writes no data or
membership, advances no cursor or operation generation, takes no ownership and
confirms no command. The client shows the original GraphQL errors for that
operation and keeps any previously admitted data readable. It closes the
failed stream. After a bounded backoff (1s, doubling to at most 30s, each
delay shortened by a random share of up to half so that clients do not reopen
in step), it refreshes the operation over HTTP and opens a fresh subscription
for the operation's current watches. That subscription resumes from the last
admitted cursors, if there are any. The backoff resets when an admitted frame
arrives, and that frame also replaces the errors. This is how a live query
recovers after its storage comes back, without a page reload. Disposing the
last watch or ending the authorization generation cancels a pending reopen.

The subscribers of a shared read get its failure at the same moment, however
many they are, and nothing at the server spreads their return. The client's
random share does: they come back over the half second from 0.5s to 1s after it,
each with one HTTP query and one subscription. If the read fails again the next
return is spread over one second, then two, up to 15.

A lost connection takes the same path. The client keeps one WebSocket per
endpoint and credential and runs every live query over it as a separate
`graphql-transport-ws` subscription. When that socket errors or closes, each
of its subscriptions ends with a retryable error and is reopened as above; the
first one to reopen dials the socket again and the others share it. The
connection keeps its own backoff, so the queries of one page cause one dial
per attempt. A close that reconnecting cannot fix is not retried: a protocol
violation (1002) and the 4400-4499 codes except 4408 and 4401. An `error`
message for one subscription is retried only when it is `LIVE_RESET_REQUIRED`
or `FRESHNESS_SCOPE_CHANGED`.

4401 is a refused or expired credential (`unauthorized` at `connection_init`,
`token expired` later). The client asks the session source's `renew()` for a
fresh credential, once for every request and socket refused while it runs,
and reports nothing meanwhile. With a new credential the subscriptions reopen
on it; without one they end with the 4401 error and are not retried. An HTTP
request refused 401 is sent once more after a renewal that changed the
credential. Ending a session that cannot be renewed (sending the user to sign
in) is the application's, in its `renew()`. A read still refused ends with
`extensions.code` `UNAUTHENTICATED`, as a socket closed 4401 does (`FORBIDDEN`
for 403 and 4403): a non-2xx HTTP answer is classified by its status and never
read as a protocol envelope. A session without the role the client's surface
asks for is answered 200 with the code `FORBIDDEN` and no envelope, over HTTP
and in a live frame; the client takes that for a 403. A SvelteKit server render renews the same way
through `createDistributedSvelteKitServer`'s `renew(event)`, per request, and
rejects its `load` with a 401 `GraphqlHttpError` when that fails (see
`js/README.md`).

Ending the authorization generation closes every socket at once. With a cookie
session the credential does not tell two users apart, and the server keeps the
user of the upgrade request until the socket closes. The next subscription dials
a new one without a backoff. The server does not end a socket when its cookie
session ends: it closes when a verified identity expires or after
`WebsocketLimits::max_lifetime`.

A lost connection is not a query error. The query keeps its data, status and
`errors`; its `live` state is `reconnecting` until the reopened stream delivers
a frame, and an HTTP refresh that fails meanwhile adds no error either. The
replica reports the loss once, as `liveConnection` (`online` or
`reconnecting`, with `subscribeLiveConnection`; in SvelteKit the store
`useDistributedLiveConnection()`), so an application shows one
"reconnecting" notice instead of an error in every query.

Whichever of the HTTP refresh and the reopened stream answers first is
admitted; the other is fenced by the operation generation, so the cache never
moves back.

Only an error-only frame is a failure frame. A live frame that carries non-null
`data` (including partial data with errors) without both `snapshot` and `live`
is invalid, as are frames with `errors` that are absent, empty or malformed and
lack live metadata, and frames with a `snapshot` or `live` but not both. A
response without the `extensions.distributed` envelope is invalid too.
Intermediaries that cannot relay a failure frame, such as shared gateway live
fan-out, end the consumer with `LIVE_RESET_REQUIRED` instead.

Snapshot delivery does not relax read permissions or invent causal evidence.
Changes affecting only denied rows must not produce activity frames. A row
leaving the authorized result disappears from that operation's membership;
absence is not a globally authoritative deletion or tombstone.

Within one current subscription, snapshot frames are ordered. Nothing orders a
frame and the frame of another subscription, or a frame and an answer over HTTP.
Local cache revisions are not server projection positions: they order the requests of
the page, and cannot confirm optimistic commands. The replica does without that order,
because two queries of the same relationship (one field with the same arguments) have
the same members in it, whatever fields they select:

- Each frame of an open subscription writes the relationships that it has. The server
  sends a frame whenever the result differs from the last one of that subscription, so
  when changes stop, the last frame of each has what there is. Until then a slower
  subscription may put an older relationship back for the time that its next frame
  takes. With one live query on the page that never happens, whatever other queries there
  are. With two it was seen at ten changes a second, if the server reads up to 40 ms
  after a change: on 2 of 60 pages. If each subscription is up to 40 ms late by itself, on
  11 of 60 at that rate and on 1 at one change a second, for at most 28 ms. If each is up
  to 150 ms late, it is common with two: on 27 of 60 at one change a second and on all at
  ten, for at most 140 ms.
- Once a subscription ends, by whoever ended it, or no longer has a relationship, what
  it wrote last may be older than what an open one said before that. So the relationship
  is written again as the open one said it, without a request. If that one ends too before
  it says anything, the other may have been the quicker one: its last frame is written
  again if both had said the same before it. If no open subscription has the relationship,
  the answers below write it, and the one that was last left to the ended subscription
  does so at once. Neither makes the relationship later than it was, so a request that is
  under way at that moment, such as a `refresh()`, is answered as the rules below say.
  Frames of a closed subscription, or of a previous authorization generation, are ignored.
- What changes after the last frame of a subscription that the page closes, nobody may
  have told. So once its query is collected (`retentionGraceMs`, 30 seconds unless the
  page says otherwise), one query on the page that has the relationship is asked for, with
  one request. It is not if another subscription has the relationship, or if one of these
  queries was asked for after the relationship was written last.
- An answer completes rows, and leaves the members of each relationship that an open
  subscription has as they are, also if the page asked with `refresh()`. They are not
  marked good if the answer has other ones. A row that is new in the answer is kept, and
  shown when a frame has it. An answer writes the other relationships, and those of
  which it has the members that are there or that a subscription said last: that makes
  one good again that was stale. One that a field of the answer failed in stays as good
  as it was, and so does one that the answer has not got at all.
- An answer does not write a relationship that was written after it was asked for. That
  holds too if positions say that the answer is later than the last frame of its own
  query: another query may have written it since. If its query still lacks something, it
  is asked for once more.
- An answer with errors puts its query in `error`. If the last frame of the query's own
  subscription had none, that begins anew, once for each such answer: its first frame has
  what the answer lacks, and is from after a command that asked. So the query is `ready`
  again. A subscription whose frames have errors too goes on as it is.
- An answer that names another user than the one it was asked for is never ignored: the
  replica is emptied, and has what that user may see.

So a change costs at most one request for each query of the page, for what a row lacks
that another query brought, and no subscription.

Rows without a key, such as aggregates, or of which the server has no evidence, as of an
external read source, are the operation's own. The relationship has those of the operation
that wrote it last, and each operation has its own besides, which it shows if those lack a
field that it selects. It is asked for again if the relationship has been written since
with another number of rows, or with other values in a field that both select. Nothing
compares such rows of two queries, so a subscription has no say in those of another query
that has one too: the answer of that is written. An older server state does not replace
them where a subscription has the relationship.

After a command whose effect the client cannot compute, the replica asks for the queries
again, and these answers write every relationship: the last frame may be from before the
command. That begins no subscription anew, whatever number of commands there is.

A subscription may be open and dead: the server's pings are WebSocket control frames,
which a browser does not show to a page. If an answer, or a frame of another
subscription, has other members than the last frame of a subscription, no position says
that it is the older one, and nothing comes of that subscription for five seconds, it is
taken for lost: it begins anew, and until its first frame the relationship has the
members of the answer that was left to it. Its first frame is written also if nothing
has changed on the server since its last one.
This is done once for the same two results, until the two agree, because the subscription
may be right. The row may have come and gone, or the server gives the two queries
different rows. Two such queries share the relationship, and both show what was written
last. If nothing is asked for beside a dead subscription, the page learns of it when the
socket closes.

With `resumable` delivery positions decide between the answers and the frames of one
query, and between those of two queries with the same SQL: the older result writes no
relationship, whoever has written it since. These rules hold where positions do not
compare, such as those of two queries with other SQL. An answer at the position of the
subscription leaves that open; a later one has it begin anew from there. Results at one
position need not be the same, because a table without a projector moves none: each is
written as if there were no positions. One that has not got a relationship, because that
failed, makes it stale, unless an open subscription has it.

The server and the generated-client runtime must speak the same protocol;
an unknown live `mode` or other wire form fails closed.

## External read sources and leaderboard roots

Roots that are not read-model roots come from an external read source
(`distributed::graphql::ExternalReadSource`, attached to a catalog
Surface with `Surface::with_external_sources` and served with
`GraphqlEngineBuilder::external_read_source(executor)`). The source declares
its roots, result object types, per-role grants, the session claims it reads,
its contract entry and its client-manifest entry; the engine renders,
authorizes, fingerprints and exports them and runs each call through the
source's `ExternalReadExecutor`, which returns the value, a scope (bound
into the protocol scope token) and the change keys a live read waits on.

Sorted-set leaderboards (the `distributed_leaderboard` crate, Redis with its
`redis` feature) are the one external read source:
`external_read_source(Arc::new(LeaderboardRoots::new(LeaderboardSurface, store)))`. For a surface
named `xp`, a role's grant (`LeaderboardGrant`) selects the roots:
`xpLeaderboard(first)`, `xpLeaderboardAround(radius)`, `xpMyRank` and, only
with `rank_any_member`, `xpRank(member)`. A board family
(`LeaderboardSurface::family`) adds `board: String!` to each. The viewer
roots take the member from the verified session claim (default `x-user-id`,
`LeaderboardSurface::member_claim`), never from an argument, and fail with
`FORBIDDEN` when the claim is absent. The same declaration feeds the static
SDL, the client manifest (`external.leaderboards`, omitted when empty) and
the generated
`leaderboards.ts` (typed documents and `@live` subscription documents).

`xpLeaderboard`, `xpLeaderboardAround` and `xpMyRank` are also subscription
roots. They re-execute when the board's change key
(`leaderboard:{board}`) or the every-board key (`leaderboard:*`) is
published, which `distributed_leaderboard::change_listener(&engine)` does
when registered on the
`LeaderboardProjector` that writes the board (applied changes and rebuild
promotions; duplicates are silent). Pushes are hash-gated like SQL live
queries, and a failed execution is terminal. With the causal protocol on,
a leaderboard result carries an incomplete snapshot
(`recordsComplete: false`, `indexesComparable: false`) and live frames use
`snapshot` mode with `reset: true`: leaderboard rows are never normalized
into the replica cache or resumed from cursors.

The listener is in-process. When the projector runs in another process
(a zone server projecting kills into Redis while a GraphQL service serves
the same boards), the change goes over the application's bus:

- the projector's process registers `LeaderboardChangePublisher::listener()`,
  which publishes a `distributed.leaderboard.changed` event
  (`{ "board": "<name>" }`) per changed board. Pending boards are a bounded
  set (`spawn(publisher, capacity)`): repeated changes to a board coalesce,
  and a change to one board more than fits replaces the set with a single
  every-board notice (`{}`), so a slow or down bus costs bounded memory and
  subscribers resync instead. Retryable publish errors are retried with
  backoff; permanently refused notices are dropped;
- the GraphQL process runs `distributed_leaderboard::change_handlers(&engine,
  group)` with `bus.subscribe(..)` under a consumer group of its own, so
  every GraphQL process receives every notice and republishes
  `leaderboard:{board}` (or `leaderboard:*`) on its `ChangeHub`.

A notice only names the board; the subscriber re-reads its store, so
duplicate or replayed notices push nothing new.
