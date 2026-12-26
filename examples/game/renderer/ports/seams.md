# Room seam disturbances

Ice fractures, ground fire, water strikes and airborne embers use the same signed room grid as player handoffs.

## Ground contact between live rooms

Each of the four faces has 40 one-metre lanes. An active owner sends a mask, tick and revision with the mean release, elevation, generation and age at the contributing lanes. Its neighbor accepts only the facing owner and applies at most one exposure per lane on a later quarter-second tick. The transport allowance is two ticks. Losing contact cancels unspent lanes. Corrections cannot charge a second dose, and packets from an earlier activation cannot start a new episode. Heat cannot cross a diagonal. Each owner integrates its own mass, slope, local weather and water.

A bucket sends one disk to every intersected live neighbor, including a diagonal at a corner. Each recipient transforms the center into its own room and deduplicates the event before wetting individual metres. Wet-history masks survive saves. Water that missed a tree cannot suppress a delayed strike on its trunk. Old records without a mask describe the entire patch.

## Replication and recovery

The `fireline` field on the room's `pit` entity uses a 30-byte ASCII header with a format tag, quarter-second clock, revision and membership mask. Each `firePatch` entity (kind 5) holds one 43–123 byte ASCII string. Byte-identical patches need no fresh delta. Observers reject superseded rows, age missing observations and reconstruct the current stage from a late baseline. The 100-character `woodland` projection remains available for older observations. New workers and generated game clients must be deployed together.

A sparse checkpoint retains the fuel classes, bound water, shoots, gas, carbon, heat, emissions, ages, pending local firebrands and integration remainder. Loading validates the entire record before replacing state. Older snapshots can still supply precise or six-bit scars. Sleep ages existing pockets locally with bounded work. Ground contact never wakes an unoccupied neighbor or simulates a chain of dormant rooms.

## Durable embers and ice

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
  planting intact. A fresh ignition can keep an empty room ticking for up to
  18 seconds while gas burns or a local firebrand is airborne. A charred
  patch alone cannot delay sleep. A consumed ember stays deduplicated
  across sleep and dousing.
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

The [two-host test](../../server/rooms/src/zone/landscape/tests.rs) checks dropped and reordered contact, a late baseline and a water cut that leaves another burning metre in the same patch. The celld scenarios cover [durable embers and ice](../../client/tests/mobpit-seams-headless.test.mjs) and [late join, dousing, reconnect, doorway and sleep](../../client/tests/mobpit-wildfire-headless.test.mjs).
