### What's changed in v5.17.0

* feat(game): tunnel under roads and carry voxel damage across Mob Pit rooms (#589) (by @patrickleet)

  * feat(game): carry excavated ground and flood connections through room crossings

  [[tasks/mobpit-tunnel-excavation]]

  * feat(game): dig supported tunnels with walkable roofs in Mob Pit

  Fit a ramp and one overhead interval per excavated column. Keep both surfaces in prediction, combat, vehicle support and rendering. Let blasts remove the roof and water enter through the floor or a breached bank.

  [[tasks/mobpit-tunnel-excavation]]

  * feat(game): inspect live cuts and tunnel headroom on the Mob Pit map

  Show a pinned pair of sections through the selected voxel, using the same roof and bed as movement. Refresh the chart even when only a ceiling changes.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): keep tunnellers visible under low ceilings and shape exposed rock

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): update voxel collision and field controls independently of rendering

  Read the authoritative soil before movement replay and refresh both Wasm consumers on receipt. Coalesce pending edits into the next mesh and map draw. Exercise a roof pin during a live two-player blast.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): keep both tunnel ramps walkable through uphill turns

  Fit the climb against the earlier floor and taper a crossing into the existing ramp. Reserve shoulder clearance on slopes and walk the route back in the regression test.

  [[tasks/mobpit-tunnel-excavation]]

  * chore(game): keep the WebGPU renderer clean under current Clippy

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): keep the descent and the turn back out of a tunnel in view

  Allow a sight line above the entrance slope and switch to a shoulder view near a wall. Check the intervening rock along the offset sight line at both wide and narrow aspect ratios.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): respect rock cover and restore actors on their own floor

  Check the solid lip and roof for visibility, crowd movement, attacks and their projected warnings. Use the saved side of the roof to resolve support again when the room wakes or a player returns.

  [[tasks/mobpit-tunnel-excavation]]

  * perf(game): keep editable terrain responsive on software WebGPU

  Select materials after the actual canvas device is known. Keep the edited mesh, field textures and water displacement while reducing shader compilation and shadow work on CPU adapters. Keep the full clothing model in the character preview.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): keep roof supports intact when a level tunnel is extended

  Limit the taper to the floor of the junction. Raising both sides of the ceiling during an extension could break the span and drop a walker on the road into the tunnel. Exercise both shoulders and the centre across four stopping positions.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): contain thrown soil below the surviving tunnel roof

  Resolve a charge against the updated mesh before emitting dust. Spread the pressure front under retained rock and bounce clods off the ceiling. Keep open-air blasts and spray at newly opened skylights.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): keep freshly cut tunnels readable after dark

  Adapt to nearby earth and exposed rock when the sun sets. Both material profiles use the same falloff and preserve the uncut surface, masonry and daylight.

  [[tasks/mobpit-tunnel-excavation]]

  * test(game): give late WebGPU players independent software devices

  Avoid starving shader validation when another world is rendering. Wait for the displayed map to catch up with collision before comparing the exact depths for both players.

  [[tasks/mobpit-tunnel-excavation]]

  * feat(game): excavate one continuous demolition crater through rock and ice

  Resolve one pressure front and settle loose banks, tunnel supports and parked wheels once. Test the diagonal reach, broken ice, the road over a gallery and mixed charges against protected ground.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): shelter the risers between adjacent tunnel ceilings

  [[tasks/mobpit-tunnel-excavation]]

  * test(game): verify live soil and the delayed room snapshot separately

  The replica, prediction and minimap see ground damage before interpolation catches up. Verify both timelines through an actual handoff and return.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): preserve solid ramps and resolve truck impacts against roof faces

  Limit the height query to overhead soil. Use the nearest point on the retained slabs for sideways impacts, so a wheel can slide over their joints or back away. Exercise both levels of an arch and a glancing truck strike.

  [[tasks/mobpit-tunnel-excavation]]

  * docs(game): distinguish tunnel and demolition keys on the signed-in page

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): keep excavated rock continuous across the texture wrap

  Fold the room coordinates before projecting a wall. Sample whole texture repetitions and use periodic strata and fractures on both sides of the 32-room boundary.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): shelter stock and floors in both masonry passes

  Share the cutaway, ground exposure and interior rules so changing adapter cannot erase a floor or let snow and rain into a covered shop.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): keep winter ground below sheltered floors on software GPUs

  Share the snow displacement and use local deposits for soil dampness. The indoor rug and banners keep their woven details. A browser test walks from the snowy pavement to the hall and checks what actually reaches the screen.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): replay pending Mob Pit inputs against the new bed in all clients

  Feed the shared prediction and aiming module from the live replica before reconciliation. Cover a delayed descent and skylight, including the first snapshot before Create is delivered.

  [[tasks/mobpit-tunnel-excavation]]

  * feat(game): share voxel drainage, attack surfaces and tunnel camera with Babylon

  Expose the bed and compact roof intervals from the simulation. Fit both cameras against the same cuts. Sample warnings at the current attack elevation and verify native and Wasm projections against a published gallery.

  [[tasks/mobpit-tunnel-excavation]]

  * feat(game): keep digging and fighting after WebGPU device loss

  Rebuild the Babylon floor, waterline, intact roof turf and clipped paving from the current room. Share charge inputs, keep the chosen orbit, fit debris under cover and drape warnings on the correct level. Exercise recovery with a real GPU device loss, then break and flood a second roof.

  [[tasks/mobpit-tunnel-excavation]]

  * perf(game): retain Babylon scenery and resurvey damaged landings

  Keep the original paving and plant vertices. Remove unsupported index runs, refresh the fragments and reuse water until an affected triangle reaches it. Compare retained geometry against full generation and exercise a doorway crater on both sides.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): protect players during WebGL arrival and keep exploration settings

  Slow shader startup let mobs reach the player before the first frame. Send quiet commands until controls and rendering are ready, retain the selected exploration mode on device loss and keep movement live through handoffs.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): show a confirmed underground swing even between slow WebGL frames

  At 425 ms between draws an entire six-tick strike left no marker. Retain its direction for one draw at the same footing. Drop it after death, movement, a room change or a long stall. The simulation and damage timing stay unchanged.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): keep tunnel lighting and camera choices through WebGL recovery

  Keep the selected sky, sun position and world settings after device loss. Seat nearby actors on the exposed rock with a height-limited contact shadow. Set the initial orbit before loading the optional scenery so it cannot undo a zoom. Exercise both the live tunnel reading and the original unsurveyed waterway labels.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): send exact mountain roof heights to WebGL

  Use the collider floats instead of saturating signed millimetres above 32.767 m. Test all 5,184 possible roof quads together through the 64 KiB prediction codec.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): keep a companion on the roof it climbed

  Carry the swept floor into the support survey on long strides and arrival. Reproduce a nine-tick climb in the mountains above a 1.4-metre drop.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): reinstall each client floor before shared Wasm replay

  Track the published soil per module and room, independently of each replica. Retry evicted floors, targeting updates and same-tick replays without re-decoding the replica.

  [[tasks/mobpit-tunnel-excavation]]

  * test(game): check planted rows before and after a tunnel roof breaks

  Drive under a root bed in the new field survey. Keep the crops over the intact roof and tear the exposed tillage and plants out when the next charge opens it.

  [[tasks/mobpit-tunnel-excavation]]

  * fix(game): resume the tunnel camera and aim after device loss

  Carry the chosen orbit and first-person angles in the fallback URL fragment. Keep the orbit distinct from the temporary lens under low roofs, restore the view toggle, and exercise movement after a device failure without resetting the camera in the test.

  [[tasks/mobpit-tunnel-excavation]]

  * test(game): sample the first frame across a flooded doorway

  A delayed uplink can carry prediction to the far side of the overlap. One measured step of 3.7 cm landed just outside the old sampling window. Keep the receiving frame and use the generated passage width. Preserve the continuity, contact and wake assertions.

  [[tasks/mobpit-tunnel-excavation]]


See full diff: [v5.16.1...v5.17.0](https://github.com/hops-ops/distributed/compare/v5.16.1...v5.17.0)
