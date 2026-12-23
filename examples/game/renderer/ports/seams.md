# Room seam disturbances

Ice fractures and windborne embers cross the same signed room grid as player handoffs.

- The authority applies a fracture immediately to the physical plate, including its one-plate overlap. Active neighbours receive prompt zone messages. Signed handoffs add only the unexpired plates shared by the two surveys and recompute support at arrival. Ordinary dry handoffs keep their original wire format.
- Each destination has a `room-ecology/pit.x.y` celld cell. The room's fact outbox records disturbances without waiting on storage in the tick. The cell validates source, adjacency, timestamp and hop budget, then merges a single SQLite row by physical plate and by ingress lane. State remains bounded by the 10×10 plate survey and 4×10 ingress lanes. It stores no growing event log. A duplicate can't extend a fracture or reignite a consumed ember.
- The live room watches its durable view. A commit pushes to that destination even after lost watch leases, with transient failures retried by the fact outbox. A cold room does not start ticking from either a zone message or a view push. On activation it reads the latest view, and unexpired cracks and historical embers merge into its snapshot.
- Ice refreezes at its original absolute deadline, 44 seconds after break.
  Both owners use the same transmitted second and boundary-lane rain for
  ember transfer. Wind at that contact governs the outbound direction. An
  ember can ignite and relay during its 12-second flight window, subject to
  local ignition conditions. A later arrival within 240 seconds reconstructs
  an aged local scar and residual heat against historical contact rain,
  ingress rain and inundation. A historical ember cannot relay further.
  A recovered burn sets the regrowth deadline for the affected orchard
  or plot using the original event time. This keeps a subsequent harvest or
  planting intact. Fresh fire can sustain a bounded tick window. A consumed ember stays
  deduplicated across sleep and dousing.
- For a live tick gap of up to one second the authority replays at most
  four quarter-second steps. Lightning strikes encounter the same weather,
  standing water and fuel on the same step as in uninterrupted play.
- A missed local lightning strike is recovered independently from the shared
  storm schedule on first tick, restore or lag, with at most two candidates
  in the 240-second history. It can leave char and crop cooldowns without
  newly active heat, damage or seam propagation. When a renderer loses a
  room observation, cached cracks, fires, crops and workshops age from the
  last authority epoch using bounded estimates. The next valid observation
  supplies the current authority state.

The seam cell migration is v9 and the internal room view is message 16. Native hosts without celld retain prompt delivery and the signed handoff behavior.

Tests cover expiry, source validation, deduplication, prior doorway format, signed carried plates, rain at a shared contact, wet and dry ignition, aged ember recovery, sleeping and active celld destinations, process restart, dormant delivery, restored masks and missed lightning. The actual headless authority scenario is `examples/game/client/tests/mobpit-seams-headless.test.mjs`.
