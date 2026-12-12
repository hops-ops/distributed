# Authenticated external facts

`DomainEventOccurrence::capture_external` represents an authenticated fact from
an external ledger, webhook or other durable source. It does not create an
aggregate, command receipt or business authorization. The adapter must verify
the source before calling the typed constructor. Deserializing an occurrence
alone does not authenticate its origin.

The source identity consists of producer, stream, numeric position and member
key, and an optional variant. Members of one external transaction share its
position, with distinct keys. The logical occurrence ID depends only on that
identity. Changing its descriptor,
body, timestamp or metadata preserves the ID and must fail the existing durable
input fingerprint fence. Retries must reproduce the same canonical bytes. When
the source has no timestamp, an adapter may explicitly use the Unix epoch as an
unknown-time sentinel; it must not present adapter receipt time as source time.

An `external_snapshot` projection applies full-row source snapshots. It orders
each external stream/member independently of actual broker delivery positions;
it does not invent an aggregate sequence. Aggregate projections and commands
keep their own authority and fencing rules. A fact derived from an external
fact keeps its source provenance and version, and an `external_snapshot`
projection takes it as a full-row snapshot at that version (see
[derived occurrences](guides/projections-and-read-models.md#input-identity-and-order)
for what its deriver owes).

NATS publishes external facts with a content-bound broker dedup key and a
separate reserved logical occurrence ID header. Thus identical retries within
the broker dedup window collapse, but altered bytes reach durable validation.
Different logical source facts with identical bodies never collapse. Retained
archive reads verify these headers and preserve external occurrences for replay.
Malformed or ambiguous identity headers fail permanently before dispatch and
remain unacknowledged. The supervisor sees the error; the adapter does not
silently terminate the message or advance progress past it.

### What a producer owes a projector

A projector orders an external fact by its source identity, not by the bus.
Each `(producer, stream, member key)` is one stream, and its position orders
the facts of that stream. A fact at one position is one immutable fact. So
the producer must:

- give every fact about one entity the same producer, stream and member key:
  one stream per entity;
- give later states of that entity strictly greater positions: a position
  that only grows, taken from the system of record;
- publish identical bytes for the same fact, however often and by whatever
  run it is published: the same source, the same `occurred_at` (the source's
  time for it, or the Unix epoch, never the time it was read) and the same
  body. A retry is then the same message id with the same bytes, a
  duplicate. The same id with other bytes is refused as message-id reuse and
  stops the partition: a producer defect, loud on purpose;
- name the content in `variant` when one position can carry different
  content (a listing whose position is the last event a state reflects, when
  the source changes state without moving it). Different variants at one
  position are different facts at one version: unordered, and a whole-row
  projection keeps the first to arrive;
- publish a full snapshot of the entity when the projection is
  `external_snapshot`. A late fact then proves itself superseded by the row's
  stored version and changes nothing.

`publish_external(source, occurred_at, event)` on a command builds the fact
from those three alone: its causation is its own id and it carries no trace
context or correlation of the command, so two commands that relay one fact
publish the same bytes. It is not one of the command's projection
obligations: a command cannot wait for the facts it relays.

A source with no monotonic position per entity (a log without sequence
numbers, a webhook that only carries a timestamp) cannot be a projector input
as it is. Give it one at ingress, for example a durable per-entity counter the
adapter commits before publishing, or keep it out of projections.

A projector that is not `external_snapshot` treats an older fact of a stream
it has passed as `out_of_order_input` and stops its partition (see
[projections and read models](guides/projections-and-read-models.md#input-identity-and-order)).

A fact delivered again under the same message id is a duplicate: it repeats no
row change, observation or business effect, in any generation. The same id
with other bytes or another causation is refused as message-id reuse (a fact
`publish_external` relays is caused by itself, so every relay agrees). Its
receipt (`projection_input_receipts`) is the only replay fence, so it must be
kept for as long as the source may replay. A bounded broker dedup window is
not such a fence.
An ingress that acknowledges an external cursor must first establish its own
required durable qualification (for example, a history projection atomically
committed with the protocol fingerprint), and retain source replay until then.
Publishing is not approval, and waiting for all UI consumers is unnecessary.

Offline snapshot rebuild preserves these same identities. It distinguishes
original aggregate positions, original external stream/position/member keys,
and derived occurrence IDs; unrelated external facts cannot collide at empty
aggregate fields. Duplicate logical IDs must retain identical canonical bytes.
Aggregate projections still require a complete original aggregate sequence
prefix. External positions may be sparse or shared by different members, so
the source adapter must certify the complete retained source range instead of
inventing a contiguous aggregate history. Rebuild still rejects omitted stored
source versions, changed content at one source position, and a different
source claiming an existing row. Derived facts rebuild like external ones:
the caller certifies the history holds every one. It does
not run business handlers, republish events, or reset delivery cursors.

Some original aggregate records are intentionally private and therefore absent
from the public archive. Public-archive-only rebuild remains fail-closed at such
a gap. An offline adapter can instead supply `AggregateRebuildCoverage`, built
from a complete original quiescent event-store stream, its independently read
head, an explicit authored private-contract inventory, and the retained public
occurrences. Missing or reordered records, unknown private contracts, missing
publications, changed public identities, and cross-stream substitution fail.
Every witnessed public occurrence must remain byte-identical in the rebuild
history. No private record is fabricated as a public event.
This constructor deliberately supports only authored single-publication streams
(one ordinal-zero occurrence per non-private record). The adapter must establish
that emitter contract; arbitrary one-to-many publication completeness cannot be
inferred from archive absence and is not covered by this API.

This is an operator trust boundary, not cryptographic authentication of an
arbitrary export: retain the original source provenance and review the artifact
digest. The digest prevents substitution of the reviewed artifact. It does not
prove arbitrary private payloads reconstruct a public JSON state. Authored
event-to-public contract mappings and typed projection body validation remain
required; an absent broker message never makes a source record private.
