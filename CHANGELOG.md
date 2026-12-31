### What's changed in v5.20.0

* chore(game): steps and podiums of stones that come apart (#624) (by @patrickleet)

  Every room has ramps and platforms, the last large things of stone in it
  that nothing broke. They are flights of steps and podiums of cut blocks now,
  which one can walk up, hew, shoot and blow away.

  - Players, their feet and their pets stand on the stones themselves.
  - Weeds and moss grow in the joints, snow lies on the treads.
  - What lies below a player's feet no longer goes see-through in the view
    from above, and the map of roofs lies around the real roofs of a room.
  - The wardrobe test waits for the answer to its own request.

  Implements [[tasks/mobpit-steps]]

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): stones shield what is behind them from a blast (#626) (by @patrickleet)

  A demolition charge beside a podium threw all 17 t of it into the grass, as
  if no stone stood in the way of another. Now what is thick loses its front
  to a charge and keeps its back, with a heap of rubble in between.

  - Stones break in faces, without spurs and folds.
  - The ground below a podium can be dug once its stones are gone.
  - Old steps have chips in their edges.
  - A hole in a wall between two rooms shows in both halves of the wall at
    once. The far half was drawn whole until one was near the next room.
  - Two browser tests wait for what they ask for.

  Implements [[tasks/mobpit-blasts]]

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): animals from animaJS walk Mob Pit's habitat rooms (#615) (by @patrickleet)

  * chore(game): animals from animaJS walk Mob Pit's habitat rooms

  Habitat rooms now have wildlife: deer, boar, foxes, farm animals,
  songbirds, owls, lizards and more, 232 species from animaJS (MIT),
  fetched at a pinned commit by the renderer build. The client picks a few
  species for a room from its biome, hour, season and weather, and runs
  animaJS's own simulation and motion, so animals graze, hunt and flee
  from players and mobs. Only animaJS's drawing layer is replaced: the
  renderer draws each animal as one skinned mesh with the scene's
  lighting, fog and shadows, and a rigid part of a bird is one more bone.

  Each client simulates its own animals from the room seed. Insects and
  the aquatic species are not included yet, see renderer/fauna/README.md.

  Implements [[tasks/mobpit-wildlife]]

  * chore(game): fit the animals inside the UI size limit and follow the room

  `distributed build` allows a UI 256 MiB and the animaJS models alone were
  256 MB, so the smoke build failed. The bundle now rounds positions to a
  quarter of a millimetre and normals to half a degree and gzips each
  model: 110 MB for the same 232 species. The client unzips with
  DecompressionStream.

  From review:
  - Animals notice players and mobs behind the camera, follow the season
    chosen in the field controls, and follow ground that is dug or flooded
    after they arrive (one row of the grid is sampled again each frame).
  - A herd's place comes from its own dice, so a player standing where one
    herd would start moves only that herd.
  - A failed model download is tried again, and a visit that was left and
    re-entered while its models loaded cannot overwrite the newer one.
  - The bundle cache is keyed by both pinned sources, a finished cache
    folder is never replaced, and the copy into the public folder goes by
    the bundle's index, not by file times.

  Implements [[tasks/mobpit-wildlife]]

  * chore(game): draw animaJS's twelve textured animals with their pictures

  The horse, foal, cow, bison, brown bear, roe fawn, hare, kitten and four
  cats have a textured model in animaJS's extras/sculpts. The build ships it
  in place of the plain one and writes its base colour picture beside it.
  The client decodes the picture for each renderer and the animal material
  takes it as its map, shaded by the vertex colours.

  A room shows the textured species of its habitat before the others.
  `?wildlife=horse,cow` shows the species named, in a habitat they share.

  The sculpts start from Tripo Studio output. animaJS licenses them under
  MIT "to the extent of the rights held by the authors"; the fauna README
  says so.

  Implements [[tasks/mobpit-wildlife]]

* chore(game): old stones have worn edges, and rooms open faster (#631) (by @patrickleet)

  Bare edges of old blocks were outlined with mortar like the joints inside a
  wall. Now feet and frost have rounded them down to paler stone.

  - A room no longer finds out which of its stones touch before it lets anyone
    in. It does so over the next ticks, and feels each stone out only once.
  - A shot goes through a hole in a wall between two rooms and stops beside it.
    A test shows that now.

  Implements [[tasks/mobpit-worn-edges]] and [[tasks/mobpit-room-opening]]

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): fur, hide and fleece on Mob Pit's plain animals (#630) (by @patrickleet)

  * chore(game): fur and feather strands on the near animals

  animaJS grows strands on the coat of a mammal and on the body, head and
  mantle of a bird for close views. The near level of a plain animal now
  carries them: 11,540 triangles on a skinned coat, sharing its vertices
  and joints, so no draw is added. 202 of the 232 species grow them. The
  twelve textured species and the reptiles, amphibians and invertebrates
  stay as they are.

  Implements [[tasks/mobpit-wildlife]]

  * chore(game): tiled coats of fur, hide and fleece on the near mammals

  animaJS grooms a skinned mammal for close views: a 256 x 256 tile of
  strands in grey and one of their normals repeat over the coat. Its
  material is a plain standard one, so the fauna material can draw them.
  The client registers each kind of coat with the renderer once
  (`faunaCoat`) and a model names its kind. `surface` gains a third
  number, how far the tiles tilt the light.

  119 species get a coat. Birds keep the strands alone: their tiles cover
  some parts only, and one material draws the whole bird. The roughness
  animaJS keeps for each vertex of a groomed coat is left out.

  Implements [[tasks/mobpit-wildlife]]

  * chore(game): try the close detail on every shipped species

  The renderer refuses a model with a wrong joint or number, and one
  material draws an animal. A test now makes the mesh of each of the 232
  species with its strands and tiles and checks both.

  Implements [[tasks/mobpit-wildlife]]

  * chore(game): count the near animals' triangles exactly in the browser

  Two sheep without strands have more triangles than one with them, so
  "at least 46,724" could pass with the strands lost in the renderer. The
  close-up tests now wait for the exact sum of one or two detailed animals
  and the rest far. Found by CodeRabbit on PR #630.

  Implements [[tasks/mobpit-wildlife]]

* feat(game): wgpu real-time shadow and reflection denoiser (#574) (by @patrickleet)

  * feat(game): add a wgpu real-time shadow and reflection denoiser

  Ports the pmndrs FidelityFX WGSL denoisers behind a wgpu 26 host, with a
  browser demo, quality and parity checks, and a MacBook benchmark command.

  Co-authored-by: Patrick Lee Scott <pat@patscott.io>

  * feat(game): denoise contact shadows and reflections in Mob Pit Habitats

  Track [[tasks/mobpit-denoiser]].

  ---------

  Co-authored-by: Cursor Agent <cursoragent@cursor.com>


See full diff: [v5.19.0...v5.20.0](https://github.com/hops-ops/distributed/compare/v5.19.0...v5.20.0)
