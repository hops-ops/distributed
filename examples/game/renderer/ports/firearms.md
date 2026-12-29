# Mob Pit firearms

## Source

This is a source port of the author's FPS work from PatrickLeet/Meridian
at `08014995`, made for this MIT-licensed project at the author's request.
The port covers the firearm simulation, tuning tables, handling, control
options, feedback and their tests. Meridian is a separate, private project.
This port grants no license to its other content.

The construction techniques, weapon-space dimensions and grips are adapted
from the original procedural field arms in Dungeon Crawler's FPS lab
(`07a9bfcf`, tools/arms_*.py and tools/hardsurface.py). See the
[MIT notice](../FPS-LAB-LICENSE.txt). The renderer generates the surfaces,
fittings, gloved arms, Warden and practice yards at runtime. The sound
engine synthesizes its own waveforms. The FPS kit needs no private export,
model download, recording, texture pack or DCC tool. Mob Pit loads its
existing [Vesper characters](../vesper/README.md#source-and-notices) for
human players. Keep their [motion credits](../vesper/THIRD_PARTY_LICENSES.md)
with the demo.

Four projects informed the follow-up work. The [Godot FPS weapon
system](https://github.com/Jeh3no/Godot-simple-FPS-weapon-system/tree/a53a1ab9ee1d298319f4f50fa61c6055a036a27d)
shows how to stage handling and recoil. [LimboAI](https://github.com/limbonaut/limboai/tree/fb3ff803e97c0f0fd49f57c9b7ffb1f949f2c048)
illustrates arrival and retreat behaviours. [Maneki VFX](https://github.com/francosae/maneki-vfx/tree/38e2a71403ebbf30bab5836360419b0c7c5a9a32)
layers short-lived muzzle effects. [jsfxr](https://github.com/chr15m/jsfxr/tree/b7b6aa27d62f8f356db267276bf54b451555c49d)
uses oscillators and moving filters to shape game sounds. These were
design references. No code, assets or packages from them are bundled.

## From the rack to the screen

Start with the [controls](../../README.md#first-person-firearms). The
[client](../../client/src/mobpit/arms/field-arms.ts) adapts the original
handling simulation to Mob Pit's input sampler. The workbench, HUD and
controller share one loadout. Settings, seed, loadout and Warden results
are local to the browser. Blocked storage falls back to the current session.

The [range card](../../client/src/mobpit/arms/range.ts) in **Loadout**
shows direct damage at the four marked distances. Each figure is for
one hit, so the Breakwater lists damage per pellet. A dash means the
round cannot reach that far. Flight time and drop assume level aim.
Fittings update the same numbers used by the drill. The range reports
the actual distance to contact, which can differ from the painted mark.

- [Shape](../src/firearms/shape.rs) sweeps sections, rounds edges and
  generates vertex normals. [Weapons](../src/firearms/weapons.rs) describe
  the five receivers in millimetres, right, up and forward. The seed
  modulo six selects a palette. The quotient varies cage spacing, slide
  grooves, cheek pads, pump furniture and energy coils. Paint and wear use
  the seed in local coordinates. [Sockets](../src/firearms.rs) anchor
  optics, muzzle effects, foregrips and hands independently of those cuts.
- The [grip pose](../src/firearms/pose/grasp.rs) curls individual glove
  joints around the magazine, grip, pump and bolt. The forearm follows
  the wrist. A cartridge leaves the ejection port at the action's stop.
- The [foreground pass](../src/render/firearms.rs) owns its depth buffer
  and reuses the indexed build while the trigger, action, magazine, hands
  and cases move. The renderer skips offscreen parts and back faces
  before shading. The [shader](../src/render/firearms.wgsl) shades metal,
  wood, rubber, cloth, enamel, luminous coils and glass. A procedural
  stencil prints the seed. Paired depth samples shade contact points
  where parts meet. To focus, the composite reconstructs depth in millimetres
  and measures it relative to the current sight. While reloading it can
  instead soften a copy of the world behind the hands. Reduced motion or
  reduced flashes disable both effects. The front lens and eyepiece
  reflect the same sky or studio as the receiver. The reflex sight has a
  faint coating and a dark surround to keep the dot legible against bright
  targets. In the rendered scope the eyepiece samples a second view of
  the scene. The flat scope option saves that scene pass. Other players
  use a cached, lower-detail build
  with the same fittings and one of twelve compact finish codes.
- The gun follows the world's sky and sunlight. At Fathom, two
  [sun probes](../src/training/light.rs) test the grip and muzzle against
  the casters that shade the yard. The flash, sparks and fading smoke
  use the current shot's age and serial. A suppressor changes the muzzle
  effect. Reduced flashes and reduced motion both suppress the flash.
- [Practice geometry](../src/training.rs) and the room use shared
  dimensions. The server tracks the moving targets, rewind, hit regions,
  player matches and score. The server replicates opponents and held
  equipment across the full yard. Its opposite starts are 30 m apart,
  beyond the usual 24 m exploration radius. The [harbour](../src/training/harbour.rs)
  is part of the same mesh as the lane. The [steel plates](../src/render/training.wgsl)
  reflect the sun, sky, ground and static obstacles using the collision
  bounds. They never expose the position of another player behind cover.
  Training does not award exploration XP.
  The presence cell remembers the last field room across practice visits.
- The [Warden](../../client/src/mobpit/arms/warden.ts) runs locally and
  searches the last known position when you break sight. Firing and
  reloading within 30 m can reveal your position. Smoke blocks sight
  while leaving walking routes open. The [mechanical target](../src/training/warden.rs)
  takes its wrists from the same carbine pose as a human opponent.
  WebGPU assembles its 15 rigid groups in one draw. A hidden opponent
  leaves no projected shadow. Cover also hides the damage meter.
- [Reported paths](../../client/src/mobpit/arms/reports.ts) follow each
  pellet from the last exit even when the next contact comes on a later
  tick. The drill caps the hit before subtracting the effect of cover,
  as in a duel. Tracers and near misses follow the same segments.
- [Particles](../src/render/particles.wgsl) use pooled scene meshes.
  One draw throws up to 24 sparks and chips. The [impact table](../../client/src/mobpit/arms/materials.ts)
  sets their colour, size, speed, lifetime and gravity by surface.
  The grenade shell disappears on the first frame of the burst. The
  rising plume fades where it meets the ground. The scope sees the
  same smoke and impacts. Smoke blocks target assistance as well as
  covering the view.

## Rendering budget

[Moving groups](../src/firearms/bounds.rs) use conservative bounds.
The foreground pass skips batches outside the view and limits the focus
composite to the occupied rectangle. A full-screen blur can still cover
the background during a reload. The triangle count in the diagnostics
reports the cached mesh before clipping.

Software WebGPU uses fewer radial subdivisions and bevels in the held
model. Opening Loadout restores the full inspection mesh. The grid and
practice sites share a [wardrobe layout](../src/render/avatar/compact.rs)
and [albedo shader](../src/render/avatar/compact.wgsl) on software adapters.
This keeps the equipped clothes, skinning, facial motion and dyes while
avoiding a separate lighting pipeline for each combination of texture maps.
The grid uses the room's sun, hemisphere and point lights. Practice uses
fixed afternoon light. On software adapters the studio, outdoor world and
airfield share a standard material layout for skin, hair and clothing. It
keeps normal, colour, occlusion and roughness maps, along with the original
lighting, weather and shadow passes. Hardware keeps the full physical
materials. The yard, targets and carried guns
share a [training shader](../src/render/training.wgsl). Practice loads
only its own room and does not schedule outdoor terrain preparation.

After the first playable frame on hardware, the range and yard
[prepare](../src/render/warmup.rs) the shot, debris and grenade materials
for both the main view and the scope. The scope uses one sample per pixel
and the main view uses four, so each needs its own pipelines. They use
the existing one-pixel lens placeholder and triangles that cover no pixels.
The temporary draws retire after one frame. This keeps a short-lived
impact from disappearing while the browser compiles its shader.

A solo first-person session in the range or against the Warden needs
no Vesper download. The camera follows an empty anchor. Visitors who
share the firing mark appear once their bodies separate. Their outfits
load in the background so movement and fire can continue. Orbit view,
character fitting and multiplayer signup wait for that same wardrobe.
A failed download can be retried before the client sends the signup.
The overlap check never hides a teammate or opponent. Watching someone
sign up leaves the spectator's controls free. The field and airfield
still install characters before joining.

## Authority and units

[Command packing](../../client/src/mobpit/arms/command.ts) and the
[Rust decoder](../../server/sim/src/mobpit/arms.rs) share the existing
16-byte input. An armed input uses the aim flag and a weapon slot in the
seed bits with no bed action. A shot carries a serial. Between shots the
same bits carry equipment actions, the peer finish and the pouch mix. Joining a match or editing its [loadout](../../server/rooms/src/zone/arms/loadout.rs)
uses a single idle frame. The primary slot and fittings keep their usual
fields. The sidearm fittings replace the unused interpolation delay. Bits
4–7 of the serial select the sidearm, grenade and smoke count. The room
checks both weapons before accepting either. Its match update echoes the
accepted kit so a last-second edit cannot give a player a different weapon
from the one the room will fire.

The player snapshot uses all 32 change bits. A visible weapon travels
in a separate `HandsView` for the same room and player. Its `weapon` field
contains two little-endian 32-bit words, pose followed by ammunition.
Changing weapons updates both together. Holstering, driving or dying
removes the hands from the snapshot. Pilot instruments stay on the player.

The room owns ammunition, draw and reload timing, cooldowns, heat,
grenade fuses, damage and scoring. The client authors aim, including recoil and spread,
and the room generates the shotgun pattern. A confirmed hit drives the
marker and feedback. Shot sounds play immediately for the shooter and
on confirmation for other listeners. Recoil and scope sway advance on
the input clock. Commands include the difference between the simulated
aim and the last camera frame, so a missed render never removes a kick.

The [stride check](../../server/rooms/src/zone/arms/stride.rs) counts
funded movement inputs. It limits how quickly a player can change
stance, checks slide entry speed and bounds the slide against the same
curve the client uses. Both sides normalize movement before applying
the stance penalty.

The client keeps a running shot number. Encoding the command and predicting
the shotgun pattern both use the same 10-bit serial, from 1 to 1023. The
room spreads eight pellets around the shell's aim by up to 3.8 degrees from
the hip or 2.9 degrees behind the sights. Running, sliding and landing
can move the whole pattern. The reticle includes both contributions.
The recoil wall removes aim dispersion and keeps the pellet spread.

A new ticket for the same body starts a fresh sequence. Token reconnects
and doorway transfers keep the sequence. Neither path refills magazines
or clears the room's cadence and heat checks.

The room frame is metres east, north and up. Room origins are 40 m apart.
[Room combat](../../server/rooms/src/zone/arms.rs) carries a round's
remaining travel, velocity, power and reflections through a doorway.
The sight line used for optics and occlusion comes from the generated
world queries. [Fittings](../../client/src/mobpit/arms/attachments.ts)
read the ballistics table shared with the simulation. Use the tests
below when changing a table or adding a socket.

## Sound

The [sound engine](../audio/src/arms.rs) is part of the existing import-free
Wasm audio guest. Each [cue](../audio/src/arms/cues.rs) schedules filtered
noise, oscillators, pitch sweeps and envelopes in sample time. Up to 96
voices share a stereo room tail. Each report uses independent noise
streams, with a short pressure front and two stages of reflections.
The low-pass and band-pass layers scale their input with the square
root of the sample rate so they keep their level on high-rate devices.
The Striker slide and carbine action have distinct timings. The
Breakwater pump and Fathom bolt each have two sliding strokes. The
[action timings](../audio/src/action.rs) also drive the hands and cases.
Brass sounds different on stone, metal and soil. The Lance splits its
oscillators further apart as its heat gauge fills. The Warden's mechanical
footfalls and animated heels use the same stride. A double chirp tells
you when the Warden starts reloading.

[Early reflections](../audio/src/arms/returns.rs)
use distances to walls on either side of the listener and the ceiling.
The engine crossfades these paths as the listener moves. Distant reports
lose high frequencies, walls attenuate them and a suppressor shortens
their reach. A plate's ring
travels back from its position at 343 m/s. Listener cues stay clear as
incoming rounds and low health muffle the world. At the training grounds
[wind and breaking water](../../client/src/mobpit/arms/harbour.ts) use the
existing habitat soundscape. The shore holds its bearing as you turn. The
workbench fades it out so you can audition the fittings. An AudioWorklet
runs the mix independently of frame rate. The effects fader follows the
compressor, so turning it down scales both the attack and the tail. Changes
in silence apply to the first sample. During playback the fader takes up
to 6 ms to avoid a click. No recording, music or network sound service is
required.

From `examples/game` after `./renderer/build.sh`, render a 21-second
stereo audition through the actual guest. Use a new filename each time.
The optional second argument selects the sample rate in Hz, defaulting
to 48000.

```sh
node renderer/audio/audition.mjs /tmp/mob-pit-firing-line.wav
node renderer/audio/audition.mjs /tmp/mob-pit-firing-line-96k.wav 96000
```

The sequence covers the pistol and reload, an automatic burst, a scoped
rifle and distant plate, pump and shell handling, a suppressed burst, a
near miss, a grenade, the Lance vent, footsteps, a slide and the Warden
approaching from the left.

## Checks

From `examples/game` with the game and renderer built and Playwright
Chromium installed, use the following checks. The browser tests start
isolated local services.

```sh
(cd renderer && cargo test --workspace --lib)
cargo test --manifest-path server/Cargo.toml -p game_sim --lib mobpit::arms
cargo test --manifest-path server/Cargo.toml -p mobpit_rooms --lib
(cd client && npm run check)
(cd client && GAME_DEMOS_BIN="$PWD/../server/target/debug/game-demos" node --test --test-concurrency=1 tests/mobpit-{firearms,training}-browser.mjs)
```

The WebGPU page exposes `window.mobpit.firearms()` for weapon, practice
and audio diagnostics. `window.mobpit.renderer.firearmStats()` returns
the slot, triangle count, number of cached local weapons, frames, scope
passes, visible peer weapons and number of cached peer meshes.

Use `window.mobpit.firearmTiming()` to inspect the timing counters. The
[fixed buffers](../../client/src/mobpit/arms/perf.ts) keep 4,096 frame
intervals and up to 256 input timings. Values are in milliseconds. The
trigger-to-shot measurement ends when the client generates its command.
Trigger-to-flash uses the next frame after WebGPU submission as an
estimate of presentation. A suppressed shot, hidden scope view or reduced
flashes can leave a shot without a flash. Pass `true` to return the latest
window and clear its samples. The times for first use stay available.
