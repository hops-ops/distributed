# Procedural stereo audio

Source revisions

- [AllWeatherJS `8e715ffa6f6e8761f96f9fff88a0ad16f54db00a`](https://github.com/maxliebscher/AllWeatherJS/tree/8e715ffa6f6e8761f96f9fff88a0ad16f54db00a), `src/sound-dsp.js`, `src/sound.js`, and `test/sound.test.mjs`.
- [FireyJS `93a4c301167d8f60d8373032b76059d18e4183ad`](https://github.com/maxliebscher/FireyJS/tree/93a4c301167d8f60d8373032b76059d18e4183ad), `src/acoustics.js`, `src/sound.js`, and `test/sound.test.mjs`.

The source projects are MIT-licensed. The world crate contains the required third-party notices. The weather and fire voices use seeded arithmetic. The Rust mixer also plays original water foley generated with OpenAI Sound. Eight edited mono PCM16 takes at 24 kHz live in `distributed_game_world/src/sound/water/`. Their filtered attacks and tapered tails come from the same session. The browser downloads them only inside the optional audio guest.

## Host interface

`distributed_game_world::sound::Soundscape` combines continuous weather and water beds, local fire voices, delayed thunder strikes and one-shot acoustic cues. It owns every DSP state and its sample clock, while the host owns the audio device and permission to play. It can render planar or interleaved f32 PCM.

```rust
use distributed_game_world::sound::{FireCue, FireProfile, FireSource, Soundscape, WeatherAudio, WaterAudio, WaterfallAudio};

let mut mix = Soundscape::new(48_000, 6138);
mix.set_weather(WeatherAudio {
    rain: 0.6,
    wind: 0.4,
    storm: 0.3,
    shelter: 0.1,
    ..Default::default()
});
mix.set_water(WaterAudio {
    falls: [WaterfallAudio { strength: 0.6, distance: 8.0, pan: -0.4 }, WaterfallAudio::default()],
    surf: 0.3,
    surf_pan: 0.5,
    ..Default::default()
});
mix.set_fire_sources(&[FireSource {
    id: 17,
    profile: FireProfile::Brazier,
    intensity: 0.9,
    wind: 0.4,
    drive: 1.0,
    distance: 5.0,
    pan: -0.3,
    gain: 0.5,
}]);
// Acoustic travel time in seconds, measured from the next unsynthesized PCM sample.
mix.thunder(686.0 / 343.0, 686.0, -0.5, 0.9);
// One footfall with strength, depth in metres, speed in m/s and stereo pan.
mix.splash(0.9, 0.35, 4.1, -0.18);
mix.cue(FireProfile::Brazier, FireCue::Catch, 0.6, 5.0, -0.3);
let mut pcm = [0.0_f32; 256 * 2];
mix.render_interleaved(&mut pcm);
```

Pass the nearest audible fire sources in order of relevance. The mixer keeps up to six current and six retiring voices. Stable source IDs and unchanged profiles preserve continuous pressure and resonance across control updates. Sources that leave the selection or change profile fade out and new ones fade in. Pan, fuel response, distance attenuation and air filtering follow smoothed targets. Distance is in metres and pan spans −1 to +1. Wind and intensity are normalized. Drive spans 0–2. The live fire bank evaluates high-rate output at a 24 kHz continuous internal excitation clock with linear interpolation to the device clock, matching the bandwidth budget of the upstream compact live-buffer path. The weather voice and offline reference retain the requested output sample rate. The shared limiter bounds simultaneous summing to 0.96 peak magnitude.

The host should only create or resume the browser audio context from an authorized gesture. It supplies the listener-relative distances and pans, schedules the generated PCM, and turns weather updates and combat/combustion events into the calls above. `WeatherMixer::render` and `FireSynth::render` are also exposed independently for numerical verification and host-specific mixing. `render_fire_sound` produces finite stereo PCM, supports scored bursts and equal-power loop crossfades, and bounds the output allocation.

### Impact charges

In WebGPU Habitats, press **B**, open **Play & sound**, enable **Sound**
and press **B** to return to play. Fire with **Z** or **L3**. A live
impact within 48 m sends the distance and camera-relative pan to
[`audio_blast`](../audio/src/lib.rs). The worklet plays a sharp impact
and delays the low rumble by the travel time of sound at 343 m/s.
The persistent terrain report carries no sound, so returning to an
excavated room stays quiet.

## Source coverage

| Feature | Port |
| --- | --- |
| Diffuse air and rain texture | Cascaded broadband filters, independently detuned stereo resonators and overlapping spray, rustle, roof, wind and tone bands |
| Season and shelter | Summer canopy, spring canopy, dry autumn leaves, bare winter branches, roof attenuation and collected runoff at eaves and gutters |
| Natural control changes | Random drift between targets, 64-frame control cadence, smoothed rain/wind/snow/shelter, runoff attack and longer decay, independent directional wind-wash |
| Discrete wet sounds | Bounded twenty-voice pool for rain, leaf crackle, roof, eaves and pipes, with damp impacts with swept bubble resonance and satellite splash |
| Wading, swimming and landings | Eight stereo voices mix original water foley. Ground speed sets foot spacing, arms displace water on a separate stroke cycle and a jump produces a single heavier entry. The depth, speed and camera-relative pan of the same visible contact shape its sound. |
| Falling and breaking water | Two restrained stereo cascade voices follow measured discharge and the squared unfrozen fraction. Spatially weighted rendered crest height, curl and foam drive the surf wash. Moving skiffs produce aerated hull wash from their actual velocity. |
| Underwater listening | Camera depth and submerged diving-body depth smoothly reduce environmental treble and level with cascaded low-pass filters. Gentle pressure noise and bubble resonance follow immersion and swimmer motion. |
| Thunder | Sample-accurate acoustic onset, seeded crack envelope and multi-cluster low pressure body, distance-dependent air loss, eight filtered stereo echo taps, shelter smoothing and foreground ducking |
| Fire timbre catalog | All 29 source profiles, exact source gains, band centers/widths, crack rates, space, breath and spool characteristics |
| Fire excitation | Coupled pressure, low modes, decorrelated air bands, clustered hairline fractures, leaky whistles, gas pockets, shell/cavity resonators and short stereo reflection lines |
| Thermal and mechanical cues | Impact, collapse, spark, match, flint, valve, latch, breath, quench and catch. Forge impact includes the complete source steel modal bank and rebound/echo response |
| Workshop performance | Smelt and pour voices follow thermal controls, the active anvil uses Forge, the active weld uses Arc, and the rocket uses Methalox with its rising distance. Completed phase intervals fade out, while eight shared thermal hammer timestamps trigger spatial steel impacts. The guest retains each room's stage and elapsed high-water mark across repeat frames and renderer remounts. The 24 kHz-or-lower hammer bank is prepared one sample per control update and played through four bounded interpolated slots. |
| Continually varying sources | Power, wind and drive automation maintains filter/oscillator/vent/delay state. Stable source IDs, fade-in/out, distance filtering, equal-power pan, fuel gain response and summing limiter |
| Offline rendering | Seeded finite stereo sounds, timed bursts at sample positions, edge fades and seamless loop crossfade |

The original fire profile index order is wood, embers, stove, barrel, torch, sconce, brazier, wick, oil, match, lighter, gas, blast, wild, city, wall, dragon, arc, forge, smelt, pour, lava, magma, magic, afterburner, methalox, vacuum, hall, pyroclastic. The upstream aliases campfire, candle, wildfire, welding, smelting and pyroclastic-flow resolve deterministically. `FireProfile::from_index` and `FireCue::from_index` validate enum indices for a Wasm host.

## Water contacts

The same `Walker` event places a ripple and plays its sound. At running speed a foot must travel a projected half-stride and at least 312.5 ms must pass between steps. The spacing decreases for a slow walk. An arm stroke needs 1.8 m of travel and at least 920 ms. The gait survives room transfers. A jump into water is a distinct one-shot, and flickering between wet and dry on a bank cannot retrigger an entry on every frame.

Each step pairs a slosh with a quieter spray of droplets. The two banks vary independently, excluding the preceding take. Deeper water brings forward the low slosh. Arm pulls and landings use their own longer washes. A fixed voice pool allows tails to overlap without allocating on the audio thread. The 16-bit contact ID holds a nonzero 14-bit sequence number and a two-bit action (0 step, 1 stroke, 2 landing). Other control fields retain their original units and offsets.

## Browser integration

The `mobpit_audio` crate in `examples/game/renderer/audio` builds an import-free WebAssembly guest. The browser creates its AudioContext and downloads the guest on an explicit Sound checkbox gesture. `sound-worklet.js` performs synchronous calls to the Rust mixer on the audio thread. The main-thread `habitat-sound.ts` transfers a 114-float control record at up to 30 Hz. The first 40 values carry weather, roof and runoff, the anchored strike and up to three nearby fire sources. Values 40–44 retain the footfall ID, strength, depth, speed and pan. Values 45–50 carry two waterfall strengths, distances and pans, values 51–54 carry surf and skiff energy and pans, and values 55–56 carry immersion and movement. Values 57–74 carry two nearest active workshop slots with stable source ID, stage, interpolated authority elapsed time, stage-start clock modulo 65536 seconds, heat, liquid fraction, distance and pan. Water source collection runs only when the controller requests a frame. Continuous water and underwater synthesis use fixed, seeded filter voices with no per-sample allocation. Dry inactive voices are skipped. The guest checks event IDs so repeated control frames trigger each contact and strike once. The worklet reads planar stereo PCM from the guest’s exported memory. Volume acts on the native output gain. Visibility suspension, opt-out, remount and re-enable are handled by the browser controller. This integration is used by the WebGPU habitat page.

The reusable DSP retains all ten cue families and offline scoring. The live
smithy uses stage-specific fire timbres and heat/liquid controls for the
furnace, casting, welding and ignition. Forge impacts follow the eight shared
thermal strike timestamps in the 9.68-second hammer cycle. Stereo pan and
attenuation follow the workbench as the listener turns or crosses rooms.
The launch cue is spatially anchored to the active workshop. A new viewer
starts at the current operation time without replaying old impacts, and idle
workshops retire their voices. Nearby active wildfire emitters also contribute
to the bounded fire source selection.

## Ground companions

The [renderer](../src/render/audio.rs) fills unused impact slots with the
local pet's paw, hoof or coat contacts. Street impacts take priority.
An even ID identifies a landing for up to 95 ms across successive control
frames. A negative material selects the animal and surface, followed by
normalized strength, distance in metres and listener-relative pan.
Older guests clamp negative materials to silence.

The [gait](../src/quadruped/gait.rs) supplies the weight of each landing.
Hind feet hit more softly. Feet landing within 51 ms of one another share
a single attack. The [contact bank](../audio/clips/footfalls.wav) has
fourteen 128 ms takes of original Foley generated with OpenAI Sound.
The [mixer](../audio/src/arms/cues/paws.rs) varies the take, pitch and
secondary contacts, then applies the same stereo delays and room returns
as the player's footsteps. A shake uses one short swish per half-turn,
so a new movement interrupts it. No steps play while the pet is swimming,
resting, airborne or stowed.

Only the owner hears a [response](../audio/src/companion/reply.rs) to a
greeting. The [client](../../client/src/mobpit/habitat-sound.ts) follows
the room countdown even while muted. It triggers the response once on
crossing stamp 21 at the hand or stamps 15 and 14 for the hawk and owl
nodding on the shoulder. A zero kind releases the voice in 24 ms without
delaying a new cast. A bounded gain follows the background during the
response so a quiet purr can still be heard beside a river. The five
[responses](../audio/clips/greetings.wav) use original animal effects
generated with OpenAI Sound, trimmed and mixed to 16 kHz mono PCM.

## Street fights

Visit Coppercross in the signed-in game at `/pit` (see
[street combat](../../README.md#street-combat)). Enable **B → Play & sound → Sound**
in Habitats. With headphones, turn toward a fight, then walk around it.
The listener turns with the camera and stays at the player's head.
Pulling the camera back leaves the level
alone. Nearby fights remain audible during a grapple.

A breath follows the striker's wind-up on the animation clock. The
room's confirmed contact selects a cheek, clothed body, guard, grip
or landing sound. On a miss you hear the rush of fabric. A jab, cross
and hook build in force, with a short wince on heavier blows. The client
samples both posed skeletons after the frame's animation update, including
the hands in a guard and the hips during a fall. Player and spectator
hear the same event from their own positions. Repeated frames and
hit-stop do not retrigger it.

Sound, controller vibration and camera movement share a freshness check.
A hit you land gives the camera a small nudge that scales with damage.
A hit you take already moves the camera when your health drops. Reduced
motion suppresses both. A viewer who saw the wind-up can still receive
a confirmed impact up to 12 ticks
(400 ms) after contact if room updates arrive together. This also covers
a grip that leads straight into a throw. Leaving the scene or hiding
the page clears that history. A new viewer cannot replay the throw's
earlier grip.

The optional audio guest contains original Foley and nonverbal performances
generated with OpenAI Sound and edited into two banks of mono PCM16
at 24 kHz. The [contacts](../audio/clips/street-contacts.wav) bank has
24 takes of 144 ms each. The [voices](../audio/clips/street-voices.wav)
bank has 14 nonverbal takes of 384 ms each. The worklet mixes these
locally. Cues 35–41 share the field audio path for travel time, stereo
arrival, wall reflections, distance roll-off and muffling behind cover.

## Street vehicles

[Road audio](../audio/src/road.rs) synthesizes the two closest occupied
rides in the same worklet. Each control row carries the vehicle ID, kind,
signed speed, effort, braking, slip, distance and stereo pan. The motor
changes under load, with separate upshift and downshift thresholds. Rain,
loose ground, standing water and damage affect the sound. The bicycle
coasts on a freewheel. Boards and skates roll over pavement joints. A
parked ride fades to silence.

The [shared control layout](../audio/src/layout.rs) reserves two 12-value
motor rows and three 5-value event rows in a 114-value frame. An event
serial keeps a collision from sounding again on every render. Distinct
synthesized transients cover a body, sheet metal, masonry, timber, a post,
a pipe, a building hinge and latch, and a vehicle handle and door slam.
Door sounds follow the moving leaf. The Rust audio worklet synthesizes
these vehicle sounds without sample downloads.

## Numerical checks

The native sound tests cover all 29 profiles against source-derived RMS fixtures, seeded stereo output, exact block-boundary independence, all ten cue families, scored impact isolation, spatial attenuation/pan, loop boundary length and fades, delayed thunder sample onset, distant treble loss, long reflection tail, weather gust movement and seasonal/shelter bands, overlapping eight-strike headroom at 8/44.1/48/96 kHz, a mixed six-voice weather/fire scene through voice retirement, cascade distance/pan/freeze attenuation, distinct surf and skiff timbres, underwater treble and power loss, smooth release to silence, and block-boundary invariance across repeated water control packets. Water controls have been checked at 8/44.1/48/96/192 kHz. The authored anvil cache is tested for seeded block independence, dry silence, duration, pan and headroom at 8/48/96/192 kHz. The tests exercise the native Rust PCM engine.

A separate direct comparison with the two original standalone ES DSP modules generated three seconds of 24 kHz PCM. With identical controls cast to binary32 at the host boundary, diffuse weather, thunder alone and their combined stereo render differed from the JavaScript source by at most about `5.96e-8` per sample. The raw Firey synthesis and ten cue-family evaluations matched source output to float rounding precision. The Afterburner phase comparison with original decimal controls versus binary32 Rust inputs had a maximum difference of about `3.1e-6`. The durable Rust tests retain reference-derived RMS fixtures and acoustic relationships.

The worklet guest has native ABI, control validation, spatial water and underwater control tests, workshop profile and hammer schedule tests including backwards time corrections, stage changes, missed attacks and remount deduplication, and strike and footfall de-duplication tests. The isolated headless Chromium test `examples/game/client/tests/mobpit-habitat-controls-browser.mjs` observes actual post-gain PCM, no audio downloads before opt-in, mute/unmute, close/restart, remount and reduced-motion behavior. The wet crossing test checks the footfall stream through the change in room ownership.

```bash
cargo test -p distributed_game_world --lib sound::
cargo test --manifest-path examples/game/renderer/Cargo.toml -p mobpit_audio --lib
```
