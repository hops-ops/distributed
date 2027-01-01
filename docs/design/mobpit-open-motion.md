# Open motion for Mob Pit

[Street combat](../../examples/game/README.md#street-combat) uses
paired Vesper motion with pedestrians in Coppercross. For repeatable input drills,
open [Open Mat](../../examples/game/renderer/README.md#open-mat). Start with a [double-leg](http://localhost:5173/mobpit/sparring/?move=shot),
then try the [sprawl](http://localhost:5173/mobpit/sparring/?move=sprawl)
and [bridge](http://localhost:5173/mobpit/sparring/?move=bridge) from
the other side. All three start from the same attack. Changing the
defender's input changes the outcome.

## Street combat

[Visit Coppercross](http://localhost:5173/mobpit/webgpu/?fight=street) or
use the city link from the game map. The signed-in destination is
`/pit?fight=street`. Focus, movement and combat are independent. The
camera follows your character while you walk, fight and leave. The
standalone lab below has its own camera and practice partners.

- Each [resident](../../examples/game/server/sim/src/mobpit/street/crowd.rs)
  has a stable route, clothes and build. A server clock origin keeps
  moving targets aligned with the room between weather reports.
  When crossing blocks, the [client](../../examples/game/client/src/mobpit/client.ts)
  advances the last confirmed clock until it has both a greeting and
  a timing sample from the new room.
  [Traffic](../../examples/game/renderer/src/render/traffic.rs) supplies
  the visible actors and checks line of sight. A resident who leaves a
  route for a fight keeps the same skeleton. Their usual route waits.
- [Focus](../../examples/game/client/src/mobpit/sparring/street-focus.ts)
  picks someone within 5 m and releases past 10 m. It also works during
  pursuit. [Street input](../../examples/game/client/src/mobpit/sparring/field.ts)
  turns an unfocused strike or grab toward the stick or camera. Closing
  distance uses ordinary movement. A fresh follow-up keeps its original
  direction across the approach. Releasing focus cancels a pending
  approach and its queued throw. For a whip or sideways throw, the
  client sends a heading and the room chooses a clear landing.
  If a turn hides the other person behind the player, the third-person
  camera eases toward the nearer shoulder once the pair finishes turning.
  Moving the camera by hand takes priority. Cycling during a grip
  [marks the next person](../../examples/game/client/src/mobpit/sparring/field-hud.ts)
  while the current opponent keeps their health bar through release.
- The [room](../../examples/game/server/rooms/src/zone/fight.rs) checks
  reach, [footing](../../examples/game/server/rooms/src/zone/fight/footing.rs)
  and ownership, then runs the [action](../../examples/game/server/rooms/src/zone/fight/motion.rs)
  at 30 Hz. A player can move clear of a windup. A timely press reverses
  it. During a grip both fighters move on the same clock. A swept check
  covers their feet, the lifted body, vehicles and the landing. Players
  who throw on the same tick reserve space in turn, including the path
  of the lifted body. A blocked throw can pivot to a clear angle. If
  the landing is obstructed but the grip is safe, its clock keeps running
  for a second choice. A fresh checkpoint prevents observers from seeing
  a rejected lift. Nearby [bystanders](../../examples/game/server/rooms/src/zone/fight/crowd.rs)
  step out of the way. Traffic still sees the people who left their route.
  A walker also makes room for a player moving along the sidewalk.
- Both grapple buttons take neutral, forward, back, left and right input.
  A sideways throw pivots the grip around the pair before the landing.
  A [whipped pedestrian](../../examples/game/server/rooms/src/zone/fight/runout.rs)
  leaves the grip, runs about six metres in open space, then
  [catches the fall](../../examples/game/renderer/src/sparring/stumble.rs).
  The room checks braking distance against walls and traffic on every step.
- An unfocused running light strike can become a
  [clothesline](../../examples/game/server/sim/src/mobpit/sparring/clothesline.rs).
  The room checks incoming velocity, passing space and fall clearance.
  The [running pose](../../examples/game/renderer/src/sparring/clothesline.rs)
  follows the same curved path on both sides. Someone coming toward the
  runner falls on their back. An overtaken walker keeps facing down the
  street and catches the fall on their hands. The player can run through
  while the pedestrian falls and gets up independently.
- The [history](../../examples/game/server/sim/src/mobpit/fight.rs) sends
  one checkpoint plus up to ten accepted inputs for the current action.
  A viewer joining mid-throw can reconstruct both poses. An old input
  cannot take over another action. A standing reversal has nine ticks.
  Impact pauses both poses for one to four ticks and retains fresh input.
- The [renderer](../../examples/game/renderer/src/render/fight.rs) fits
  the poses to actual city roots through the same Vesper director as
  Open Mat, including grips, foot plants, joint limits and the
  [Irish whip](../../examples/game/renderer/src/sparring/whip.rs).
  [Transitions](../../examples/game/renderer/src/render/avatar/street.rs)
  blend from the displayed pose, including the fingers and twist bones.
  The [pelvis](../../examples/game/renderer/src/locomotion/transition.rs)
  turns from its last displayed orientation each frame. A pedestrian
  facing away gets up to 225 ms to turn into a grip. A small adjustment
  still takes 110 ms. The focus marker follows the rendered torso during
  a fall.
  The [outfit pass](../../examples/game/renderer/src/sparring/outfit.rs)
  handles differences in build and height.
- A person can chase you after you release focus or pick a new target.
  The room applies damage to your normal health and tracks each
  pedestrian separately. Each remembers repeated throws and can counter
  the third attempt. Downed pedestrians recover. A disengaged
  pedestrian walks back to their route. No wave kills, XP or drops are
  awarded. Street wrestling is unarmed and only targets NPCs.

## Open Mat controls

The mat is flat. Movement is along one axis. The fighters face each
other and can switch sides during an exchange. The [rules](../../examples/game/server/sim/src/mobpit/sparring.rs)
run at 30 Hz in the browser. Practice and counter drills never deplete
health. CPU and same-device bouts score damage and end the round.
Outside a street action, [room melee](../../examples/game/renderer/README.md#melee-combat)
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
and the game load it on demand. The [input digests](../../examples/game/renderer/vesper/motion/sparring/inputs.json)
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
Armed drills stay in the lab. Street wrestling uses the unarmed set.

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
   a player with one pedestrian at a time. Before supporting two players,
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
(cd examples/game/server && cargo test --locked -p mobpit_rooms --test street)
(cd examples/game/client && node --test tests/mobpit-fight-input.test.mjs)
(cd examples/game/renderer && cargo test --locked --lib sparring)
(cd examples/game/client && node --test tests/mobpit-sparring-browser.mjs)
(cd examples/game/client && node scripts/audit-mat.mjs --out /tmp/open-mat.json)
(cd examples/game/client && node scripts/audit-mat.mjs --arena --out /tmp/arena.json)
(cd examples/game/client && node scripts/judge-mat.mjs --ticks cleave:28,shot:22,slam:74.125)
```

The audit replays [the wrestling key sequences](../../examples/game/client/scripts/arena-programs.mjs)
through the game controller. It covers both directions of the whip, early
throw choices, both mount entries, a reversal, a contested bridge, striking and a feint.
Open the HTML report beside the audit JSON to locate the worst samples
for a joint. The [review guide](../../examples/game/renderer/vesper/README.md#inspecting-a-joint)
covers frame selection, replaying inputs from freeplay and interpreting
the separate findings on unprocessed motion.

The Open Mat browser test starts Vite and needs no game services.
For a live street fight, follow the [browser setup](../../examples/game/README.md#signed-in-rendering)
and run `node --test tests/mobpit-fight-browser.mjs` in the game client
with `CELLD_BIN`, `GAME_DEMOS_BIN` and `CELLD_ESBUILD` set. This exercises
the room, a second player, keyboard and pad input, recovery from a failed
load, a target switch, a whip and evasion by moving out of range.
Set `MOBPIT_WEBGPU_SWIFTSHADER=1` for software WebGPU. Scrub the demo
timelines across the impact, switch bodies, then play the same sequence
manually. Confirm that a miss, block or reversal changes both the
reaction and the result. Test narrow and wide viewports and reduced motion.
