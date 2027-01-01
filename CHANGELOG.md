### What's changed in v5.21.1

* chore(game): Mob Pit's animals stand upright, move smoothly, and birds land (#655) (by @patrickleet)

  * chore(game): animals stand upright across a slope

  animaJS lays an animal's body against the ground. A horse on a pond
  bank leaned 35 degrees like a post, and a standing one took that from
  the half-metre cell under its middle, whatever lay under its feet.

  The body is now turned upright about the middle of its soles and still
  tips with the ground along its length. The bones of the legs move with
  the ground under them, so a leg down the slope reaches further and the
  hooves stay on the ground: within 2 cm on a slope of 17 degrees, where
  turning the body alone left them 6 to 14 cm off. A standing animal reads
  the slope over a fifth of its length each way. A banking bird, a climber
  and a bat on a ceiling keep the pose they have.

  Implements [[tasks/mobpit-wildlife]]

  * chore(game): animals move every frame, between animaJS's steps

  animaJS steps its animals thirty times a second, those 7 m from every
  player ten times and those 26 m away twice. Its own drawing layer draws
  each animal on the way between its last two steps. Ours drew it at the
  last step, so animals walked and turned in jumps, and those further
  than 14 m were posed only every second or fourth frame on top.

  Each animal is now drawn between its steps, one tick behind, every
  frame. All animals of a room step at the full rate: one woken between
  two slow steps jumped up to 0.36 m. A frame of 16 animals takes 2.5 ms
  in Node on a loaded machine, against 1.3 ms.

  Implements [[tasks/mobpit-wildlife]]

  * chore(game): a far level that came with a near one has its bones too

  The legs follow the ground by where each bone's vertices lie, kept when
  a level is registered. A near level brings a far level of its own, which
  the renderer already has under the same name, so it was never registered
  and the game stopped drawing on the first slope. Found by running the
  game. Its bones are now worked out when they are first needed.

  Implements [[tasks/mobpit-wildlife]]

  * chore(game): a bird that fled lands instead of watching from the air

  After an escape animaJS has a bird watch from the perch it fled to. A
  room names no perches, and without one animaJS brings down only its
  small birds. A grouse, a partridge or a wood pigeon stopped at flight
  height, a metre up, and kept still there for as long as somebody stood
  near: with a player 3 m away, 46% of a capercaillie's time.

  Such a bird now gets the ground as its goal. Species that live on the
  wing are left as they are.

  Implements [[tasks/mobpit-wildlife]]

  * chore(game): a bird over a slope rolls by its bank alone

  A bird with any bank kept animaJS's pose, laid against the ground under
  it, and one without was turned upright. Taking off or landing across a
  slope of 0.3 it went from one to the other in a frame, 16 degrees.

  The body axes are now made without the bank, turned upright, and banked
  last, the way animaJS's `orient` banks. On level ground the result is
  animaJS's own to 1e-16. Over a slope a bird's roll is the same as over
  level ground.

  Two tests could pass without a horse being drawn. They now require both.

  Review of #655. Implements [[tasks/mobpit-wildlife]]

* fix(game): release old shadow maps and restore graphics quality changes in Mob Pit (#658) (by @patrickleet)

  * fix(game): keep Auto adapting through sustained multi-second frames [[tasks/mobpit-graphics-after-621]]

  * fix(game): retire replaced WebGPU shadow atlases after submission [[tasks/mobpit-graphics-after-621]]

  * fix(game): enable deferred screen effects when changing quality [[tasks/mobpit-graphics-after-621]]


See full diff: [v5.21.0...v5.21.1](https://github.com/hops-ops/distributed/compare/v5.21.0...v5.21.1)
