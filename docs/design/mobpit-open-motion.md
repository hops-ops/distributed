# Open motion for Mob Pit

[Arena wrestling](../../examples/game/README.md#arena-wrestling) uses
paired Vesper motion in a Mob Pit room. For repeatable input drills,
open [Open Mat](../../examples/game/renderer/README.md#open-mat). Start with a [double-leg](http://localhost:5173/mobpit/sparring/?move=shot),
then try the [sprawl](http://localhost:5173/mobpit/sparring/?move=sprawl)
and [bridge](http://localhost:5173/mobpit/sparring/?move=bridge) from
the other side. All three start from the same attack. Changing the
defender's input changes the outcome.

## Arena combat

[Enter the arena](http://localhost:5173/mobpit/webgpu/?fight=spar) for
a CPU bout using the character, outfit and world of the WebGPU game.
The signed-in destination is `/pit?fight=spar`. A practice partner never
awards XP. In a wave the opponent is a living raider, and other threats
remain active. Human opponents are local to Open Mat.

- The [input adapter](../../examples/game/client/src/mobpit/sparring/field-input.ts)
  follows Meridian's street wrestling controls. A grab opens the move
  choices, including directional throws, a second grab to whip and a
  modified attack to take the fight to the ground. The first follow-up
  keeps its direction across the approach and grip. On a body slam or
  outer reap, a fresh grab on landing continues into top control. The
  defender can bridge before a queued punch lands. Each unarmed strike
  requires a fresh press. No commercial clips are required.
- The [room](../../examples/game/server/rooms/src/zone/fight.rs) checks
  ground, clearance, distance, equipment and ownership before admitting
  the pair. It advances at 30 Hz. Only the room applies damage, through
  normal player and mob health. A stale command cannot drive a rematch.
  If the connection goes quiet, held input expires before the claim does.
  One unclaimed raider can attack the flank. The others keep their
  distance. A throw prevents new wind-ups until the fighters recover,
  without cancelling swings that the player already saw.
- The [input history](../../examples/game/server/sim/src/mobpit/fight.rs)
  carries a checkpoint plus up to ten accepted commands. It travels with
  the two identities, their origin, heading and round. A late viewer can
  replay both roles from one row. The [client](../../examples/game/client/src/mobpit/sparring/field.ts)
  uses the latest confirmed timing for prompts.
- The [room renderer](../../examples/game/renderer/src/render/fight.rs)
  feeds the pair into the same Vesper director as Open Mat, including
  grips, foot plants, joint limits and the [Irish whip](../../examples/game/renderer/src/sparring/whip.rs).
  A standing reversal has nine ticks. An unarmed hit holds both poses
  for one to four ticks according to damage. The simulation keeps a
  tapped input through impact and scores contact once. The CPU can
  reverse a third identical throw after seeing its wind-up. Practice
  stays passive.
- The [outfit pass](../../examples/game/renderer/src/sparring/outfit.rs)
  compensates for height and build when aligning knuckles and planted
  feet. It uses a separate path at 240 Hz so fitting never changes the
  reference pose for the next action. The room marks a lethal contact
  once. A standing raider falls after the pause. A raider who has
  already landed in a throw stays down through the next target change.
  When another target is available, the client keeps the final pair in
  view for up to 300 ms while the room confirms the new claim. In a
  scored spar either fighter can lose. At zero health, attacks stop and
  the fall and recovery play out before the result freezes.

## Open Mat controls

The mat is flat. Movement is along one axis. The fighters face each
other and can switch sides during an exchange. The [rules](../../examples/game/server/sim/src/mobpit/sparring.rs)
run at 30 Hz in the browser. Practice and counter drills never deplete
health. CPU and same-device bouts score damage and end the round.
Outside a focused arena exchange, [room melee](../../examples/game/renderer/README.md#melee-combat)
uses its own free movement and controls.

Move with **A / D**. High and low are **W** and **S**. A plus means
hold together. An arrow means wait for the on-screen prompt before
pressing the next button. These are the sixteen [drills](../../examples/game/client/src/mobpit/sparring/moves.ts).

| Context | Input | Result |
|---|---|---|
| Standing | Hold J | Jab, cross and hook |
| Standing | K | Uppercut |
| Standing | S + J | Body shot with a separate reaction on contact |
| Facing a strike | Tap Shift → J | Parry and jab |
| Standing | S + K | Push kick |
| In range | L → J | Clinch knee |
| In range | L → K | Shoulder throw |
| In range | L → W + J | Hip throw |
| In range | L → S + K | Outer reap |
| Opponent commits to a throw | Tap Shift | Reverse into a reap |
| Standing | S + L | Double-leg into top control |
| In range | L → W + K | Body slam |
| After the double-leg | S + L → J | One ground punch from above |
| Under a ground punch | Hold Shift through contact | Cover to reduce damage |
| Underneath before the punch | Tap L on the bridge prompt | Bridge and roll |
| Opponent shoots for the legs | Tap Shift before contact | Sprawl |

**E** steps out of range. Holding guard reduces strike damage and leaves
the legs open to a shot. A fresh guard press opens the parry window.
**L** can break a clinch or release top control. A bridge beats a
simultaneous punch request. The defender can still cover through the
punch after it starts. Both fighters recover before a new exchange.
Computer opponents select commands from the previous state.

Link directly to a drill with `?move=shoulder`. Add `swap=1` for Lyra
as player one and `tick=67` to [pause at impact](http://localhost:5173/mobpit/sparring/?move=shoulder&swap=1&tick=67).
A tick is one 30 Hz simulation step. Seeking replays both players'
inputs from the start. **Swap** preserves the selected tick.

## What the game ships

The [packer](../../examples/game/renderer/vesper/motion/sparring/pack.mjs)
reads pinned public inputs and writes a separate motion bank. Open Mat
and the game load it on demand for a bout. The [input digests](../../examples/game/renderer/vesper/motion/sparring/inputs.json)
and [clip list](../../examples/game/renderer/vesper/motion/sparring/sources.json)
record revision, roles, frame cuts, rates, terms and output hash. One
take can serve several techniques. A demo replays controller inputs,
including misses and defensive timing. It never plays a prerecorded outcome.

Motions and muscle data: Booca All Sports, booca.org, CC BY 4.0

Copyright 2026 Booca, Inc. The fifteen sports takes are adapted from
[Booca All Sports](https://github.com/marcohildebrandmh-ops/booca-all-sports/tree/cc7cbb06bbf3ae15de3834ac2d9be50521ec8110).
We selected sections, retargeted rotations and root displacement, aligned
roles, corrected wrists and support, adjusted timing and quantized the data.
The derivatives retain [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
The stand-up comes from [Mesh2Motion under CC0](https://github.com/Mesh2Motion/mesh2motion-app/blob/342da14956893dab0d2a4687588c2ce09f423e01/LICENSE-CC0.MD).
Keep the [notices](../../examples/game/renderer/vesper/THIRD_PARTY_LICENSES.md#open-mat-practice)
with every build and derivative.

The sports publisher [flags](https://github.com/marcohildebrandmh-ops/booca-all-sports/blob/cc7cbb06bbf3ae15de3834ac2d9be50521ec8110/FLAGGED.md)
eleven selected takes. Flags identify issues to inspect in the source.
A turn or a grip may still slip on either character.

| Source keys | Inspect first |
|---|---|
| boxen, bx_clinch, bx_koerper | Foot sliding, contact and support |
| judo, ju_ogoshi, mm_boden | Wrist orientation at contact |
| osoto, bj_upa | Wrists, feet and sliding through the turn |
| ri_beinangriff, n2w_slam | Wrist angles and partner contact |
| mm_sprawl | Foot contact, sliding and skin deformation |
| aufwaertshaken, bx_deckung, mm_knie, mt_teep | No publisher flag in this revision. Still inspect both casts. |

The [adapter](../../examples/game/renderer/vesper/motion/sparring/booca.mjs)
uses one horizontal origin and scale for both roles, leaving a lifted
receiver off the floor. The [director](../../examples/game/renderer/src/sparring.rs)
captures outgoing poses on simulation ticks. It blends into the next
technique and adjusts for height. [Contact corrections](../../examples/game/renderer/src/sparring/contact.rs)
aim fists, stabilize the opening grip and plant the shoes. In the shoulder
and hip throws the pulling hand follows the partner’s forearm through the
lift. The hip throw releases its waist grip before the sleeve. On the way
up the elbow clears the mat without moving the planted wrist. Only the
simulation awards a hit.

A [thigh grip](../../examples/game/renderer/src/sparring/leg_grip.rs)
uses the direction and spacing of the thighs to turn the palm
inward and curl the fingers around the outside. The hand can slide along
the thigh during a double-leg. During a slam it opens before the legs
cross on the way down. The [joint limits](../../examples/game/renderer/src/anatomy.rs)
keep flexion at the elbows and knees separate from rotation around the
arm or leg. The [twist helpers](../../examples/game/renderer/src/twist.rs)
spread that rotation over the skin.

Both fighters follow one [trajectory](../../examples/game/renderer/src/sparring/trajectory.rs)
with eight samples per simulation tick. This keeps contact and hit-stop
in sync while the renderer checks intermediate poses for fast turns and
crossings. The [native audit](../../examples/game/renderer/src/sparring/quality.rs)
checks both cast orders, including all 88 local transforms per character,
support, equipment clearance and deformation of the neutral skin.
Separate tests inspect selected poses wearing the default outfit. The
collision volumes cannot rule out clipping on every frame or outfit.

## Sword and shield in Open Mat

[Action specifications](../../examples/game/server/sim/src/mobpit/sparring/specs.rs)
give each action its timing, movement, reach and effect. Equipped actions also
select the animation, equipment, hand poses and IK targets. Existing unarmed
poses still use their own selection logic. Both kits use the same 30 Hz bout.
The [six armed drills](../../examples/game/client/src/mobpit/sparring/weapons.ts)
drive it with player inputs, including a parry followed by a return slash.

| Attack | Reach | Damage | Against held guard | Cancel window | Hit-stop on a clean hit |
| --- | ---: | ---: | --- | ---: | ---: |
| Slash | 1.65 m | 12 | Blocked | 4 ticks | 4 ticks |
| Cleave | 1.75 m | 20 | Blocked | 7 ticks | 6 ticks |
| Shield bash | 1.20 m | 8 | Breaks guard | 3 ticks | 4 ticks |

Fighters start 1.50 m apart and keep at least 1.10 m between their roots.
Step in for a shield bash. A fresh guard or available dodge can interrupt
the early wind-up. The cleave feint shows the last part of that window.

Each attack has three active ticks. The first eligible contact resolves once.
On a hit, block or parry the bout clock keeps counting while the two
fighters pause together. Blocks pause for three ticks and parries for five.
The next live tick processes taps received during the pause. Replay inputs use
the same clock. Misses and dodges continue without a pause. The first five ticks
of guard can parry. Holding through a later cut prevents damage.

The simulation measures fighter separation. The
[pose solver](../../examples/game/renderer/src/sparring/armed.rs) moves the
hilt and blade together, fits the wrist and elbow, and limits the blade's
travel against the raised shield and approximate body surfaces. These checks
do not cover every triangle of clothing and gear. Equipment comes from Vesper.
The same weapon solver runs for armed arena exchanges.

## Preview equipment

The [prop module](../../examples/game/renderer/vesper/motion/preview-props.mjs)
creates original geometry for the offline Open Motion viewer. It runs only
in the preview. Open Mat renders its own equipment. The motion banks retain
their original samples.

Use **With props** in the source list. Toggle **Props** at a paused frame
to compare the original pose. Handheld items use the wrist and finger bases.
Ladder and beam studies add travel and fit nearby hands or feet. Throw and
pickup timing is estimated from the hand path. Check the release, support
hand and shoe contacts on both characters before using a clip in a game.

For another Three.js viewer, call `propFor(row)` with the source record.
`mountProps(THREE, scene, row, rig, pose)` builds a prop for each performer.
The rig supplies a dedicated base group at the origin, the hips rest vector,
22 Vesper body bones and 30 finger bones ordered right then left, thumb to
pinky. The pose callback samples normalized clip time without rendering.
Restore the original local transforms before each `update(time, visible)`
and call `dispose()` on clip changes. Unmapped clips return null.

## Intake for the next batch

A free download or a code license alone is insufficient evidence that
a public repository may distribute animation data. Check the file's
grant, original author, derivative rights and notices. Obtain the input
from the publisher. Keep a source revision, SHA-256 and the applicable
terms alongside the derived motion. Exclude uncertain takes, including
converted, cropped and retargeted variants. Keep the authoring originals
and explicit permission for any newly commissioned work.

| Need | Starting point | Decision |
|---|---|---|
| Paired ground or standing actions | [Booca terms](https://github.com/marcohildebrandmh-ops/booca-all-sports/blob/cc7cbb06bbf3ae15de3834ac2d9be50521ec8110/README.md) and [third-party list](https://github.com/marcohildebrandmh-ops/booca-all-sports/blob/cc7cbb06bbf3ae15de3834ac2d9be50521ec8110/THIRD_PARTY.md) | Start with reconstructed data, inspect individual credits and require both roles. The packer checks the reconstruction tag, empty recording number and equal frame counts. The brand, film and audio are excluded. |
| Falls, recovery, ladder and rolls | [Mesh2Motion manifest](https://github.com/Mesh2Motion/mesh2motion-app/blob/342da14956893dab0d2a4687588c2ce09f423e01/static/assets/manifest.json) and [Quaternius](https://github.com/Mesh2Motion/mesh2motion-assets/blob/6a6bd24f450fcc2e068e9e2238f17deffae85841/CC0-packs/Quaternius/License.txt) | Start with CC0. Separate root displacement from the pose before packing long travel. Check for alternate exports of the same performance. |
| Strikes, reactions and everyday motion | [ACCAD Open Motion Project](https://accad.osu.edu/research/motion-lab/mocap-system-and-data) | Compare the solo BVHs and credit ACCAD / The Ohio State University under CC BY 3.0 when using them. A solo attack needs an independently authored reaction. |
| Hand and social poses | [J. Beardmore](https://github.com/J-Beardmore/FreeMotionPack1/blob/ea8b5c2c9eecd72f6e5ead5a0218e59044a4e846/LICENSE) | Check CC0 gestures against the finger and hand axes. Keep finger tracks outside the 22-joint locomotion bank. |
| Directional footwork | [100STYLE](https://www.ianxmason.com/100style/) | Keep the existing attributed Neutral takes. Compare additional styles at matched ground speeds before growing the bank. |

## Order of work

1. **Tighten the exchanges.** Compare the shoulder, hip and double-leg
   in slow motion on both casts and from the opposite side. Track
   hand-to-sleeve distance, support drift, shoulder clearance, floor
   penetration and release. Use a new transition where the source starts
   halfway into a grip. A jump cut into a submission breaks the defender's
   ability to read the move.
2. **Extend room play to consenting players.** The current room pairs
   one player with a partner or a raider. Before supporting two players,
   require mutual acceptance, arbitrate simultaneous grabs and supply
   independent inputs from both connections. Test death, disconnect,
   departure and replay from each seat.
3. **Prove traversal on measured fixtures.** Start with a roll, ladder
   and low vault. Specify entry speeds, wall height, ledge or rung
   anchors, contact phases and clear exits. Separate collision motion
   from poses. Reject a path before playing it if either endpoint is
   obstructed. Compare both bodies and test a missed or cancelled entry.
4. **Author missing transitions and aerial work.** Record or keyframe
   original holds, carries, releases and recoveries. Keep both roles on
   one clock, preserve an editable source and state its license. Require
   clearance and a safe interruption path before attaching either body.

## Reproduce and test

Follow the [bank rebuild](../../examples/game/renderer/vesper/README.md#rebuild-animation-data)
and [renderer setup](../../examples/game/renderer/README.md#pin-and-setup).
With the client dependencies and Playwright Chromium installed, run from the repository root.

```sh
(cd examples/game/server && cargo test --locked -p game_sim --lib mobpit)
(cd examples/game/server && cargo test --locked -p mobpit_rooms --test encounter wrestling)
(cd examples/game/client && node --test tests/mobpit-fight-input.test.mjs)
(cd examples/game/renderer && cargo test --locked --lib sparring)
(cd examples/game/client && node --test tests/mobpit-sparring-browser.mjs)
(cd examples/game/client && node scripts/audit-mat.mjs --out /tmp/open-mat.json)
(cd examples/game/client && node scripts/audit-mat.mjs --arena --out /tmp/arena.json)
(cd examples/game/client && node scripts/judge-mat.mjs --ticks cleave:28,shot:22,slam:74.125)
```

The audit replays [the arena key sequences](../../examples/game/client/scripts/arena-programs.mjs)
through the game controller. It covers both directions of the whip, early
throw choices, both mount entries, a reversal, a contested bridge, striking and a feint.
Open the HTML report beside the audit JSON to locate the worst samples
for a joint. The [review guide](../../examples/game/renderer/vesper/README.md#inspecting-a-joint)
covers frame selection, replaying inputs from freeplay and interpreting
the separate findings on unprocessed motion.

The Open Mat browser test starts Vite and needs no game services.
For an actual arena bout, follow the [browser setup](../../examples/game/README.md#signed-in-rendering)
and run `node --test tests/mobpit-fight-browser.mjs` in the game client
with `CELLD_BIN`, `GAME_DEMOS_BIN` and `CELLD_ESBUILD` set. This exercises
the room, a late spectator, a standard gamepad mapping and a wave kill.
Set `MOBPIT_WEBGPU_SWIFTSHADER=1` for software WebGPU. Scrub the demo
timelines across the impact, switch bodies, then play the same sequence
manually. Confirm that a miss, block or reversal changes both the
reaction and the result. Test narrow and wide viewports and reduced motion.
