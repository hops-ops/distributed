### What's changed in v5.24.0

* chore(game): keep Mob Pit mobs chasing while storage is slow (#677) (by @patrickleet)

  A mob that follows somebody into the next room is on loan there: it asks
  its home room every 2/3 s and was dropped after 2 s without an answer.
  celld holds back what a room sends until what it stored is written, so
  on a busy disk the answers came too late and the mob vanished in the
  middle of a chase. It waits 6 s now, and its home room 10 s.

  Resolves [[incidents/mobpit-visiting-mob-vanishes-on-a-busy-disk]]

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): make the rooms of Mob Pit houses look like photos (#678) (by @patrickleet)

  Compared with photos of real rooms, walls took on the green of the grass
  outside, white paint was grey, bathroom floors were rough roof slates
  and rooms with lamps burned out. Daylight in a room keeps less of its
  color now, lamps level off, ceilings and china are whiter, and floors
  and hearths are of sawn slate with mortar. Mirrors show the room once.

  The search for reflections reads each tile of the picture once, so that
  it gets farther with as many reads, and it blurs by distance.

  Implements [[tasks/mobpit-rooms-like-photos]]

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): keep Mob Pit drawing when a fawn grows up (#682) (by @patrickleet)

  After a few minutes a young animal turns into another species, for
  instance a roe fawn into a buck. Its model was never fetched unless the
  room had grown ones of that kind too, and the WebGPU page stopped with
  "Cannot read properties of undefined (reading 'span')".

  The models of the grown ones come in with the young now, and the animal
  gets a new body when it changes. If such a model cannot be fetched, the
  animal keeps its young body.

  Resolves [[incidents/mobpit-growing-fawn-stops-the-renderer]]

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* feat(game): unify Mob Pit startup and preload the world during guest sign-in (#684) (by @patrickleet)

  * Run Mob Pit with production WebGPU Habitats defaults [[tasks/mobpit-one-runtime]]

  * Welcome Mob Pit guests and stream character and world downloads before entry [[improve-mob-pit-first-run]]

  * Isolate Chrome profiles for the required denoiser browser check [[improve-mob-pit-first-run]]


See full diff: [v5.23.0...v5.24.0](https://github.com/hops-ops/distributed/compare/v5.23.0...v5.24.0)
