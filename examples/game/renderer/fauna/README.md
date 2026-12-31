# Wildlife

The animals walking around Mob Pit's habitat rooms, their motion and the
simulation that decides what they do are [animaJS](https://github.com/maxliebscher/animaJS)
by maxliebscher, MIT. Nothing of it is checked in here. The build fetches
one pinned commit and one pinned three.js release, see `ANIMAJS` and
`THREE` in [bundle.mjs](bundle.mjs).

## What the build writes

`node fauna/bundle.mjs <public dir>...` writes a `fauna/` folder into each
directory:

| Path | Contents |
| --- | --- |
| `anima/*.js` | animaJS `src/`, unchanged except that `three` imports point at `three/` |
| `three/` | `three.core.min.js`, `GLTFLoader.js` and the two utilities it imports |
| `glb/<species>.glbz`, `glb/<species>-far.glbz` | one gzipped GLB per species and level, cut from the packs by [split.mjs](split.mjs) |
| `glb/<species>.jpg` | the 2048 × 2048 coat picture of a textured species, as it was in its GLB |
| `index.json` | the pinned sources and the byte sizes of each species: `near`, `far` and, if textured, `coat` |
| `ANIMAJS-*`, `THREE-LICENSE.txt` | licence, third-party credits and the motion references |

The first run downloads about 320 MB into `$MOBPIT_FAUNA_CACHE`, by default
`~/.cache/mobpit-fauna`, and checks the commit id and the tarball's
integrity. Later runs, in any checkout, only copy.

232 species ship in 118 MB: 5.6 MB of far models, 106 MB of near ones and
6.8 MB of coat pictures.
`distributed build` allows a UI 256 MiB in all, and the packs as animaJS
ships them are 256 MB alone. So the build rounds positions to a quarter of
a millimetre and normals to half a degree, which leaves the floats with
zero bytes at their ends, and gzips each model to under half its size. The
client unzips with the browser's `DecompressionStream`.

A browser downloads the far model of a species when a room first shows it,
about 24 kB, and its near model, about 450 kB, when the player comes close
to one. A textured species is about 620 kB and a picture of 570 kB.

## Textured species

Twelve species have a second, textured model in animaJS's `extras/sculpts`:
horse, foal, cow, European bison, brown bear, roe fawn, brown hare, kitten
and four cats. The build ships that model in place of the plain one. It has
the same key, joints and motion. Its near level carries texture
coordinates, and its picture is a file of its own, so the client decodes
it and hands it to the renderer with the mesh. The far level has vertex
colours like every other animal.

A room shows the textured species of its habitat before the others,
because they look best. `?wildlife=horse,cow` shows two of each species
named instead of the room's own choice, in a habitat they share.

These twelve start from meshes and pictures generated with Tripo Studio.
animaJS applies the MIT licence to them "to the extent of the rights held
by the authors" and points to section 5.2 of Tripo's terms for the
generated material. `ANIMAJS-THIRD_PARTY.md` in the folder says so in
full. Everything else animaJS ships is its own work or MIT-licensed
geometry.

## Fur and feathers

The other mammals and the birds get animaJS's close detail when their near
model arrives, made in the page by its `detail.js`. Nothing more is
shipped for it.

- **Strands.** 11,540 small triangles on the coat of most mammals, 7,400
  to 8,600 on the body, head, mantle and neck of a bird. They share the
  coat's vertices and joints, so an animal is still one draw. 202 species
  grow them.
- **Tiles.** The 119 mammals with a skin also get a coat that repeats over
  them: a 256 x 256 picture of strands in grey and one of their normals,
  for fur, short hair, hide or fleece. The client hands each kind to the
  renderer once (`faunaCoat`) and each model names its kind. A bird's
  tiles cover only some of its parts, and one material draws the whole
  bird, so birds have strands alone.

Making them takes 20 to 60 ms for a species, in the frame its near model
arrives. animaJS also keeps a roughness for each vertex of a tiled coat
(glossy eyes, dull fleece). The renderer's material has one roughness for
the animal, so that part is left out. Reptiles, amphibians and
invertebrates have no close detail in animaJS. The twelve textured species
are left as they are.

## How the game uses it

[wildlife.ts](../../client/src/mobpit/wildlife.ts) imports the modules at
run time. It maps a room to an animaJS site, asks animaJS which species
are active there, starts a few of them from the room seed and steps
animaJS's own simulation. Animals graze, hunt, flee from players and mobs,
and stay out of deep water unless they swim. They also keep off ground
steeper than a player can walk, 37 degrees, anywhere under their body:
animaJS sets each foot on the ground under it, so an animal on a cliff is
drawn out from its top to its foot.

animaJS poses each animal, and lays its body against the ground. Across a
slope that leans it over like a post, so `wildlife.ts` turns the body
upright about its soles and moves the bones of the legs with the ground
under them: a leg down the slope reaches further. The animal still tips
with the ground along its length. A standing animal reads the slope
between its feet, not of the half metre under its middle.

animaJS steps its animals thirty times a second. Like animaJS's own
drawing layer, `wildlife.ts` draws each one on the way between its last
two steps, one step behind, in every frame. animaJS steps animals far
from every player less often, and one that is woken between two such
steps jumps. A room is in sight from end to end, so all its animals step
at the full rate.

A bird that fled watches whoever scared it from the perch it fled to. A
room gives animaJS no perches, and animaJS lands only its small birds
without one. A grouse, a partridge or a pigeon stopped where its flight
ended and watched from the air. `wildlife.ts` sets it down. Birds that
live on the wing, such as a hawk, stay up.
Only its drawing layer is replaced: every animal becomes one skinned mesh,
with one bone for each rigid part of a bird, and the renderer draws it
with the lighting, fog and shadows of everything else
([fauna.rs](../src/render/fauna.rs)).

Each client runs its own simulation. Everybody sees the same species start
in the same places. Where an animal walks afterwards is not shared.

## Not included

- The insect packs. animaJS computes their legs and wings in its drawing
  layer, which this build replaces.
- Fish, seal, crab, starfish and ray. Their skins are textures that
  animaJS draws at load time.

## Updating

Change the commit in `ANIMAJS`, or the version, URL and integrity in
`THREE`. Raise `LAYOUT` when the bundler writes different files from the
same sources. The tests in `client/tests/mobpit-wildlife.test.mjs` run the
shipped animals through a room.
