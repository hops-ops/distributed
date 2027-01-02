# distributed_game demo: Mob Pit

One playable game, **Mob Pit**, on the authoritative game runtime
([`distributed_game`](../../distributed_game/README.md)), its browser SDK
([`@hops-ops/distributed/game`](../../js/README.md#game-zones)) and celld.
Mob Pit uses the signed-in SvelteKit app, WebGPU Habitats, celld rooms,
Redis leaderboards and the SQL read model. See [Run](#run) to play.
The separate `./run.sh leaderboard` example demonstrates projections.

`./run.sh smoke` runs the smoke tests (Rust bots, headless JS, the generated
client checked current, the SvelteKit app driven headlessly); `./run.sh gen`
regenerates the client; `./run.sh list` lists the pages.

**How the demos are written.** Each zone describes its world with the
`distributed_game` authoring derives: `#[derive(Replicated)]` view structs
for the kinds (`mobpit::zone::PlayerView`, `mobpit::zone::MobView`, …),
`#[derive(GameInput)]` for the input frame (`game_sim::mobpit::PitInput`),
`#[derive(GameEvent)]` enums for events
(`mobpit::zone::PitEvent`) and `#[derive(FactCommand)]` on the cell
command inputs they emit as facts (`mobpit::crawler::RecordKillInput`).
The movement that clients predict is declared once with `#[predict]` in
the `game_sim` crate (`server/sim/`, no server dependencies):
`pit_step`; the rooms call it in `on_tick`. The surface module
exports `game_surface()`; `run.sh gen` runs `distributed game-manifest` on
it, `distributed game-client` writes `client/src/generated/<demo>/`
and `distributed game-wasm` compiles the step — and Mob Pit's
`#[game_pure]` room generation — to
`client/src/generated/<demo>/wasm/<demo>.wasm`. All of it is a build output
(gitignored, never checked in), so it cannot drift from the Rust: the
client's Vite plugin (`@hops-ops/distributed/game/vite`) regenerates it on
dev start, Rust changes and build, `npm run check|build` generate before
`tsc`, and `run.sh <demo>` generates it too (WASM rebuilt only when the
Rust sources change). The pages use
the generated `create<Demo>Client`, which predicts with the compiled step,
typed field accessors (`mobFields(entity).hp`), the input encoder and typed
`on('kill', …)` handlers.

No simulation or content code is written twice. Movement is the compiled
step; Mob Pit's rooms (biome, danger, mobs) come from the compiled
`pit_room` (`createMobpitPures`); static data the pages
draw is a generated constant from the Rust values (`PIT_WORLD` — room
size, doorways, pillars, capsule radius —, `WEATHER` names, `PIT_RULES`
tier radii, ranged reach, eye and hip heights, mob heights,
`CONTENT_PACKS`, `GATE_ROOM`). What TypeScript still mirrors is small and listed under
[Remaining client-side mirrors](#remaining-client-side-mirrors).

Requirements: Rust (stable) with the `wasm32-unknown-unknown` target
(`rustup target add wasm32-unknown-unknown`), Node ≥ 22.18 (runs `.ts`
test imports natively).

## Run

From the repository root with [renderer prerequisites](renderer/README.md#pin-and-setup),
the pinned celld and worker-build installed, run

```sh
docker compose up -d redis
REDIS_URL=redis://127.0.0.1:6379 examples/game/run.sh mobpit
```

The launcher builds the WebGPU renderer, generates the game client and
compiles the simulation to WebAssembly before starting celld, the services
and the [SvelteKit app](#sveltekit). The first build can take several minutes.
Once Vite is ready, sign in at [localhost:5573](http://localhost:5573/) with
a local username. Open `/pit` without flags to return to the saved room.
Local sign-in uses a development identity in place of OIDC.
For two players, use separate browser profiles. Use the same command and
URL for manual QA. The browser fixtures have their own isolated test worlds.

**Rendering and replay.** Run `examples/game/run.sh replay` and open
[the replay viewer](http://localhost:5173/mobpit/replay/) without a room connection.
Use `replay --build` to refresh the renderer after changes. The
[rendering guide](renderer/ports/render-pipeline.md) covers comparing builds,
profiling live frames and checking lighting, motion and room handoffs with
`examples/game/run.sh test-render`.

**Flying at Kestrel Sound** starts under **Player stats → Fly at Kestrel Sound**.
Walk to a pilot door and hold **F** or controller **Y** to climb in.
Switch to first person before you board to see the pilot work the latch
and climb in. Use **V** or **View** to switch cameras. Hold **C** or
**R3** to look back.

**W / S** or **RT / LT** controls throttle in the plane and lift in the
helicopter. Applying power starts a cold engine. **A / D** or **LB / RB**
controls yaw. Steer the stick with the **arrows**, **number pad**, left
mouse drag or **left stick**. Pull back to raise the nose.

Take the NX 42 down the runway. Pull back at **34 kt** and ease off
after liftoff. Above **74 kt** with power on, hold full back for a loop,
full sideways for a roll, or both for a barrel roll. Let go upside down
to stay inverted. The K-61 can roll or flip during a fast climb. Keep
collective up and allow room to recover.

For a short dusk flight, press **L** or **D-pad left** and follow the lights
from runway 09 to East Channel in the NX 42. For rain and a lighthouse
landing, sit in the K-61 and press **M** or **D-pad up** twice to select
Cape Light. For the long flight west, select **Coppercross** in the plane
or **Coppercross apron** in the helicopter. After landing, stop and hold
**F** or **Y** to climb out. Walk to the arrivals hall to enter the market.
See the [flight controls, cruise, landings and emergency procedures](renderer/README.md#kestrel-sound).

[Habitats](renderer/README.md#habitats) uses the same live world
with procedural vegetation, architecture, materials, atmosphere, fire and
water. The game uses the surveyed bed for movement
and collision. A flooded doorway connects the two lowered approaches.
Press **M** or tap the minimap to see the waterways in the world.
Point for a depth reading. Tap an opening or use **Passage** to inspect
the route and its banks for five metres either side of the room boundary.
Brown cuts mark exposed earth. Gold stripes mark ground you can walk
under. Tap either to see the east–west and north–south sections, including
headroom and roof thickness. A pinned section updates as players dig.
The [water guide](renderer/README.md#water-crossings-and-surface-interaction) covers
the shared geometry, handoff and headless checks.

The WebGPU view adds live storm tracking, seasonal ice, swimming and diving,
fire spread, harvesting and metalwork. **L** cycles local landmarks. **I**
opens the seed collection. Choose **Field guide** in the atlas for
[interactive routes](http://localhost:5173/guide/) or see the
[world guide](renderer/README.md#habitats) for controls and verification.

From the signed-in game, choose **Player stats → Visit Coppercross** or open
`/pit?city=1`. This opens the market in room `pit.20.-60` with your character.
You can also open the map with **M** and choose **Visit** next to
Coppercross. Choose **Entrance** on the city map to return. To travel on
foot or by road, choose **Track**. The compass points to the market, about 2.53 km
south-southeast of the entrance on the default seed.
Use **Player stats → Return to entrance** to get back to `pit.0.0`.
In [Coppercross](renderer/README.md#walking-coppercross), the world keeps
running while you explore furnished shops and climb the guild hall's six
upper floors. The minimap switches to a floor plan as you enter. The
buildings share their damage across players and room restores. Outside,
residents walk to the crossings in Vesper street clothes. Open **M** and
point at a parked ride. Press **F** beside a door to drive or join a
stopped car, then press **F** again at a stop to step out. **Shift + F**
pulls an occupant out. A yellow cab stops west of the market crossroads
and in the service lane behind the cottage. Stand by a door and press
**F** when it stops to ride to the next stop. The driver yields to
pedestrians and waits for closing doors. Vehicles can cross the sidewalk and continue
into the countryside. The [driving guide](renderer/README.md#driving-and-skating) covers all seven
rides and where to find them.

The page keeps `client.ts` for watches, handoffs and the input pacer. The
predicted step and the room meshes call `pit_step` / `pit_room` / `terrain`
inside the renderer. Proximity wake and the bow path still use the generated
pure module. See [the renderer guide](renderer/README.md) for details.

### Try the shared renderer without a game server

The [small scene](three_scene/src/gpu.rs) shows how to adopt individual
rendering features. After building the three-scene Wasm, start Vite in the
client with `GAME_CODEGEN=external npm run dev`. Open the
[basic camera](http://localhost:5173/three-scene/) or the
[upscaled photograph](http://localhost:5173/three-scene/?quality=high&temporal=upscale).
Drag to orbit. The sphere uses object motion while the walls use camera
motion. The [rendering guide](../../distributed_game_three/frame.md)
explains the stage graph, budgets and lifetime of the two histories.

### Street combat

Start the signed-in game as described in [Run](#run), then choose
**Player stats → Visit Coppercross** or visit Coppercross on the world map.
For direct entry, open [/pit?fight=street](http://localhost:5573/pit?fight=street).
The optional `examples/game/run.sh street` and older `examples/game/run.sh sparring`
shortcuts start that same signed-in game and print the direct entry link.
For guest development against the Vite client and a running game server,
use [/mobpit/?fight=street](http://localhost:5173/mobpit/?fight=street).

Exploration opens just behind your shoulder at the closest zoom. The
street stays in focus when you zoom out and back in. The camera nudges
more on a slam than a jab and follows a takedown toward the ground.
For a wider view, press **B** and choose
**Play & sound → Camera**.

To hear a fight, enable **Sound** in that panel and press **Esc**.
Try headphones and circle a pedestrian between strikes. Breaths, hits and
landings come from the [moving characters](renderer/ports/sound.md#street-fights).
Turning the camera changes the direction you hear them from.

Walk up to a pedestrian. Point the movement stick toward them or face
them with the camera. Tap **J** to strike or **L** to grab. To keep
someone in view, tap **Tab** within 5 m. Focus lets you circle them with
**A / D** and back away with **S**. It never starts a fight. People keep
walking, cars keep moving, and the camera stays under your control.

For a first throw, tap **L**, then hold **W** and tap **K**. You can
queue that choice while closing the distance. Tap **L** as the slam
lands to mount, then **J** to punch. On an Xbox controller the same
sequence is **B**, **↑ + A**, **B**, **X**.

To leave after a throw, hold a direction as they land. Your character
steps out of the follow-through and releases focus on the fallen person.
From top control, move to push off and get to your feet. Stay still to
keep the mount option after a slam or reap. Someone you've hit can
pursue you once they're back up, even if you focus on another person.
During a pedestrian's windup you can sidestep their punch or grab.

With focus off, turn toward another person within 2.5 m as your punch
or standing throw lands and tap **J** or **K**. Three light taps chain
a jab, cross and hook on the same person. If you tapped early while
closing in, move during the cross to skip the hook. Tap **Tab** to keep
attacking a specific person.
Tap **E** or **RB** to dodge out of a reach or let go before the throw.
After a combo, watch for the pedestrian to cover up. Grab through
their guard or take a step back to let them swing and miss.

For two people in reach, grab the first and tap **]** during the grip.
The **Next** arrow marks your new focus. Tap **L** again to whip the person
in your hands, then tap **J** to strike the second person. On a controller,
hold **LT** and flick the right stick to switch, then press **B**, **X**.

| Action | Keyboard | Standard pad (Xbox labels) |
|---|---|---|
| Move, look | WASD, mouse | Left stick, right stick |
| Focus or release | Tap Tab, Esc to release | Tap LT |
| Change focus | [ or ] | Hold LT and flick right stick |
| Strike, heavy, grab | J, K, L | X, RT + X, B |
| Running clothesline | Run toward someone without focus and tap J | Run toward someone without focus and tap X |
| Body shot, push kick, double-leg | Shift + J, Shift + K, Shift + L | RT + Y, RT + RB, RT + B |
| Knee or shoulder throw from a grip | J or K | X or A |
| Hip toss or slam from a grip | W + J or W + K | ↑ + X or ↑ + A |
| Double-leg or outer reap from a grip | S + J or S + K | ↓ + X or ↓ + A |
| Turn a hip toss to the left or right | A + J or D + J | ← + X or → + X |
| Reap left or slam right | A + K or D + K | ← + A or → + A |
| Cancel your reach or let go of a grip | E | RB |
| Irish whip from a grip | Tap L again, optionally with a direction | Tap B again, optionally with a direction |
| Takedown from a grip | Shift + J or Shift + K | RT + X or RT + A |
| Mount after a body slam or outer reap | Tap L on landing | Tap B on landing |
| Ground punch or let up from the top | J or L | X or B |
| Break their grip or bridge from below | L when prompted | B when prompted |
| Reverse, dodge | Tap U, hold U or press E to dodge | Tap Y, hold Y or press RB to dodge |

Tap **J** for each link of a jab, cross and hook. You can queue
the next strike during the windup or at impact. Each strike needs
a fresh tap. Feint a heavy early with **U** or **E**. Time a reversal
to the incoming strike. The prompts change during grips, throws and
ground control. The move buttons also accept touch. Repeated throws
become easier for a pedestrian to reverse.

**No room to throw** means a wall, vehicle or another player blocks
the lift or landing. If the grip is still safe, you have the rest of
its original time to choose another move. Release the direction and
tap **J / X** for a knee, or tap **L / B** for an Irish whip.

For a directional whip, point the stick or hold a movement key relative
to the camera and tap grab again. In the open, the pedestrian runs about
six metres and trips. Cars and walls shorten the run. You can move as
soon as you let go. Try changing focus to someone else while they recover.

For a clothesline, release focus and run straight at someone. Tap strike
one or two strides away. Keep holding forward to run past as they fall.
Someone coming toward you falls backward. Catch someone from behind and
they fall forward onto their hands. You need clear space beside them.
In a tight spot you get a jab instead.

Street combat is unarmed and targets pedestrians. Other players can see
the fight. The room applies damage to your character and to the same
person you approached. A knocked-out pedestrian recovers and returns
to their route. They give no XP, loot or wave kills. Get away from
pursuers to end the chase. Regular [free melee](renderer/README.md#melee-combat)
and arena waves keep their own controls. For repeatable drills, armed
practice or two players on one device, use Open Mat.

### Open Mat practice

[Open Mat](http://localhost:5173/mobpit/sparring/) runs a local practice
bout in the WebGPU client. After building the renderer, run `npm run dev`
from the client directory. No game services are needed for this page.
Hold **J** to box, or press **L** and wait for the clinch before pressing
**K** for a shoulder throw. The [practice guide](renderer/README.md#open-mat)
covers the other controls, demonstrations and two-player setup.

### Sharing Coppercross

The original city code and procedural assets in this example use the
[MIT license](renderer/LICENSE). Start with the [building and street
plan](server/sim/src/mobpit/city.rs) and [vehicle simulation](server/sim/src/mobpit/street.rs).
They share the same seed, geometry and damage state with the browser.
The [room interactions](server/rooms/src/zone/traffic.rs), [architecture](renderer/src/architecture/city.rs),
[vehicle meshes](renderer/src/traffic.rs), [WebGPU effects](renderer/src/render/traffic.rs),
[road sound synthesis](renderer/audio/src/road.rs) and Coppercross browser tests are
part of that work. No purchased city models or vehicle recordings are required.

Keep the [renderer and material credits](renderer/README.md#pin-and-setup),
[world shader notices](../../distributed_game_world/THIRD_PARTY_NOTICES.md),
[Vesper motion attribution](renderer/vesper/THIRD_PARTY_LICENSES.md)
and the [animaJS wildlife notices](renderer/fauna/README.md) with the demo.
The city license covers the new city work only. The existing
[JavaScript SDK](../../js/README.md) is still marked UNLICENSED.

### First-person firearms

Choose **Firearms** to visit the 100 m range or Fathom Yard.
Complete character creation if prompted. Click the scene to
capture the mouse and enable sound. Drag to look if capture is unavailable.

| While armed | Action |
|---|---|
| **1** · **2** · **3** · **4** · **5** | DW-C7 Carbine, DW Fathom, DW Breakwater, DW-9 Striker, Prism Lance |
| Mouse buttons · **R** | Fire, aim down sights, reload. The Lance vents heat. |
| Hold **Tab** | Open the [weapon wheel](#weapon-wheel), with the DW-84 Longshore rocket launcher |
| **G** · wheel · **H** or **6** | Quick swap, cycle the rack, holster and restore exploration controls |
| **WASD** · **Space** · **Shift** | Move, jump, sprint or steady a scoped shot |
| **C** · **Q** / **E** · **M** | Crouch, hold for prone or slide from a sprint. Lean left or right. Hold M by cover to brace. |
| **V** or middle button | Strike up close, or toggle a brace while aiming near cover |
| **B** · **K** | Hold and release to throw. Aim for a short toss. K switches between the selected grenade and smoke. |
| **T** · **L** · **I** | Inspect, open Loadout and Travel, adjust controls and effects volume |

Choose a gun in **Loadout** and drag its preview or use the arrow keys to
rotate it. Zoom with the wheel, a pinch or **+** / **−**. Hold **Shift**
while dragging or pressing the arrows to pan. Double-click or press **Home**
to reset. **Shuffle** generates a build. Record its seed to reproduce it.
Choose a finish and up to three compatible fittings. The three grenade
pockets can carry up to two smoke canisters. Changes to a partially spent
pouch take effect on refill. **Test sound** auditions the fitted gun locally
without spending a round. **Controls** has a walkthrough, controller
bindings, aim assistance, reticle, flash reduction, motion and scope options.

In the field, fragmentation and sticky grenades cut into loose soil after the
room resolves damage against cover. Smoke leaves the ground intact. The
range and yard keep fixed floors for repeatable practice. Holster with **H**
to use the field's **Z** charge, or take a charge from the wheel.

With a standard gamepad, press **View** / **Share** for Loadout. Use the
bumpers to switch tabs, the D-pad to move between controls, **A** to
select, **X** to audition and **B** to return. In the preview, rotate with
the right stick, pan with the left, zoom with the triggers and click the
right stick to reset. In play, tap the right bumper to change grenades or
hold it to throw. Press D-pad down for the **J** action or hold the right
bumper and press down to start Warden practice.

#### Weapon wheel

Hold **LB** (**L1**) or **Tab**, armed or not. Point with the right stick or the
mouse, and let go to take what lights up. D-pad left and right or the mouse
wheel go through a sector, and the arrow keys work without a mouse. Near a pedestrian,
tap **Tab** to focus or release. Hold it for 200 ms to open the wheel.
You can keep walking while you choose. The camera holds still and you
must release the trigger before firing again.

| Sector, clockwise from the top | In it |
|---|---|
| Rifle · Precision · Shotgun | DW-C7 Carbine, DW Fathom, DW Breakwater |
| Heavy | DW-84 Longshore rocket launcher |
| Unarmed | Hands and blade |
| Sidearm · Beam | DW-9 Striker, Prism Lance |
| Charges and thrown | Small, demolition and tunnel charge, grenades, smoke |

With a charge in hand, each click or pull of **RT** sets one off. During
a match the wheel offers your kit. In the range and the yard **Tab** shows the
scores, and only **LB** (**L1**) opens the wheel.

**Sprint.** Click the left stick (**L3**) to run until the stick is back in the
middle. On the keyboard tap **W** twice and hold it, or hold **Shift** with a
firearm in hand. Nobody sprints in deep water, or while they aim, guard or crouch.

**Rocket launcher.** The Longshore holds one rocket and takes three seconds to
load the next of 19. A rocket flies at 90 m/s, falls like any other round and
crosses into the next rooms. It has four times the strength of the small charge,
and a demolition charge has 40. That opens a wall of bricks or concrete and clears
the glass around it, but a temple or a castle only loses a few stones. It hurts
and throws everybody within five metres, you too. The numbers are in
[blast.rs](server/rooms/src/zone/blast.rs).

Under **Travel**, the range has moving and stationary steel at 10, 25, 50
and 100 m and a recoil board to the left. **J** replenishes ammunition and
**Y** resets your score. At the yard, press **J** for a duel, **N** for
teams, **U** for free-for-all or **Shift + J** for private Warden practice.
**Y** changes the Warden's tier. The orange training robot raises its
carbine and its visor turns red before it fires. A blue visor and a double
chirp signal a reload. Break sight behind cover or smoke, then move quietly.
The Warden can hear shots and reloads within 30 m.
Solo first-person practice uses no character files. Holster, open the
wardrobe or play with another person to load the fitted characters.

Select your primary, sidearm and grenades in **Loadout** before the first
countdown ends. Each player match locks those weapons and fittings until
the results. The room draws the primary at each round start. Use **G** or
the wheel to switch between the pair. The range and Warden keep the full
rack available.

Hold **Tab** for standings, damage and
accuracy. A match is first to three rounds. Press **J** during play to
concede or at the results screen to request a rematch. Choose **Mob Pit**
under Travel to return to your last field room.

See the [firearms port](renderer/ports/firearms.md) for generation, sound,
multiplayer behavior, provenance and checks.

### Signed-in rendering

The server selects your starting room and issues admission tickets. Press
**B** for world controls, **M** for the map and **U** for equipment. Graphics
start on Auto each visit. WebGPU failure stops play and shows a reload message.

**WebGPU room streaming.** Run `examples/game/run.sh test-streaming`
from the repository root with the [renderer prerequisites](renderer/README.md)
and Playwright Chromium installed. The command builds this checkout's JS SDK,
server, cells, generated game client and renderer. For an existing Chromium
installation, set `MOBPIT_CHROMIUM` to the browser executable. After setup, rerun the browser tests from the repository root.

```sh
cd examples/game/client
export CELLD_BIN="$(../../../scripts/celld.sh check)"
export GAME_DEMOS_BIN="$PWD/../server/target/debug/game-demos"
export CELLD_ESBUILD="$PWD/node_modules/.bin/esbuild"
npm run test:streaming
```

Keep these exports for the other browser commands below.
Rebuild the SDK after SDK edits. Both commands use temporary rooms and guests.
The game smoke suite builds the same three-rs-wasm renderer before running
`npm run test:arrival`. The tests require WebGPU throughout the twelve doorway
crossings and first playable frame checks. Linux CI uses Chromium's SwiftShader.
Set `MOBPIT_WEBGPU_SWIFTSHADER=1` to request it locally.

`window.mobpit.pit.arrival.snapshot()` records authority,
player, controls and scene readiness for the current attempt. A completed
render with all four gates ready sets `firstPlayableMs`.

**The celld dev state only grows.** `celld dev` keeps every write
(`MOBPIT_DATA_DIR/celld/.celld/dev`; epoch GC, `CELLD_LTX_RETENTION_SECS`,
stalls rooms by ~20 % of their ticks while it deletes, so it stays off).
A room writes its snapshot every minute and when a player leaves, and its
crash watchdog alarm about every 3 minutes, but facts, the outbox queue
and rooms waking and sleeping around players add up: ~5k stored objects
per played room-hour. Past a few hundred cells, restarts get slow: a
crashed `celld dev` (run.sh stops it with SIGKILL) recovers every cell
before rooms answer (~2 min at ~730 cells). On a few-day state with
rebalancing on (~560 cells, 91k objects), rooms dropped 166 ticks per 30 s.
`run.sh` launches it with `CELLD_REBALANCE_INTERVAL_MS=0` (one node) and
warns at start past 500 cells or 100 MB (a 255-cell, 216 MB state, 2.5
hours of play at 5 s snapshots, never became ready after a restart) (`CELLD_STATE_WARN_CELLS`,
`CELLD_STATE_WARN_MB`) with the reset command (deleting `.celld/dev` drops
the rooms, players and progress on celld). The debug overlay (rooms panel;
on by default, **O** toggles) shows the room's dropped ticks over the last ~30 s, red
when it degrades. `MOBPIT_SOAK=1 node --test
client/tests/mobpit-soak-headless.test.mjs` ages a state and checks rooms
still keep their pace (`MOBPIT_SOAK_FLEET=3` on a local fleet). The test
also walks across three consecutive doors with proximity wake disabled.
It logs time to Welcome, time to first Delta and input replay counts, then
checks the player's replicated position inside each destination.
Set `MOBPIT_SOAK_CROSSINGS=6` to walk back through the same doors.
The soak creates its own temporary project and leaves existing saves alone.

The zone lease, zone snapshot and borough read models are snapshot
projections (`source: aggregate_snapshot`). A data directory an earlier build
wrote, when they were stream-ordered, holds rows without a source version:
the first event that touches one stops its projector with a recorded
`modeled_apply` failure and leaves the row as it was (never overwritten out
of order). Reset such a state before running this build: delete
`MOBPIT_DATA_DIR` (default `.data/mobpit`, and `.data/mobpit-sveltekit` for
`run.sh mobpit`), which drops the rooms, players and progress with the
read models.

Network panel (Mob Pit's HUD): **P** toggles client prediction (off = your
capsule is drawn like everyone else's, one RTT + the interpolation delay
behind your keys), **G** the wireframe ghost at the room's latest
authoritative position; the readout shows pending inputs, the last acked
input and corrections. The NetSim sliders set the simulated one-way latency
(applied in both directions), jitter and loss (a TCP-like retransmit delay)
for **every room on celld**: `/dev/netsim` writes the cells worker's dev
settings object (`zone-dev/netsim`), every room object reads it within a
second and delays its sockets' frames and inputs (`distributed_game::netsim`,
`ZONE_DEV_SETTINGS=1`). The dashed ring is your interest radius
(`hello.viewRadius`, 24 m): mobs and players outside it are not replicated.

**Bow and first person** (Mob Pit, from the Shooting Gallery): **R** or a
click looses an arrow, **V** toggles first person (click to capture the
mouse; you face where you look and arrows leave from the eye with the
look's pitch — in third person they fly level at the hip along the
camera's heading), **C** toggles lag compensation per shot. The page
predicts the hit by ray-testing the mobs *as rendered* (a yellow marker);
the room resolves the arrow with `ctx.rewind()` at the shooter's view time
(`client_tick` minus the interpolation delay the input carries, clamped to
`MAX_REWIND_MS` = 600 ms; the mobs' hit capsules are recorded every tick)
and answers with a verdict: the marker turns green (hit) or red (miss).
Obstacles stop arrows; a jump raises the eye. The input frame carries the
aim (yaw, pitch), the shot id and the view delay (`PitInput`, 11–14
bytes). The SvelteKit page aims with the mouse (top-down), and its "first
person" turns the canvas with the aim under pointer lock.

**Live content updates** are exercised in the isolated browser tests. The test
client rolls a content pack (`mobpit_rooms::content_packs`: Classic,
Frostfall — mobs 30 % slower, 20 % tougher, icy —, Emberfall — 25 %
faster, brittle, glowing) out to **every live room**:

- `POST /dev/mobpit/rollout` (admin secret) starts the rollout on the
  world's `content-rollout/world` cell
  (`distributed_game::world::content_rollout`) for the services' admin
  session — the body names a known pack, never a principal.
- The cell drives itself on its own schedule: `freezing` → (`freezeMs`,
  default 3 s) `applied` → (3 s) `running`; each phase is an outward
  event. Every room object follows it (`ZONE_CONTENT_ROLLOUT=world`: read
  on wake and every second while it ticks): it freezes (the SYSTEM overlay
  with the change notes; inputs are held by the SDK), switches to the pack
  (`ZoneHost::set_content_version` → `on_content_version_changed`) and
  resumes (`Resume` with the version). Facts from then on carry the new
  version in their stamp. A room that slept through it catches up on wake
  (a Hello on another version waits for the read, so a doorway admits on
  the live version).
- The page patches live (`setContentVersion`, which tells the room —
  protocol `Content`); an old client keeps its pack and is stale
  (`StalePolicy::SafeRoom { roam: false }`): every doorway but the
  entrance's stays closed to it (a `stale` notice), and the entrance
  (`Zone::is_gate`) reloads it (`Kick(RELOAD)` → `reloadContent` → back
  with the new version and the same body). A fresh join on old content is
  told to reload. `hard` reloads stale clients at once instead.

## Measuring WebGPU gameplay

Press **O** to see the performance readout. The browser keeps a local five-second
window of gameplay and clears it when the tab is hidden. In the console,
`window.mobpit.performance()` returns a snapshot without enabling the meter.

- FPS and frame intervals measure submitted frames. A stall is a gap of at
  least 50 ms. Deferred callbacks are render attempts skipped while the GPU
  queue was full. The browser can also miss a refresh without a callback.
- CPU spans the start of the game callback through submission. Queue time
  spans submission through the existing WebGPU completion callback, which
  includes browser scheduling. Times show the 95th percentile.
- RTT and jitter sample the room clock. Pending inputs include commands in
  transit. Queued inputs estimate the backlog beyond transit time. The
  correction count includes all reconciliations with changes. Distance is
  the largest horizontal correction in metres.

Habitats normally use wide and close-up sun shadows. Under sustained GPU
pressure the renderer keeps just the wide pass at the lowest pixel budget.
Close-up shadows return after the budget recovers to its starting level.
Software adapters start with the wide pass. To compare the same view, add
`shadows=full` or `shadows=wide` to the query string. From `examples/game/client`
run `npm run perf:metal` on a Mac after building the renderer. Set
`MOBPIT_SHADOWS=full` or `MOBPIT_SHADOWS=wide` for fixed shadow settings.
The benchmark records draw and triangle counts after the timing run.

## Hops local (Kubernetes)

Mob Pit also runs in the machine's Hops cluster (OrbStack k3s, context
`orbstack`; kind-hops until 2026-11-05), through the same
gateway, at a portless HTTPS address per checkout:
`https://<checkout>.gitkb.localhost/mobpit/` (this checkout:
`https://distributed-mobpit-world.gitkb.localhost/mobpit/`).

```sh
hops local env discover .            # from the repo root
hops local env enable mobpit-system  # once per machine: the celld fleet
hops local env enable distributed-mobpit-world
```

- **`mobpit-system`** (`.gitops/local/mobpit-system.yaml`, manifests in
  `.gitops/mobpit-system/`): a `CelldStack` (celld-stack, RustFS) in
  namespace `mobpit-celld`; its celld pods carry Istio sidecars. Shared by
  every Mob Pit Environment; the last one to deploy its worker owns it.
- **The Environment** (`.gitops/local/mobpit.yaml`, chart
  `.gitops/local/`): its setup (`scripts/hops/mobpit-setup.sh`) runs
  `./run.sh build` on the host (JS SDK, WebAssembly, cells worker) and makes
  the Environment's secrets. The pod (sidecar too) runs the services +
  gateway (`cargo run` from the mounted checkout; target dir on a PVC) and
  Vite (`/` through the gateway). A deployer `celld deploy`s the worker
  whenever `cells/build` changes, with this Environment's secrets and relay
  URL.
- Outbox relay: celld → `http://mobpit.<ns>.svc.cluster.local:2567`, mTLS
  between the sidecars (not ambient: kind-hops' Dory kernel has no IPv6
  policy routing, which istio-cni's ambient redirection needs). The worker opts in with `CELLD_QUEUE_RELAY_MESH=1`
  (`CelldQueueHttpPublisher::new_mesh`: HTTP only to `*.svc` hosts);
  without it the relay must be HTTPS.
- Traffic: browser → Dory (TLS) → Istio Gateway `platform` → HTTPRoute
  `<checkout>.gitkb.localhost` → gateway → `/zones/{room}` to celld,
  `/dev` to the services, `/` to Vite.

The cluster overlay (`.gitops/local/cluster/`) pins the celld-stack
package; the first boot compiles the services in the pod (minutes).

## Preview environments (pull requests)

Label a pull request **`preview:mobpit`** and it gets its own running Mob
Pit on the cluster, so a branch can be looked at without starting it on your
machine:

```
https://mobpit-pr-<number>.distributed.ops.com.ai/mobpit/
```

The page asks you to sign in with your platform account
(`auth.ops.com.ai`) once; after that every preview opens. The workflow
comments the link on the pull request when the image of a commit is
published. A new commit updates the preview, and the previous commit keeps
running until the new one answers. Removing the label or closing the pull
request removes the preview and its namespace.

The preview runs the WebGPU client behind platform sign-in with an isolated
guest gateway and one celld node. Rooms, players and progress live in the pod and start empty on every commit.

How it is put together:

- **Image** (`.github/workflows/preview-mobpit.yaml`). On the label and on
  every later commit the workflow builds `deploy/preview/Dockerfile`,
  starts the container once (the page, the gateway, a player joining a
  room) and only then pushes
  `ghcr.io/hops-ops/mobpit-preview:sha-<head commit>`. An image that does
  not start is a failed check, and the previous commit keeps running. What
  is built is the pull request merged with its base, so a branch behind
  main still gets main's recipe and workflow; a branch stacked on another
  needs them somewhere in its stack. The build uses the checkout's own
  steps (`scripts/celld.sh install`, `./run.sh build`, `renderer/build.sh`)
  and takes a full compile, about 15 minutes. Only branches of this
  repository are built.
- **Deploy**, by GitOps. Argo CD's ApplicationSet `mobpit-previews` (in
  `hops-ops/distributed-prod-env`) lists the pull requests that carry the
  label and installs `.gitops/preview` from main for each, into the
  namespace `mobpit-pr-<number>`, with that commit's image. Nothing is
  committed per pull request.
- **Sign-in**. No preview host is routed to its pod. Each one routes to a
  small router in the namespace `mobpit-preview` (nginx and oauth2-proxy,
  in `distributed-prod-env`), which lets signed-in callers through to
  `mobpit.mobpit-pr-<number>`.
- **Fences**. A preview runs a pull request's code on the production
  cluster. Its pod has no service account token, no secret and no volume
  but its own scratch space, runs as an ordinary user, and is limited to 2
  CPUs and 4 GiB. The chart's NetworkPolicy allows it to be reached only
  from the router and to reach nothing but DNS; that policy has an effect
  only where the cluster enforces NetworkPolicies.

To check a change to `deploy/preview/` or the workflow, label its pull
request: the image is built and started from that branch.

## SvelteKit

```sh
docker compose up -d redis         # at the repo root: the leaderboard is the Redis board
REDIS_URL=redis://127.0.0.1:6379 examples/game/run.sh mobpit
# → http://localhost:5573/ — sign in with any username
```

`sveltekit/` is Mob Pit as a SvelteKit app over its rooms on celld
(gameplay) and `mobpit-service` (the business-side read models). The
script starts `celld dev` with the rooms and cells (`cells/`; state in
`.data/mobpit-sveltekit/celld`), then `game-demos mobpit`
(the services, no `--dev`) on `GAME_DEMOS_PORT` (default 2967 here; data in
`.data/mobpit-sveltekit`) with the rooms' ticket secret, `--redis-url
"$REDIS_URL"` (its kill boards) and `--projection-bus sqlite:…/bus.db`
(celld's outbox Queue relays the cells' domain events to it; the board
change notices go there too), then runs `distributed dev server/`: the
application lifecycle generates the `$distributed` GraphQL client, starts
`mobpit-service` on `MOBPIT_SERVICE_PORT` (default `GAME_DEMOS_PORT + 2`)
and `vite dev` on `SVELTEKIT_PORT` (default 5573). What each piece replaces:

- **Sign-in and tickets.** `src/auth.ts` is Auth.js, the session mechanism
  of the framework's SvelteKit apps (`tests/e2e-ui`): with `OIDC_ISSUER`
  set it offers OIDC. With the API signing key configured, guests can also
  choose a display name. Auth.js assigns a random subject per new guest.
  The encrypted session cookie resumes the character. Signing out or losing
  that cookie loses guest access. No Zitadel account is created. For local play, `GAME_DEV_AUTH=1` enables a **dev-only**
  username sign-in (`dev-<username>` principal, same encrypted session
  cookie, nothing external). The welcome page starts downloading the world
  renderer, simulation and character bundle together. Its MB counts measure
  decoded file bytes. The game reuses these files on entry. A saved character
  skips creation and resumes its room.

  `src/lib/server/game.ts` is the whole ticket
  path: `createGameTicketHandler({ secret, getSession: (e) =>
  e.locals.auth(), zone })`, exported as `POST` from
  `routes/api/game/ticket/+server.ts`. The principal comes from the session,
  the room from the server: on a page load the room the player was last
  in (its presence cell on celld, read with `CELLD_URL` /
  `DISTRIBUTED_INTERNAL_SECRET`), else the entrance `pit.0.0`; or the room
  a client rejoins (after a room restart closed its socket); moving
  through doorways needs no ticket from here (the room signs a transfer
  ticket). A body naming a principal is refused (400), something that is
  not a room gets 409, another origin 403, no session 401. The page's
  `load` uses `tickets.resolve(event)`. There is no `/dev/ticket` call and
  no guest token.
- **Deployment updates.** The sealed SvelteKit build uses Distributed's
  program feed and the deployment's increasing `DISTRIBUTED_PROGRAM_SEQUENCE`.
  The welcome page updates automatically and restores an anonymous name
  draft. Signing in defers updates. In the pit, **Update & rejoin** lets
  players finish a fight or save their character first. The framework
  verifies the new files before reloading the same URL. A failed download
  offers a retry. The session and saved room determine where play resumes.
  A single server restarting can still briefly interrupt connections.

- **Code generation.** `distributed.config.js` lists both surfaces.
  `games`: the Mob Pit zone surface; the Vite plugin runs `game-manifest`,
  `game-client` and `game-wasm` on start and on Rust changes (`server/src`,
  `server/sim`; a failing Rust build is reported in the overlay and the dev
  server keeps running), `src/lib/generated/mobpit/` (TypeScript and `wasm/`) is a build output,
  gitignored like the GraphQL client; `npm run check` generates it before
  `svelte-check`. `clients` (from `distributed.clients.json`): the `mobpit`
  application surface of `mobpit_service`; `distributed build|dev server/`
  generates it from `src/lib/pit/*.graphql` into the lifecycle's generation
  store (never checked in), which is why the UI runs under the lifecycle
  instead of plain `vite` (`server/Cargo.toml` points
  `[workspace.metadata.distributed.ui]` at `../sveltekit`).
- **HUD.** `routes/pit/+page.svelte` calls `useGame(() =>
  createMobpitClient({ url, ticket: gameTicketSource() }), { zone, events:
  EVENTS })` and renders `status`, `zone`, `rttMs`, `predictionReady`,
  `error`, `events('kill')` and `events('saved')` as Svelte markup.
  `src/lib/pit/loop.ts` is the canvas render and input loop (one input per
  tick via `InputPacer`), plain TypeScript started from an `$effect`; Svelte
  never sees per-frame state. **Auto-hunt** steers to the nearest mob (used
  by the headless test). Kills show as "saving" until their `saved` event.
- **Settled read model (business side).** The *Settled* panel is two
  generated GraphQL islands, both `@load @live`:
  `src/lib/pit/MyStats.graphql` (my `player_stats` row; `$playerId` is bound
  by `MyStats.graphql.bindings.js` to `sessionClaim('user', 'id')`, so the
  value is the verified session's id for SSR and in the browser, never a URL
  or form value) and `src/lib/pit/Leaderboard.graphql` (display names from
  `player_stats`). The root layout's `createDistributedSvelteKitServer` runs
  them during SSR, the page hydrates without refetching, and the
  `graphql-transport-ws` subscription pushes every later settlement — to
  every signed-in player.
- **Leaderboard (Redis, through GraphQL).** The ranking is the zone
  server's Redis XP board, served by `mobpit-service` as GraphQL board roots
  (`xpLeaderboard`, `xpLeaderboardAround`, `xpMyRank` and the `kills…`
  twins; `leaderboard_surfaces()`), and generated into `$distributed` as
  `XpLeaderboardLeaderboard` & co. (`leaderboards.ts`). The page `load`
  (`routes/pit/+page.server.ts`) runs it once with
  `loadDistributedLeaderboard` for SSR; `Leaderboard.svelte` follows it with
  `useDistributedLeaderboard` (`@hops-ops/distributed/sveltekit`), which
  subscribes to the `@live` document over the client's WebSocket. Pushes
  cross processes on the bus: the zone server's `LeaderboardProjector`
  publishes `distributed.leaderboard.changed` for each changed board
  (`LeaderboardChangePublisher`), and `mobpit-service` subscribes with
  `distributed_leaderboard::change_handlers` (`spawn_board_notices`).
  Both processes use `REDIS_URL` and the same key prefix
  (`MOBPIT_REDIS_PREFIX`, default `mobpit`).
  The rows come from the cells (see *Mob Pit*, step 5).
- **Rooms.** `src/lib/pit/Rooms.graphql` (`zone_activities`, `@load
  @live`) is the minimap: every room's status (active, dormant, asleep,
  never ran) live as rooms wake, empty and sleep, with toasts when a room
  goes to sleep or wakes from its snapshot. The debug overlay polls the
  current room object's `GET /zones/{room}/info` (node, isolate,
  activation). `GAME_ZONES_URL` lists celld's entry points (comma
  separated for a local fleet); the page rotates over them per connection —
  entry points, not placement: celld forwards each socket to the room's
  node.
- **API identity.** `mobpit-service` trusts no identity header
  (`IdentityConfig::OidcBearer`). Auth.js's `session` callback puts a Bearer
  in `session.accessToken`: an ES256 JWT this server signs for the session's
  verified `sub` (15 min, `src/lib/server/api-token.ts`;
  `MOBPIT_API_SIGNING_JWK`), or, with OIDC and no signing key, the
  provider's access token. `run.sh` and the smoke test generate a key pair per
  run and give the service only the public JWKS (`MOBPIT_API_JWKS`). The
  browser calls the service directly (`MOBPIT_PUBLIC_GRAPHQL_URL`, CORS for
  `MOBPIT_UI_ORIGINS`, no cookies).

`./run.sh smoke` generates the game client (and checks the generation is
deterministic), then `distributed build server/` (the
GraphQL client, `svelte-check`, `vite build` with the game codegen and WASM)
and `tests/pit.test.mjs`: the production build (`node build`) against the
rooms on a 3-node celld fleet (docker compose + RustFS; a single `celld
dev` when docker or the aws CLI is missing), the services and
`mobpit-service` (on the Redis in `REDIS_URL`, with a per-run key prefix)
in headless Chromium — sign-in, ticket rejection paths, an
unauthenticated GraphQL request refused, join, keyboard movement, auto-hunt
until a kill settles, the killer's stats and a second signed-in player's
leaderboard updating live without a reload, both players walking through
doorways (one into a room on another node, by the overlay), the room they
left asleep on the minimap and restored on return, another kill settled
live, the server-rendered numbers after a reload, navigation away, no page
errors.

## Architecture

The SvelteKit session issues a ticket for the saved room. The WebGPU
client connects to the room on celld. The room runs the authoritative
simulation and writes facts to its outbox. The relay delivers events
to the read models and Redis boards, which the app reads over GraphQL.

Prediction is exact because (1) every input is one command frame of exactly
one tick (sent by the SDK's `InputPacer`), consumed one per tick with a small
credit bank (`distributed_game::InputCredits`, a room's `MAX_CREDITS`), (2) the
client runs the server's own Rust step compiled to WebAssembly, over a
binary ABI that keeps every binary32 bit, and the step uses only operations
that round identically on every target (`+ - * /`, `sqrt`, comparisons; no
trig), and (3) the server snaps its state to the wire quantization after
each step, so the client rebases on exactly what the server holds.
`client/tests/prediction-wasm.test.mjs` replays the native traces of
`game-demos predict-trace` (recorded input streams per step function, and
recorded arguments per pure function) through every surface's module and
requires byte-identical states and results; it also times prediction
(≈ 1–3 µs per step, ≈ 10–30 µs for a reconciliation replaying 10 inputs)
and room generation.

## Remaining client-side mirrors

What the TypeScript still restates, and why it stays:

- **Zone id formats and defaults** — `pit.<x>.<y>` (`parseRoom` /
  `roomZone` in `mobpit/client.ts`) and each page's default zone
  (`pit.0.0`). They are addressing, needed synchronously before
  any module loads; a mismatch fails loudly (the server rejects the zone).
- **Dev / admin HTTP JSON shapes** — `RoomStatus`, `TiersAround`,
  `ContentInfo`, `BoardPosition`: debugging routes outside the game surface.
- **The predicted arrow hit** (`rayCapsule` over rendered mobs) — cosmetic
  feedback; the room's rewound `HitQuery` decides. It could become a
  `#[game_pure]` over the rendered mobs.
- **Presentation** — colors, tier display names, camera and HUD constants:
  client-only by nature.

## Layout

```
examples/game/
  run.sh                     one-command dev + smoke runner
  cells/                     crate `game-demo-cells` (own workspace, wasm32, worker-build): Mob
                             Pit's rooms (`PitRoom`, one Durable Object per room) and the demos'
                             celld cells — Crawler + presence + zone activity + dev settings
                             (`ZoneDevObject`: the rooms' NetSim) + hood / borough / city tiers
                             + the world's content rollout (`ContentRolloutObject`), and the
                             `game-demo-outbox` Queue consumer (relay + the tier saga)
  server/                    Rust crate `game_demos`, its own cargo workspace (with sim/,
                             crawler/, rooms/, service/); also the `distributed build|dev` project
    crawler/                 crate `mobpit_crawler`: Crawler aggregate, RecordKill (XP rules),
                             `CrawlerState` domain event (shared by the zone and the service)
    tiers/                   crate `mobpit_tiers`: Hood / Borough / City aggregates, the boss
                             fact, the saga steps (tests/tiers.rs on the reference host)
    rooms/                   crate `mobpit_rooms` (wasm32-portable): the Mob Pit room zone
                             (combat, doorways, hibernation) and its `CelldZone` hooks
    service/                 crate `mobpit_service` (bin `mobpit-service`): player_stats and
                             zone_activities read models, projectors from the bus, the Redis
                             boards as GraphQL board roots (@live from bus notices), GraphQL
                             @live (Bearer only), tests/projection.rs (cells → bus → table →
                             live push, board push over bus notices, no mutations, 401)
    sim/                     crate `game_sim`: the `#[predict]` step (arena.rs planar movement,
                             mobpit.rs `pit_step` + `#[game_pure]` pit_room, doorways, obstacles),
                             grid.rs seeded noise, biomes and props); compiled natively for the
                             server and to wasm32 for the browser
    src/main.rs              `game-demos mobpit|leaderboard` (+ hidden `predict-trace`)
    src/predict_trace.rs     native traces of every step (recorded inputs) and pure function (arguments)
    src/common/              shared: CLI options, dev ticket wire types, guests;
                             celld.rs (CelldOptions: celld URL + internal secret),
                             relay.rs (authenticated /internal/celld-queue/relay → SqliteBus),
                             zone_status.rs (zone lease/snapshot/activity status read model)
    src/devcelld.rs          `celld dev` harness for tests (own project, port, process tree)
    src/mobpit/              Mob Pit services (the rooms run on celld): dev room tickets, relay,
                             crawler directory and room status projections, leaderboards
    tests/                   mobpit_smoke.rs (facts, rooms on celld, celld crash, boards, presence)
  sveltekit/                 SvelteKit app over the Mob Pit server + mobpit-service (see SvelteKit above)
    distributed.config.js    game surface (`games`) + GraphQL client (`clients`) for the Vite plugin
    distributed.clients.json the `$distributed` client of `mobpit_service` (lifecycle-generated)
    src/auth.ts              Auth.js (OIDC, or dev username sign-in with GAME_DEV_AUTH=1)
                             + the session-bound API Bearer
    src/lib/server/          game.ts (createGameTicketHandler), distributed.ts (SSR loader),
                             api-token.ts (ES256 Bearer for the session subject)
    src/lib/generated/mobpit generated by the Vite plugin (build output, gitignored)
    src/lib/pit/             loop.ts (canvas render + input loop, outside Svelte);
                             MyStats / Leaderboard .graphql islands (@load @live) + components
    src/routes/+layout.*     session + SSR seed, provideDistributed
    src/routes/pit/          load (zone) + page (useGame HUD, settled panel)
    tests/pit.test.mjs       headless Playwright against `node build` + game-demos + mobpit-service
  client/                    Vite + TypeScript + WebGPU (multi-page)
    index.html, mobpit/index.html, leaderboard/index.html
    src/generated/mobpit/    generated by `run.sh gen` (do not edit): schema/input/events/client.ts,
                             predict.ts, pures.ts, constants.ts, surface.json,
                             wasm/mobpit.wasm (gitignored build output); also the leaderboard page's
    src/shared/              hud.ts, input.ts, scene.ts, dev-api.ts, latest.ts, style.css
    src/mobpit/              client.ts (headless + /dev/mobpit API), webgpu.ts, style.css
    src/leaderboard/         main.ts (DOM page over the observer connection), style.css
    tests/                   prediction-wasm (native ↔ WASM exact match of steps + pure functions, cost),
                             mobpit-headless, mobpit-network-headless (NetSim on celld rooms,
                             exact prediction, interest), mobpit-restarts-headless, leaderboard-headless,
                             mobpit-neighbours-headless (passive watchers), mobpit-wake-headless (proximity wake: doorway rooms in reach wake and release, corners never, toggle off), mobpit-ranged-headless (lag-compensated arrows), mobpit-events-headless, mobpit-content-headless (live content rollout),
                             mobpit-respawn-headless (a respawn is a cut), mobpit-doorway-bow-headless
                             (a bow fight, then doorways into a sleeping room: exact, no jump),
                             mobpit-bosses-headless (hood → borough → city) (+ helpers/demo-server.mjs,
                             helpers/mobpit.mjs, helpers/celld.mjs for
                             a per-test `celld dev`)
```

The server crate is excluded from the root workspace (`Cargo.toml`
`exclude`), depends on `../../../distributed_game` by path and keeps its own
`Cargo.lock`; the client depends on the SDK via `file:../../../js` (the built
`dist`).

## Mob Pit

Mob Pit is a near-infinite grid of **rooms**: room `(x, y)` is zone
`pit.<x>.<y>`, and **every room is a celld Durable Object** (the cells
worker declares `PitRoom` with `distributed_game::celld_zone_object!`; the
zone code is `server/rooms`, `mobpit_rooms`). celld decides where a room
runs — the node that first touched it, forwarded from any other node,
evicted when idle, moved when idle, recovered elsewhere if its node
crashes. The game never names a node; the debug overlay only *shows* the
one celld chose.

Controls: WASD / stick move (predicted by `pit_step`, the Rust step as
WASM), **Space** attack (120° cone, 2.2 m), **R** / click / RT fire the
laser, **Z** fire an impact charge,
**Shift + Z** fire a demolition charge, **Shift + X** dig
a tunnel with weapons holstered, hold **Tab** / **LB** (**L1**) for the
[weapon wheel](#weapon-wheel) with weapons and charges,
**W** twice / L3 (click the left stick) sprint, **C** build (the mouse wheel picks a part, **R** turns it),
**E** dash, **Q** jump, **V** first-person view, **O** debug
overlay, **P** prediction, **G** server ghost (see the network panel
under [Run](#run)).

The WebGPU client loads your character before joining the room. If loading
fails, choose **Retry**. New accounts open the [character creator](renderer/vesper/README.md#character-creator)
automatically. Returning players wear their saved outfit. Press **U** during
play to change appearance and equipment.
Start in a T-shirt, jeans and sneakers. Try five builds and adjust shoulders,
chest, waist, belly, hip width, seat depth, thighs and arms separately.
Choose from 16 haircuts and 20 outfits. The first five committed kills
unlock weapons, shields, Skyweave boxers, Ranger clothing and armor in order.
Try any item in the private fitting room. Save an unlocked outfit to wear it
in the shared world. With Skyweave equipped under any clothing, hold **Q**
to fly and release it to land. The two preview menus let you inspect
the same outfit under different lights, in rain or after combat.
[Wear](renderer/vesper/README.md#condition-during-play) travels with each
garment. Swimming cleans the mud from what you have on.

In [WebGPU melee combat](renderer/README.md#melee-combat), hold **Space**
to chain three strikes. Face the attacker with the camera and hold **Shift**
to guard, or press just before a slam to parry. Use **E** with a movement
direction to dodge. The room resolves hits and carries combo and defense
timers through doorways.

**Companions in WebGPU.** Press **9** or click **Pets** above the XP
bar to choose a companion or recall it. **7** cycles through all five
and recall. Press **8** or click the ability to use it. There is one
shared cooldown across all companions, including after a switch. It starts
at 12 seconds.
In third person, press **0** to focus on your companion. Drag to orbit.
Scroll in for a portrait that follows the animal’s head. The camera widens
as a bird takes flight and moves in as it perches on your shoulder.
For a dog, cat or goat, the player fades out up close. Scroll back to
include both of you. Press **0** or **Escape** to restore the player’s view.
Press **minus** to cycle the active animal's coat, or select a swatch in
**Pets**. Bramble has sable, black and tan, and frost coats. Miso has
ginger, silver and tuxedo. Flint has chestnut, ivory and slate.
Silver, frost and ivory have longer fur. Each animal keeps its own coat
after a switch, recall or login.
Changing a coat leaves combat, cooldowns and your shared level alone.
Turn on **Sound** in Habitats to hear your pet's paws or hooves on
different surfaces and the shake after a swim.
With weapons holstered, press left or right on the D-pad to cycle,
up to use the ability, and down to toggle the close camera.

To greet your companion, holster your weapon and stand still in an
open spot on dry ground. Wait for combat to end and your pet to catch up.
Open **Pets** with **9** or the controller's Menu button. Choose the
heart to pet Bramble or Miso, scratch Flint, or call Ember or Rime to
your shoulder. On wide screens, press Left from the roster, then Enter
or A. With **Sound** on, listen for a chirp, hoot, snuffle, purr or bleat
as your pet responds. Other players can see the greeting. It lasts four
seconds and gives no XP. Move, attack or use an ability to end it early.

In third person the camera moves in to frame you together, then eases
back out. You can still drag and zoom. Switch to first person or a
companion portrait to take back the camera for the rest of the greeting.
Reduced motion keeps your chosen view.

| Companion | Automatic attack at level 1 | Ability at level 1 | Unlock at level 2 |
| --- | --- | --- | --- |
| Ember, red-tailed hawk | Talons deal 6 damage every 2 s | Stoop dives for 22 damage | +5 damage at or below one third enemy HP |
| Rime, snowy owl | Silent Rush deals 4 damage every 2.5 s | Mend restores up to 18 HP | Interrupts a non-boss enemy winding up a slam |
| Bramble, dog | Bite deals 6 damage every 2 s | Guard halves slam and falling debris damage for 4 s | Each successful bite restores up to 3 HP |
| Miso, cat | Rake deals 5 damage every 1.6 s | Pounce leaps for 26 damage | +6 damage above half enemy HP |
| Flint, goat | Headbutt deals 7 damage every 2.5 s | Charge deals 18 damage and staggers non-bosses for 1 s | Charge also deals 8 damage to other visible enemies within 2 m of the impact |

Attack or fire to have your companion assist for five seconds. Birds
can reach 8 m. Ground animals assist within 4.5 m. Stoop, Pounce and
Charge can start combat with the nearest reachable enemy within 8 m.
The room checks the path, target and floor again at contact. A wall,
a missed strike or a doorway crossing can break contact. Guard ends
if you recall Bramble or switch companions.

All five share your Crawler's XP and level. Kills, loot and damage count
toward your character. Each level through 13 adds one damage to automatic
attacks and two damage or healing to Stoop, Mend, Pounce and Charge.
Your choice and the cooldown persist with your character.

Open **Pets** to check each animal’s bond and compare its two charms.
An active companion gets its own copy of your kill XP, even if you land
the finishing blow. A tier 1, 2 or 3 enemy gives 10, 25 or 60 bond XP.
A boss gives 200. Recalled pets and pets stowed while driving earn none.
Only you see your team's progress. Other players see the equipped charm
on the collar or breast.

A shot through a doorway credits the companion you had when you fired.
The room where the enemy died saves the kill once, then sends the result
to your room. If you cross several rooms or disconnect before it arrives,
the next profile load restores the saved XP.

| Bond | Total XP | Fang improves the automatic attack | Star improves the signature ability |
| --- | ---: | --- | --- |
| 1 | 0 | Locked | Locked |
| 2 | 10 | +1 damage | +4 damage or healing, or +1 s of Guard |
| 3 | 40 | +1 damage, 0.2 s faster | +4 or +1 s of Guard, 11 s cooldown |
| 4 | 100 | +2 damage, 0.2 s faster | +8 or +2 s of Guard, 11 s cooldown |
| 5 | 200 | +2 damage, 0.4 s faster | +8 or +2 s of Guard, 10 s cooldown |

The table shows the total bonus at each rank. Equip one charm per pet.
You can switch or remove it for free once the ability is ready. An attack
in flight keeps its original damage. At Bond 5 the charm gains a gold rim.
On a standard controller with weapons holstered, **Menu** opens the book.
Use the D-pad to move, **A** to select and **B** to close.

Birds glide alongside you and settle on the shoulder pad when you stop.
If an enemy leaves reach, the bird banks back without striking. Watch for
the marks of the talons on impact. Mend sends two strands of light from
Rime to the player. Green crosses appear when the room confirms the heal.
Reduced motion keeps the crosses still and skips the trails.

Ground animals follow on foot and leave paw or hoof prints in snow, sand
and soft mud. At a room boundary a nearby pet keeps its stride if the way
is clear. After you stop, watch Bramble tilt his head, Miso blink slowly
and Flint nod as they look up at you. Ground animals paddle through
deep water and shake off at the first quiet stop. Reduced motion skips
the shake. Pause for a few seconds to see Bramble sit and catch a
breath, Miso settle with tail curled around both front paws, or Flint graze.
Companions wait while you drive or respawn. Other WebGPU players see the
same companion. Enable **Sound** in Habitats to hear calls and attacks.

**Jumping** is part of the predicted step: Mob Pit's state is the Arena
capsule plus a height (`PitState`: `z`, `vz`; take-off 8.5 m/s, gravity
24 m/s², ≈ 1.5 m up, ≈ 0.7 s in the air), predicted in WASM and
reconciled like the rest, replicated to everyone (`z`), and carried
through a doorway mid-air (the handoff carries `z`/`vz`). A mob's slam
is a ring on the floor: a player 0.9 m up or higher clears it
(`SLAM_CLEARANCE`; ranged hits will test the height too). Like every
step, gravity runs per command frame (one input per tick). Walk through a **doorway** — the glowing gap in the
middle of each wall (go beside the pillar on its axis) — into the
neighbouring room. The rooms are **one continuous world**: room `(x, y)`
sits at world `(x, y) × 40 m` (they share walls), the rooms around yours
are drawn from their seeded layout, so you see into the next room, and
going through a doorway just carries on walking — no scene swap, no jump. Mobs wander near home, aggro within 7 m, chase, stop and
show a red **telegraph ring** that fills for 0.8 s, then hit everyone
inside it. Grunts (green, 10 XP), brutes (purple, 25 XP) and elites (red,
60 XP) respawn 4 s after dying. Level `n` starts at `40·(n−1)²` XP.

**Ground.** Every room has rolling hills (a `Heightfield`), one to three
seeded **ramps** of 10–60° (45° or flatter you walk up; steeper ones are
walls you slide off, or bounce off if you hit them fast), jumpable
**platforms**, and some rooms have **holes**: fall in and you die. All of
it is in the predicted step (`step_among` in `game_sim::mobpit`) against
the room's colliders, so prediction matches the server bit for bit. About
a third of room sides are **open** (no wall: cross anywhere along them);
the others have a doorway in the middle.

**The laser** (R / click / RT) fires from the eye along your view: 100 m,
up to four bounces off walls, pillars and ramps, 12 damage, lag
compensated up to 600 ms (the room rewinds the mobs to what you saw).
In third person a click fires on release and only if the mouse did not
move, so a left drag turns the camera without shooting. Walls stop it at any height (an invisible barrier on each wall line, so
it never clears a wall into the next room); through a doorway or an open
side it carries on into the next room (`PitMessage::LaserLeg`), which
resolves the rest against its own mobs and credits you for a kill.

**Impact charges.** In this riverside room (`pit.5.4`),
press **Z** to blast a crater five metres ahead. Fire into the same bowl to
dig deeper, or turn the camera to join cuts into a
trench. In first person (**V**), aim at the ground with the crosshair
within 22 m. The first solid surface stops the charge. Cover shields mobs,
loose stones can lose their support and the laser shares the cooldown.

**Demolition charges.** Press **Shift + Z** for one that is 40 times as
strong, every five seconds. It cuts a wider, deeper bowl and breaks ice
and tunnel roofs out to about 5.3 m. In first person (**V**) it goes off
where you look, up to 22 metres away, so you can stand back. Stone and concrete need
it: a sword, a laser or bullets only chip them, and an impact charge blows
out a crater. What weighs on a stone holds it in place: a drum of a temple
that carries ten tonnes stays where a loose one is gone after two blows.
Three charges at one column bring down half of the temple
(`pit.-3.2`).

To open a river channel, enter Wildflower Meadow (`pit.2.-7`)
in a fresh room. Fire once beside the blue tower. Stay in place and turn
about 60° right. Fire into the strip of land between the crater and the
river. Watch the front cross the bank and run into the lower cut. Wade in and the player starts
swimming where the pool gets deep. In cold rooms a blast breaks nearby
ice. Water rushing into a newly opened channel stays open for 44 seconds
before it can freeze. A dry crater stays free of ice.

**Water.** Widen a small pond and its old shoreline recedes. The room
tracks the volume in each half-metre square and moves water ten times
a second. The sea and flowing rivers can replenish a cut through a
submerged opening. Far from either, an open pit stays dry until it
reaches groundwater at −7.5 m. Seepage through exposed soil can raise
the water at most six centimetres a second, up to that level. An intact
tunnel floor keeps the seepage out.

**Tunnels.** In a fresh Old Wood (`pit.4.0`)
room, turn about 10° right to face due west across the cobbled road.
The river is close on the left. With weapons holstered, press **Shift + X**
(or take the tunnel charge from the [wheel](#weapon-wheel)) in third person. Walk about six metres down the ramp, stop
under the road and switch to first person with **V**.

- To walk out on dry ground, aim up about 30° and press **Shift + X** again.
- For a longer tunnel, aim level instead. Walk to the far wall and look
  back at the entrance. Each charge cuts up to 7.5 m.
- To go deeper, aim down and advance along the ramp between charges.
  To continue into the next room, tunnel through an open side or under
  the centre of a doorway, then keep digging on the other side.
- Aim an ordinary **Z** at the ceiling to open a skylight. To flood the
  passage, face west at the far wall and tunnel uphill into the river.
  Breaching the floor seal can also let water in and bring down the roof.

To check before you dig further, press **M** and tap the striped part
of the map. The two profiles show the same floor and ceiling that stop
a moving player. Leave a pin there to see a skylight open from above.

The [tunnel simulation](server/sim/src/mobpit/earth/gallery.rs) cuts up to
11 m below the original surface. A column can retain five layers of
supported rock with space to walk beneath each. Two passages can cross
at different depths while the road above stays open. A roof needs a
path through solid rock to a nearby bank. Adjacent rooms share two
metres of terrain on either side of a crossing. Foundations and corners
stay intact.

The room [excavates the voxels](server/sim/src/mobpit/earth.rs) and sends
the settled depths to players and observers. Their movement, laser sights
and combat warnings follow the new surface. The map shows the new banks
and pools. The floors and water levels survive room sleep. Grenades and
charges throw up dust and falling clods on land or a plume of spray in
water. For stereo impacts, press **B**,
open **Play & sound** and enable **Sound**. Joining a room shows the
crater without replaying the blast or its sound.

To add another explosive, call
[`MobPit::excavate_ground`](server/rooms/src/zone/blast.rs) from the
room after resolving damage against the original cover. Pass the actual
centre of the blast, including its height. An airburst only removes soil
within reach. The weapon sends its own sound and impact event.

**Crossing rooms** (`server/rooms/src/zone/cross.rs`). A mob chasing you
when you leave follows you through the same side, and a mob you shoot
from the next room comes after you. The mob is *lent* to the room it
enters, on a lease (`distributed_game::lease`): the visitor renews it
every 2/3 s, its home takes it back 4 s after the last renewal, and the
visitor lets go at 2 s (so one lost renewal or a short restart of its
home room does not drop it), so a mob is never in two rooms and a lost message
or a crashed room only sends it home. Bosses stay home.

**Feel.** Movement has coyote time and a jump buffer (3 ticks each), ground
grip with half the acceleration in the air, and a lift over corners you
clip. Drawing adds hit stop (50–100 ms on a hit), trauma screen shake,
eased popups and pooled beams and sparks (`client/src/shared/feel.ts`);
none of it touches the predicted step. Props and mobs have three levels
of detail with hysteresis, and entities off screen skip their per-frame
updates. `window.mobpit.feel()` reports the trauma, hit stops and pool use.

**Coming back.** Sign in with the same account. The server looks up
the room you were last in — the presence cell, written from the rooms'
verified lifecycle facts — and you are back where you stood: a reload
inside the reconnect grace takes over the same body (`on_rejoin` keeps it
and re-greets the page; a network drop resumes it with the reconnect
token), and a room keeps the place and HP of every player whose slot ended
(closed page, grace expired) and of the connected ones in its snapshot, so
it survives the room sleeping, the services restarting and celld
restarting (the last snapshot: one a minute, and one whenever a player
leaves the room). XP, level and kills come from
your Crawler cell. Tested by `client/tests/mobpit-restarts-headless.test.mjs`.

**Rooms.** What a room holds — its biome (the seeded noise of `game_sim::grid`),
danger (grows with the distance from `pit.0.0`) and 6–12 mobs with their
tiers and homes — is `game_sim::mobpit::pit_room(seed, x, y)`, a
`#[game_pure]` function: the zone builds the room from it, the page runs
the same Rust compiled to WebAssembly (`createMobpitPures().pitRoom`) for
the floor colour and the minimap; nothing static is replicated. Seed:
`MOBPIT_SEED` (worker var).

**World events.** Each borough runs its own events on its own schedule:
a room that wakes tells its borough (a zone fact, `borough.room_awake`),
whose cell arms its cycle (`ctx.schedule`): 10 s later an event starts
(in turn `invasion` — mobs aggro from twice as far and rise again a
second after falling —, `frenzy` — mobs 40 % faster —, `blessing` —
players heal five times as fast), runs 30 s, and the next starts 30 s
after it ends, for as long as rooms of the borough keep waking. Rooms
read the event with their tiers and apply it; the pages show a banner
with the time left. Events are effects only: XP stays the Crawler cell's
decision, so there is no "double XP" a room could claim. The borough's
domain events (`borough.event_started` / `event_ended` / `changed`) feed
the `boroughs` read model in `mobpit-service` (GraphQL, `@live`: the
SvelteKit page's "World events" list); the Vite page reads them from the
borough cells (`/dev/mobpit/tiers`).

**Every room looks different.** Besides biome and mobs, `pit_room` lays
out the room's obstacles in one of six seeded patterns (`PATTERNS`:
classic pillars — always in the entrance —, a colonnade, a ring of columns
round a plinth, scattered boulders, a rounded hall with corner boulders, a
grove of trees). Generation keeps the door corridors, the walls, the spawn
points, the boss's home and every mob home clear and leaves at least a
player's width between obstacles, so every room stays one connected floor
(`rooms_vary_and_every_room_stays_one_floor` walks it on a 0.5 m lattice)
and the doorways sit where they always do. Collision is part of the step:
`pit_step` takes the room (`PitRoomContext`) as its predicted context and
generates the obstacles inside (cached), so the room and the browser's
WASM prediction collide identically (`prediction-wasm` replays streams in
rooms of every pattern); the page sets the context on every authority
change. Floors, walls and the light's tint follow the biome.

**Leaving and coming back.** A doorway is a passage: the predicted step
(`pit_step`) lets you walk through the gap past the wall line, and 0.5 m
past it (hysteresis, so dithering at the line does not bounce you back) the
room hands you over. The signed ticket carries velocity, position in the
neighbour's coordinate frame and the player's remaining input balance.
The SDK predicts through the doorway and replays unacknowledged inputs
and commands sampled during the crossing. The rooms carry fractional
ticks across boundaries, including time in transit. If Welcome is delayed
after admission, the destination can use the elapsed server time to process
the waiting commands. The extra allowance is bounded by one input queue.
Packets from the same replay can arrive over several ticks. Unused time
expires after the regular jitter window. Each host advance processes at
most eight commands per player.
An older ticket carrying only movement can still enter a new room.
On failed admission the celld client requests a fresh source ticket.
Positions on the wire stay
room-local; the page adds the room's offset and keeps a floating origin at
your room. **The rooms next door are watched**: the page observes the 8
rooms around yours (`watchZones` in the SDK, re-synced on every doorway)
and draws their mobs where they are (a watcher sees the whole room). On
celld an observer is a **passive watcher**: it never counts as occupancy
(a room with only watchers stops ticking, goes dormant and hibernates, and
lets its watchers go) and never wakes a sleeping room (its Hello is
refused with `ASLEEP`; the page retries every 3 s and shows nothing
meanwhile — the HUD counts rooms watched and asleep, the minimap outlines
the watched ones). **Wake rooms in reach** (HUD toggle, key N, on by
default and remembered per browser; the same on the SvelteKit page): rooms
connect only through the four mid-wall doorways, so only those four
neighbours can be woken — corner rooms never are. Within 11 m of a doorway
(`PIT_WORLD.wakeReach`, measured from your predicted position to the middle
of the doorway) the watcher of the room behind it says it is **near**
(`watchZones(...).setNear`, the protocol's `Near` message — no reconnect):
the room wakes and keeps ticking although nobody is in it, and is let go
only beyond 19 m (`wakeRelease`: 8 m of hysteresis), so you see it live
before you step through. A moving ride looks one second ahead along its
velocity, stopping at the first room edge. At cruising speed this gives
the next block time to wake before the car arrives. At most **two** rooms
are kept awake. A stationary player in the centre wakes none. The rule is shared
Rust (`game_sim::mobpit::rooms_in_reach`, a `#[game_pure]` the pages run as
WASM). The minimap draws a room kept awake with a solid cyan border (dashed:
watched only). Off: every neighbour is a passive watcher, as before.
*Abuse bound:* a watcher wakes a room only when its ticket carries the
`wake` grant, and the ticket routes (`/dev/ticket`, the SvelteKit
`/api/game/ticket`) grant it only for rooms within two doorways of the room
the principal's presence says it was last in (one doorway of slack: the next
room's watchers are asked for right after a doorway, before presence
follows); a watcher refused `WAKE_DENIED` gets a fresh ticket (at once, then
backing off). The grant is checked when the ticket is issued: a client that
keeps its near watchers open and walks far away keeps those rooms awake
until it closes them (bounded by how many rooms it walked past; tickets are
rate limited) — the rooms do not ask where their watchers' players are now.
A room that has been empty for `ZONE_DORMANT_AFTER_MS` (10 s; a player
circling by a doorway would otherwise wake and release the room behind it
every few seconds) writes its snapshot
(`Zone::hibernate`: every mob's position, HP, state, generation and
respawn timer, and the room's kill count) and goes **dormant**; after
`ZONE_HIBERNATE_AFTER_MS` (10 s) it is **hibernated**: dropped from memory,
the snapshot in celld's object storage. Coming back wakes it and restores
the mobs as you left them (the dead stay dead until their respawn), with
a toast. The minimap (bottom right) shows every known room live from the
`zone_status` read model — active, dormant, asleep, never ran — fed by
each room's lifecycle facts into its `zone-activity/{room}` cell, whose
events reach the services through the outbox Queue relay.

**Hoods, boroughs, the city.** Rooms group into hoods (3 × 3 rooms) and
hoods into boroughs (3 × 3 hoods, 9 × 9 rooms) under one city
(`game_sim::mobpit::{hood_of, borough_of}`; minimap: purple hood borders,
yellow borough borders). Every hood has one seeded **boss room**
(`boss_room`, shared Rust: rooms, cells and the page agree) whose boss
(tier 4, a red tower) hits hard. Each tier is an **aggregate cell** on
celld (`server/tiers`, `mobpit_tiers`), with its own schedule:

- `hood/{hx.hy}`: a boss kill is a zone fact of the boss room
  (`hood.boss_defeated`, keyed by the boss's life, only from that room's
  zone principal and only into its own hood): the boss is down, the hood's
  **tier** rises, and the hood schedules the boss's return
  (`ctx.schedule`, 90 s). The slayer's Crawler cell credits 200 XP (decided
  by the cell).
- The hood's `hood.changed` domain event leaves through its outbox; the
  worker's Queue consumer runs the **saga**: `borough.hood_changed` into
  `borough/{bx.by}` (bosses down → its **weather**: storm, rain, clearing,
  clear), whose `borough.changed` becomes `city.borough_changed` in
  `city/city` (bosses down, boroughs liberated, the **banner**). Each step
  is an idempotent command (id from the event id) carrying the source's
  stream sequence, so a repeated or late step changes nothing.
- Down again: every room reads its hood and borough every 2 s and the city
  every 10 s (`CelldZone::refresh`, off the tick) and tells its players
  (`world`); a hood's tier makes its rooms' mobs tougher (+25 % HP and
  +20 % damage per tier), and a fallen boss stays down until its hood
  says it is back.
- The page draws the borough's weather (Boss Ripple's exp2 fog, clear
  colour and light; lightning in a storm) and, within it, fog and darkness
  thicken the closer the room is to a boss room (`boss_distance` of the
  generated layout). The minimap marks boss rooms (red; grey while down)
  with their hood's tier (`GET /dev/mobpit/tiers?room=` reads the cells
  around); the HUD shows hood, borough, weather and the city banner.

**One kill, end to end:**

1. `rooms/src/zone.rs`, tick N: the mob's HP reaches 0. The zone builds
   the Crawler command's own input, `RecordKillInput { mob, tier, name }`
   (a `#[derive(FactCommand)]` bound to `RECORD_KILL`), as a typed fact
   keyed by `m{id}` and the mob's generation, emits it for the killer and
   broadcasts a `kill` event. The host binds the killer's **verified ticket
   principal**; the zone never awaits storage.
2. The room object writes the fact to its **outbox** in object storage
   right after the tick and sends it **object to object** to the killer's
   `crawler/{principal}` cell (`CelldObjectHost` under `CommandFactSink`;
   the command id is `sha256(service ‖ fact key)`, so the cell's ledger
   turns any repeat into a replay of the stored receipt). Settled, it is
   deleted; a crash leaves it to be resent by the room's next activation or
   its alarm: **exactly once**.
3. `crawler/src/lib.rs`: `crawler.record_kill` takes the principal from the
   trusted session and **decides the XP from the tier**; event, ledger
   receipt, snapshot and outbox row commit in one cell SQLite transaction.
4. Tick N+k: `Zone::on_fact_settled` sends the killer `saved` and
   `profile`; the popup turns from "saving…" to "+XP saved ✓". (The profile
   on joining a room comes from the Crawler cell too, read by the room
   object off the tick and delivered as a zone message.)
5. Read models: `crawler.mob_killed` is a **domain event** (the post-kill
   `CrawlerState`). celld drains the cell outbox to the `game-demo-outbox`
   Queue; its consumer relays each message to the services'
   `/internal/celld-queue/relay`, which publishes it onto the `SqliteBus` at
   `--projection-bus`. `mobpit-service` projects `player_stats` (and the
   rooms' `zone_activities`) and serves them over GraphQL `@live`; the
   services (`game-demos mobpit`) project their own copy (crawler list,
   room status) and feed the leaderboard from it.

**What `game-demos mobpit` is now.** The services next to the rooms, no
room runs in it: the dev ticket route (`POST /dev/ticket` for `pit.<x>.<y>`,
signed with the rooms' `GAME_TICKET_SECRET`, persisted in the data dir as
`dev-ticket-secret`), the Queue relay, the read models, the boards and the
`/dev/mobpit/*` routes, all behind the framework gateway, which also
routes `/zones/{room}` to the rooms (`--zones-origin`, default
`--celld-url`) and, with
`--ui-origin`, `/` to a UI. `--public-origin` names the origin clients use
behind an ingress. The Vite page reaches rooms at `/zones/{room}` and the
services at `/dev`, both through the gateway.

`tests/mobpit_smoke.rs` (each test on its own `celld dev`): kill facts
exactly once into the cells and the board following them; bots fighting in
a room, the room going dormant → hibernated → restored; `celld dev` killed
(`SIGKILL` of its process tree) mid-fight and restarted, after which cells,
crawler list and board agree; presence cells fed by the rooms' lifecycle
facts. The framework's own crash test (`distributed_game`'s `celld_zone`
fleet test) kills the owner node of a room with 200 facts in flight and
counts exactly 200 in the cell.

**celld.** Every demo with durable state runs on celld:
`run.sh mobpit|leaderboard|smoke` need the celld
version pinned in the repository's `.celld-version` (`CELLD_BIN`, default
`celld` on PATH; `scripts/celld.sh check` verifies it and prints the install
command) and `worker-build` (`cargo install worker-build --locked`) for
`cells/`. The tests each
start their own `celld dev` on a temp project (`game_demos::devcelld`,
`client/tests/helpers/celld.mjs`); the SvelteKit Playwright test starts a
3-node fleet (`client/tests/helpers/fleet.mjs`) when docker and the aws CLI
are available.

## Leaderboard

`server/src/mobpit/board.rs`. Kills project into two boards,
`mobpit.kills` and `mobpit.xp`, through `LeaderboardProjector`.

- **Store**: `InMemoryLeaderboard` by default; `RedisLeaderboard` when
  `REDIS_URL` is set (`docker compose up -d redis` at the repo root, then
  `REDIS_URL=redis://127.0.0.1:6379 examples/game/run.sh leaderboard`).
- **Live**: the services' crawler list (the `player_stats` projection of
  the cells' events) feeds the boards: every change of a crawler's totals
  becomes one `CrawlerTotals` occurrence applied by the projector with
  `max` on both boards (a Redis outage defers it: the directory poller
  offers the same totals again on its next pass). Repeats, replays and
  reordering are no-ops.
- **Rebuild** (button, `POST /dev/mobpit/leaderboard/rebuild`, and at every
  server start): read every cell's durable event stream, project each kill
  (`capture_external`, source `mobpit.crawler-cell` /
  `Crawler:{principal}` / event sequence / `mob_killed`) into the staging
  boards, promote atomically, then compare each cell's kills/XP with its
  scores (`matchesCells`) and the top 10 with the previous one
  (`identicalTop`).
- **Page**: polls the snapshot (`GET /dev/mobpit/leaderboard`), reads your
  rank and neighbours on each change (`?member=…`), and observes the
  entrance room (no avatar) for a live mini map (a passive watcher: the
  map stays empty while the entrance sleeps).

Dev routes (`--dev` only, none takes an identity or a reward):
`POST /dev/ticket`, `POST /dev/mobpit/start`, `GET /dev/mobpit/rooms`
(room status), `GET /dev/mobpit/stats`, `GET /dev/mobpit/crawlers` (every
crawler in the directory, eventually consistent), `GET
/dev/mobpit/presence?principal=` (the presence cell), `GET
/dev/mobpit/leaderboard[?member=]`, `POST /dev/mobpit/leaderboard/rebuild`,
`GET /dev/mobpit/tiers?room=`, `GET|POST /dev/netsim`, `GET
/dev/mobpit/content` and `POST /dev/mobpit/rollout` (admin secret). On celld, `GET /zones/{room}/info` is the
room object's debug JSON (node, isolate, activation, wakes, tick timing).

## Adding a mechanic

Mob Pit is the one game; a new mechanic goes into it, not into a new demo.

1. **Rules the client must agree with** (movement, room contents) go into
   `server/sim/` (`game_sim`, wasm32-portable, no server dependencies): the
   predicted step (`#[predict]`) or a `#[game_pure]` function, with a trace
   in `src/predict_trace.rs` (the exact-match test fails until you add one).
2. **Authority** goes into the room (`server/rooms/src/zone.rs`): input
   fields in `PitInput`, events in `PitEvent`, replicated fields in the
   view structs, facts as the cell command inputs (`#[derive(FactCommand)]`).
   Anything above one room is a cell (`server/tiers/`, mounted in
   `cells/`), read off the tick by `CelldZone::refresh`.
3. `./run.sh gen` regenerates `client/src/generated/mobpit/`; the SvelteKit
   copy is generated by its Vite plugin.
4. Both pages get the feature (`client/src/mobpit/`,
   `sveltekit/src/routes/pit/` + `src/lib/pit/loop.ts`), networking in
   `client/src/mobpit/client.ts` so Node can test it.
5. Tests: `server/rooms/tests/rooms.rs` (the room on the reference host), a
   headless `client/tests/mobpit-<feature>-headless.test.mjs` on its own
   `celld dev` (`startPit` from `tests/helpers/mobpit.mjs`), and a step in
   `sveltekit/tests/pit.test.mjs`.

## Security notes (why this is dev only)

- `--dev` (or `DG_DEMO_DEV=1`) mounts `/dev/*`; without it only the
  internal relay route exists. `run.sh` binds `127.0.0.1` and always sets it.
- `/dev/mobpit/rollout` needs the admin secret (`x-game-admin-secret`); the
  services then run the rollout cell's command for their own admin session.
  The SvelteKit app's `/api/dev/rollout` (dev sign-in only) builds the admin
  session from the signed-in user; in the dev demo every user is an admin.
- `/dev/ticket` never accepts an identity: the principal is generated by the
  server (`guest-<hex>`); the caller may pass a display name (sanitized,
  ≤ 16 chars) and a server-signed guest token from an earlier response to
  stay the same guest. Unknown fields (e.g. `principal`) are rejected.
- `/dev/netsim` changes the simulation for every connection on the server.
- The ticket secret is random per process unless `DISTRIBUTED_GAME_SECRET`
  is set (needed to point `game-bots` at a running demo). `run.sh` sets it
  from `.data/<demo>/dev-ticket-secret` (Mob Pit: `MOBPIT_DATA_DIR`), kept
  across runs so a returning browser's guest token still verifies.
- The SvelteKit demo uses no services `/dev/*` route: its tickets are minted by the
  SvelteKit server from the Auth.js session, and its read model is
  `mobpit-service`, so `run.sh mobpit` and the smoke test start the zone
  server without `--dev`. It is still dev only: `GAME_DEV_AUTH=1` lets
  anyone sign in with any username, the SvelteKit server signs the API
  Bearer with a per-run key, and the bus is a SQLite file shared by two
  local processes. A real deployment sets the OIDC variables, leaves
  `GAME_DEV_AUTH` unset, and uses a networked bus (NATS, Postgres…) and
  database for `mobpit-service`.
