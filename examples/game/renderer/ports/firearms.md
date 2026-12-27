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
fittings and gloved arms at runtime. The sound engine synthesizes its own
waveforms. Building and running this feature requires no other checkout,
private exports, models, recordings, texture sets or DCC tools.

## From the rack to the screen

Start with the [controls](../../README.md#first-person-firearms). The
[client](../../client/src/mobpit/arms/field-arms.ts) adapts the original
handling simulation to Mob Pit's input sampler. The workbench, HUD and
controller share one loadout. Settings, seed, loadout and Warden results
are local to the browser. Blocked storage falls back to the current session.

- [Shape](../src/firearms/shape.rs) sweeps sections, rounds edges and
  generates vertex normals. [Weapons](../src/firearms/weapons.rs) describe
  the five receivers in millimetres, right, up and forward. The seed
  modulo six selects a palette. The quotient varies cage spacing, slide
  grooves, cheek pads, pump furniture and energy coils. Paint and wear use
  the seed in local coordinates. [Sockets](../src/firearms.rs) anchor
  optics, muzzle effects, foregrips and hands independently of those cuts.
- The [foreground pass](../src/render/firearms.rs) owns its depth buffer
  and reuses the indexed build while the trigger, action, magazine, hands
  and cases move. The [shader](../src/render/firearms.wgsl) shades metal,
  wood, rubber, cloth, enamel, luminous coils and glass. A procedural
  stencil prints the seed. Paired depth samples shade contact points
  where parts meet. In the rendered scope the lens samples a second view of the scene. The flat scope option
  saves that scene pass. Other players use a cached, lower-detail build
  with the same fittings and one of twelve compact finish codes.
- [Practice geometry](../src/training.rs) and the room use shared
  dimensions. The server tracks the moving targets, rewind, hit regions,
  player matches and score. The Warden runs locally, uses the yard's cover
  and keeps a local scorecard. Training does not award exploration XP.
  The presence cell remembers the last field room across practice visits.
- [Particles](../src/render/particles.wgsl) use pooled scene meshes. The
  same smoke and impacts are visible through the scope. Smoke blocks
  target assistance as well as covering the view.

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

The room owns ammunition, draw and reload timing, cooldowns, heat, grenade fuses,
damage and scoring. The client authors aim, including recoil and spread,
and the room generates the shotgun pattern. A confirmed hit drives the
marker and feedback. Shot sounds play immediately for the shooter and
on confirmation for other listeners.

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
voices share a stereo room tail. [Early reflections](../audio/src/arms/returns.rs)
use distances to walls on either side of the listener and the ceiling.
The engine crossfades these paths as the listener moves. Distant reports
lose high frequencies, walls attenuate them and a suppressor shortens
their reach. A plate's ring
travels back from its position at 343 m/s. Listener cues stay clear as
incoming rounds and low health muffle the world. An AudioWorklet runs the
mix independently of frame rate. No recording, music or network sound
service is required.

From `examples/game` after `./renderer/build.sh`, render a 21-second
stereo audition through the actual guest. Use a new filename each time.

```sh
node renderer/audio/audition.mjs /tmp/mob-pit-firing-line.wav
```

The sequence covers the pistol and reload, an automatic burst, a scoped
rifle and distant plate, pump and shell handling, a suppressed burst, a
near miss, a grenade, the Lance vent, footsteps and a slide.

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
the slot, triangle count, builds, frames, scope passes, visible peer
weapons and cached builds.
