### What's changed in v5.9.0

* feat(game): board and fly procedural helicopters and planes in Mob Pit WebGPU (#527) (by @patrickleet)

  * feat(game): put a persistent fleet and shared flight simulation in Mob Pit

  Generate the Kestrel Sound airfield and islands. Give a single room ownership of parking, foot access, seat transfers and recovery. Step helicopter and fixed-wing controls and ground contact in shared Rust.

  Implements [[tasks/mobpit-flight]]

  * feat(game): generate flyable aircraft and Kestrel Sound in the WebGPU renderer

  Loft airframes, articulate the doors and Vesper, and render the cockpit and island chain with WGSL. Synthesize the turbine, propeller and ground contact in the Wasm worklet. Share the flight predictor with the room.

  Implements [[tasks/mobpit-flight]]

  * feat(game): open Kestrel Sound on foot from the Mob Pit atlas

  Wire walk-up entry, flight instruments, the controller and a landing circuit into the WebGPU client and the signed host. Exercise aircraft handoff using two real clients.

  Implements [[tasks/mobpit-flight]]

  * test(game): exercise airfield handover and signed round trip

  Walk the last few metres with the pad or keyboard and wait for the room to confirm each pilot. Enter the same airfield from the signed WebGPU view and return to Habitats.

  Implements [[tasks/mobpit-flight]]

  * feat(game): animate the climb through the pilot door and navigate by cockpit instruments

  Solve both feet and hands to the moving door, step, jamb and controls. Hold incomplete remote animations until a seat is confirmed. Feed the current waypoint and ground velocity to WebGPU for a heading-up chart, runway extension and neutral cyclic drift cues.

  Implements [[tasks/mobpit-flight]]

  * feat(game): light the approaches and give pilots a clear view on foot

  Trace terrain shading on the GPU, add approach and threshold lights to all six runway ends, flesh out the headland landing sites and forest canopies, and spatialize the flight sounds. Align the parked pilot and camera to the door when dismounting and rejoining.

  Implements [[tasks/mobpit-flight]]

  * feat(game): follow the pilot through the doorway in first person

  Follow the same climb as the exterior view, look down at the latch and step, turn into the seat and pull the inside handle. Let the rig own the coordinate frame change when boarding or parking. Guide the pilot to shutdown at a full stop.

  Implements [[tasks/mobpit-flight]]

  * perf(game): expand the island mesh from shared height samples on WebGPU

  Replace the large expanded mesh with one indexed patch, sparse patch origins and the collision heights. Compute border normals and lighting together. Reuse storage across seeds, clear the shadow atlas on the device and skip tree candidates on open sea. Check the complete collision forest against the resulting instance stream.

  Implements [[tasks/mobpit-flight]]

  * feat(game): give the pilot haptic cues for physical contact

  Signal the latch, climb, engine start, stall and touchdown on dual-rumble controllers. Weight landings by sink rate and suppress pulses with reduced motion or an unfocused tab.

  Implements [[tasks/mobpit-flight]]

  * feat(game): cast aircraft lights and rotor shadows across Kestrel Sound

  Orient lamp pools in each aircraft frame and integrate blade motion over the shutter. Light the grass and sea as well as the runway. Trace the canopy reflection towards the islands and add the paired wing lights.

  Implements [[tasks/mobpit-flight]]

  * fix(game): keep power available when a pilot door is obstructed

  Check the actual footfall before shutting down, again before the door opens, and in the WebGPU guidance. Cover both types of aircraft and a new obstruction during spin-down.

  Implements [[tasks/mobpit-flight]]

  * feat(game): let the pilot reach for the rotary starter

  Fit both instrument panels with a spring-return selector. The pilot reaches and turns the switch with the left hand as the measured shaft speed rises, then returns to the yoke or collective. Follow the glance in first person with reduced motion support.

  Implements [[tasks/mobpit-flight]]

  * fix(game): keep the four alternate recovery bays disjoint

  Separate the recovery spots by more than two clearance radii. A player parked at an exact midpoint could previously block two alternatives at once. Test the worst case with an occupied original stand and two parked tails.

  Implements [[tasks/mobpit-flight]]

  * feat(game): settle the NX 42 on its sprung main gear before lowering the nose

  Fit the flight attitude to the contact patches and drive leg compression from measured sink rate. Roll and steer the separate wheels, damp the rebound, and leave a short GPU tyre plume at the touchdown point. Test both axles at three render rates.

  Implements [[tasks/mobpit-flight]]

  * fix(game): show aircraft controls in the Kestrel Sound field guide

  Format keys in the landing advice, offer gamepad directions and cover the atlas shortcut, destination card and guide route in the browser.

  Implements [[tasks/mobpit-flight]]

  * test(game): include aircraft in the Mob Pit welcome schema

  Check that the airfield kind is advertised while the ordinary entrance still contains no aircraft.

  Implements [[tasks/mobpit-flight]]

  * test(game): replay wall crossings from the same rubble state after restore

  A player walking through a breach can move the stones. Save before probing the gap and repeat both directions in the original order from that snapshot. Keep the exact wall round trip and require each crossing without another attack.

  [[tasks/mobpit-webgpu-frame-time]]

  (cherry picked from commit 8ef76b7a1367b7ef9e7a3c8417ae6eb27ce3da46)

  * fix(game): keep airfield entry, exit and reconnect in sync with the fleet

  Use ground and vertical coordinates consistently for door markers. Reverse the exit animation if a step becomes obstructed, and resume outlying pedestrians only near an available aircraft. Keep the wardrobe preview active on foot and retire inaudible contact sounds.

  Implements [[tasks/mobpit-flight]]

  * fix(game): keep the signed-in WebGPU preview responsive before airfield entry

  Pace the private fitting room separately while a software adapter is drawing the world. Keep the command clock alive for profile changes and verify both the preview and the world through real controls. Hardware keeps its frame cadence. Adapt the shared fixes from ff748eada, 70e72264b and 8ea3aaa85 to the flight host including the authenticated return trip.

  Implements [[tasks/mobpit-flight]]

  * fix(game): present the saved pilot before submitting terrain on software WebGPU

  A slow first landscape could mask the save confirmation in the signed-in test. Let the browser present the dialog closing and keep input live during a stalled draw. Leave automatic texture generation on hardware and allow software adapters to opt into the extra bake. Verify an actual save, fresh navigation and all four aircraft. Adapted from 587630b9c.

  Implements [[tasks/mobpit-flight]]

  * test(game): require a playable room when travelling to Kestrel Sound

  The Linux software-WebGPU test reached Fly at Kestrel Sound, then the Enter action timed out after 30 seconds while the document was committing. Apply the navigation and playable-frame checks from d3af4cbc8 to the airfield round trip. Preserve the saved pilot, fleet, movement and reconnect assertions.

  Implements [[tasks/mobpit-flight]]

* perf(game): reduce frame time and prediction latency in WebGPU Mob Pit (#528) (by @patrickleet)

  * Measure live Mob Pit frame time and WebGPU calls on four routes

  [[tasks/mobpit-webgpu-frame-time]]

  * Cut WebGPU presentation, wall draw and overlay costs in Mob Pit

  Keep the snapshot source stable for refraction, resolve single-pass scenes directly and share the camera projection across actor and label tests. Reuse wall geometry by room openings and avoid rebuilding unchanged UI and actor bookkeeping.

  [[tasks/mobpit-webgpu-frame-time]]

  * Limit grass contact recovery and packing to imprinted row spans

  [[tasks/mobpit-webgpu-frame-time]]

  * Compact surviving grass on the GPU and submit indirect draws

  [[tasks/mobpit-webgpu-frame-time]]

  * Overlap independent WebGPU program validation during Mob Pit startup

  [[tasks/mobpit-webgpu-frame-time]]

  * Sample only the active terrain maps and upload the atlas once

  Retain dry grass hues when applying the baked turf grain.

  [[tasks/mobpit-webgpu-frame-time]]

  * Reuse fire noise planes and avoid idle hearth updates and redundant wall distances

  [[tasks/mobpit-webgpu-frame-time]]

  * Batch visible Grid props by shape and level of detail

  [[tasks/mobpit-webgpu-frame-time]]

  * Prepare Vesper and terrain assets off the main thread and cache one verified atlas

  [[tasks/mobpit-webgpu-frame-time]]

  * Prepare Mob Pit terrain off-thread and retain the current window for recovery

  [[tasks/mobpit-webgpu-frame-time]]

  * Trim offscreen terrain and basin strips using a shared frame camera

  [[tasks/mobpit-webgpu-frame-time]]

  * Batch living stone and spectral ocean dispatches into single compute passes

  [[tasks/mobpit-webgpu-frame-time]]

  * Validate independent Mob Pit effects together and share cloud noise

  [[tasks/mobpit-webgpu-frame-time]]

  * Capture Mob Pit’s displayed view and map GPU readbacks without timer polling

  [[tasks/mobpit-webgpu-frame-time]]

  * Count readback samples in the browser before returning to Playwright

  [[tasks/mobpit-webgpu-frame-time]]

  * Reuse validated Vesper rigs and upload only the joints used by each equipped part

  [[tasks/mobpit-webgpu-frame-time]]

  * Benchmark a crowd of animated players and report sync time and buffer bytes

  [[tasks/mobpit-webgpu-frame-time]]

  * Compile Vesper animation bindings once and share key searches across joints

  [[tasks/mobpit-webgpu-frame-time]]

  * Share terrain survey rows across the WebGPU water mesh and shore atlas

  [[tasks/mobpit-webgpu-frame-time]]

  * Skip the full-weight quaternion blend at the start of each action mix

  [[tasks/mobpit-webgpu-frame-time]]

  * Upload only live water contacts and skip empty per-pixel impact loops

  [[tasks/mobpit-webgpu-frame-time]]

  * Build room meshes from packed positions without temporary copies or redundant shoreline data

  [[tasks/mobpit-webgpu-frame-time]]

  * Compute terrain normals once per face and skip shoreline work inside wet cells

  [[tasks/mobpit-webgpu-frame-time]]

  * Trim offscreen vegetation strips with conservative wind, contact and stage bounds

  [[tasks/mobpit-webgpu-frame-time]]

  * Upload coalesced shoreline changes and keep partial ice refreshes in sync

  [[tasks/mobpit-webgpu-frame-time]]

  * Skip zero-coverage water shading and avoid redundant optical samples

  [[tasks/mobpit-webgpu-frame-time]]

  * Clip static stonework and standing walls while preserving moving debris and shadows

  [[tasks/mobpit-webgpu-frame-time]]

  * Reuse one atlas lookup when all four shore samples share a room

  [[tasks/mobpit-webgpu-frame-time]]

  * Cull reef schools by their swept volume including evasive swimming and fin strokes

  [[tasks/mobpit-webgpu-frame-time]]

  * Trim the refractive sheet against the camera with wave and wake margins

  [[tasks/mobpit-webgpu-frame-time]]

  * Pack grass camera planes using fixed-size words

  [[tasks/mobpit-webgpu-frame-time]]

  * Iterate contact spans over fixed-width grass rows

  [[tasks/mobpit-webgpu-frame-time]]

  * Reuse the stationary chart beneath live markers and water readings

  [[tasks/mobpit-webgpu-frame-time]]

  * Read Vesper buffer views directly and free the second model before converting the first

  [[tasks/mobpit-webgpu-frame-time]]

  * Build adjacent stone sections in one mesh and skip hidden mortar scans

  [[tasks/mobpit-webgpu-frame-time]]

  * Sample a single gamepad snapshot for HUD toggle edges

  [[tasks/mobpit-webgpu-frame-time]]

  * Cull canopy and stone shadows that cannot reach the camera

  [[tasks/mobpit-webgpu-frame-time]]

  * Clip rooted reef and plant strips to the camera and the shader fog radius

  [[tasks/mobpit-webgpu-frame-time]]

  * Keep active surf and hull support while culling invisible crests, spray and wake surveys

  [[tasks/mobpit-webgpu-frame-time]]

  * Pack water depth into vertices and reuse strip bounds for room clipping

  [[tasks/mobpit-webgpu-frame-time]]

  * Reuse staged or resident terrain on the first predicted input in a room

  [[tasks/mobpit-webgpu-frame-time]]

  * Predict WebGPU avatar turns with the shared room rule and reuse the movement buffer

  [[tasks/mobpit-webgpu-frame-time]]

  * Start loading the renderer as soon as WebGPU is selected

  [[tasks/mobpit-webgpu-frame-time]]

  * test(game): replay wall crossings from the same rubble state after restore

  A player walking through a breach can move the stones. Save before probing the gap and repeat both directions in the original order from that snapshot. Keep the exact wall round trip and require each crossing without another attack.

  [[tasks/mobpit-webgpu-frame-time]]

  * perf(game): give the WebGPU fitting room priority over the hidden world

  Keep the private preview drawing when a world submission is outstanding. Let software adapters start the visible stage first and pace each canvas independently. Keep sending input at the network rate, including saves. Cover an unresolved world queue with a real browser test.

  [[tasks/mobpit-webgpu-frame-time]]

  * perf(game): reserve software WebGPU for the active Mob Pit canvas

  Defer software terrain while editing, reuse cached materials and make cold software baking opt-in. Verify creation, world rendering and restoration in a fresh document without tying the session checks to compositor timing.

  [[tasks/mobpit-webgpu-frame-time]]

  * fix(game): keep WebGPU input flowing when software presentation stalls

  Feed the existing input pacer from a single monotonic clock during software presentation. Exercise a real multi-command character save while animation callbacks are held, then release the frame and require playable terrain.

  [[tasks/mobpit-webgpu-frame-time]]

  * perf(game): keep terrain uploads off the busy software portrait queue

  Wait for the outstanding portrait submission even if the editor closes before the adapter is done. Keep the command pacer active until the first terrain submission.

  [[tasks/mobpit-webgpu-frame-time]]

  * ci(game): allow for cold WebGPU builds before the browser and Redis suites

  The cold Linux job reached the signed-in host after 30 minutes and was cancelled by the runner at 35. Keep the existing test suite, assertions and individual timeouts while budgeting time for all remaining steps.

  [[tasks/mobpit-webgpu-frame-time]]

  * fix(game): keep the presented camera and room origin together across airfields and doors

  Use the same presentation step after either camera rig. Keep visibility tests and labels in the last rendered coordinate system until the next frame is ready.

  [[tasks/mobpit-webgpu-frame-time]]


See full diff: [v5.8.0...v5.9.0](https://github.com/hops-ops/distributed/compare/v5.8.0...v5.9.0)
