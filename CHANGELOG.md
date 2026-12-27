### What's changed in v5.11.0

* feat(game): bring procedural WebGPU firearms and spatial audio to Mob Pit (#534) (by @patrickleet)

  * Port Meridian arm simulation, procedural WebGPU weapons and spatial audio

  Track with [[tasks/mobpit-fps]].

  * Wire the WebGPU armory, controls, spatial feedback and replicated poses into live Mob Pit

  Carry shots through doorways and verify a two-player scope, hit, reload and smoke exchange. Track with [[tasks/mobpit-fps]].

  * Bring the Fathom range, Warden and opt-in matches to the WebGPU pit

  Run hits, scores and fights in the room. Generate both sites with cover shadows, detailed seeded finishes, working target plates and a separate spatial sound for the return ring.

  Track with [[tasks/mobpit-fps]].

  * Refine the generated rack, spatial mix, close combat and practice travel

  Track with [[tasks/mobpit-fps]].

  * Add room reflections, hands-on inspection, throwable feedback and match results

  Track with [[tasks/mobpit-fps]].

  * Validate the fitted pair in the first countdown and keep it through player matches

  Track with [[tasks/mobpit-fps]].

  * Tune the weapon mix and depth of field, check slide limits and measure shot timing

  Track with [[tasks/mobpit-fps]].

  * Keep inspection inside its panel, steady D-pad input and measure the worklet output

  Check late ammunition snapshots, signed-in training return and quantized stick bounds. Track with [[tasks/mobpit-fps]].

  * Shape the practice harbour, reflect cover in the plates and mix wind and surf

  Keep the sight clear on mouse fallback. The training grounds drive the existing weather and water voices, which fade for workbench auditions.

  Track with [[tasks/mobpit-fps]].

  * Keep chasers safe through handoffs and preserve gun cadence on rejoin

  Check smoke only for targets still in the room. Restart shot numbering on a fresh ticket without clearing heat, ammunition or cooldowns. Exercise the two-player handoff and distinguish a Lance bank from an absorbed shot.

  Track with [[tasks/mobpit-fps]].

  * test(game): replay wall crossings from the same rubble state after restore

  A player walking through a breach can move the stones. Save before probing the gap and repeat both directions in the original order from that snapshot. Keep the exact wall round trip and require each crossing without another attack.

  [[tasks/mobpit-webgpu-frame-time]]

  (cherry picked from commit 8ef76b7a1367b7ef9e7a3c8417ae6eb27ce3da46)

  * perf(game): give the WebGPU fitting room priority over the hidden world

  Keep the private preview drawing when a world submission is outstanding. Let software adapters start the visible stage first and pace each canvas independently. Keep sending input at the network rate, including saves. Cover an unresolved world queue with a real browser test.

  [[tasks/mobpit-webgpu-frame-time]]

  (cherry picked from commit ff748eada895f12aefe95ed32652d4b2ca5e2d49)

  * Keep signed-in character saves and range travel responsive on software WebGPU

  Hold terrain until the character preview closes, run commands on the room clock during a stalled software frame, and leave the optional texture bake to hardware by default. Verify real saves while callbacks are withheld and follow signed-in software navigation through reload and the range.

  Adapt the shared fixes from 70e72264b and 587630b9c to the FPS input, instrumentation, and signed-in return path. Track with [[tasks/mobpit-fps]].

  * Keep controls live until the final software portrait finishes

  Wait for the submitted portrait when returning to terrain after saving. Hold the two WebGPU queues separately in the browser regression and check for continued room input, a resumed world frame, and a playable signed-in arrival.

  Apply the shared queue fixes from b8d360324, d8874d8c4 and d3af4cbc8 to the FPS host and its fitting-room test. [[tasks/mobpit-fps]]

  * Give the cold WebGPU build and signed-in range round trip time to finish

  Apply the shared game job budget from f7e68af5b. A cold build used about 30 minutes before signed-in play. Allow time for the extra two world loads, gun rendering and all Redis checks without changing their assertions or individual budgets. [[tasks/mobpit-fps]]

  * Cast held weapon shadows in Habitats without the grid fog program

  Verify the same replicated shot with a grid shooter and a Habitats observer. The standard vertex-colour material supplies the rigid depth pass for peer weapons. [[tasks/mobpit-fps]]


See full diff: [v5.10.0...v5.11.0](https://github.com/hops-ops/distributed/compare/v5.10.0...v5.11.0)
