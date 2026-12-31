# Mob Pit WebGPU renderer

Mob Pit uses [`distributed_game_three`](../../../distributed_game_three), the shared
`three-rs-wasm` client renderer, to render the same multiplayer world as the
Babylon.js page. The signed-in WebGPU route `/pit` opens Habitats. The standalone demos start on the grid.
[Habitats](#habitats) adds the procedural landscape, climate, materials and
living systems to that world.

This crate is a separate workspace, excluded from the framework and the game
server workspace. It builds a wasm-pack cdylib using Rust 1.100.1. The shared
renderer supplies scene, camera, mesh, lighting, input and the frame loop.
Mob Pit owns its scene generation, presentation and flat predicted-step ABI.

[Frame controls, recordings and profiling](ports/render-pipeline.md)
covers the adaptive quality settings, lighting and temporal paths, live
inspection, and the [offline replay viewer](http://localhost:5173/mobpit/replay/).

## What runs where

| Work | Implementation |
|---|---|
| Authority, room handoff, combat, hydrology, harvest, fire and ice | [Game rooms](../server/rooms/src/zone.rs) and [shared simulation](../server/sim/src/mobpit.rs) |
| Client prediction | [`step_components`](src/step.rs) in WebGPU, generated `pit_step` in Babylon. Both call the same Rust movement step. |
| Room watches, handoff bridge, input pacing and arrival | [Mob Pit client](../client/src/mobpit/client.ts) |
| World weather, water, combustion and botany | [Shared world crate](../../../distributed_game_world), with renderer-free authority code and presentation kernels |
| Terrain and landmarks, chart and laser queries | Generated Rust pures, including `pit_room`, `terrain`, `field_guide`, `storm_chart`, `floor_patch` and `laser_path` |
| [Procedural firearms](ports/firearms.md), optics, training environments and sound effects | [Geometry and rig](src/firearms.rs), [WebGPU passes](src/render/firearms.rs), [range and yard](src/training.rs), [audio guest](audio/src/arms.rs) |
| WebGPU meshes, dynamic surfaces, effects and camera | [Renderer](src/render.rs) and its `render/` modules |
| Browser controls, network and HUD | [WebGPU page](../client/src/mobpit/webgpu.ts), [world controls](../client/src/mobpit/habitats.ts), and [shared panels](../client/src/mobpit/panels.ts) |

The WebGPU client runs the room's Rust movement step on each local input.
When the room replies, the SDK applies the confirmed state, drops acknowledged
inputs and replays the rest. The local avatar turns using the same
`PitInput::facing` rule as the room. Other players use interpolated snapshots.
Damage, defense results and equipment changes wait for confirmation.

After movement and cooldowns settle, the WebGPU client saves one duplicate
idle command. A fresh WASD or arrow press can spend that step immediately.
The avatar starts moving on the next picture while the room checks the
input. The next command waits a full tick. Driving uses its own pacer.

On software WebGPU, the fitting room gets the adapter until the dialog
closes. A timer keeps movement and save commands flowing when the browser
delays animation callbacks. The timer and the renderer use the same input
pacer, so a tick is sent only once.

The renderer checks the canvas device each time it mounts. On a software
adapter, [simpler materials](src/render/compact) use the same edited bed,
shoreline, tree silhouettes and buried-plant mask as the hardware path.
Grass has a shorter drawing distance and fewer blades. One 1024-pixel sun
map covers the area around the player. The second close shadow map and
the more expensive light scattering and reflections stay on hardware.
The simulation and the network messages are identical on both paths.

At a doorway, the first prediction can reuse terrain already in the renderer
or supplied by its worker. The cache key includes the seed and both room
coordinates. Prediction applies the latest known wall damage separately and
uses the regular seeded generator on a cache miss.

`pitStepFrame` reuses a single buffer with 15 state values
(`x y vx vy dash cd z vz air buf held ambient travel drive dents`) and seven inputs
(`mx my buttons yaw pitch shot delayMs`). The step reads confirmed water
conditions from `ambient`. It writes the next state in place and replaces
the first input slot with a heading in radians or NaN for no change.
On a ride, the heading follows the chassis even when braking or reversing.
The previous `pitStepFields` entry point remains available.

## Pin and setup

[`takahirox/three-rs-wasm`](https://github.com/takahirox/three-rs-wasm) is pinned
to `e66d38c3fa8d4dfd39464ef38f2b98a950c52f1e` (2026-11-06). The `basisu`
feature is disabled. See [Cargo.toml](Cargo.toml) and
[rust-toolchain.toml](rust-toolchain.toml).

Build from `examples/game/renderer` with Rust, `wasm-pack` and the
`wasm32-unknown-unknown` target.

```sh
./build.sh
```

The script produces the WebGPU module, separate Wasm audio guest, offline
material packs and seed illustrations in the ignored client and SvelteKit
static directories. It runs the material authoring example natively.

The renderer and its procedural city assets use the [MIT license](LICENSE).
Both browser hosts include the license and the [world shader
notices](../../../distributed_game_world/THIRD_PARTY_NOTICES.md).
Keep the [Vesper credits](vesper/THIRD_PARTY_LICENSES.md), including
the attribution for adapted 100STYLE motion, with the characters.
Keep the [FPS lab notice](FPS-LAB-LICENSE.txt) with the renderer too.
The animals are [animaJS](fauna/README.md), MIT. The build puts its
licence, third-party credits and motion references in `fauna/`. Keep them
with the animals.

Start the game services and client from `examples/game`.

```sh
./run.sh mobpit
```

- [World atlas](http://localhost:5173/)
- [Interactive field guide](http://localhost:5173/guide/)
- [Babylon grid](http://localhost:5173/mobpit/)
- [WebGPU grid](http://localhost:5173/mobpit/webgpu/)
- [Kestrel Sound airfield](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.428.-106)
- [Habitats](http://localhost:5173/mobpit/webgpu/?world=habitats&weather=live)

### Habitats lighting

On hardware WebGPU with spare frame time, Habitats adds short contact
shadows and glossy reflections to the existing lighting. The renderer
traces one ray per effect at half width and height, filters each signal
with the FidelityFX denoisers and composites it into HDR before bloom.
The extra rays run at High or Ultra screen quality on unconstrained
hardware. Auto can release those resources when the screen budget falls.
Software adapters start with the filter off.

Use the same camera and weather to compare [filtered rays](http://localhost:5173/mobpit/webgpu/?world=habitats&denoise=on),
[raw rays](http://localhost:5173/mobpit/webgpu/?world=habitats&denoise=raw)
and [original lighting](http://localhost:5173/mobpit/webgpu/?world=habitats&denoise=off).
The explicit modes override automatic selection. A view recording preserves
changes to this setting. To reproduce filtered live lighting on both sides of
a replay benchmark, add `denoise=on` to both queries.

Only visible surfaces contribute. Normals and camera motion come from
scene depth. Upward-facing surfaces get a stronger reflection in wet
weather. Moving objects have no independent velocity buffer, so some
temporal smearing is possible. Camera cuts, room changes and resizes
discard history. The grid, airfield and WebGL renderer are unchanged.

With services already running, use `npm run dev` in `examples/game/client`.
Set `WEBGPU=1` to include WebGPU, the atlas and the field guide in a production build.
Build the renderer first, then run `WEBGPU=1 npm run build` in the client.
The ordinary client build remains available on machines without WebGPU tools.

## Presentation

Both grid views draw biome-tinted floors, wall openings, props, mobs, health
bars, lasers, impact marks, swings and ground-draped attack warnings. They
support camera-relative movement, orbit and first person. The WebGPU server
ghost shows visible differences between predicted and authoritative poses.
Short visual contact pauses preserve ongoing input and simulation. Scene nodes
and fade materials for combat effects are pooled.

Coordinates are game X/Y with height Z. three-rs uses X, up Y and reflected
Z (`-game_y`). Rooms share a two-metre simulation overlap, while drawn terrain
and walls end at the room edges. The 5×5 renderer window maintains a floating
origin and defers expensive non-urgent uploads. At a gate the outer row begins
80 m away and streams into view as the player moves. Nearby terrain remains
resident through the handoff. A worker uses the same compiled Wasm module
to prepare height samples during GPU startup and then along the four edges.
The client retains up to 25 grids for device recovery and 20 for crossings.
Only ready samples for the exact world seed and room coordinates are passed
to the renderer. It generates missing terrain synchronously and keeps one
window of staged or recently evicted grids for quick reversals. See
[room_window.rs](src/room_window.rs) and
[terrain-preparation.ts](../client/src/mobpit/terrain-preparation.ts).

The renderer also retains up to 48 MiB of recent wall and plant vertex
and index data across rooms. Turning back can reuse those GPU buffers.
Damage invalidates the affected wall variants. Planting, seasonal changes,
fire and rubble invalidate the affected cover. Close-up crowns stay in
place when the same plants qualify in the same order at the same detail.

While the page creates the WebGPU device and materials, a short-lived
[worker](../client/src/mobpit/guardian-worker.ts) uses the compiled Wasm
module to carve all guardian variants. It transfers the resulting arrays
to the page for upload. The same carving code runs locally if the worker
is unavailable, including after device loss.

### Wildlife

Habitat rooms have animals: deer, boar, foxes, farm animals, songbirds,
owls, lizards and more, 232 species from [animaJS](fauna/README.md). The
client chooses a few for each room from its biome, hour, season and
weather, and runs animaJS's own simulation and motion. The renderer draws
each animal as one skinned mesh with the scene's lighting, fog and
shadows. Twelve species, among them the horse, the cow and the brown bear,
are textured, and a room shows those first. The other mammals and the birds
grow fur or feather strands when a player comes close, and the mammals a
coat of fur, hide or fleece that repeats over them. `?wildlife=0` turns the
animals off, and `?wildlife=horse,cow` shows the species named.

### Vesper players

The WebGPU client loads [two gameplay GLBs](vesper/README.md) in a shared
Zstandard download from `/mobpit-renderer/vesper/`. A short-lived worker
uses the already compiled renderer module to expand the bundle during GPU
startup. If the browser blocks the worker, the page expands it in small
steps. If the bundle fails, the client requests the same two GLBs individually.
It joins the room only after installing Vesper. If installation fails, **Retry**
repeats the load on the same renderer. A remount reuses the imported models.
Run `./build.sh` with
the client's Node version (22.18 or newer) to bundle the models and copy
them and the notices to both browser hosts. New characters wear a T-shirt, jeans and
sneakers. Press **U** or click **Character** to change the body, face, hair,
colors, independent body proportions and twelve equipment slots. See the [character creator](vesper/README.md#character-creator)
for progression and the save protocol. Names seed only the first preset.
The account's Crawler cell owns saved choices. The room replicates the
confirmed appearance, outfit and visible wear to other players. Open
**Face** and try the lighting and condition menus to preview the same
[skin, fabric and damage effects](vesper/README.md#condition-during-play).

[Avatar playback](src/render/avatar.rs) shares geometry and textures. Each
player gets a separate skeleton, face tracks and mixer. A shared
[motion bank](vesper/README.md#movement-in-mob-pit) supplies distance-driven
locomotion, jump and landing poses, sword actions and reactions. Held
poses stop advancing. The HUD links to [credits](vesper/THIRD_PARTY_LICENSES.md).
Travel uses the same stroke and rowing phases as the water simulation. First person
hides only the local rig and shows the camera-space blade when equipped. The
server ghost stays separate. Close views have extra hair, brow and eyelash
detail, with transitions at 8 m in and 10 m out. Distant players keep their
Vesper rig and confirmed outfit at every level of detail.

For a two-client check, follow [Verification](#verification) and run
`node --test --test-concurrency=1 tests/mobpit-avatars-browser.mjs tests/mobpit-wardrobe-browser.mjs tests/mobpit-wardrobe-headless.test.mjs` from the client directory
with the same environment. `window.mobpit.renderer.avatarStats()` reports
active rig counts in the order total, Kael, Lyra, moving, attacking, jumping,
dashing, firing, each of the three combo stages and guarding.

### Companions

[The play guide](../README.md) lists every companion and ability. The
[room](../server/rooms/src/zone/companion.rs) drives target selection,
movement, recovery and damage. The [shared pose](../server/sim/src/mobpit/companion.rs)
packs the action clock, cooldown and guard timers together with a ground
animal's heading, speed, swim state and position relative to the owner.
Birds use the position word for the endpoint of the current dive.

A greeting is a one-shot order for the current species (`0x300 | kind`).
While the action is idle, the low five bits of `pet_status` count down
from 30 in steps of four room ticks. A value of 31 briefly signals a
declined request. An attack owns the same bits during combat and always
takes priority. The room checks the walk to the hand and back to heel.
The [greeting](src/greeting.rs) coordinates the player's pose with the
animal's head, using the same clock for both. A local [camera](src/render/portrait.rs)
frames the pair independently of the player's movement and aim.

In `PlayerView.pet`, bits 0–2 identify the species, 3–4 the coat and
5–6 the equipped charm. Bit 7 marks a fully trained animal wearing a charm.
The public snapshot only describes the active pet. The [private roster](../server/crawler/src/companions.rs)
stores the three coats as base-three digits in the same save byte as
the active species. [Each bond](../server/crawler/src/training.rs) has
its own XP and timestamped equipment choice. A private training event
updates the owner's menu. Both the client and the room use the generated
[combat rules](../server/rooms/src/zone/companion.rs).

Each animal shares a [bevelled setting](src/charm.rs) with the two
reliefs. The collar uses one on each side. The birds wear one at the
keel on a leather loop. The vertex program selects the visible relief in
both the colour and the shadow pass. Switching gear takes no additional
draws or shader compilation. To regenerate the portrait atlas after changing
an animal, run `node renderer/companion-portraits.mjs` from this demo
after building the renderer and installing the client browser dependencies.

One [model cache](src/render/companion_models.rs) serves all owners.
A selection starts a [worker](../client/src/mobpit/companion-worker.ts)
while the order travels to the room. Another player's animal requests
detail when it first comes close. The worker uses the same compiled
WebAssembly module as the game and transfers the vertex and index arrays.
The page runs one job at a time and releases the worker after each transfer.
An animal can already move, land a hit or take off on its distant mesh.
Swapping in the detailed mesh keeps its pose and action clock intact.
Blocked workers and standalone replays build on the page. The shadow and
colour passes bind the same buffers, with the pigment in the spare tangent.

[Quadrupeds](src/quadruped.rs) share one close mesh and one distant mesh per
species. The [skin builder](src/quadruped/volume.rs) joins the torso, neck
and legs into one surface. On the close mesh the [groom](src/quadruped/groom.rs)
samples that surface by area, carrying pigment, joint weights and normals
into each lock. The colour and shadow passes share the pose, including the
longer coats and the swing of each [collar](src/quadruped/collar.rs)
pendant. The mesh test caps the two resolutions at 80,000 and 16,000
triangles. Switching coats reuses the existing mesh. The [eye sockets](src/quadruped/orbit.rs)
are cut into each skull. A mesh test verifies that the outer edge of the
lid stays under the fur and the centre clears the skin through a blink.

The [track](src/quadruped/track.rs) smooths the pet in world coordinates
before the [gait solver](src/quadruped/gait.rs) measures travel. Feet stay
planted through turns, with a separate slope under each pad. The
[toes](src/quadruped/feet.rs) spread under load and gather as the foot
lifts. The same contacts drive shadows and [tracks](src/render/tread.wgsl).
On a bank the shader measures the print along the slope. Look for the
narrower hind paws, the dog's claw marks and the ridge of sand between the
two halves of a hoof.

Wakes and grass respond at the animal's location, even when the owner
has crossed a room boundary. Near your pet, [flowering stalks](src/render/grass/grow.wgsl)
bend clear of loaded feet. When the animal sits, [low leaves](src/cover.wgsl)
fold under the haunches and the resting [tail](src/quadruped/tail.rs).
The roots stay in place as the animal gets up. A leap releases the
pressure. Water plants still follow the current.

The [contact shadows](src/render/climate.wgsl) follow the slope under
the paws. The nearest four animals share a buffer with the ground and
foliage. When a pet tucks its feet close together, only the strongest
contact darkens the light beneath its body.

A swimmer paddles with its tail trailing behind and shakes off water on
the bank. The [wet coat](src/quadruped/wet.rs) darkens and clumps at the
waterline and dries gradually. The shake and spray respect reduced motion.

In third person **0** moves the orbit to the animal. Zooming in moves
the aim from the chest to the animated head. A short orbit also scales the
[foliage cutaway](src/cover.wgsl) to the animal. Leaves in front of the
lens fade while the plants behind the subject stay visible. **Escape**
restores the player's camera.

With **Sound** enabled in Habitats, your animal's [paws or hooves](audio/src/arms/cues/paws.rs)
land on firm ground, loose soil, snow or shallow water. The sound follows
the same feet as the prints. A wet coat swishes in time with each turn of
the head. The [worklet](ports/sound.md#ground-companions) combines synthesis
with four [animal calls](audio/src/companion.rs) and fourteen short contacts
generated using OpenAI Sound. The [trimmed clips](audio/clips/) are 24 kHz
mono PCM. The five softer [responses to greetings](audio/src/companion/reply.rs)
use a separate 16 kHz bank. All clips live in the optional audio module.

### Melee combat

Hold **Space** to jab, cross and uppercut. Equipping a longsword changes
the sequence to a rising cut, return slash and overhead finish.
The room resolves strikes 13 ticks apart at 30 Hz. Unarmed strikes deal
10, 12 and 16 damage inside the existing cone. The sword adds 5 per
strike. A pause of 24 ticks resets the chain.
The three diamonds by the XP bar show the current strike.

Face the attacker with the camera and hold **Shift**. A hit from within
60° of either side of your facing deals one quarter damage, rounded up.
With a shield that block absorbs the whole hit. Each equipped steel piece
reduces a damaging monster hit by one, with at least one damage left.
Press just before impact to parry. The first five ticks can deflect one
frontal hit and extend the attacker's recovery by 12 ticks. A new parry
requires a fresh press after an 18-tick cooldown. Attacks from behind
still land. Guarding requires free hands and ground contact.

Use **WASD + E** to dodge in the chosen direction. The first four ticks
of a ground dash evade mob slams. The dodge shares the dash cooldown.
On a controller use X or RB to strike, LT for guard and the left stick
with B or LB to dodge.

The [room](../server/rooms/src/zone/melee.rs) replicates the combo and
defense result. The [WebGPU poses](src/melee.rs) use the current rig's
arm proportions and shield attachment, keeping the feet on terrain.
Blue sparks mark a block and gold marks a parry. Reduced motion hides
sparks and sword trails.

<a id="habitats-experiment"></a>

## Kestrel Sound

Choose **Airfield** in the atlas or enter `pit.428.-106` in the WebGPU client.
The signed SvelteKit route is `/pit?airfield=1`. The flight scene requires
WebGPU. Sound starts on a key or pointer gesture. Use the speaker icon to mute
or enable it when playing with a gamepad. Controllers with dual rumble give
brief feedback when you grab a door, step up, start, lift off, pull hard, stall or land.
The system's reduced motion preference also disables these pulses.

You arrive on foot between two pairs of aircraft. The **K-61** is on the
left pad and the **NX 42** is at the threshold to your right. More aircraft
are parked west of the pads, including the blue and gold plane marked
**NX 43**. Markers show the closest free door of each type on the apron.
Look for the gold arrow if one is behind you. Walk to the marked step beside
the right-hand door and stand still. Hold the indicated button until it opens. Your
character pulls it open, climbs onto the skid or step and settles into the
seat. Switch to first person on foot before boarding to see the step and
inside pull from the pilot's point of view. Start the engine to turn the
rotary switch below the map. The pilot releases it as the engine catches.
An occupied seat stays with its pilot until they land and get out.

| Action | Keyboard and mouse | Standard gamepad |
|---|---|---|
| Walk to an aircraft | W A S D | Left stick |
| Jump on foot | Space | A |
| Board at the step, or shut down and climb out at rest | Hold F | Hold Y |
| Start or restart engine | R | X |
| Increase / reduce throttle or collective | W / S | RT / LT |
| Yaw or steer on the runway | A / D | LB / RB |
| Pull back / push forward | ↓ / ↑ or Num 5 / 8 | Left stick back / forward |
| Roll or bank left / right | ← / → or Num 4 / 6 | Left stick left / right |
| Wheel brake | Space or B | B |
| Cut fuel in flight | K | D-pad down |
| Chase / cockpit, third / first person on foot | V | View |
| Look back while seated | Hold C | Hold R3 |
| Look around while seated | Right drag | Right stick |
| Orbit on foot | Drag | Right stick |
| Cycle navigation target | M | D-pad up |
| Engage or disconnect cruise in flight | J | D-pad right |
| Enter the market on foot at Coppercross arrivals | F | Y |
| Toggle dusk lighting | L or moon icon | D-pad left |
| Hide / show flight display | H | |

Advancing power with **W** or **RT** also starts a cold aircraft once
seated. After a fuel cut, restart explicitly. On a number pad, **2** also
pulls back. In both aircraft the stick commands pitch and roll.

**Dusk.** Try the East Channel crossing with the flight display hidden.
Look for white edge lights, the green threshold and red lights at the far
end of the strip. Green rings mark the helipads. At Cape Light a rotating
beacon identifies the headland. The step light follows the door and the
instrument backlights come on when seated. Lighting is local to your view.
Other pilots can fly in daylight with the same weather, traffic and runway
positions.

**First helicopter trip.** Wait for rotor speed, raise collective and
clear the roofline. Releasing the triggers holds altitude once the climb
settles. Turn northwest to about **315°** and head for Relay Peak.
The pad is 162 m above the field. Keep climbing as you cross the water.
Inside 96 m the hover display shows the pad in amber and your estimated
stopping position in cyan. Release the cyclic as the dot reaches the ring,
then ease onto the skids when the ring turns green. At full speed allow
about 50 m to stop. Cape Light is a second landing site by the lighthouse.

The cockpit map follows your heading, zooms in on approach and stays
active with the overlay hidden. **M** or **D-pad up** changes the destination
on both displays. Planes cycle through the five runways. Helicopters can
also select the pads at Relay Peak, Cape Light and Coppercross.

For a short trip through weather, board the K-61, select **Cape Light**
and fly southwest. On the moving map green and amber patches show the
extent and intensity of showers. The shower across this channel and a
broader one west of Breakwater bring crosswind gusts and downdrafts. The
K-61 wipers start as you enter rain under power. Switch to the cockpit
to hear drops on the canopy. Reduced motion keeps the blades parked and
hides the streaks outside.

**First plane trip.** Start the engine, apply full throttle and keep
straight on runway 09. Pull back to rotate at 34 kt and release the
elevator after the initial climb. Use partial back stick or taps to
climb to 65 m above the field. Throttle holds its last setting. East Channel lies straight ahead on a plateau 24 m above the
starting runway. Use the distance and alignment cues to reduce power
and ease the nose down. Look for a green threshold and four approach
lights on the left. Two red and two white mark the descent path for
these short strips. More red means low, more white means high. The
lights change with your viewing angle, so check them from the seat.

The low-speed flare assist eases the nose up close to the deck. Hold
the brake through rollout, wait for a full stop and hold the door
button to shut down. If water, a steep drop or another aircraft blocks
the step, the pilot keeps the engine running. Move to a clear spot
and try again. The aircraft remains where you left it, available to
another pilot.

The shorter North Strip runs north–south. Look at the windsocks before
rolling. The wind readout gives the direction the air comes **from**.
Airspeed measures movement through that air. A crosswind can push you
to one side even with the heading held steady. The map and hover cue
track movement over the ground.

**Fast passes and aerobatics.** Fly the controls throughout each maneuver.
Use a little stick to turn normally. On a keyboard, tap the arrows for
small corrections. A left drag on the canvas gives you finer control.
The ring marks full travel and releasing the mouse centres the stick.

In the NX 42, leave the brakes off and keep at least 45% power. Full stick
travel commands a rotation at **74 kt** once you have more than **5.5 m**
of ground clearance. Build extra height over open water for practice.
Hold **W** or **RT** at full power for a fast pass. Releasing it keeps the
throttle setting and lets the propeller settle back to cruise.

| NX 42 maneuver | How to fly it |
|---|---|
| Loop | Hold **↓**, **Num 5** or full back stick through the climb, over the top and down. Ease off as the nose comes level. Allow about five seconds. |
| Aileron roll | Hold **←** or **→**, **Num 4** or **6**, or full sideways stick. Centre as the wings come level after about two seconds. |
| Inverted flight | Release halfway through a roll, or level out at the top of a loop. Roll another half turn to return upright. Pulling back while inverted takes you toward the ground. |
| Barrel roll | Pull back and roll together. Keep both inputs in through the turn, then ease off as you return upright. |
| Half loop and roll | Release at the top of a half loop, then roll upright to fly the opposite heading. Reverse the order for a descending turn with plenty of room below. |

In the K-61, build at least **35 kt** of forward airspeed and climb above
**46 m** with the rotor at speed. Practise higher, around 100 m. Keep
**W** or **RT** held and move from forward cyclic to hard left or right
for a roll, or pull all the way back for a flip. Keep the input through
the rotation, then centre or push forward to resume translation. The
rotor loses lift upside down. Complete the rotation promptly.

The chase camera opens up with speed. The cockpit moves with the aircraft
even when inverted. Use the motion blur icon beside the moon to toggle
the shutter separately. Reduced motion turns off blur, condensation
trails, speed zoom and camera vibration.

**Crossing to Coppercross.** Select Breakwater for an 8.4 km hop or
Coppercross for the full 16.4 km flight. Fly west along the channel,
keeping the high mountains to your left. The shorter Breakwater strip
is a diversion between the two coasts. After passing it, look for the
valley running inland from the far shore. Runway 27 is 720 m long.
Helicopter pilots can aim for the marked pad west of the taxiway.

For longer trips, climb at least 22 m above the ground,
release the controls and tap **J** or **D-pad right**. Cruise uses normal
stick, pedal and power inputs to bank onto course, correct for wind,
climb and descend. You can look around or switch cameras. Move a flight
control, change destination or tap the switch again to disconnect.
It also releases on an engine failure or stall. The helicopter needs a leg
of at least 2.2 km. The plane needs 2.2 km of east–west separation, an
east–west runway and at least 18 m/s of ground speed. Watch the terrain throughout the flight.

Take over on final. The NX 42 hands back control about 510 m before the
threshold. Follow the centreline, reduce power on the approach cue and
brake through touchdown. The K-61 hands back control 210 m from the pad.
Continue forward, allow room for the flare and descend in a hover.

At Coppercross, come to a stop and climb out. Follow the arrow on foot to
the arrivals hall across the apron. Press **F** or **Y** at the marked doors
to enter the live market. To return, open the field controls with **B**
and select **Airfield**. If a plane or helicopter is still available on
the field, you return on foot at the hall. Follow the marker back to a
pilot door. **M** or **D-pad up** switches directions between the market
and the nearest available aircraft. If the last one has left, you return
on foot at Kestrel.

The flight scene uses the city's street grid and building generator for its exteriors.
The market session loads separately with residents, destructible interiors
and street vehicles. The aircraft stays with the airfield.

**Power loss and hard landings.** Practise with height to spare. Cut fuel
with **K** or **D-pad down**. The K-61 turbine spins down independently
of the rotor. Hold **S** or **LT** to keep air flowing up through the
blades, then raise collective in the last few metres to cushion the landing.
The flare spends stored rotor energy. Pulling early leaves less for touchdown.
The NX 42 trims into a glide with its propeller windmilling. A steep turn or
an abrupt pull can stall the wing even above the straight-flight stall speed.
Lower the nose, level the wings and add power as the buffet subsides.

Press **R** or **X** to restart a healthy engine. A tip strike or hard landing
can damage the aircraft and trip the engine. Stay with the aircraft, brake
to a stop, then exit at the door or wait for the restart prompt. If the
step is blocked, wait for the engine to cool before restarting to move
clear. A severe runway impact folds the nose strut and leaves dust where
the plane hit. A ditching sends up spray and a wave as the hull settles.
If you brush a hangar roof in a powered hover, raise collective to lift
clear. An engine-out impact there leaves the helicopter on the roof.
After a crash, rescue brings you back to the apron on foot.

### Room and renderer

- The [shared simulation](../server/sim/src/mobpit/airfield.rs) runs at
  30 Hz in both the room and the WebAssembly predictor. One authority covers
  the island chain. Terrain collision, runway elevations, building and tree
  placement and aircraft doors all use the same metre coordinates.
- [Fleet ownership](../server/rooms/src/zone/airfield.rs) transfers between
  a parked room entity and its pilot. A player's four additional state
  words encode engine and phase, attitude, course and either the approach
  to the door or the engine speed, damage, impact and flow separation.
  To fit the 32-field player update mask alongside companions, the room
  sends the engine word in `motor` and the last three as little-endian
  bytes in `instruments`. An empty byte string means all three are zero.
  During [aerobatics](../server/sim/src/mobpit/airfield/dynamics/aerobatics.rs)
  the door timer byte carries both signed stick deflections.
  [Body-axis rotations](../server/sim/src/mobpit/airfield/attitude.rs)
  cross the vertical and the roll seam. The [camera](src/aviation/attitude.rs)
  interpolates orientations and carries the chase frame around a loop.
  The client predicts flight and the interaction meter. A room snapshot
  confirms ownership changes and shutdown. Parked positions survive room
  sleep. A reconnect within grace keeps the existing seat.
- [Procedural surfaces](src/aviation.rs) generate the aircraft sections,
  door and glazing, controls, flight decks and airport. Rigid parts share
  indexed geometry between tail numbers. The player uses Mob Pit's existing
  Vesper wardrobe and skeleton, with the grip, reach and climb solved against
  the same hinges and pivots. A [strut model](src/aviation/gear.rs) takes
  the measured sink rate at touchdown and fits the rolling tyres, fork,
  legs, pilot and camera to the runway. The aircraft and scenery use no
  imported assets.
- [WebGPU](src/render/flight.rs) handles the cockpit gauges and moving map,
  livery, runway markings, atmosphere, ground materials, forest instances,
  canopy shadows, runway lights, headlamp spill, rotor exposure and shadow,
  tyre smoke, downwash and FFT sea. The [air mass](../server/sim/src/mobpit/airfield/wind.rs)
  supplies the shower footprints to the map, atmosphere and aircraft.
  The GPU projects the rain over the actual sight line. The moving blades
  and the [cleared arcs](src/render/flight/glazing.wgsl) follow the same
  curved glass as the procedural shell. The airframe, transparent parts
  and [airport](src/render/flight/terminal.wgsl) use separate programs
  to keep the instrument code out of the glazing and buildings. At dusk
  the moon shares the daytime shadow direction. The ground and aircraft
  use the same nine pairs of [floodlights](src/render/flight/lighting.wgsl)
  as the hangars and arrivals canopy.
  One indexed 8 × 8 tile repeats over the land. The vertex shader reads
  each instance's grid coordinates, height and slope. A [compute pass](src/render/flight/horizon.wgsl)
  traces the sun and sky visibility and computes normals once per field.
  The ground, grass, trees and aircraft share that shading. A compact
  uniform block supplies the moving aircraft transforms and instruments.
  The [shutter](src/render/flight/shutter.wgsl) uses scene depth and the
  last camera projection to blur moving scenery while keeping the cockpit,
  aircraft and interface clear. [Tip vortices](src/render/flight/wash.wgsl)
  use the last 16 wing positions and disperse in the local wind.
  The [Wasm worklet](audio/src/flight.rs)
  synthesizes engine, airflow, rain and mechanical sounds from those same
  aircraft. Pressure, sideslip and clearance change the wind during a pass.
- The [browser scenario](../client/tests/mobpit-flight-browser.mjs) drives
  a keyboard and an emulated standard controller through real room inputs.
  Run `node --test tests/mobpit-flight-browser.mjs` from the client
  directory with the [WebGPU browser prerequisites](#verification).

## Habitats

Follow the [field guide](ports/living-world.md) to try each environmental
system, see which changes other players share and find the corresponding
Rust implementation and tests.

The [world atlas](http://localhost:5173/) offers 35 starting rooms on the
ordinary seeded world, with photographs captured in play. Its Explore map
surveys the entire signed grid of room coordinates from −1,000,000 to
+1,000,000 on either axis. Browse terrain and available landmarks, search by
coordinates or choose a random room. The atlas uses pure survey results on a
worker, so browsing needs no room admission or live player subscription.

Enable the storm layer to see the moving rainbands and 40-second vortex
tracks. The 65×65 weather grid samples at ten-metre spacing with north at the
top. **Find a lookout** selects a room away from the forecast danger corridor
and carries a bearing to the moving storm into play. The atlas forecasts from
the world seed and device clock. Conditions continue changing during room
admission, and the in-game warning uses the live authority clock.

On the ordinary map, **Find dry fuel** surveys the nearest seven-by-seven
group of rooms. It checks orchards against a short weather forecast, snow,
water and access, then offers a bearing to a candidate. Other players can
burn, harvest or douse a tree before you arrive. The live game shows the
actual condition. Opening the atlas does not start a room.

Use the **Field guide** link at the top of the atlas for fourteen activities.
Select a destination from the list or the narrow-screen menu. Each selection
has a shareable link such as [rowing](http://localhost:5173/guide/#skiff) or
[building from a photo](http://localhost:5173/guide/#image). The guide loads
the chosen photograph. Opening the room starts the game session.

Try these starts for different parts of the living world.

- [Wildflower Meadow](http://localhost:5173/guide/#meadow) opens a close view of the grass beside a river. Walk east and turn the camera back toward your tracks.
- [Meadow Ford](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.22.-16&weather=live&hour=8.4&season=summer&toward=north) leads north through the river arch. Wade or take a skiff.
- [Reef Garden](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-16.29&weather=clear&hour=15.8&find=deep) offers a dive among coral. Hold **X** to descend and tap **V** for first person.
- [Squall Reach](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-11.-12&weather=rain&sea=squall&hour=15.5&toward=north) starts over a deep shelf. Board with **F** and row through the rain.
- [Open Channel](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.6.8&weather=clear&hour=14.8&sea=windsea&toward=north) crosses from shore into open water. Board with **F** and hold **W** to row from 6, 8 through 6, 9 to 6, 10.
- [Storm Road](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-3.1&weather=front&clouds=anvil&hour=14.2&find=storm) demonstrates a passing tornado in a local preview. Use Live weather or the atlas lookout for the actual world storm.
- [Kitchen Garden](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-12.18&weather=clear&hour=16.7&season=summer&roots=1&find=garden) faces the kitchen beds. Choose one of 31 seeds with **I**. Walk up to a ripe crop, press **F**, step onto the picked bed and use **I → Plant now** within 15 seconds. Leaving the plot alone lets the same crop regrow.
- [Wild Orchard](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-16.16&weather=live&hour=16.4&find=tree) has harvestable figs, dense layered crowns in summer and winter snow on the slope.
- [Cinder Grove](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-88.-94&weather=live&hour=17.6&season=summer&find=tree) has a meadow orchard. Press **V** to aim, **R** to light dry fuel and **F** within reach to douse a fire.
- [Ember Foundry](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.4.-17&weather=fair&hour=16.98&find=smithy) takes steel through furnace, casting, forging and welding to launch a rocket. The **F** prompt follows the shared operation.
- [Ice Crossing](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-9.-16&weather=clear&hour=15.5&find=fall) has a seasonal frozen spring. Dash on thin ice to fracture it in live cold conditions.
- [Molten Ravine](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-6.0&weather=fair&hour=17.45&season=summer&find=vent) has flowing lava and ash in a lethal trench. Approach its rim and tilt the camera down.

Launch links choose the room and an initial heading (`toward`) or landmark
(`find`). The same browser guest can revisit different rooms. Movement and
camera control remain available immediately after playable arrival. All
starts share the same generated geometry and multiplayer authority.

### Shader areas

Each of these places demonstrates one kind of shader. The world seed decides
where they are, so they turn up all over the map. The rules for that are in
[game_sim](../server/sim/src/mobpit), which the server and the renderer share.
The shaders are in [src/render](src/render). To add an area, write a rule and a
shader, then use the rule where the renderer builds or draws a room.

| Area | What it shows | Where it is decided | Shader |
|---|---|---|---|
| [Northern lights](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-4.-5&weather=clear&hour=23&season=winter) | Marched curtains of light, reflected in the water | `wonders::aurora` | `aurora.wgsl` |
| [Glowing lagoon](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-7.2&weather=clear&season=summer&hour=22.5) | Light where the water is disturbed | `wonders::plankton` | `water/surface.wgsl` |
| [Fallen star](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.0.-10&weather=clear&season=summer&hour=18.6) | A black hole that bends the finished picture behind it | `wonders::fallen_star` | `star.wgsl` |
| [Dunes](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-4.11&weather=clear&season=summer&hour=17) | Wind ripples, and footprints that fill in | `wonders::sand` | `soil.wgsl`, `tracks.rs` |
| [Crystal hollow](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.4.-4&weather=clear&season=summer&hour=20) | Facets seen inside the crystal | `wonders::crystal_hollow` | `glaze.wgsl` |
| [Living stones](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.0.-7&weather=clear&season=summer&hour=17) | Reaction and diffusion, simulated on the GPU | `wonders::living_stone` | `growth.wgsl`, `masonry.wgsl` |
| [Ink and neon worlds](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-2.-1&weather=clear&season=summer&hour=11&toward=west) | A whole room redrawn after it is lit. Its gates show it from outside | `wonders::look` | `look/` |
| [Mountain passes](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-3.-13&weather=clear&season=summer&hour=10) | Granite, sandstone, slate and basalt without a texture | `upland.rs` | `stone.wgsl`, `vista*.wgsl` |
| [Caverns](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.8.-1&weather=clear&season=summer&hour=11&toward=east) | Crystals that split light, a dripstone roof and a pool, in a room under the hill | `cavern.rs`, `cavity.rs` | `grotto/` |
| [Old wood](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.4.0&weather=clear&season=summer&hour=9.5) | Leaves that let the sun through, shafts of light, fireflies | `wonders::wood` | `wood/` |
| [Portal and temple](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.4.-1&weather=clear&season=summer&hour=10.5) | A window onto another map, with mirrored floors and folding walls | `portal.rs`, `temple.rs` | `temple/` |
| [Mason's wall](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.1.-1&weather=clear&season=summer&hour=9.5) | Stones that come out one at a time, and a wall that falls when too few are left | `ruin.rs` | `ruin/` |
| [Mason's cottage](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.2.-2&weather=clear&season=summer&hour=9.5) | A house of stone and oak that keeps the rain out, until its walls no longer carry the roof | `ruin.rs` | `ruin/` |
| [Coppercross](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.20.-60&weather=clear&season=summer&hour=16.5&toward=north) | A destructible market city with walkable interiors, residents and seven ways to ride | [Street plan](../server/sim/src/mobpit/city.rs), [architecture](src/architecture/city.rs), [driving](../server/sim/src/mobpit/street.rs) | [city.wgsl](src/render/city.wgsl), [traffic.wgsl](src/render/traffic.wgsl) |

A mountain, a cavern or the temple changes the ground itself. Movement,
collision and the picture all read its height from `upland.rs`. A portal
leads to a room of the same grid so far away that nobody walks there, which is
all that a second map is.

An old wall is made of stones, a cottage of stones and timber, and each piece
of 7 cm voxels. `distributed_game_world::masonry` holds how the pieces are laid,
how strong stone, oak, mortar and pegs are, how much weight each joint carries
and what a blow breaks. The authority of a room runs the
physics of what comes loose, and what is broken stays broken. A client is told
which stones are gone and where the others lie. It draws them as smooth stones
and straight timbers, never as cubes, and walks against the same shapes as the
authority. From more than 12 m away a whole piece is drawn as only its visible
sides, which looks the same with about a sixth of the triangles.

### Local lights

At night, windows, lanterns and vehicle beams in Coppercross use the
[shared light grid](../../../distributed_game_three/lighting.md).
The renderer projects lights after the camera moves and room coordinates
change. Each fragment looks up its own depth. Wet streets use those same
lights for highlights. A window's power controls its direct reach between
10 and 16 metres. Its glow in rain and fog extends eight metres.
Participating media gather a separate list along the full camera ray and
stop at the visible surface. Rooms keep their own window
and daylight model.

The grid also carries the light from combat effects and [hearths](ports/fire.md).
The [surface shader](src/render/local_lights.wgsl) reads the normal,
roughness, metallic weight and transmission that each material supplies.
The room, plant, character and vehicle shaders keep their own pigments,
reflections and sunlight.

To compare clustered and exhaustive lighting on the same camera, run
`node --test tests/mobpit-local-lights-browser.mjs` in
`examples/game/client` after building the renderer and generating the
client. The test mounts the renderer directly in headless Chromium and
does not need a running gateway.

### Walking Coppercross

Start at the market in `pit.20.-60`. The gold compass northeast of the
crossroads marks the guild hall. Walk in, turn left and go up the short
flight. Cross the gallery at the back of the hall and take the stairs on
the right. On each landing, walk around the railing toward the back of
the building to climb again. The hall has six full floors above the gallery.
Press **V** to look around in first person or **Y** to watch dusk fall.

The compass switches to a north-up floor plan as you enter. The label
matches the brass number on the landing. **UP** and **DN** mark the
ends of usable flights. A broken flight loses its markers. Press **M**
for the street map and **Escape** to return to the floor plan.

Every shop and inn has a front door, a back door into a lane and a stairwell
on the left as you enter from the street. Look for the open book, crossed
needles and tankard on the hanging signs. The floors, furniture, windows
and street share one space. You can look down from the gallery, walk
straight through the ground floor or shoot through both doorways.

To make another entrance, face the stonework beside the front door, fire
with **R** and strike it up close with **Space**. A broken section opens
for everyone. Stairs, stock and furnishings can break too. Bring down
enough load-bearing wall or destroy the floor joists and the unsupported
storeys collapse. Two piles of broken masonry settle on the last surviving
floor, leaving the central aisle clear. You can climb the broken courses,
take cover behind them or clear them with a weapon or vehicle. Smaller
chips are decorative. The mason's cottage southwest of the crossroads
uses individual stones and beams with physics.

The default seed places 153 multistorey buildings and the cottage across
25 streamed rooms. The generator surveys a five-by-five site every 80
rooms, avoiding the starting region, mountains and open sea. The street
continues across each open room edge. Perimeter gates lead into the country.

The two illuminated clocks on the Guild Hall follow local game time. Look
for the brass lamps inside, the standards hanging from the gallery and
the guards below the upper windows. Each fitting belongs to the wall,
counter or railing that holds it. Slate roofs and rooftop tanks mark the
north side. Gables and timber guards are common in the west. The eastern
and southern streets have painted shutters, balcony rails and planters.

The server, browser predictor and renderer share the seeded Rust plan.
Each room stores two damage bits per member, up to 512 bytes for a ruined
block and zero for an intact one. The room restores damage from its
snapshot. WebGPU draws the street and buildings in a shared mesh. Nearby
rooms include the interiors, stair cuts, window reveals and shop displays.
Farther out, the same plan supplies street facades and a simpler skyline.
In clear weather the view reaches 76 m in the center and tapers to 49 m at
the edge of town. This uses the existing room window.
WGSL shades the paving, brick courses, timber, glazing, stock and fabric.
The buildings, road furniture and vehicles use procedural geometry.
The atlas thumbnail comes from the running demo.

### Driving and skating

Open **M** at the market. Point or tap to identify a building or a parked
ride. Amber marks cars and trucks, yellow marks a taxi in service, and
mint marks lighter rides. The map shows live vehicles in the rooms you can
see. The default seed starts with 123 parked rides and 16 taxi routes.
All seven kinds of ride are available at the market.

| From the market crossroads | Where to look |
|---|---|
| North | Red car on the right beside the guild hall, inline skates on the left |
| East | Bicycle and moped on the south curb, occupied green car on the north curb |
| South | Motorcycle on the west side, skateboard on the east side |
| West | Delivery truck on the north curb, yellow cab stop on the south side |

Wait just west of the crossing and tap **F** beside a stopped cab for a
ride. The driver waits for passengers to settle, yields to walkers and
vehicles, and stops again in the service lane behind the cottage. Press
**F** there to get out. Each autonomous route stays in one block. A cab
taken over by a player can travel anywhere and stays where it is parked.
The room saves route progress and does not replace a cab that left.

Stand beside a ride and press **F**. Your character steps to the door or
saddle before the controls engage. **W** accelerates, pedals or pushes.
Release to coast. **S** slows you down and then reverses. Steer with
**A** and **D** while looking around. **V** switches between the chase
camera and the view from your seat. Hold **Space** to brake. **E** or
**Shift** pulls the handbrake in a car or truck.

Stop and tap **F** again. The person steps out on a clear side and the
vehicle stays where it stopped. If both sides and ends are obstructed,
move to a spot with room to get off. The receiving room saves parked
vehicles, including their heading, elevation and damage, through room
sleep. Anyone can take the wheel from there.

A car seats four and a truck seats two. Approach a stopped, occupied cab
and press **F** for a free seat. Stand behind the front door to favour the
rear bench. The driver waits for the last door to close. Passengers can
look around and leave at a stop. They travel with the driver across room
boundaries. To pull someone out, stand beside their door and press
**Shift + F**. The room checks the reach, speed and landing first.

To try this alone, walk east from the crossroads past the guild hall.
The green car by the north curb has a driver and someone in the back.
Stand by the front left door on the road side and press **Shift + F**.
The driver steps out, recovers and walks away. Press **F** after the
door closes. The rear passenger stays in the car while you drive,
even if you park it in another block. Other cars and trucks have a
mix of empty and occupied seats.

On a standard gamepad, use **Y / Triangle** to get on or off and steer
with the left stick. **LT + Y** pulls an occupant out. Squeeze **RT** for
power or **LT** to brake and reverse. **X / Square** applies the brakes
and **B / Circle** pulls the handbrake.

For a first drive, take the red car north past the guild hall. Try a
low-speed turn at the next crossing, or keep going into the countryside.
You can drive across pavements, yards and room boundaries. Rocks, steep
slopes, deep water and walls still matter. Each car wheel follows the ground independently. A hard corner impact
can flatten a tyre or put out one headlamp. The seats and steering wheel
stay visible through the glass after you get out. The bike and motorcycle lean,
the skateboard carves and the inline skates alternate strides. Enable
sound under **B → Play & sound** to hear the engine change gear, tyres
on different surfaces, bicycle freewheels, skate wheels, door latches
and impacts.

The Rust simulation and WebAssembly predictor share steering, powered
and braked tyre forces, limited lateral grip, drag and the effect of slopes.
Braking hard can lock the wheels. The handbrake locks the rear axle while
the fronts keep turning. On dirt, adding power can spin the driven wheels.
Skid marks fade within 24 seconds. Dirt keeps the latest 32 pairs of
grooves per room. The server joins straight sections, saves them when the
room sleeps and sends them to later visitors. Spin digs deeper. Wheels
sink into the tracks and meet more rolling resistance. Walking, drainage
and the terrain mesh use the coarser half-metre soil grid. A blast can
erase tracks, break through the asphalt and leave a physical crater.
Parked vehicles settle with the bed. Intact foundations keep their support.

A glancing blow can scrape one panel. A harder crash buckles neighbouring
panels, pulls the steering off line and can cost engine power. Impacts can
shove other vehicles, knock over street furniture, break a water pipe or
damage a wall. Steering, wheel spin, hinged doors and cranks share a pose
with the hands and feet of the Vesper rig. The chassis rolls above the
tyre contact points. The inside front wheel takes the tighter turn.

The street population uses the bundled open-source Vesper generator and
fitted clothing. A block seed selects outfits, faces, builds and routes.
Up to twelve nearby walkers follow the world clock, wait at crossings
and recover from impacts. Players and combatants hit by vehicles also
take damage and knockback.

When a city loads, the renderer submits a single invisible triangle for
each material used along the road to the forest and shore. These draws
let the GPU compile the pipelines before the first drive. The temporary
meshes are released after submission. The client samples controls at the
room tick rate even when the GPU queue is full. Hardware can have two
frames in flight. A software adapter gets one.

The renderer checks each resident and their shadow against the camera
before drawing the full rig. Three-rs calculates a garment's bounding
sphere by posing its vertices on the CPU. The crowd shares a budget of
8,000 vertices per frame for new bounds, with one larger part allowed to
use a frame on its own. Clothes remain visible while their bounds are
pending.

When you drive, the client looks ahead along your velocity for up to one
second, stopping at the first room edge. This wakes the next room early,
including when you reverse or slide. While the transfer is pending,
the car can use the watched block's walls, parked vehicles and terrain
cuts. If the street appears before the first observer packet, prediction
uses its seeded walls and parking until the live report arrives. The camera
stays in the original frame until the room signs the transfer. If the next
block is missing, the client keeps the current room's limits. The server
always decides where the car ends up.

Each room accepts 90 outstanding inputs. When more than 45 commands
await a reply, the client gradually sends fewer repeated pedal and
steering samples. It continues to sample the controls at 30 Hz and keeps
four spaces for changes such as braking and releasing the pedal. The last
few repeats stretch over several frames. A steering or pedal change
interrupts that interpolation. A slow room can still slow the drive,
and the car has to wait if the full replay budget runs out.

Press **O** to inspect the GPU queue and the most recent ride. The
maxima measure time between animation callbacks, time between submitted
frames, CPU time through submission, time until the queue signals completion
and time between acknowledged inputs. The last reading, `hold`, measures
how long the car stayed in place while the simulation reported at least
2 m/s of motion. The page also exposes these in
`window.mobpit.feel().ride` in milliseconds. Switching tabs suspends the
measurements.

### Excavation

Try two **Z** shots from the [riverbank](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.5.4&toward=west&hour=10.5&weather=clear&season=summer&grass=lush).
The first strips away paving and grass and exposes the soil. Blow through
the bank to watch water advance. Deep inland cuts start to seep when
the unlined bed drops below the water table at −7.5 m.

**Shift + Z** fires a demolition charge at the same target. Its horizontal
reach is about 5.3 m compared with 2.85 m for a regular charge. The room
cuts one bowl, then settles the banks and checks which roofs still have
support. Ice over bedrock can break even when the bed stays put.

In [Old Wood](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.4.0&toward=west&season=summer&hour=15&weather=fair&grass=lush),
holster your weapon and press **Shift + X**. Walk down the ramp, switch
to first person with **V** and aim straight ahead. A second **Shift + X**
extends the passage under the road. Look up and press **Z** to blow out
a skylight, or aim uphill at the far wall and press **Shift + X** to
cut a way out. Breaking into the river can flood the passage.

[Loose earth](../server/sim/src/mobpit/earth.rs) has up to 110 layers of
50 × 50 × 10 cm voxels. [Solid spans](../server/sim/src/mobpit/earth/column.rs)
leave room for up to five passages under the same road. The
[simulation](../server/sim/src/mobpit/earth/gallery.rs)
checks for overlapping rock leading back to a bank after every cut.
Cutting away the supports can bring a roof down. The
[mesh](src/terrain_mesh.rs), collision boxes and [third-person camera](../server/sim/src/mobpit/earth/camera.rs)
use the same remaining spans. Shallow cuts retain the original compact
format. A deeper stack adds the thickness and spacing of the remaining rock.

Open cuts, covered passages and water connections cross room boundaries. Both sides
share the [same soil samples](../server/sim/src/mobpit/earth/border.rs)
for two metres either side of an opening. Late reports cannot refill a
cut with soil. Bedrock, corners, crags, caverns,
temple floors and fixed foundations stay solid.

[Water](../server/sim/src/mobpit/earth/water.rs) flows in steps of
100 ms. Each millimetre over a post represents a quarter litre.
An isolated pond spreads the same volume over its new bed. Only
groundwater, flowing rivers and the open sea can supply more. Neighbours
acknowledge cumulative transfers so a retried message cannot add the
same water twice. The room replicates local surface heights separately
from the cuts. The [water material](src/render/water/pools.wgsl)
interpolates between samples and shades the moving front on the
resident mesh. Joining a room mid-flow starts at its current levels.

On receipt, the movement and aim caches use the authoritative soil.
Movement also checks the replica on the first replay of a new tick
because reconciliation runs before delta listeners. The delayed view
of a remote player cannot put an older roof back into either cache.
On its next frame the renderer rebuilds the bed, clips paving and vegetation, and
surveys the new shoreline. Dust, clods and spray play only on live hits.
Floating ice is clipped to the same shoreline. A charge can break the
ice above it even at bedrock. In freezing weather the newly flooded
part of a cut uses the same 44-second thaw as a broken ice plate.
The plant shader checks a 2 KiB visibility mask for the room so each
uprooted plant disappears as a whole. An intact room keeps the same
placement and wind phase. The chart samples the edited triangles, marks
sealed depressions as dry and hatches walkable roofs. Tap a cut or roof
to see both profiles through the selected voxel. The pin stays live even
if another player changes only the ceiling.

After a device loss the Babylon client reads the room's current cuts
before replaying pending movement. Its [ground mesh](../client/src/mobpit/fallback-earth.ts)
uses the same floor, roof intervals and drainage survey. Intact roofs
keep their original topsoil and roads. When paving or vegetation loses
support, Babylon removes those triangles from the draw list and keeps
the original vertices on the GPU. A dry cut away from the shoreline
also reuses the water mesh. The camera fits inside the passage for
each draw and releases the original orbit on exit. Swings and slam
warnings use the attacker's floor and stop at cover. Both clients send
quiet inputs until the first playable frame on arrival or reconnect.
The habitat setting **Explore quietly until I attack** survives a renderer
switch. Walking through a doorway keeps live controls. Babylon uses the
fixed basin level without seasonal ice or moving water.

With the demo built, run
`cd client && node --test tests/mobpit-earth-browser.mjs` from the game
directory to check two WebGPU players, a late join, roof collapse and a
doorway round trip. A cut inside a room stays there. A cut through a
doorway must have the same depths and water on both sides. Set
`MOBPIT_WEBGPU_SWIFTSHADER=1` for the software WebGPU run.
Run `cd client && node --test tests/mobpit-fallback-earth-browser.mjs`
to destroy a real WebGPU device after digging and continue the tunnel
in Babylon. The other cases check paving and plant removal, open a
crater across two doorway markers, break a roof and flood the exposed bed.

The [shader gallery](http://localhost:5173/shaders/) shows eleven effects on
their own, with one WGSL file for each and no game around them.

### Controls

| Key | Action |
|---|---|
| WASD | Move, swim, row the skiff or drive a street vehicle |
| E / Q | Dodge while moving, dash or break thin ice, jump or hold to fly with Skyweave |
| U | Open or close character creation and equipment |
| F | Interact, harvest, douse, operate a workshop, board or leave a skiff, take or park a ride |
| X | Hold to dive in deep water, release to surface |
| Space | Strike on foot or brake while riding |
| Shift | Hold to guard or press just before impact to parry |
| R | Fire a laser |
| Z or L3 (left stick click) | Fire an impact charge five metres ahead, or at the crosshair in first person |
| Shift + Z | Set off a demolition charge at the same target as Z. It needs five seconds to recharge |
| Shift + X or LT + L3 | With weapons holstered, dig a tunnel from your feet. Aim uphill to cut an exit |
| V / H / O | First person or orbit, hide the interface, diagnostics |
| I | Browse seeds, choose a variety or replant a harvested bed |
| L | Point to the next landmark, including surveyed diving pools and nearby wildfires |
| B / T / Y | World controls, cycle local weather, change solar hour |
| M or minimap | Find streets and parked rides or chart water, ice and wildfire. Zoom with + or −. Close with M or Escape. |

The **B** panel offers three tabs.

- **Sky & sea** shows the live forecast and offers solar time, clock rate,
  season, weather, authored cloud formations, wave presets and shoreline controls.
  Select a formation, then **Shape clouds** to edit bearing, spacing, density,
  height and high wisps. Copy the URL to share your [sky settings](ports/weather.md#shape-clouds).
- **Land** offers [grass fields](#grass-fields), planting, masonry, hearth profile and palette, root cutaway,
  [local image sampling for the landscape](ports/caldera.md#landscape-materials-from-an-image),
  an [editable facade and GLB export](ports/architecture.md#export-a-reference-building).
  **Mark house** points to a suitable foundation, including across multiple room edges.
- **Play & sound** offers quiet exploration until an attack, lightning flashes,
  and opt-in stereo audio and volume. Fire, tornadoes and other hazards still
  affect an exploring player.

Choose **Use live weather** in the atlas or sky panel to follow the shared
world clock. Solar, weather, season, wave and
other presentation overrides change the current view. Water levels, ice
support, current, damage, fire spread, harvests, workshops and ownership follow
the authority. The live tornado warning appears near a damaging vortex even
when local weather or reduced motion hides its funnel. Sound begins on an
explicit gesture. See [interactions](ports/fire.md), [weather](ports/weather.md)
and [sound](ports/sound.md).

### Grass fields

On WebGPU, enter [Wildflower Meadow](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.2.-7&weather=clear&hour=16.4&season=summer&toward=east&camera=close&grass=lush)
or [walk the hillside](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-22.15&weather=clear&hour=16.3&season=summer&toward=north&camera=close&grassWind=1.4).
Every Habitats room uses the same [terrain survey](src/habitat/grass.rs).
It leaves room for paths, foundations and crops. Wind, snow, changing water
levels, scorch and the season affect the standing grass.

On a first visit, select **Create character** to close the fitting room.
Look for separate blades around the player's legs. In the browser console,
`window.mobpit.renderer.grassStats()[4]` reports the candidate triangle budget.
The GPU drops stems outside the view or excluded by the terrain, density
and weather before drawing. The game never waits for those counts.
The ground is drawn without textures from files.

Compare the rise in [Cinder Grove](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-88.-94&weather=clear&hour=16.4&season=summer&camera=close&grass=lush)
with the margins of the water. Exposed leaves bleach from the tips. Cured
stems turn to straw, lean into neighbouring tufts and darken in rain.
Sheltered growth stays greener. Pull the camera back to see the same
patches on the ground beyond the blade cutoff.

Grass colour follows the [seasonal fuel survey](../../../distributed_game_world/src/grass.rs)
and local exposure. Treat it as a clue. Wet straw can resist ignition and
dry litter can carry fire under green leaves. Local weather and season
previews leave the shared fuel and burn history alone.

![Wildflower Meadow in spring and autumn, with the same slope in summer, autumn rain, winter and snow](ports/grass-seasons.webp)

To compare the same hillside, open [Wildflower Meadow at 15:24](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.2.-7&weather=clear&hour=15.4&season=autumn&toward=east&camera=close&grass=lush).
Keep the camera still and change **Season** and **Weather** under **B → Sky & sea**.
Look for the straw around the pink flowers and the green growth near water.

**B → Land → Grass fields** adjusts density, variety, height, wind and
contact. **Local mix** grows meadow rye among clumps of fine fescue and
broad, arching woodland oats. Dry, shaded and open ground favour different
plants. Override the mix in **Variety** to compare their silhouettes.
The URL records `grass=off|low|normal|lush`, `grassForm=local|rye|fescue|oat`,
`grassHeight=0.5…1.6`, `grassWind=0…2` and `grassTouch=0|1`.
Use `camera=close` for a low starting
orbit. Reduced motion stops gusts and drifting husks. Brush marks are local
to the viewer. A winding-up enemy clears the sightline to its damage ring
even when contact is disabled. Grass never changes movement or the hit area.

| Density | Peak candidates per m² | Cutoff |
| --- | ---: | ---: |
| Low | 380 | 27 m |
| Normal (default) | 740 | 36 m |
| Lush | 980 | 37 m |

**O** shows the four candidate counts, triangle budget, draws, visible tiles
and clipped workgroups. The budget includes candidates rejected by the
[compute pass](src/render/grass/grow.wgsl). The renderer prioritizes nearby
tiles and caps work at 6,144 groups of 64 per frame. The [GPU packer](src/render/grass/pack.wgsl)
writes each pair of ribbon levels from opposite ends of one buffer range.
A blade can move to its coarser mesh as soon as the extra rows coincide,
even when its neighbours still need them. Flower dots retain their supporting
row, and the separate head mesh stops drawing at zero scale. The GPU supplies
the instance counts for all five indexed indirect draws without a CPU wait.
Off skips dispatch and drawing, keeping about 19.7 MiB of GPU buffers
allocated for switching density without reloading.
The grid and WebGL 2 paths retain their existing ground cover.

The [Grassworks demo](https://grassworks.techredux.co/) provided visual
direction. The [field model](../../../distributed_game_world/src/grass.rs),
geometry and shaders are original Rust and WGSL. No Grassworks package or
assets are required.

<a id="how-a-water-crossing-works"></a>

### Water crossings and surface interaction

The low-water datum is **−0.48 m** below the plain. Inland basins can reach
**−1.20 m**, with exposed reefs excavated down to **−3.60 m**. Rain, delayed
upstream discharge and snowmelt add up to **0.26 m** to the datum.
[Drainage](../server/sim/src/mobpit/drainage.rs) uses the signed regional survey,
shared inlet geometry and graded banks. Foundations, hazard lips, ramps and
wall corners retain stable support. Adjacent owners agree on the entire
handoff overlap. The shared terrain step follows the surveyed triangle and
preserves ordinary collisions and falls.

Two strongly marine approaches open the shared edge between corner rocks.
Wholly offshore rooms leave space for swimming and rowing across the entire
shelf. They retain encounters and reef life. Drier banks, hazard ends and
reserved encounters keep their ordinary constraints. Crossing, parking and
rejoining use the same open-lane mask.

Players wade on the bed or swim when water depth exceeds 1.04 m. Hold **X**
to dive where depth exceeds 1.69 m. Current and ice thickness come from the
actual local water contact. **F** boards a skiff in at least 0.42 m of liquid
water with hull clearance. Its draft and support govern beaching and leaving.
The skiff uses a larger collision envelope, so it must fit the doorway and
clear obstacles. Load and dash can fracture thin ice. Shared plates and
windborne embers retain bounded, durable seam history through dormant rooms.
See [water](ports/water.md) and [room seams](ports/seams.md).

The WebGPU skiff uses nine surface probes for heave, pitch and roll. The
seated rider shares the hull's attitude. Paired wooden oars pivot in fixed
oarlocks and the two hands follow their handles through each stroke. The sword
is stowed between attacks. Stroke effort follows velocity relative to the
water, so drifting with the current settles the oars. Water contact drives
surface pressure, the bow rise and compensating trough, breaking foam, spray,
footfalls and world-anchored wakes. An active oar sweeps the actual surface,
with submerged blade contact producing ripples and spray. Wake history and emitted splash contacts
survive a turn or room cut. Underwater lighting and audio follow actual depth.

[Waterways](../client/src/mobpit/map-view.ts) shows the surveyed bed in both
renderers. The north-up map uses pale teal for shallows and darker blue for
deeper channels. Tap to pin a depth measurement, or clear the pin to follow
your player. Choose **Passage** or tap a shared opening for ten-metre sections
along and across the banks. Measurements use the still-water stage and the
bed triangles. Waves, foam and a bridge above the bed have separate visual
and collision behavior. A fully submerged, continuous sampled path reads
**Flooded passage**. The map cache limits resident tiles to 196.
In WebGPU Habitats, the chart places fires and cooling scars at their
surveyed fuel sites. Cycle **L** for the nearest active fire within 52 m.
A marked site can be across the next doorway.

### Shared systems and visual ports

The renderer streams detailed presentation within its 5×5 room window.
The authority and prediction compile the shared world with presentation
features disabled. The linked notes retain upstream revisions, numerical
coverage and detailed implementation limits.

| System | Notes |
|---|---|
| Vegetation, rooted plant communities and burn recovery | [Botany](ports/weeds.md) |
| Settlements, masonry, local facades and materials | [Architecture](ports/architecture.md), [materials](ports/caldera.md) |
| Solar atmosphere, clouds, spatial rain and snow, lightning and tornadoes | [Weather](ports/weather.md), [precipitation](ports/precipitation.md), [storms](ports/storm.md) |
| Spectral waves, drainage, shore wetness, breaking surf, ice, underwater optics and vessel wakes | [Water](ports/water.md) |
| Wildfire, aged lightning scars, ember handoff, lava, ash and metalworking | [Fire](ports/fire.md), [fuel and burnout measurements](ports/fire-behavior.md), [seams](ports/seams.md) |
| Rust stereo weather, thunder, water, workshop and street audio in an AudioWorklet | [Sound](ports/sound.md) |

See [port evaluation](ports/evaluation.md) for integration coverage, performance
measurements and remaining limits. GPU-accelerated waves, volumetric clouds,
lightning, full water optics, volcanic and workshop effects and the procedural
audio guest use the WebGPU Habitats presentation. Babylon Habitats uses native
scene meshes, CPU water and a sampled sky with simpler shaders. Both renderers
share the movement and room authority. With the optional renderer module
missing, the Babylon grid remains playable.

## Storage, remount and recovery

The browser stores its guest identity, chosen name and wake preference in
local storage when available. World presentation controls update the URL.
Local image authoring works on the device and can survive a renderer remount
within the same page. Audio is opt-in for each document.

The Babylon [room worker](../client/src/mobpit/room-worker.ts) persists only the pure
terrain height grid. Its versioned IndexedDB database uses 128 slots and a
64 KiB entry limit, keyed by seed, signed coordinates and a hash of the Wasm
content. Layouts and live entities are regenerated or supplied by the network.
Blocked workers or unavailable storage fall back to pure generation on the
main thread. Atlas/map previews do not create live room subscriptions.

An authority stores its room snapshot, including combat, crops, ice, workshop
and per-metre wildfire state. Live rooms exchange brief ground contact and
one-shot water disks. A durable seam cell merges expiring fractures and embers
without starting cold-room tick chains. Cached renderer observations age when
a room leaves observation. The next authority snapshot reconciles them.
See [seams](ports/seams.md).

WebGPU initialization, frame or device failure closes the current session and
navigates to the same room and presentation on Babylon using the stored guest.
Normal navigation disposes the scene, GPU resources and listeners. Renderer
remount preserves controls and starts a fresh presentation for the same live
player. A browser with a blocked shared WebGPU swapchain may fail before the
first playable frame.

<a id="three-rs-wasm-caveats-for-a-later-meridian-port"></a>

## Pinned renderer caveats

- The `three-rs-wasm` git dependency vendors a patched wgpu 26.0.1. Cargo ignores
  patches inside a git dependency, so this project uses stock wgpu 26.0.1. Its
  basic canvas path works with the stock build. Layered 3D slice attachments,
  subgroups and WebXR helpers depend on the vendor patch.
- `Renderer::new` owns its device and the browser canvas owns its surface.
  The WebGPU Habitats directional light targets the current scene and uses a
  2048² shadow map. Custom WGSL casters need a matching depth program.
- Indexed geometry supplies the cylinders, capsules and cones. Actor joint
  poses use the same deformation in colour and shadow programs. The shared
  collision step remains independent of scene geometry and rigid-body physics.
- The grid presentation uses authored colours, unorm output and radial fog
  matched to Babylon. Habitat materials and atmospheric tables add their own
  optical response.

<a id="verify-the-generator"></a>
<a id="native-webgpu-browser-verification"></a>

## Verification

After generating the client, the following native checks exercise shared
simulation, world numerical models and renderer code without a GPU.

```sh
# From the repository root
cargo test -p distributed_game_world --all-features --all-targets
cargo test --manifest-path examples/game/server/Cargo.toml -p game_sim -p mobpit_rooms
cd examples/game/renderer
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --target wasm32-unknown-unknown --all-targets -- -D warnings
```

From `examples/game/client`, `npm test` includes native/Wasm prediction and
pure-function parity, movement, handoff and authority cases. `npm run test:water`
checks the shared bed and ten-metre passages. Add `-- --sweep` for the extended
signed-world drainage, foundations, collision and handoff survey. The
`mobpit-seams-headless.test.mjs` and `mobpit-wildfire-headless.test.mjs`
scenarios exercise actual celld room lifecycle and environmental interactions.

The opt-in Chromium suites start independent temporary celld and gateway
instances. Prepare the demo and renderer from the repository root, then run
from the client directory.

```sh
examples/game/run.sh build
cargo build --manifest-path examples/game/server/Cargo.toml
examples/game/renderer/build.sh
cd examples/game/client
npx playwright install chromium
CELLD_BIN="$(../../../scripts/celld.sh check)" \
  GAME_DEMOS_BIN="$PWD/../server/target/debug/game-demos" \
  CELLD_ESBUILD="$PWD/node_modules/.bin/esbuild" \
  npm run test:webgpu
```

The suite checks 37 atlas starts, exploration without admission, landmarks,
storms, controls, opt-in sound and a flooded WebGL 2 crossing. It compares
the moving server ghost with the authoritative replica across twelve
doorways, delaying one Welcome by 500 ms to catch accumulated input lag.
Tests also cover persistent storage, renderer recovery, device loss,
remounting and effect reuse. The city tests climb the guild hall and
verify shared damage. The traffic tests drive all seven rides and follow
a car between players across a live block boundary.

With the same environment, run `npm run test:streaming` for WebGPU arrivals
and repeated handoffs. Run `npm run test:fallback` for worker caching,
unavailable workers and renderer recovery. Use `npm run test:webgpu-parity`
for the grid comparison and the [Three scene example](../three_scene/).

To measure the WebGPU client with the same environment, run `npm run perf:webgpu`
in the client directory. Select routes with `npm run perf:webgpu -- grid crowd meadow sea storm`.
Use `npm run perf:webgpu -- retina` to orbit the Habitats entrance for 1,080
frames in a 1728×1030 viewport at 2× device scale. The report includes FPS,
frame intervals, the number of callbacks deferred by a full GPU queue and
each change in drawing resolution. Compare runs on the same display and
GPU, since refresh rates and available graphics capacity vary.

Set `MOBPIT_CHROMIUM` to the Chrome for Testing executable for the browser
version you want to measure. Browser versions can differ substantially on
the same GPU. On Apple Metal with Chromium 159, returning a struct directly
from each WGSL switch case slowed the Habitats building and foliage passes
even when the affected material was out of view. Assign the result in each
case and return once after the switch. Check the entrance and Coppercross
when changing those shaders.

Use `npm run perf:webgpu -- drive` to take the market car to the shore and
reverse back. This measures the entire trip across six room transfers.
The report includes frame intervals, the longest GPU and server delays,
each transfer time and the number of inputs replayed by the next room.
`ride.draw` measures the longest gap between drawings. `longestHoldMs`
measures the longest span of repeated drawings with the chassis stationary
to within one centimetre while predicted speed is at least 2 m/s.
Use `MOBPIT_DRIVE_LATENCY_MS=150 npm run perf:webgpu -- drive` to delay
room traffic throughout the drive. To test a slow first crossing, run
`MOBPIT_DRIVE_DELAY_MS=11000 npm run perf:webgpu -- drive`. Only the first
driver admission is delayed. The benchmark requires the same car to make
all six crossings and checks the replay against room capacity. With an
injected delay, a second without a draw fails the run. For injected delays
of up to 12 seconds, a second in place at a reported speed of at least
2 m/s also fails.

The `crowd` scene adds eight synthetic Vesper players around the local player
on the client. It exercises the renderer with a single authority connection.
Each headless 1440×810 run waits for the player model and a playable frame.
The five stationary routes report 360 submitted frames each after warmup. `cpuMs` covers the game
callback, `syncMs` and `renderMs` measure the two Wasm calls within it, and `intervalMs`
includes display pacing. GPU work continues asynchronously. The benchmark
counts WebGPU calls, buffer upload bytes and direct triangles across all passes per frame in a
separate sample. It reads back the final grass draw arguments as
`indirectTriangles` after timing. `oceanCompute` identifies whether the GPU
is running the spectral ocean. Compare repeated runs on
the same adapter, viewport and build profile. Live mobs and weather can vary.

For a longer water route run `npm run test:webgpu-channel` with the same
environment. It boards a skiff in Open Channel, steers north two rooms and
rows back three times. Set `MOBPIT_CHANNEL_TRIPS=12` to reproduce the
longer 48-crossing run. It checks the order of all crossings, player
survival, hull clearance, wake history and rider alignment throughout. The
report includes frame intervals, the slowest interval within the first
second after any crossing, minimum health, peak drawn triangles, resident
plant rooms and Wasm memory at each turn.
These measurements depend on hardware and are logged separately from the
gameplay assertions.

The shooting soak reports frame rate, Wasm memory, collected JS heap and
Chromium renderer/GPU RSS. `MOBPIT_WEBGPU_SOAK_S` defaults to 120 seconds.
`MOBPIT_WEBGPU_SCREENSHOTS` saves captures to a supplied directory.
`MOBPIT_CHROMIUM` selects Chromium, and `MOBPIT_WEBGPU_SWIFTSHADER=1` enables
ANGLE SwiftShader for headless machines. Chromium on Linux needs
`--use-gl=angle --use-angle=swiftshader --enable-unsafe-webgpu` for software
WebGPU. The `swiftshader-webgl` backend may advance the HUD while displaying
a blank canvas due to a failed swapchain shared image.

The optional aged-state soak restarts the runtime after waking 150 rooms,
drives four players and traverses cold doors. From the client directory use
the same server/worker environment as above with `MOBPIT_SOAK=1 node --test tests/mobpit-soak-headless.test.mjs`.
It reports connection, first-message and predicted-arrival timing. During
play it records server tick loss and the longest interval without a message
on the initial player socket separately.
