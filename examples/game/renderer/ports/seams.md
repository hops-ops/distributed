# Room seam disturbances

Ice fractures and windborne embers cross the same signed room grid as player handoffs.

- The authority applies a fracture immediately to the physical plate, including its one-plate overlap. Active neighbours receive prompt zone messages. Signed handoffs add only the unexpired plates shared by the two surveys and recompute support at arrival. Ordinary dry handoffs keep their original wire format.
- Each destination has a `room-ecology/pit.x.y` celld cell. The room's fact outbox records disturbances without waiting on storage in the tick. The cell validates source, adjacency, timestamp and hop budget, then merges a single SQLite row by physical plate and by ingress lane. State remains bounded by the 10×10 plate survey and 4×10 ingress lanes. It stores no growing event log. A duplicate can't extend a fracture or reignite a consumed ember.
- The live room watches its durable view. A commit pushes to that destination even after lost watch leases, with transient failures retried by the fact outbox. A cold room does not start ticking from either a zone message or a view push. On activation it reads the latest view, and unexpired cracks and historical embers merge into its snapshot.
- Ice refreezes at its original absolute deadline (44 seconds after break). An ember can ignite and relay only during its 12-second flight window; a later arrival within 240 seconds reconstructs locally aged char and heat against the departure weather and inundation. No retroactive relay chain wakes unseen authorities. A dormant in-memory room with fresh fire can tick for a bounded burn window, and an already-consumed ember stays deduplicated across sleep and dousing.

The seam cell migration is v9 and the internal room view is message 16. Native hosts without celld retain prompt delivery and the signed handoff behavior.

Tests cover expiry, source validation, deduplication, prior doorway format, signed carried plates, aged ember recovery, sleeping and active celld destinations, process restart, dormant delivery and restored masks. The actual headless authority scenario is `examples/game/client/tests/mobpit-seams-headless.test.mjs`.
