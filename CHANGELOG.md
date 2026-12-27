### What's changed in v5.10.0

* feat(game): add five leveling companions to Mob Pit (#532) (by @patrickleet)

  * feat(game): add five leveling companions to Mob Pit [[tasks/mobpit-ground-companions]]

  Share XP and combat credit with the owner. Follow room geometry, persist coats and ability recovery, render and voice the animals on WebGPU and keep orders responsive when an idle client falls behind.

  * test(game): replay wall crossings from the same rubble state after restore

  A player walking through a breach can move the stones. Save before probing the gap and repeat both directions in the original order from that snapshot. Keep the exact wall round trip and require each crossing without another attack.

  [[tasks/mobpit-webgpu-frame-time]]

  (cherry picked from commit 8ef76b7a1367b7ef9e7a3c8417ae6eb27ce3da46)

  * fix(game): keep companion controls live during software WebGPU draws [[tasks/mobpit-ground-companions]]

  Let the private character stage render first on software adapters, pace its submissions, and process input and pet acknowledgements while the world queue is busy. Exercise both canvases during a delayed world submission.

  * Keep WebGPU character creation responsive while a software frame is pending

  Defer the software world until the creator closes. Keep sending input on the room clock during preview draws. Exercise the real preview, save and world in that order with a keyboard on software and mouse input on hardware.

  The ordering and SwiftShader pixel budget build on 70e72264b from the voxel integration. [[tasks/mobpit-ground-companions]]

  * Wait for the last software portrait before submitting terrain

  Track the actual submission through close and resource release. Keep pet orders moving and verify a playable world on reload. The two-queue regression test switches from Bramble to Miso while the portrait is still pending.

  [[tasks/mobpit-ground-companions]]

  * Allow time for the full game smoke and Redis suite after a cold renderer build [[tasks/mobpit-city]]

  (cherry picked from commit f7e68af5b7bc707a1ef50c470af0b4a1f9de85e9)

  * fix(game): restore focus before a closed panel can swallow the pet shortcut [[tasks/mobpit-ground-companions]]

* fix(game): skip WebGPU movement prediction during confirmed Mob Pit deaths (#543) (by @patrickleet)

  The room consumes inputs without stepping a dead player. Skip the Wasm movement and floor lookup on both local input and replay until the authority respawns the player. Keep sending and acknowledging input normally.

  [[tasks/mobpit-webgpu-frame-time]]


See full diff: [v5.9.1...v5.10.0](https://github.com/hops-ops/distributed/compare/v5.9.1...v5.10.0)
