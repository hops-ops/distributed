### What's changed in v5.19.0

* feat(game): excavate stacked tunnels, move finite water and stage grenade impacts (#617) (by @patrickleet)

  * feat(game): dig stacked cross-room tunnels and drain finite ponds over time

  Carry galleries, floors and water flow through saves, prediction and live handoffs. Draw the changing surface in each renderer and give grenades light, dust, water spray and falling debris. Use a smaller photo pipeline on software WebGPU.

  [[tasks/mobpit-deep-water]]

  * fix(game): preserve stacked passages and pond volume across sleeping rooms

  [[tasks/mobpit-deep-water]]

  * fix(game): keep water and splash effects above solid tunnel roofs in both renderers

  [[tasks/mobpit-deep-water]]

  * test(game): replay a draining pond through native and WebAssembly prediction

  [[tasks/mobpit-deep-water]]

  * fix(game): keep water in its occupied passage through recuts and sleep

  Preserve pending transfers across one-sided closures, cap a submerged pool at its ceiling, and retain in-flight volume until it can drain. Use the same surface when projecting markers and when ice refreezes.

  [[tasks/mobpit-deep-water]]

  * fix(game): show pools, ice and grenade impacts on the right floor

  Keep precise map readings for moving ponds and separate a wet roof from the passage below. Match clipped water bounds and dry banks to their supporting slab. Clip the blast volume to overhead cover while keeping its interior and reduced-flash water hits visible.

  [[tasks/mobpit-deep-water]]

  * fix(game): clip regional water off isolated tunnel decks

  A low slab only carries water after a pool actually reaches it. Clip dry intermediate floors even when the lower layer has a roof.

  [[tasks/mobpit-deep-water]]


See full diff: [v5.18.1...v5.19.0](https://github.com/hops-ops/distributed/compare/v5.18.1...v5.19.0)
