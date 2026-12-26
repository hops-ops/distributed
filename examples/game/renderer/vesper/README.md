# Vesper players

These self-contained gameplay models use metres, +Y up, +Z forward and a
ground plane at Y = 0. Each GLB has one 88-joint skin, 15 attachment nodes,
12 animated facial controls and two additive rest-shape controls. All 24 scenes
share the rig. A GLB viewer opens Everyday. Other examples include
Training, Sentinel, Rider and Vanguard. Each file embeds `Idle`, `Walk`,
`Combo`, `Flight` and `Slash`. The sword follows the right hand and the
shield is fitted to the left forearm.

| File | Everyday triangles | Sentinel triangles | All meshes in file | Bytes |
| --- | ---: | ---: | ---: | ---: |
| `kael.glb` | 66,856 | 85,394 | 497,697 triangles | 32,877,940 |
| `lyra.glb` | 74,808 | 82,990 | 502,824 triangles | 33,456,448 |

## Loading in WebGPU

The build [packs both complete GLBs](bundle.mjs) in order into a single
Zstandard frame, `vesper-v2.zst`. It verifies the decompressed bytes before
publishing to the local build directories. Serve this file as binary data
without applying a Zstandard HTTP content encoding. The browser downloads
about 24.5 MB once per page. The ordinary GLBs remain available individually
for asset tools and as a recovery path.

The [loader](../src/render/avatar/package.rs) yields between decompression
steps, checks the GLB lengths and decodes distinct images through the
browser without premultiplication or color conversion. A page keeps one
device-independent library through renderer replacement. Each mounted
player gets independent pose, animation and material state.

## Materials and secondary motion

The baker authors all added surface detail deterministically. [Complexion](complexion.mjs)
generates a 2048² face color map, 1024² tissue, oil and fold data, a tiled
pore normal and a 512² iris map. The [WebGPU material](../src/render/avatar/surface.wgsl)
uses the game lights for corneal reflections, adjusts pupil size to the sky
and approximates light through thin skin. Skin tone affects diffuse color
separately from surface reflections.
[Textiles](textiles.mjs) give jersey, twill and wool distinct weaves. Extra
UVs track the rest surface while the rig moves.

[Hair](fibre.mjs) combines opaque volume, masked ribbons and individual
geometric fibers. Both WebGPU views use alpha-to-coverage on the fine
strands with 4× multisampling. The [occlusion baker](occlusion.mjs) measures
the sky visible around the fitted locks from 72 directions. It packs one
crown per channel of a 512² face map. The ponytail shares the braided crown
and the shaved style bypasses the map. Ordinary glTF viewers see zero
occlusion strength because they cannot select a channel by style.
The short beard follows the facial expressions. Close
detail enters below 8 m and leaves above 10 m with game LOD enabled.
[Secondary motion](../src/secondary.rs) solves six pinned ponytail links,
spring motion for short styles and hems, and a [two-edge cloth panel](../src/secondary/drape.rs)
on the cowl. The final head and spine poses anchor the simulation after IK.
It runs only for close characters, freezes on held frames and resets on
large jumps, style changes and reduced motion. The depth and color passes
share the same [vertex displacement](../src/render/avatar/deform.wgsl).
Head and shoulder collision is approximate. The exported GLBs have the
rest shapes and skinned animation. The guide simulation and light response
run in Mob Pit and are not baked into the five portable animation clips.

## Character creator

Open `/mobpit/webgpu/?world=habitats&camera=close&creator=1` through the
game server or sign in to a WebGPU-enabled SvelteKit build. A new account
opens the creator automatically. Named standalone demo links such as
`?name=Kael` start in play unless `creator=1` is set. The guest ticket in
browser storage identifies a standalone player. Use separate browser
profiles or distinct `?player=` labels to test different guest identities.

Press **U** to reopen the creator. Drag the preview to turn or use the
arrow keys on its canvas. **Face** moves in for a close-up. **Strike** can
chain three attacks. **Guard** and **Fly** toggle poses. **Escape** discards
the draft. The private stage uses the same GPU skinning, materials, facial
animation and equipment rules as the world. Other players see a change
only after its save is confirmed. The world keeps running during a fitting.

Use the two menus above the character to inspect a fit in **Studio**,
**Sunset** or **Moonlight**. **As worn** shows the live body and the
condition of pieces still equipped. A replacement appears clean until the
room confirms it. **Clean**, **Rain**, **Battle wear** and **Ash** show
temporary samples. Closing the dialog resets the menus. These samples
cannot change saved wear, health, rewards or the room's weather.

| Settled kills | New items | Effect while equipped |
| ---: | --- | --- |
| 0 | Boxers, sport top, T-shirt, shorts, jeans, sneakers | Fists and basic guard |
| 1 | Longsword | Sword combo, +5 damage each strike |
| 2 | Round shield | An active frontal block absorbs the full monster hit |
| 3 | Skyweave boxers | Hold **Q** on foot to rise, hover and fly. Release to land |
| 4 | Tunic with lining, cowl, belt | Cosmetic layers |
| 5 | Steel boots, harness, bracers | Each absorbs one damage per monster hit, minimum one on a damaging hit |

This progression is a prototype rule. The room counts committed kills.
An item can be previewed before it is earned. Clothing can cover the
Skyweave without disabling it. Equipping regular boxers removes lift.
Flight shares the normal horizontal collision sweep and room handoff.
Its 3.35 m ceiling uses the room height datum to fit the replicated Z range.
Swimming, diving and rowing retain their own movement rules.

## Data and layering

- The [portable Rust catalog](../../server/vesper/src/lib.rs) defines the
  fields exported to the editor. The original `u32` look keeps its bit
  layout. The `u32` outfit now has thirteen slots. Bit 13 selects a
  second bank of haircuts, giving sixteen styles in all. An additional
  `u32` holds eight signed four-bit body adjustments. Zero preserves the
  rest shape of older saves. Keep choice indices stable across catalog
  changes and preserve all 32 bits of each word in JavaScript.
- [The baker](wardrobe.mjs) fits pieces on a common rest shape and
  splits the body and tunic lining at triangle boundaries. Region masks
  let opaque layers hide covered triangles without changing the equipped
  items. The sports top and shorts-style underwear provide base coverage.
  Jeans have a tucked variant for steel boots. Height and build scale the
  rig and all clothing together. Reach and collision stay identical.
- [The input codec](../../server/sim/src/mobpit.rs) carries a full
  fitting in two consecutive 16-byte frames. The first sends look and
  gear, the second a matching tag and the body adjustments. Both use
  `BED_ONE | BED_TWO | NO_COMP | DIVE` with optional `EXPLORE`. The
  second adds `AIM`. Reserving `DIVE` keeps even a zero-valued fitting
  separate from arena readiness. An older, single-frame clothes change
  uses `BED_TWO | NO_COMP` and leaves body adjustments untouched.
  Prediction and authority strip the payload before any gameplay action.
- [The room](../../server/rooms/src/zone/wardrobe.rs) and [the player
  cell](../../server/crawler/src/lib.rs) each check earned choices.
  `crawler.save_character` uses the ticket principal and a character
  revision independent of XP. A successful change stores a private
  `crawler.figure_saved` event. Older `crawler.character_saved` events
  still replay. The owner receives rank and revision.
  Peers receive the confirmed appearance and visible equipment. A door
  ticket can carry a pending edit across rooms. A retry against the old
  revision returns the latest choices. Rebuilding scores reads kill
  events only.

## Condition during play

- **E** plus a direction on the ground marks the exposed clothes and
  shoes. A hit leaves a bruise on the side facing the attacker. The
  strength controls discoloration and the visibility of cuts. A full
  shield block can scuff the shield while protecting the wearer.
- Exertion adds perspiration. Water and rainfall darken fabric, change
  skin reflections and damp hair movement. A swim or sustained heavy
  rain washes off soil and soot on the body and mud on exposed items.
  Stored clothes keep their own dirt. Fire can leave a lasting scorch.
- Bruises and skin soot fade one grade per 30 seconds, including offline.
  Respawning clears the injuries. Tears, scratches and scorch marks stay
  on each item for now. Wear has no effect on protection or abilities.
- [The room](../../server/rooms/src/zone/condition.rs) sends a body word
  and a visible wear word with each player's state. These two unsigned
  32-bit fields have their own [packing rules](../../server/vesper/src/condition.rs).
  Room handoffs carry pending changes and transient moisture. The private
  `crawler.save_condition` command persists only changes to dry condition,
  independently of wardrobe revision and XP. A delayed receipt can add a
  permanent tear without undoing a wash. Unworn inventory stays private.
- [Surface shading](../src/render/avatar/condition.wgsl) uses fixed rest
  coordinates for damage, pigment, relief and gloss. Marks indicate
  direction and severity with predefined patterns. They do not locate
  individual contact triangles or cut holes through the mesh.

## Movement in Mob Pit

The WebGPU renderer keeps an in-place motion library in WASM. Both bodies
share 18 clips built from 16 recordings. [Animation credits](THIRD_PARTY_LICENSES.md)
cover the adapted data. The embedded clips provide the fitted stance,
grip, punches, flight and natural facial animation.

- [The motion sampler](../src/motion_bank.rs) blends captured forward,
  backward and lateral steps at matching foot contacts. Third-person
  movement turns toward predicted velocity. Remote players can face a
  different direction from their velocity. Diagonals blend adjacent gaits.
- [Locomotion](../src/locomotion.rs) advances phase by ground distance.
  At 5 m/s the run mixes the neutral capture with a longer jog. Near
  contact the renderer adjusts each ankle against local terrain and
  platform support. It releases this correction during leg recovery.
- [Action layers](../src/performance.rs) keep the sword swing independent
  of the legs. Damage, firing, landing and dash are visual responses to
  existing gameplay signals. The simulation owns hit timing and travel.
  Swim, dive, boarding and ice retain their procedural controls.
- [Melee poses](../src/melee.rs) layer original sword arcs, guard,
  parry and directional dodge poses over the shared motion bank. They
  use the fitted sword hand and equipped slots. A shield covers
  the chest on guard. The single sword intercepts blows across the body.
  [Combat timing and controls](../README.md#melee-combat) follow the room.
- [Swing and twist](../src/twist.rs) restores the controls before
  blending, then regenerates all 24 helpers after IK. Eyes and facial
  expressions have their own clock. The cutting edge follows the final
  hand pose.

## Rebuild animation data

The [source record](motion/sources.json) pins filenames, original hashes,
sample cuts and the digest of the final bank. The offline compilers read
only the Neutral takes from the original 100STYLE ZIP and nine GLBs at
the pinned Mesh2Motion revision. Source recordings stay in the ignored
`target/motion` cache. Rebuilding requires Node 22.12+, Python 3 and curl.
From the renderer directory run

```sh
npm install --prefix target/motion --ignore-scripts --no-save three@0.188.0
python3 vesper/motion/fetch-style.py
node vesper/motion/pack.mjs
```

The last command compares a fresh bake with the checked-in files. To
intentionally regenerate after changing the compiler, run
`node vesper/motion/pack.mjs target/motion --write`. An existing studio
directory with the same Three.js version can replace `target/motion` in
that command. Keep `poses.bin`, `sources.json` and the credits together.
Run `cargo test --locked --lib` for rig, motion and gameplay pose checks.

## Source and notices

Vesper 1.2.0 derives its body and facial data from
[Google GNM v4](https://huggingface.co/google/gnm-v4/tree/8d61589a34a9d2edbaf29a36bf280421f3aab632/v4_0).
Vesper adjusts proportions and anatomy, simplifies the mesh, fits clothing
and weapons, and adds materials and animation. This game export adds
two sculpt targets, modular outfits, alternate hair and shared scenes. It packs vertex
colors and joint IDs into bytes and weights into normalized 16-bit values.
Each GLB records its source revision, parameters, modifications and GNM notices.

Keep [GNM-LICENSE.txt](GNM-LICENSE.txt) (Apache 2.0 and the MIT notice for
Salvador Medina's tongue geometry) and [MESHOPT-LICENSE.txt](MESHOPT-LICENSE.txt)
with the models. These notices cover their respective upstream components.
The [MIT license](VESPER-LICENSE.txt) covers our original Vesper work,
including wardrobe, hair, accessories and authored animation. The upstream
body data, geometry and captured motion retain their own terms. Distribute
the [animation credits](THIRD_PARTY_LICENSES.md) and source record with
the models and the baked animation bank.

## Regeneration

Normal builds use the checked-in files. Regeneration requires the external
`gnm-studio` 1.2.0 project, including `public/model.json`, `public/model.bin`,
its npm dependencies and Playwright Chromium. With Node 22.12 or later,
run from this directory.

```sh
node generate.mjs /path/to/gnm-studio
```

The script uses the studio's dependencies, checks the rig and clips, runs
the Khronos glTF validator and rewrites the models and notices in this directory.

After rebuilding the renderer, run `node swatches.mjs` from this directory
to refresh the hair and outfit previews. It runs the same fitting room in
headless Chromium and writes the two WebP sheets used by the picker.
