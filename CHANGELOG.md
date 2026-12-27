### What's changed in v5.8.0

* feat(game): share the Mob Pit Babylon and Three renderers with authenticated recovery

  Extract the game adapters from #500 and keep the production host from #507. Carry forward the WebGPU build target and camera settling fixes from #503.

  Implements [[tasks/mobpit-renderer-extraction]]

* feat(game): restore cold cells and keep motion continuous between rooms

  Port #500 grid helpers and the independent runtime changes from #503, retaining the existing presence commands and schema.

  Implements [[tasks/mobpit-world-restack]]

* feat(game): isolate seeded world generation in a private Rust library

  Extract the world library and upstream notices from #503 without enabling the new simulation in Mob Pit.

  Implements [[tasks/mobpit-world-restack]]

* feat(game): connect Mob Pit habitats and ecology to the authenticated host

  Implements [[tasks/mobpit-world-restack]]

* feat(game): port terrain shaders, caverns and portal travel

  Ports #508 atop the extracted world. Retains the room dormancy assertion. Implements [[tasks/mobpit-world-restack]]

* feat(game): bring Vesper rigs and motion into signed-in WebGPU play

  Includes MIT terms for original Vesper work and separate upstream notices in both exports. Implements [[tasks/mobpit-world-restack]]

* feat(game): preserve melee combos, parries and dodges on portal handoff

  Implements [[tasks/mobpit-world-restack]]

* feat(game): persist Vesper characters and equipment across rooms and sign-ins

  Keep cave clearance during flight and carry equipment through portals. Implements [[tasks/mobpit-world-restack]]

* feat(game): sync breakable walls without changing Collider literals

  Replays #510 using Colliders::push_with_base and tests flight under a lintel. Implements [[tasks/mobpit-world-restack]]

* fix(game): grade mountain shorelines and align obstacle colliders with terrain

  Implements [[tasks/mobpit-world-restack]]

* test(game): park signed-in players during slow renderer recovery

  Implements [[tasks/mobpit-world-restack]]

* : 

* : 

* : 

* : 

* : 

* : 

* : 

* : 

* test(game): verify two-way passage and exact wall damage across restore

  Implements [[tasks/mobpit-world-restack]]

* : 

* feat(game): bind Synth-6K PBR maps on Mob Pit terrain and masonry

  Vendor Synth-6K v6.1.0 and a curated CC0 preset set, bake once at load,
  and sample the atlas on habitats terrain and breakable stone walls.
  WebGL2 and missing WebGPU keep the existing procedural materials.

  Co-authored-by: Patrick Lee Scott <pat@patscott.io>

* fix(game): align room boundaries, intersect mesh ridges and check restored event progress

  Implements [[tasks/mobpit-world-restack]]

* test(game): gate Mob Pit room handoffs on three-rs-wasm WebGPU

  Keep the twelve crossings, delayed admission and queue and drift bounds. Require the actual WebGPU backend in the doorway and signed-in smoke runs. Keep the legacy worker checks available separately.

  Implements [[tasks/mobpit-world-restack]]

* : 

* : 

* fix(world): select precipitation sizes without a redundant closure

  Implements [[tasks/mobpit-world-restack]]

* : 

* docs(game): identify the WebGPU meadow and the environment for browser reruns

  Implements [[tasks/mobpit-world-restack]]

* : 

* :  (by @patrickleet)

* :  (by @patrickleet)

* :  (by @patrickleet)

* :  (by @patrickleet)

* :  (by @patrickleet)

* chore(game): ignore the signed-in build copy of the Synth-6K presets (by @patrickleet)

  Implements [[tasks/mobpit-world-restack]]

* docs(game): distinguish meadow grass from the Synth-6K surface textures (by @patrickleet)

  Implements [[tasks/mobpit-world-restack]]

* feat(game): build Mob Pit a cottage of stone and oak (by @patrickleet)

  A cottage stands in about one level room in six: stone walls with a door
  and windows, and a roof of oak plates, rafters and boards. A plan now
  holds pieces on several lattices. Oak is chopped through and splits along
  its grain, pegs and nails hold it. When too little wall is left, the roof
  comes down by its load.

  Rubble that lies still becomes a fixed body, so piles come to rest.
  Whole pieces are drawn as their visible sides from 12 m on.

  The crates that work out the falling are compiled with optimisation for
  tests, which takes the room tests from minutes to seconds.

  Implements [[tasks/mobpit-cottage]]

* feat(game): stop Mob Pit's blades at stone and wood (by @patrickleet)

  A strike now ends at the first solid thing in its way. The authority
  breaks what is there, and every client works out the same point: the
  edge or the knuckles rest on it, sparks or splinters fly off it, and
  the arm is thrown back. The view sword of first person does the same.

  A sword reaches further than a fist and does more to stone, as it
  does to a mob. Dust rises where voxels are lost, not at the centre of
  their stone.

  Implements [[tasks/mobpit-blows]]

* feat(game): let falling stones and beams hurt in Mob Pit (by @patrickleet)

  What comes down on a player or a mob costs hit points by its weight and
  its speed where it meets them, once for each piece, and glances off. A
  raised guard and steel help as against a mob, and a mob that is killed
  counts for whoever brought the stone down, from next door too. What
  lies still, is pushed or is stood on hurts nobody.

  Implements [[tasks/mobpit-blows]]

* test(game): wait for a still camera before comparing Mob Pit's grass (by @patrickleet)

  The slam ring check compares four captures pixel by pixel, two frames after
  it moves the camera to a staged spot. The camera takes about 3 s to settle
  over the ground there and moves 35 pixels meanwhile, so the share of the ring
  that counted as visible was between 60 and 99 percent.

  Found in [[tasks/mobpit-blows]]

* fix(game): keep players out of the walls of a damaged Mob Pit house (by @patrickleet)

  Once any stone overlapped a player, the wall was tested with a body only
  4 cm wide, and that body slipped through the joints. A few blows were
  enough to walk through a wall that was still standing.

  A stone that already overlaps a player now stops them from getting any
  closer to it, at their full width: they can always step out, but not go
  through. The new `Colliders::stops` in the framework decides that, for
  players and mobs alike.

  A hole has to fit a body now, so blows go for what is still in its way:
  a blade meets the closest stone anywhere in the path of the body, up to
  the head, also where the player would step up. A blow at the hollow of a
  broken stone hits what is left of that stone. In 21 tries at
  seven places of the cottage, a way through took 4 to 23 seconds.

  Refs [[tasks/mobpit-blows]]

* :  (by @patrickleet)

* fix(world): preserve fire progress and prevent reservoir flow overshoot (by @patrickleet)

  Implements [[tasks/mobpit-world-restack]]

* test(game): wait for each independent leaderboard update before rebuilding (by @patrickleet)

  Implements [[tasks/mobpit-world-restack]]

* fix(game): share the first guest identity across concurrent room admissions (by @patrickleet)

  Implements [[tasks/mobpit-world-restack]]

* feat(game): shade Vesper skin, fiber hair and woven gear with secondary motion (by @patrickleet)

  Implements [[tasks/mobpit-vesper-realism]]

* feat(game): persist Vesper wear and shade injuries, rain and soot in WebGPU (by @patrickleet)

  Implements [[tasks/mobpit-vesper-realism]]

* perf(game): stream a shared Vesper download and reuse imported rigs across WebGPU devices (by @patrickleet)

  Implements [[tasks/mobpit-vesper-realism]]

* feat(game): shade fitted hairstyles and filter fine Vesper strands in WebGPU (by @patrickleet)

  Implements [[tasks/mobpit-vesper-realism]]

* fix(game): preserve Vesper eye and hair lighting between lightning flashes (by @patrickleet)

  Implements [[tasks/mobpit-vesper-realism]]

* feat(game): keep expanded kits and individual wear on a player across rooms (by @patrickleet)

  Implements [[tasks/mobpit-vesper-collection]]

* feat(game): keep independent body adjustments in one confirmed fitting (by @patrickleet)

  Implements [[tasks/mobpit-vesper-collection]]

* feat(game): fit Vesper bodies, hair and layered outfits to player proportions in WebGPU (by @patrickleet)

  Implements [[tasks/mobpit-vesper-collection]]

* chore(game): use fixed-size pairs for WebGPU cave uniforms (by @patrickleet)

  Keep the eight vec4 entries in four coordinate and plane pairs. This satisfies the pinned renderer Clippy check after the terrain integration.

  Implements [[tasks/mobpit-vesper-restack]]

* :  (by @patrickleet)

* :  (by @patrickleet)

* fix(game): keep in-flight characters from earlier equipment rooms (by @patrickleet)

  Decode the original ticket with its two 16-bit kits before falling back to a pre-wardrobe handoff. Widen the gear and initialize both physique settings to neutral so entering the next room keeps the crossing and any pending change.

  Implements [[tasks/mobpit-vesper-restack]]

* feat(game): add terrain shaders, cavern cameras and portal travel (#516) (by @patrickleet)

  * feat(game): share the Mob Pit Babylon and Three renderers with authenticated recovery

  Extract the game adapters from #500 and keep the production host from #507. Carry forward the WebGPU build target and camera settling fixes from #503.

  Implements [[tasks/mobpit-renderer-extraction]]

  * feat(game): restore cold cells and keep motion continuous between rooms

  Port #500 grid helpers and the independent runtime changes from #503, retaining the existing presence commands and schema.

  Implements [[tasks/mobpit-world-restack]]

  * feat(game): isolate seeded world generation in a private Rust library

  Extract the world library and upstream notices from #503 without enabling the new simulation in Mob Pit.

  Implements [[tasks/mobpit-world-restack]]

  * feat(game): connect Mob Pit habitats and ecology to the authenticated host

  Implements [[tasks/mobpit-world-restack]]

  * feat(game): port terrain shaders, caverns and portal travel

  Ports #508 atop the extracted world. Retains the room dormancy assertion. Implements [[tasks/mobpit-world-restack]]

  * fix(game): grade mountain shorelines and align obstacle colliders with terrain

  Implements [[tasks/mobpit-world-restack]]

  * test(game): park signed-in players during slow renderer recovery

  Implements [[tasks/mobpit-world-restack]]

  * fix(game): align room boundaries, intersect mesh ridges and check restored event progress

  Implements [[tasks/mobpit-world-restack]]

  * test(game): gate Mob Pit room handoffs on three-rs-wasm WebGPU

  Keep the twelve crossings, delayed admission and queue and drift bounds. Require the actual WebGPU backend in the doorway and signed-in smoke runs. Keep the legacy worker checks available separately.

  Implements [[tasks/mobpit-world-restack]]

  * fix(world): select precipitation sizes without a redundant closure

  Implements [[tasks/mobpit-world-restack]]

  * docs(game): identify the WebGPU meadow and the environment for browser reruns

  Implements [[tasks/mobpit-world-restack]]

  * fix(world): preserve fire progress and prevent reservoir flow overshoot

  Implements [[tasks/mobpit-world-restack]]

  * test(game): wait for each independent leaderboard update before rebuilding

  Implements [[tasks/mobpit-world-restack]]

  * feat(game): connect the living world to signed-in Mob Pit (#515)

  * feat(game): share the Mob Pit Babylon and Three renderers with authenticated recovery

  Extract the game adapters from #500 and keep the production host from #507. Carry forward the WebGPU build target and camera settling fixes from #503.

  Implements [[tasks/mobpit-renderer-extraction]]

  * feat(game): restore cold cells and keep motion continuous between rooms

  Port #500 grid helpers and the independent runtime changes from #503, retaining the existing presence commands and schema.

  Implements [[tasks/mobpit-world-restack]]

  * feat(game): isolate seeded world generation in a private Rust library

  Extract the world library and upstream notices from #503 without enabling the new simulation in Mob Pit.

  Implements [[tasks/mobpit-world-restack]]

  * feat(game): connect Mob Pit habitats and ecology to the authenticated host

  Implements [[tasks/mobpit-world-restack]]

  * test(game): park signed-in players during slow renderer recovery

  Implements [[tasks/mobpit-world-restack]]

  * fix(game): align room boundaries, intersect mesh ridges and check restored event progress

  Implements [[tasks/mobpit-world-restack]]

  * test(game): gate Mob Pit room handoffs on three-rs-wasm WebGPU

  Keep the twelve crossings, delayed admission and queue and drift bounds. Require the actual WebGPU backend in the doorway and signed-in smoke runs. Keep the legacy worker checks available separately.

  Implements [[tasks/mobpit-world-restack]]

  * fix(world): select precipitation sizes without a redundant closure

  Implements [[tasks/mobpit-world-restack]]

  * docs(game): identify the WebGPU meadow and the environment for browser reruns

  Implements [[tasks/mobpit-world-restack]]

  * fix(world): preserve fire progress and prevent reservoir flow overshoot

  Implements [[tasks/mobpit-world-restack]]

  * test(game): wait for each independent leaderboard update before rebuilding

  Implements [[tasks/mobpit-world-restack]]

* :  (by @patrickleet)

* :  (by @patrickleet)

* :  (by @patrickleet)

* :  (by @patrickleet)

* :  (by @patrickleet)

* feat(game): animate Vesper players with a shared motion library (#517) (by @patrickleet)

  * feat(game): share the Mob Pit Babylon and Three renderers with authenticated recovery

  Extract the game adapters from #500 and keep the production host from #507. Carry forward the WebGPU build target and camera settling fixes from #503.

  Implements [[tasks/mobpit-renderer-extraction]]

  * feat(game): restore cold cells and keep motion continuous between rooms

  Port #500 grid helpers and the independent runtime changes from #503, retaining the existing presence commands and schema.

  Implements [[tasks/mobpit-world-restack]]

  * feat(game): isolate seeded world generation in a private Rust library

  Extract the world library and upstream notices from #503 without enabling the new simulation in Mob Pit.

  Implements [[tasks/mobpit-world-restack]]

  * feat(game): connect Mob Pit habitats and ecology to the authenticated host

  Implements [[tasks/mobpit-world-restack]]

  * feat(game): port terrain shaders, caverns and portal travel

  Ports #508 atop the extracted world. Retains the room dormancy assertion. Implements [[tasks/mobpit-world-restack]]

  * feat(game): bring Vesper rigs and motion into signed-in WebGPU play

  Includes MIT terms for original Vesper work and separate upstream notices in both exports. Implements [[tasks/mobpit-world-restack]]

  * fix(game): grade mountain shorelines and align obstacle colliders with terrain

  Implements [[tasks/mobpit-world-restack]]

  * test(game): park signed-in players during slow renderer recovery

  Implements [[tasks/mobpit-world-restack]]

  * fix(game): align room boundaries, intersect mesh ridges and check restored event progress

  Implements [[tasks/mobpit-world-restack]]

  * test(game): gate Mob Pit room handoffs on three-rs-wasm WebGPU

  Keep the twelve crossings, delayed admission and queue and drift bounds. Require the actual WebGPU backend in the doorway and signed-in smoke runs. Keep the legacy worker checks available separately.

  Implements [[tasks/mobpit-world-restack]]

  * fix(world): select precipitation sizes without a redundant closure

  Implements [[tasks/mobpit-world-restack]]

  * docs(game): identify the WebGPU meadow and the environment for browser reruns

  Implements [[tasks/mobpit-world-restack]]

  * fix(world): preserve fire progress and prevent reservoir flow overshoot

  Implements [[tasks/mobpit-world-restack]]

  * test(game): wait for each independent leaderboard update before rebuilding

  Implements [[tasks/mobpit-world-restack]]

* test(game): isolate the second WebGPU sign-in on software adapters (by @patrickleet)

  Implements [[tasks/mobpit-world-restack]]

* :  (by @patrickleet)

* :  (by @patrickleet)

* :  (by @patrickleet)

* :  (by @patrickleet)

* fix(game): let a blow reach every stone that stops its maker (by @patrickleet)

  Two tests passed on arm64 and failed on x86_64, where the stones fall a
  little differently.

  Who hews at a wall could be stuck there for good:
  - A body is 0.34 m wide to each side, but blows felt only 0.3366 m. A stone
    whose edge lay between the two stopped the player and was never hit. This
    is what failed on x86_64.
  - A blow at the hollow part of a long stone, more than 0.3 m from what is
    left of it, broke nothing.
  - Thin pieces slipped between two rows of a blow, and low steps between the
    places where it looked for them.
  - A stone overhead that the player was leaving behind kept them from
    stepping up, and no blow goes that way.

  A new test holds blows against whatever stops a body, for random stones. The
  hewing test now checks each tick that nobody goes deeper into a stone. It
  measured the least distance, which rubble below the feet changes as well.

  The cottage test had people stand beside the beams, where it is chance
  whether a stone grazes them hard enough to hurt. They now stand below the
  beams, and all of them must be hurt. A pile may also take longer to rest.

  Implements [[tasks/mobpit-blows]]

* :  (by @patrickleet)

* :  (by @patrickleet)

* test(game): isolate the second WebGPU sign-in on software adapters (by @patrickleet)

  Implements [[tasks/mobpit-world-restack]]

* :  (by @patrickleet)

* :  (by @patrickleet)

* :  (by @patrickleet)

* :  (by @patrickleet)

* feat(game): add terrain shaders, cavern cameras and portal travel (#516) (by @patrickleet)

  feat(game): add terrain shaders, cavern cameras and portal travel

* feat(game): animate Vesper players with a shared motion library (#517) (by @patrickleet)

  feat(game): animate Vesper players with a shared motion library

* feat(game): replicate melee combos, guards, parries and dodges (#518) (by @patrickleet)

  feat(game): replicate melee combos, guards, parries and dodges

* feat(game): persist Vesper characters and equipment across sign-ins (#519) (by @patrickleet)

  feat(game): persist Vesper characters and equipment across sign-ins

* feat(game): synchronize breakable walls and preserve Collider compatibility (#520) (by @patrickleet)

  feat(game): synchronize breakable walls and preserve Collider compatibility

* feat(game): bind Synth-6K PBR maps on Mob Pit terrain and masonry (#521) (by @patrickleet)

  feat(game): bind Synth-6K PBR maps on Mob Pit terrain and masonry

* fix(game): resolve Synth-6K browser imports through the bundled type declarations (by @patrickleet)

  Implements [[tasks/mobpit-world-restack]]

* feat(game): build Mob Pit a cottage of stone and oak (#522) (by @patrickleet)

  feat(game): build Mob Pit a cottage of stone and oak

* feat(game): make blows land and falling stones hurt in Mob Pit (#523) (by @patrickleet)

  feat(game): make blows land and falling stones hurt in Mob Pit

* feat(game): customize Vesper proportions and persist clothing wear in Mob Pit (#524) (by @patrickleet)

  feat(game): customize Vesper proportions and persist clothing wear in Mob Pit

* fix(game): open the living WebGPU world after Mob Pit sign-in (#525) (by @patrickleet)

  * fix(game): open the living WebGPU world after Mob Pit sign-in

  Implements [[tasks/mobpit-world-restack]]

  * fix(game): keep player stats clear of the habitat shortcuts

  Implements [[tasks/mobpit-world-restack]]

* feat(game): excavate shared voxel terrain with explosions in Mob Pit (#530) (by @patrickleet)

  * feat(game): excavate shared voxel terrain with impact charges

  [[tasks/mobpit-voxel-terrain]]

  * feat(game): settle rubble, water, vegetation and chart against excavated ground

  [[tasks/mobpit-voxel-terrain]]

  * perf(game): retain plant and masonry meshes through voxel blasts

  Use per-root visibility masks and retained paving buffers. Share the ground impulse with other explosives and bind charges to D-pad Up.

  [[tasks/mobpit-voxel-terrain]]

  * feat(game): seat fractured paving on the new crater slopes

  Reuse the actual torn flags and their finishes. Restore or deepen the same fragments from a complete room report.

  [[tasks/mobpit-voxel-terrain]]

  * fix(game): preserve falling rubble momentum across room sleep

  Resume stones above excavated ground with the same velocity and settling history. Retain old snapshots and avoid storing extra state for sleeping pieces. Fix a breached wall closing on a return jump after hibernation.

  [[tasks/mobpit-voxel-terrain]]

  * test(game): load legacy moving debris at its saved pose

  [[tasks/mobpit-voxel-terrain]]

  * test(game): retain edited terrain through a live doorway round trip

  Count edge-triggered charges at the client, then confirm the authority sends the same surface to a late player. Release the player at the door and verify the neighboring room and the journey back.

  [[tasks/mobpit-voxel-terrain]]

  * fix(game): reserve the D-pad for companions and use L3 for impact charges

  [[tasks/mobpit-voxel-terrain]]

  * docs(game): show how to open and swim into a river channel

  [[tasks/mobpit-voxel-terrain]]

  * fix(game): show the impact shortcut beside the laser in the play HUD

  Leave room for the health bar and for the longer flight prompt at intermediate screen widths.

  [[tasks/mobpit-voxel-terrain]]

  * docs(game): explain live terrain impact audio and its controls

  * fix(game): keep ice off dry craters and break it over flooded cuts

  Clip the floating sheets to the same sealed bed as water. Share the timed plate fractures across handoffs. Exercise a wall strike and a bank breach in midwinter, then restore both from room sleep.

  [[tasks/mobpit-voxel-terrain]]

  * refactor(game): distinguish ice over bedrock from a changed floor

  Keep the street impact hook ahead of both outcomes in the combined city build. Ice without a soil change can use the lighter support update.

  [[tasks/mobpit-voxel-terrain]]

  * fix(game): let crater rims shade the floor in flat habitats

  A blast turns a level lawn into a bank. Include the new surface in the existing sun depth pass and restore the original shadow behavior on a full reset.

  [[tasks/mobpit-voxel-terrain]]

  * test(game): replay wall crossings from the same rubble state after restore

  A player walking through a breach can move the stones. Save before probing the gap and repeat both directions in the original order from that snapshot. Keep the exact wall round trip and require each crossing without another attack.

  [[tasks/mobpit-webgpu-frame-time]]

  (cherry picked from commit 8ef76b7a1367b7ef9e7a3c8417ae6eb27ce3da46)

  * fix(game): let signed-in players create a character before drawing terrain on software GPUs

  The first habitat frame can hold animation callbacks for over a minute on SwiftShader. Pace the private stage separately, keep commands flowing, and reserve the software adapter for the visible dialog until it closes. Exercise both the real preview and the world after creation, retaining the normal scene and handoff checks.

  Adapted from ff748eada895f12aefe95ed32652d4b2ca5e2d49 in #528, using this branch’s GPU types and holding the world through the full dialog.

  [[tasks/mobpit-voxel-terrain]]

  * fix(game): keep input flowing while software WebGPU draws the first habitat

  Let the browser show a saved character before building the landscape.
  A fallback adapter can stall animation callbacks even on a small canvas.
  Keep sending both fitting inputs at the room tick rate until the device
  catches up. Avoid a third software device and sixteen texture bakes at
  startup, with s6k=1 to opt back in.

  Hold animation callbacks and the world queue to prove a real browser
  can still save. Exercise the same signed-in controls by keyboard on the
  software backend and pointer on hardware. Require a new document, the
  restored character and a rendered room across reloads.

  Adapt the software clock and keyboard checks from 779882cb3 and
  8ea3aaa85 and the navigation handoff from defc2a3c1.

  [[tasks/mobpit-voxel-terrain]]

  * test(game): require a playable frame when switching signed-in terrain

  Linux Chromium can report visible geometry at frame zero. Wait for
  the rendered player and room as well as the saved outfit. Enter on
  the grid link also waits for document commit, so give it the same
  budget used for software navigation. The movement and reconnect
  assertions keep their own deadlines.

  [[tasks/mobpit-voxel-terrain]]


See full diff: [v5.7.0...v5.8.0](https://github.com/hops-ops/distributed/compare/v5.7.0...v5.8.0)
