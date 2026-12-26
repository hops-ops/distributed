# Vesper players

These self-contained gameplay models use metres, +Y up, +Z forward and a ground
plane at Y = 0. Each has an independent 88-joint skin, 15 attachment nodes,
12 facial controls and natural facial motion. The sword is already skinned to
`right_hand`. The clips are `Idle` (4 s), `Walk` (1.2 s) and `Slash` (2.2 s).
The forward strike occurs about one second into `Slash`.

| File | Outfit | Triangles |
| --- | --- | ---: |
| `kael.glb` | Ranger armor, boots, sword and shield | 46,557 |
| `lyra.glb` | T-shirt, jeans, sneakers and sword | 43,145 |

## Movement in Mob Pit

The WebGPU renderer keeps an in-place motion library in WASM. Both bodies
share 18 clips built from 16 recordings. [Animation credits](THIRD_PARTY_LICENSES.md)
cover the adapted data. Standalone GLB viewers play the three embedded
clips. These supply a fitted stance, grips and natural facial animation
in the game.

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
  use the fitted sword hand and detect the shield mesh. A shield covers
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
and weapons, and adds materials and animation. The game export packs vertex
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
