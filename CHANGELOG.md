### What's changed in v5.12.0

* feat(game): build Coppercross with destructible interiors and drivable streets in Mob Pit (#531) (by @patrickleet)

  * Make every Coppercross storey walkable and destructible across room restores [[tasks/mobpit-city]]

  * Build street elevations, lit rooms and live breaches from the city plan [[tasks/mobpit-city]]

  * Integrate the full-width collision sweep from mobpit-blows 921b34cfe [[tasks/mobpit-city]]

  * Keep arena unlocks and Vesper 6c6bf3941 gear and wear across city rooms [[tasks/mobpit-city]]

  * Light the new stairwells, preserve floors in cutaways and test a live breach and climb [[tasks/mobpit-city]]

  * fix(game): keep players out of the walls of a damaged Mob Pit house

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

  * Line shopfronts with destructible street trees, barrels and stock [[tasks/mobpit-city]]

  * Expose broken brick courses, align windows and refresh just the damaged city mesh [[tasks/mobpit-city]]

  * Layer the encounter raiders on the shared 32-bit Vesper wardrobe [[tasks/mobpit-city]]

  * Give city windows a reveal and one set of glazed bars [[tasks/mobpit-city]]

  * Cast daylight through the window bars, number landings and settle rubble on intact floors [[tasks/mobpit-city]]

  * Furnish the hall and reading alcoves with breakable furniture clear of the stairs [[tasks/mobpit-city]]

  * fix(game): keep WebGPU active on Linux through presentation and handoff

  Implements [[tasks/mobpit-world-restack]]

  * Integrate Vesper a0eaea481 body fitting and generated collection alongside arena readiness [[tasks/mobpit-city]]

  Carry the current local character generator and its licensed outputs forward on the authenticated game stack. Keep extended gear, physique and ranked arena items through both saves and handoffs. Disambiguate fitting from readiness in the existing controls and test the new meshes.

  * Follow the player between street, gallery and numbered landings on the minimap [[tasks/mobpit-city]]

  Read a local directory of stair endpoints from the same seeded building plan. Only show working connections on the live floor and keep the outdoor chart, its scale and passage inspection on M.

  * Keep the current Vesper v2 generator, outfit previews and weapon motion on the city stack [[tasks/mobpit-city]]

  Carry forward the local Vesper assets, shaders and picker while retaining arena ownership checks, handoffs, room-relative trails, model licenses and the existing build paths. Test all shipped scene combinations and use a separate bundle name for the expanded kit.

  * Track the cottage restack check for loose stone after restored crossings [[tasks/mobpit-city]]

  Keep the exact restore comparison. A stone can still fracture when the player pushes through it after restoration.

  * Replay every city block and prove a late arrival can bring a player down with the floor [[tasks/mobpit-city]]

  * Show the new Coppercross street, stairs and destructible floors in the field guide [[tasks/mobpit-city]]

  * test(game): wait for Linux GPU work before measuring actual doorway movement

  Implements [[tasks/mobpit-world-restack]]

  * Give Coppercross a shared curb inventory, road surfaces and predicted controls for seven kinds of wheels [[tasks/mobpit-city]]

  * Translate only continuous movement fields when a predicted action is corrected [[tasks/mobpit-city]]

  * Build and animate street transport and Vesper neighbours, with rider poses and driving controls [[tasks/mobpit-city]]

  * Fit streetwear and Vesper bodies from 5adce9bbc alongside arena unlocks and riding poses [[tasks/mobpit-city]]

  * Drive across Coppercross, exchange a parked car and ride all seven types in Chromium [[tasks/mobpit-city]]

  * Ground street users with soft shadows and cast headlights and brake lights on paving [[tasks/mobpit-city]]

  * fix(game): keep controls responsive while software WebGPU is busy

  Limit fallback adapters to one outstanding frame and continue sending input at the network rate. Read the actual canvas queue in browser tests.

  Implements [[tasks/mobpit-world-restack]]

  * Steer on the wheel paths, keep market lanes clear and allow parking at the city gates [[tasks/mobpit-city]]

  * Synthesize passing engines, braking tyres and freewheels in the opt-in worklet [[tasks/mobpit-city]]

  * Build driver cabins with working gauges, steering and reversing lamps [[tasks/mobpit-city]]

  * Show live parking and shop names on the street map and tailor riding prompts [[tasks/mobpit-city]]

  * Have residents check for moving and parked traffic before crossing [[tasks/mobpit-city]]

  * Balance skaters through turns and articulate trucks and inline wheels [[tasks/mobpit-city]]

  * Keep pre-vehicle handoffs compatible for skiffs and street traffic [[tasks/mobpit-city]]

  * Keep the next two blocks in view with lighter skyline meshes [[tasks/mobpit-city]]

  * Guide players through the market, its upper floors and curbside rides [[tasks/mobpit-city]]

  * Trace the actual rear tyre paths during handbrake slides [[tasks/mobpit-city]]

  * Separate steering and pedals, meter braking and support gamepads [[tasks/mobpit-city]]

  * Keep nearby characters dressed across a camera origin change [[tasks/mobpit-city]]

  * Keep surface controls and texture format in sync through GPU remounts [[tasks/mobpit-city]]

  * Keep tyres planted with Ackermann steering and individual wheel spin [[tasks/mobpit-city]]

  * Let a driver reverse out of a lane occupied across a room boundary [[tasks/mobpit-city]]

  * Model the windscreen, light lenses and persistent vehicle plates [[tasks/mobpit-city]]

  * Ship the renderer license with both Mob Pit builds and document asset credits [[tasks/mobpit-city]]

  * Carry rolling speed along kerbs on shallow contact [[tasks/mobpit-city]]

  Resolve the pavement normal against both the heading and the direction of travel. Sweep the deflected path before accepting it so a scrape cannot carry a rider through a post, a parked car or a closed edge.

  Exercise the seven chassis in forward and reverse, cover a second impact during the same step, and replay a tyre contact in the native and WebAssembly prediction traces.

  * Use the upstream Synth-6K types in both Mob Pit hosts [[tasks/mobpit-city]]

  Point the vendored browser entry at the shipped declarations and supply their WebGPU types at build time. The SvelteKit check can now check the game against the baker interface without rechecking the external JavaScript. Remove the unchecked wrapper and the redundant device and map definitions.

  * Drive beyond the city with articulated vehicles, contact damage and procedural sound [[tasks/mobpit-city]]

  * feat(game): build Mob Pit from many materials

  Pieces are sized in millimetres and have a voxel grid of their own, so
  that bricks, planks and castle stones fit the same model. Joints have
  their own axes, which lets arches and rafters carry. Adds materials with
  their own strength and look, and first versions of a timber house, a brick
  shop, a temple and a castle.

  Implements [[tasks/mobpit-materials]]

  * feat(game): add leveling hawk and owl companions to Mob Pit [[tasks/mobpit-pets]]

  * Bound the hardware draw queue and pace high-density WebGPU canvases [[tasks/mobpit-city]]

  * test(game): verify a signed-in companion across page reloads [[tasks/mobpit-pets]]

  * fix(game): keep a hole that was hewn into a wall open

  What came loose sagged straight down and stood in the gap like the wall
  before. Stones now bulge out of the wall as it gives way, and a loose one
  that is hit springs out of the hole instead of further in.

  Implements [[tasks/mobpit-materials]]

  * fix(game): give ready companion abilities priority over a fresh assist [[tasks/mobpit-pets]]

  * Animate boarding, keep parked vehicles in place and share seats across city rooms [[tasks/mobpit-city]]

  * Share door actions with companions and refresh changed curb data only [[tasks/mobpit-city]]

  * feat(game): excavate shared voxel terrain with impact charges

  [[tasks/mobpit-voxel-terrain]]

  * Read cottage door jambs and beams in millimetres [[tasks/mobpit-city]]

  * Give the waiting cars local drivers and passengers who keep their seats across rooms [[tasks/mobpit-city]]

  * Measure live Mob Pit frame time and WebGPU calls on four routes

  [[tasks/mobpit-webgpu-frame-time]]

  * Cut WebGPU presentation, wall draw and overlay costs in Mob Pit

  Keep the snapshot source stable for refraction, resolve single-pass scenes directly and share the camera projection across actor and label tests. Reuse wall geometry by room openings and avoid rebuilding unchanged UI and actor bookkeeping.

  [[tasks/mobpit-webgpu-frame-time]]

  * Port Meridian arm simulation, procedural WebGPU weapons and spatial audio

  Track with [[tasks/mobpit-fps]].

  * Check local riders and occupied curb inventory in the browser and room [[tasks/mobpit-city]]

  * Keep the guild hall crossing clear and document the occupied car [[tasks/mobpit-city]]

  * Limit grass contact recovery and packing to imprinted row spans

  [[tasks/mobpit-webgpu-frame-time]]

  * Compact surviving grass on the GPU and submit indirect draws

  [[tasks/mobpit-webgpu-frame-time]]

  * Break the paving, settle parked cars and protect shop footings around a blast [[tasks/mobpit-city]]

  * Overlap independent WebGPU program validation during Mob Pit startup

  [[tasks/mobpit-webgpu-frame-time]]

  * Sample only the active terrain maps and upload the atlas once

  Retain dry grass hues when applying the baked turf grain.

  [[tasks/mobpit-webgpu-frame-time]]

  * Prepare road shaders before their first visible draw and measure ride queue delays [[tasks/mobpit-city]]

  * Replay a city crossing on broken road fill in native and browser prediction [[tasks/mobpit-city]]

  * Curve the coachwork highlights and keep delivery door detail at a distance [[tasks/mobpit-city]]

  * Reuse fire noise planes and avoid idle hearth updates and redundant wall distances

  [[tasks/mobpit-webgpu-frame-time]]

  * Batch visible Grid props by shape and level of detail

  [[tasks/mobpit-webgpu-frame-time]]

  * Wire the WebGPU armory, controls, spatial feedback and replicated poses into live Mob Pit

  Carry shots through doorways and verify a two-player scope, hit, reload and smoke exchange. Track with [[tasks/mobpit-fps]].

  * feat(game): settle rubble, water, vegetation and chart against excavated ground

  [[tasks/mobpit-voxel-terrain]]

  * Prepare Vesper and terrain assets off the main thread and cache one verified atlas

  [[tasks/mobpit-webgpu-frame-time]]

  * Scope the truck detail level outside the panel writer [[tasks/mobpit-city]]

  * Check ordered armory values and keep invalid smoke ages out of the simulation [[tasks/mobpit-city]]

  * Skip footfalls of seated residents and riders in spatial audio [[tasks/mobpit-city]]

  * Show passengers through tinted glass with one extra pass on occupied cabins [[tasks/mobpit-city]]

  * Prepare Mob Pit terrain off-thread and retain the current window for recovery

  [[tasks/mobpit-webgpu-frame-time]]

  * Exercise the predictor again when a pristine market replaces a crater [[tasks/mobpit-city]]

  * Reuse spine rotation across joints and upload complete triangles [[tasks/mobpit-city]]

  * Keep the arm solver accessible in the torso pose [[tasks/mobpit-city]]

  * Trim offscreen terrain and basin strips using a shared frame camera

  [[tasks/mobpit-webgpu-frame-time]]

  * feat(game): bring dogs, cats and goats into Mob Pit [[tasks/mobpit-ground-companions]]

  Give each companion room-authoritative movement, combat, shared progression and a persistent selection. Render articulated pets on land and water with two detail levels, synchronized effects, calls and a close camera. Exercise the room, guest, signed-in and two-player paths.

  * Share dry-site surveys and reuse room foundations and colliders at crossings [[tasks/mobpit-city]]

  * Batch living stone and spectral ocean dispatches into single compute passes

  [[tasks/mobpit-webgpu-frame-time]]

  * feat(game): give built pieces shared noise and real joints

  Every material of a ruin needs the same few marks, so noise that belongs to
  the piece moves to a file of its own, turned so that no lump lines up with the
  sides of a piece. A face now knows where the eye is, its place in the room and
  its height in the building. With that a joint can lie behind the faces of its
  stones and take their shadow. No material uses this yet, so nothing looks
  different.

  Implements [[tasks/mobpit-materials]]

  * perf(game): retain plant and masonry meshes through voxel blasts

  Use per-root visibility masks and retained paving buffers. Share the ground impulse with other explosives and bind charges to D-pad Up.

  [[tasks/mobpit-voxel-terrain]]

  * feat(game): give built pieces shared noise and real joints

  Every material of a ruin needs the same few marks, so noise that belongs to
  the piece moves to a file of its own, turned so that no lump lines up with the
  sides of a piece. A face now knows where the eye is, its place in the room and
  its height in the building. With that a joint can lie behind the faces of its
  stones and take their shadow. No material uses this yet, so nothing looks
  different.

  Implements [[tasks/mobpit-materials]]

  * Prepare the first wheel splash with the shore and forest pipelines [[tasks/mobpit-city]]

  * Validate independent Mob Pit effects together and share cloud noise

  [[tasks/mobpit-webgpu-frame-time]]

  * Bring the Fathom range, Warden and opt-in matches to the WebGPU pit

  Run hits, scores and fights in the room. Generate both sites with cover shadows, detailed seeded finishes, working target plates and a separate spatial sound for the return ring.

  Track with [[tasks/mobpit-fps]].

  * Capture Mob Pit’s displayed view and map GPU readbacks without timer polling

  [[tasks/mobpit-webgpu-frame-time]]

  * refactor(game): share the terrain blast in the combined city build

  Bring the charge helper from d0bdd6924 to the integration point with the FPS weapons.

  [[tasks/mobpit-voxel-terrain]]

  * feat(game): excavate the bed beneath frag and sticky grenades

  Use the actual centre of the detonation after resolving cover. Leave smoke and airbursts above the fracture radius alone.

  [[tasks/mobpit-voxel-terrain]]

  * Hold the stopped chassis while a predicted exit awaits acknowledgement [[tasks/mobpit-city]]

  * Replay a delayed parking update during a real driver change [[tasks/mobpit-city]]

  * feat(game): seat fractured paving on the new crater slopes

  Reuse the actual torn flags and their finishes. Restore or deepen the same fragments from a complete room report.

  [[tasks/mobpit-voxel-terrain]]

  * fix(game): preserve falling rubble momentum across room sleep

  Resume stones above excavated ground with the same velocity and settling history. Retain old snapshots and avoid storing extra state for sleeping pieces. Fix a breached wall closing on a return jump after hibernation.

  [[tasks/mobpit-voxel-terrain]]

  * Count readback samples in the browser before returning to Playwright

  [[tasks/mobpit-webgpu-frame-time]]

  * test(game): load legacy moving debris at its saved pose

  [[tasks/mobpit-voxel-terrain]]

  * Reuse validated Vesper rigs and upload only the joints used by each equipped part

  [[tasks/mobpit-webgpu-frame-time]]

  * Benchmark a crowd of animated players and report sync time and buffer bytes

  [[tasks/mobpit-webgpu-frame-time]]

  * Compile Vesper animation bindings once and share key searches across joints

  [[tasks/mobpit-webgpu-frame-time]]

  * Refine paws, hooves, coats and the Guard shield in close view [[tasks/mobpit-ground-companions]]

  * Share terrain survey rows across the WebGPU water mesh and shore atlas

  [[tasks/mobpit-webgpu-frame-time]]

  * feat(game): put a persistent fleet and shared flight simulation in Mob Pit

  Generate the Kestrel Sound airfield and islands. Give a single room ownership of parking, foot access, seat transfers and recovery. Step helicopter and fixed-wing controls and ground contact in shared Rust.

  Implements [[tasks/mobpit-flight]]

  * feat(game): generate flyable aircraft and Kestrel Sound in the WebGPU renderer

  Loft airframes, articulate the doors and Vesper, and render the cockpit and island chain with WGSL. Synthesize the turbine, propeller and ground contact in the Wasm worklet. Share the flight predictor with the room.

  Implements [[tasks/mobpit-flight]]

  * feat(game): open Kestrel Sound on foot from the Mob Pit atlas

  Wire walk-up entry, flight instruments, the controller and a landing circuit into the WebGPU client and the signed host. Exercise aircraft handoff using two real clients.

  Implements [[tasks/mobpit-flight]]

  * Support D-pad controls, pet selection through reconnects and compact screens [[tasks/mobpit-ground-companions]]

  * test(game): retain edited terrain through a live doorway round trip

  Count edge-triggered charges at the client, then confirm the authority sends the same surface to a late player. Release the player at the door and verify the neighboring room and the journey back.

  [[tasks/mobpit-voxel-terrain]]

  * Skip the full-weight quaternion blend at the start of each action mix

  [[tasks/mobpit-webgpu-frame-time]]

  * Warm tyre spray and impact dust before the first bend or stop [[tasks/mobpit-city]]

  * fix(game): reserve the D-pad for companions and use L3 for impact charges

  [[tasks/mobpit-voxel-terrain]]

  * Upload only live water contacts and skip empty per-pixel impact loops

  [[tasks/mobpit-webgpu-frame-time]]

  * Tint the closed range entrances with the shared wall palette [[tasks/mobpit-city]]

  * Wake the next block along the ride’s actual velocity before arriving at speed [[tasks/mobpit-city]]

  * Refine the generated rack, spatial mix, close combat and practice travel

  Track with [[tasks/mobpit-fps]].

  * Mark the ground impact fixture as a world encounter outside a match [[tasks/mobpit-city]]

  * Build room meshes from packed positions without temporary copies or redundant shoreline data

  [[tasks/mobpit-webgpu-frame-time]]

  * Compute terrain normals once per face and skip shoreline work inside wet cells

  [[tasks/mobpit-webgpu-frame-time]]

  * Save and replicate individual coats for dogs, cats and goats [[tasks/mobpit-ground-companions]]

  * docs(game): show how to open and swim into a river channel

  [[tasks/mobpit-voxel-terrain]]

  * Trim offscreen vegetation strips with conservative wind, contact and stage bounds

  [[tasks/mobpit-webgpu-frame-time]]

  * feat(game): weather brick, stone, marble and granite like real walls

  Every mark now has a cause: the kiln, the mason's tool, the bed a stone lay in,
  rain, soot and lichen. Joints lie behind the faces and take their shadow. The
  rough walls no longer use the Synth-6K maps. Those show pebbles much smaller
  than the stones of a wall, so a wall looked like gravel. A worktop mirrors the
  sky, or the bright band of windows in a room.

  Implements [[tasks/mobpit-materials]]

  * Upload coalesced shoreline changes and keep partial ice refreshes in sync

  [[tasks/mobpit-webgpu-frame-time]]

  * feat(game): fill Mob Pit's rooms with daylight

  A room took most of the light of the sky away and gave little back, so a
  house with seven windows was dark at two in the afternoon. Now the light
  of the sky fills a hall as walls and floor pass it on, falls off into the
  corners, and follows the hour and the weather.

  Implements [[tasks/mobpit-materials]]

  * fix(game): show the impact shortcut beside the laser in the play HUD

  Leave room for the health bar and for the longer flight prompt at intermediate screen widths.

  [[tasks/mobpit-voxel-terrain]]

  * Bound doorway replay to the room capacity and preserve control changes [[tasks/mobpit-city]]

  * Dispatch aircraft to their own renderer using the shared actor kind [[tasks/mobpit-city]]

  * Skip zero-coverage water shading and avoid redundant optical samples

  [[tasks/mobpit-webgpu-frame-time]]

  * Keep airfield dimensions and stream strides explicit on current Rust [[tasks/mobpit-city]]

  * Keep ground companions clear of the player on turns and in narrow passages [[tasks/mobpit-ground-companions]]

  * feat(game): lay Mob Pit's shop brick by brick over two storeys

  The shop was one storey of bare walls. It now has a front in Flemish
  bond with burnt headers, garden bond elsewhere, wedge arches with
  keystones, a timber shopfront below a beam, sash windows, a floor on
  joists, stairs, a fireplace with its chimney and a slate roof.

  Nobody sees the inner half of a wall, so blocks do for it between the
  courses that tie both halves. That keeps it near 8000 pieces.

  Two tests hold what is easy to lose: no joint lies above a joint, and a
  player fits through the door and up the stairs.

  every_building_fits_and_stands still fails for the shop on this branch:
  its joints of slate and batten are as stiff as mortar here, and the
  search for the balance needs more calls than the test allows.

  Implements [[tasks/mobpit-materials]]

  * Clip static stonework and standing walls while preserving moving debris and shadows

  [[tasks/mobpit-webgpu-frame-time]]

  * Reuse one atlas lookup when all four shore samples share a room

  [[tasks/mobpit-webgpu-frame-time]]

  * Group room actor arguments and keep duel fixtures lint clean [[tasks/mobpit-city]]

  * test(game): exercise airfield handover and signed round trip

  Walk the last few metres with the pad or keyboard and wait for the room to confirm each pilot. Enter the same airfield from the signed WebGPU view and return to Habitats.

  Implements [[tasks/mobpit-flight]]

  * feat(game): animate the climb through the pilot door and navigate by cockpit instruments

  Solve both feet and hands to the moving door, step, jamb and controls. Hold incomplete remote animations until a seat is confirmed. Feed the current waypoint and ground velocity to WebGPU for a heading-up chart, runway extension and neutral cyclic drift cues.

  Implements [[tasks/mobpit-flight]]

  * Cull reef schools by their swept volume including evasive swimming and fin strokes

  [[tasks/mobpit-webgpu-frame-time]]

  * Measure an entire Coppercross drive and all six room crossings [[tasks/mobpit-city]]

  * Add room reflections, hands-on inspection, throwable feedback and match results

  Track with [[tasks/mobpit-fps]].

  * Trim the refractive sheet against the camera with wave and wake margins

  [[tasks/mobpit-webgpu-frame-time]]

  * docs(game): explain live terrain impact audio and its controls

  * Warm Vesper accessories before the first drive into a new block [[tasks/mobpit-city]]

  * Validate the fitted pair in the first countdown and keep it through player matches

  Track with [[tasks/mobpit-fps]].

  * Pack grass camera planes using fixed-size words

  [[tasks/mobpit-webgpu-frame-time]]

  * Check each generated vehicle body and transparent cabin against its chassis [[tasks/mobpit-city]]

  * Exercise pilot hand placement and read packed terrain and pet data as fixed-size slices [[tasks/mobpit-city]]

  * Iterate contact spans over fixed-width grass rows

  [[tasks/mobpit-webgpu-frame-time]]

  * Release the prior room watcher and wake grant after a failed transfer [[tasks/mobpit-city]]

  * Reuse the stationary chart beneath live markers and water readings

  [[tasks/mobpit-webgpu-frame-time]]

  * Read Vesper buffer views directly and free the second model before converting the first

  [[tasks/mobpit-webgpu-frame-time]]

  * Allow delayed drivers to use the signed transfer window and test their real admission [[tasks/mobpit-city]]

  * Prepare road materials when returning to a car parked in the country [[tasks/mobpit-city]]

  * Build adjacent stone sections in one mesh and skip hidden mortar scans

  [[tasks/mobpit-webgpu-frame-time]]

  * Document which Coppercross sources and procedural assets can be shared under MIT [[tasks/mobpit-city]]

  * Dispose the canopy scene node when a block no longer needs foreground trees [[tasks/mobpit-city]]

  * Sample a single gamepad snapshot for HUD toggle edges

  [[tasks/mobpit-webgpu-frame-time]]

  * Predict moving vehicles against the watched block until the handoff arrives [[tasks/mobpit-city]]

  * Cull canopy and stone shadows that cannot reach the camera

  [[tasks/mobpit-webgpu-frame-time]]

  * Track road collision hysteresis on each predicted pose and rebase on admission [[tasks/mobpit-city]]

  * Measure stationary vehicle frames independently of camera stalls under simulated latency [[tasks/mobpit-city]]

  * Exercise parked vehicle aiming and isolate native parity replays from previous drives [[tasks/mobpit-city]]

  * Refresh both wall sections when one changes level of detail [[tasks/mobpit-city]]

  * Wake a block on approach even when its passive observer is still connecting [[tasks/mobpit-city]]

  * Keep a snapshot of city damage and parking for the stationary map [[tasks/mobpit-city]]

  * Pace repeated driving inputs as the replay queue fills and preserve control changes [[tasks/mobpit-city]]

  * Report a stuck chassis separately from a delayed draw or acknowledgement [[tasks/mobpit-city]]

  * Load native parity traces only when comparing simulation outputs [[tasks/mobpit-city]]

  * Lay intact masonry rows in voxel coordinates [[tasks/mobpit-city]]

  * Measure face culling across draw bays with a wall of known dimensions [[tasks/mobpit-city]]

  * Refresh shore atlas recency when excavation changes the resident bed [[tasks/mobpit-city]]

  * Let arena enemies lose sight of a player leaving the room [[tasks/mobpit-city]]

  * Prefer the moving driver when the observer already sees the arriving car [[tasks/mobpit-city]]

  * Use the visible street plan while its first parking report is in flight [[tasks/mobpit-city]]

  * Exercise passenger departure and animated parking in the room handoff test [[tasks/mobpit-city]]

  * Compare the room welcome to every generated kind and check ordinary rooms have no riders or aircraft [[tasks/mobpit-city]]

  * Keep the fitting room and input responsive during slow WebGPU frames

  Port the software preview pacing from ff748eada, the signed-in ordering from 70e72264b and the pending-world controls from c589146be to the city frame scheduler. Exercise companion orders, both canvases, and saving before the first world frame.

  [[tasks/mobpit-city]]

  * Allow time for the full game smoke and Redis suite after a cold renderer build [[tasks/mobpit-city]]

  * Publish the flight camera to the shared WebGPU arrival and projection checks [[tasks/mobpit-city]]

  * Keep studio controls live through software GPU delays and verify signed-in reloads

  Adapt the keyboard path and software adapter checks from 8ea3aaa85. Keep checking the character, world, companions, airfield, practice range and rejoin, including while animation callbacks are delayed. Wait for a new document and the restored player on reload.

  [[tasks/mobpit-city]]

  * Prime both Vesper front faces and track vertex effects on the first drive [[tasks/mobpit-city]]

  * Present a confirmed character before the first software terrain frame

  Adapt the save acknowledgement and software material defaults from 587630b9c to the city worker and frame clock. Verify the save with animation callbacks paused and require a fresh document on signed-in reload.

  [[tasks/mobpit-city]]

  * Wait for the room and predictor to stop before checking a walking route [[tasks/mobpit-city]]

  * Wait for the portrait queue before returning to the street on software WebGPU

  Adapt the outstanding submission check from b8d360324 and the playable navigation check from d3af4cbc8. Keep input available with both queues blocked. Test each queue release separately.

  [[tasks/mobpit-city]]

  * fix(game): let wool and shingles hang without carrying

  A house of boards has thousands of joints that carry nothing: wool that is
  squeezed between studs, and shingles on a nail. All joints were equally
  stiff, so the balance let the roof and the walls lean on them, and they
  broke in a house that nobody had touched. A bond now says how stiff it is.

  Pieces on two lattices also counted as joined over a gap of 35 mm, which
  nailed the siding to whatever was near it. Such a gap is bridged only where
  something was laid by eye, like the stones of a wall of rubble.

  A balance from nothing takes more calls for so many pieces, so the tests
  search longer for it. In the game it goes on from the last one.

  Implements [[tasks/mobpit-materials]]

  (cherry picked from commit 78c3ba82cf60a6cb605d9416592abc363dad1bb3)

  * feat(game): give Mob Pit's shop gutters, a sign and goods to sell

  Seen live next to photos, the shop lacked what tells a real one: white
  boards and iron gutters under its eaves, pipes down its corners, a name on
  its fascia, and jars and boxes on its shelves. The band and the sills are
  stone now, and so are the blocks behind the bricks, which looked like
  modern concrete between the joists. Plaster goes on without seams, and
  beside the stairs too.

  Slates are 7 mm thick, as real ones are. So each lies on two battens
  instead of hanging on one, which takes most of the load off the roof.
  Gables are half as thick as the walls below them. 7,874 pieces in all.

  Implements [[tasks/mobpit-materials]]

  (cherry picked from commit 588ea0d2fd1e0522d3bee85458360a923fdfba45)

  * feat(game): pave the shop's front and let its walls weather

  Tall grass stood against the shopfront, so two rows of flags lie before it.
  Burnt headers come in patches, as the kiln gave them, and not evenly over the
  wall. Under the sills, at the foot and below the eaves black rain ran down:
  the plan knows where, and the paint of a brick says how much. The core of the
  walls is rubble in lime. Upstairs there are blinds and curtains, in the
  shop's windows there are goods, and the sign has thick and thin strokes.

  Implements [[tasks/mobpit-materials]]

  (cherry picked from commit a2efc3b14e64dfb241ab8fcb80448c8b393a6a81)

  * fix(game): drop what the shop's bond no longer uses

  Clippy takes warnings as errors, and two imports were left over from the
  noise that the bond had before.

  Implements [[tasks/mobpit-materials]]

  (cherry picked from commit bf292d9ead43007b0833af9d209907a2766703be)

  * fix(game): make a fresh shop stand by itself

  Hundreds of joints carried more than they bear, the worst 6.6 times as
  much. A room that wakes weighs its buildings, so boards and goods fell
  off a shop that nobody had hit. Now the worst joint carries 0.85 of what
  it bears, and nothing comes loose.

  - One beam runs over the front from wall to wall. Joists and rafters are
    thick enough for pegs, and every pair of rafters has a tie and posts.
  - The plates are whole and hold the gables. The ties beside the chimney
    rest in pockets, and battens end below the edges of slates.
  - The stairs stand on posts of their own instead of the upper floor.
  - Large stones, sheets of plaster and window sills settle on their own,
    with sills ending where the bricks below them do.
  - Larger blocks fill the hidden half of the walls, 200 pieces fewer.

  The search for the balance takes 137 calls for the shop, so the test
  that weighs every building may take 200.

  Implements [[tasks/mobpit-materials]]

  (cherry picked from commit 69b2a3ee093e142f2b3712b5ebdc95ce9bfd4ff2)

  * Run the full masonry checks with the same solver optimization as the game server

  Keep debug assertions, all eight roof layouts and the full shop load case while running within the workspace per-test limit under instrumentation.

  [[tasks/mobpit-city]]

  * test(game): measure a stone's volume from one of its corners

  The volume of a drawn piece was summed up from the origin of the world. A
  glazing bar of the house is 0.18 litres and stands 13 m away from there,
  so rounding alone made it 6 % too large and the test failed. Measured from
  its own corner it is right to 1 in 100000.

  Implements [[tasks/mobpit-materials]]

  (cherry picked from commit 038370d44c11909d3902909576dfff960f368744)

  * Send quiet exploration on field welcome before a delayed first draw [[tasks/mobpit-city]]

  * Test terrain and companion controls with the correct gamepad focus [[tasks/mobpit-city]]


See full diff: [v5.11.0...v5.12.0](https://github.com/hops-ops/distributed/compare/v5.11.0...v5.12.0)
