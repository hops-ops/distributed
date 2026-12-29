//! Import-free stereo guest for an AudioWorklet. No audio device, JavaScript
//! callbacks, DOM access or host imports are needed by the synthesis code.
//!
//! The renderer sends a `Float32Array` of **114 values**, in this order:
//!
//! - 0..10: rain, wind, storm, snow, shelter, drips, gutter, season, gust,
//!   wind pan. Optional drips/gutter use a negative value for automatic levels.
//! - 10..15: strike id (positive for a discharge, 0 for none), remaining
//!   delay in seconds, distance in metres, pan, strength. A strike id is
//!   consumed only once, even if later frames repeat it.
//! - 15: fire profile index (`FireProfile::ALL`).
//! - 16..40: three eight-value fire sources: id low 16 bits, id high 16 bits,
//!   intensity, wind, drive, distance in metres, pan, gain. Zero gain means
//!   unused. The two ID halves preserve an exact u32 in float32 transport.
//! - 40..45: the last fresh water contact's tagged id, strength, depth in metres,
//!   speed in metres/second and listener-relative pan. A zero id is silent.
//! - 45..51: two waterfalls (flow after freeze, distance, pan).
//! - 51..53: breaking surf energy and pan.
//! - 53..55: skiff wash energy and pan.
//! - 55..57: listener immersion and swim movement, normalized.
//! - 57..75: two workshop sources: id low/high, stage, elapsed seconds,
//!   stage-start clock modulo 65536 seconds, heat, liquid, distance and pan.
//! - 75..99: two road users. ID, type, signed speed, throttle, brake,
//!   tyre slip, distance, pan, loose ground, wheelspin, engine damage and
//!   water depth. Parked motors are silent.
//! - 99..114: up to three recent impacts. Exact 24-bit ID, material,
//!   closing speed in m/s, distance in metres and pan. Negative materials
//!   describe the local companion's steps and shake, with normalized force.
//!
//! `audio_init` resets an instance at the AudioContext sample rate. The host
//! writes the frame to `audio_frame_ptr`, then calls `audio_update`. It asks
//! for at most `audio_max_frames` planar samples with `audio_render`, then
//! copies the left and right buffers from their respective pointers. Calls
//! are synchronous, on one worklet thread; the host accesses the exported
//! memory only between calls and refreshes its views after memory grows.
use distributed_game_world::sound::{
    FireCue, FireProfile, FireSource, ForgeAudio, Soundscape, WaterAudio, WaterContact,
    WaterfallAudio, WeatherAudio,
};
use std::cell::RefCell;

mod action;
mod arms;
mod companion;
mod flight;
mod forge;
mod layout;
mod road;
pub use layout::FRAME_LEN;
pub const MAX_FRAMES: usize = 2048;
const FIRE_SLOTS: usize = 3;
const SOURCE_SLOTS: usize = FIRE_SLOTS + layout::FORGE_SLOTS;

fn bounded(v: f32, min: f32, max: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        min
    }
}
fn optional(v: f32) -> Option<f32> {
    (v.is_finite() && v >= 0.).then_some(v.min(1.))
}
fn id_half(v: f32) -> u32 {
    bounded(v, 0., 65535.).round() as u32
}

struct Guest {
    synth: Option<Soundscape>,
    arms: Option<arms::Mixer>,
    aircraft: Option<flight::Mixer>,
    frame: [f32; FRAME_LEN],
    left: [f32; MAX_FRAMES],
    right: [f32; MAX_FRAMES],
    seen_strikes: Vec<u32>,
    last_splash: u16,
    forge: forge::ForgeMixer,
    road: road::Mixer,
    pet: companion::Voice,
}

impl Guest {
    const fn empty() -> Self {
        Self {
            synth: None,
            arms: None,
            aircraft: None,
            frame: [0.; FRAME_LEN],
            left: [0.; MAX_FRAMES],
            right: [0.; MAX_FRAMES],
            seen_strikes: Vec::new(),
            last_splash: 0,
            forge: forge::ForgeMixer::new(),
            road: road::Mixer::empty(),
            pet: companion::Voice::new(48000),
        }
    }
    fn init(&mut self, rate: u32, seed: u32) {
        self.aircraft = None;
        self.synth = Some(Soundscape::new(rate, seed));
        self.arms = Some(arms::Mixer::new(rate, seed));
        self.frame.fill(0.);
        self.left.fill(0.);
        self.right.fill(0.);
        self.seen_strikes.clear();
        self.last_splash = 0;
        self.forge = forge::ForgeMixer::new();
        self.road = road::Mixer::new(rate, seed);
        self.pet = companion::Voice::new(rate.clamp(8000, 192000));
    }
    fn apply(&mut self) {
        if let Some(mixer) = &mut self.aircraft {
            mixer.update(&self.frame);
            return;
        }
        let Some(synth) = self.synth.as_mut() else {
            return;
        };
        let values = &self.frame;
        synth.set_weather(WeatherAudio {
            rain: values[0],
            wind: values[1],
            storm: values[2],
            snow: values[3],
            shelter: values[4],
            drips: optional(values[5]),
            gutter: optional(values[6]),
            season: bounded(values[7], 0., 3.).round() as u8,
            gust: values[8],
            wind_pan: values[9],
        });
        let strike_id = if values[10].is_finite() && values[10] > 0. {
            values[10].round() as u32
        } else {
            0
        };
        if strike_id != 0
            && values[14].is_finite()
            && values[14] > 0.
            && !self.seen_strikes.contains(&strike_id)
        {
            synth.thunder(values[11], values[12], values[13], values[14]);
            self.seen_strikes.push(strike_id);
        }
        let profile = FireProfile::from_index(bounded(values[15], 0., 255.).round() as u8)
            .unwrap_or(FireProfile::Brazier);
        // Fixed input storage: no per-frame source allocation. Soundscape's
        // retained voices keep their filters and excitation history by ID.
        let dummy = FireSource {
            id: 0,
            profile,
            intensity: 0.,
            wind: 0.,
            drive: 0.,
            distance: 0.,
            pan: 0.,
            gain: 0.,
        };
        let mut sources = [dummy; SOURCE_SLOTS];
        let mut count = 0;
        for slot in values[16..layout::FIRE_END].as_chunks::<8>().0 {
            if !slot[7].is_finite() || slot[7] <= 0. {
                continue;
            }
            let id = id_half(slot[0]) | (id_half(slot[1]) << 16);
            if sources[..count].iter().any(|source| source.id == id) {
                continue;
            }
            sources[count] = FireSource {
                id,
                profile,
                intensity: slot[2],
                wind: slot[3],
                drive: slot[4],
                distance: slot[5],
                pan: slot[6],
                gain: slot[7],
            };
            count += 1;
        }
        let workshops = std::array::from_fn::<_, { layout::FORGE_SLOTS }, _>(|i| {
            let slot =
                &values[layout::WATER_END + i * layout::FORGE_WIDTH..][..layout::FORGE_WIDTH];
            ForgeAudio {
                id: id_half(slot[0]) | (id_half(slot[1]) << 16),
                stage: bounded(slot[2], 0., 5.).round() as u8,
                elapsed: bounded(slot[3], 0., 80.),
                cycle: bounded(slot[4], 0., 65536.),
                heat: bounded(slot[5], 0., 1.),
                liquid: bounded(slot[6], 0., 1.),
                distance: bounded(slot[7], 0., 1000.),
                pan: bounded(slot[8], -1., 1.),
            }
        });
        self.forge.update(
            synth,
            &workshops,
            &mut sources,
            &mut count,
            bounded(values[1], 0., 1.),
        );
        synth.set_fire_sources(&sources[..count]);
        self.road.update(values);
        if let Some(bus) = self.arms.as_mut() {
            bus.footfalls(&values[layout::IMPACT_START..]);
        }
        // Frames arrive in order over one message port. A contact persists
        // across several control frames to tolerate missed animation frames.
        let contact = &values[layout::FIRE_END..layout::CONTACT_END];
        let id = id_half(contact[0]) as u16;
        if id != 0 && id != self.last_splash {
            self.last_splash = id;
            let action = match id & layout::CONTACT_KIND {
                layout::STROKE => WaterContact::Stroke,
                layout::LANDING => WaterContact::Landing,
                _ => WaterContact::Step,
            };
            synth.water_contact(action, contact[1], contact[2], contact[3], contact[4]);
        }
        let falls = &values[layout::CONTACT_END..layout::FALL_END];
        synth.set_water(WaterAudio {
            falls: std::array::from_fn(|i| WaterfallAudio {
                strength: falls[3 * i],
                distance: falls[3 * i + 1],
                pan: falls[3 * i + 2],
            }),
            surf: values[layout::FALL_END],
            surf_pan: values[layout::FALL_END + 1],
            skiff: values[layout::SURF_END],
            skiff_pan: values[layout::SURF_END + 1],
            immersion: values[layout::SKIFF_END],
            motion: values[layout::SKIFF_END + 1],
        });
    }
    fn render(&mut self, count: usize) -> usize {
        let count = count.min(MAX_FRAMES);
        let (left, right) = (&mut self.left[..count], &mut self.right[..count]);
        if let Some(mixer) = &mut self.aircraft {
            mixer.render(left, right);
        } else if let Some(synth) = self.synth.as_mut() {
            synth.render(left, right);
            self.road.mix(left, right);
            self.pet.mix(left, right);
            if let Some(mixer) = &mut self.arms {
                mixer.render(left, right);
            }
        } else {
            left.fill(0.);
            right.fill(0.);
        }
        count
    }
}

thread_local! {
    static AUDIO:RefCell<Guest> = const {RefCell::new(Guest::empty())};
}

/// Edge-triggered separately from the continuous environment frame.
#[unsafe(no_mangle)]
pub extern "C" fn audio_companion(kind: u32, action: u32) {
    AUDIO.with(|guest| guest.borrow_mut().pet.cue(kind, action));
}

/// The local pet answers at contact. Zero releases a previous answer.
#[unsafe(no_mangle)]
pub extern "C" fn audio_greeting(kind: u32) {
    AUDIO.with(|guest| guest.borrow_mut().pet.greet(kind));
}

#[unsafe(no_mangle)]
pub extern "C" fn audio_init(sample_rate: u32, seed: u32) {
    AUDIO.with(|guest| guest.borrow_mut().init(sample_rate, seed));
}
/// Select the aircraft mixer when the airfield starts its own worklet.
#[unsafe(no_mangle)]
pub extern "C" fn audio_flight_init(sample_rate: u32) {
    AUDIO.with(|guest| {
        let mut guest = guest.borrow_mut();
        *guest = Guest::empty();
        guest.aircraft = Some(flight::Mixer::new(sample_rate));
    });
}
#[unsafe(no_mangle)]
pub extern "C" fn audio_frame_len() -> u32 {
    FRAME_LEN as u32
}
#[unsafe(no_mangle)]
pub extern "C" fn audio_max_frames() -> u32 {
    MAX_FRAMES as u32
}
#[unsafe(no_mangle)]
pub extern "C" fn audio_frame_ptr() -> *mut f32 {
    AUDIO.with(|guest| guest.borrow_mut().frame.as_mut_ptr())
}
#[unsafe(no_mangle)]
pub extern "C" fn audio_left_ptr() -> *const f32 {
    AUDIO.with(|guest| guest.borrow().left.as_ptr())
}
#[unsafe(no_mangle)]
pub extern "C" fn audio_right_ptr() -> *const f32 {
    AUDIO.with(|guest| guest.borrow().right.as_ptr())
}
/// Reliable one-shot impacts arrive separately from the ambient control
/// frame. Use the mixer's bounded voices and the same gain as the landscape.
#[unsafe(no_mangle)]
pub extern "C" fn audio_blast(distance: f32, pan: f32) {
    AUDIO.with_borrow_mut(|guest| {
        if let Some(synth) = &mut guest.synth {
            let d = bounded(distance, 0., 48.);
            let pan = bounded(pan, -1., 1.);
            synth.cue(FireProfile::Blast, FireCue::Impact, 1., d, pan);
            synth.thunder(d / 343., d, pan, 0.56 / (1. + d * 0.08));
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn audio_update() {
    AUDIO.with(|guest| guest.borrow_mut().apply());
}
/// Post a field-arm sound to the mixer. No samples cross the JS boundary.
#[unsafe(no_mangle)]
pub extern "C" fn audio_cue(
    id: u32,
    kind: u32,
    gain: f32,
    pan: f32,
    metres: f32,
    enclosure: f32,
    blocked: u32,
    rear: f32,
) {
    AUDIO.with(|guest| {
        if let Some(bus) = &mut guest.borrow_mut().arms {
            bus.cue(arms::Cue {
                id,
                kind,
                gain,
                pan,
                metres,
                enclosure,
                blocked: blocked != 0,
                rear,
            });
        }
    });
}

/// Distance to the listener's side walls and roof in metres. Zero means open.
#[unsafe(no_mangle)]
pub extern "C" fn audio_space(left: f32, right: f32, roof: f32) {
    AUDIO.with(|guest| {
        if let Some(bus) = &mut guest.borrow_mut().arms {
            bus.space([left, right, roof]);
        }
    });
}

/// Listener health, nearby rounds and the field effects level.
#[unsafe(no_mangle)]
pub extern "C" fn audio_listener(injured: f32, suppressed: f32, volume: f32) {
    AUDIO.with(|guest| {
        if let Some(bus) = &mut guest.borrow_mut().arms {
            bus.listen(injured, suppressed, volume);
        }
    });
}
#[unsafe(no_mangle)]
pub extern "C" fn audio_render(frames: u32) -> u32 {
    AUDIO.with(|guest| guest.borrow_mut().render(frames as usize) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(guest: &mut Guest) {
        guest.frame[0] = 0.8;
        guest.frame[1] = 0.3;
        guest.frame[2] = 0.7;
        guest.frame[3] = 0.1;
        guest.frame[8] = 0.2;
        guest.frame[9] = -0.25;
        guest.frame[10] = 37.;
        guest.frame[11] = 0.01;
        guest.frame[12] = 120.;
        guest.frame[13] = 0.5;
        guest.frame[14] = 0.9;
        guest.frame[15] = FireProfile::Brazier as u8 as f32;
        guest.frame[16..24].copy_from_slice(&[65535., 43981., 0.7, 0.2, 1., 3., -0.6, 0.9]);
    }
    #[test]
    fn imported_frames_produce_finite_stereo_and_remain_block_invariant() {
        let mut a = Guest::empty();
        let mut b = Guest::empty();
        a.init(48000, 17);
        b.init(48000, 17);
        control(&mut a);
        control(&mut b);
        for guest in [&mut a, &mut b] {
            guest.frame[layout::IMPACT_START..][..layout::IMPACT_WIDTH].copy_from_slice(&[
                2.,
                -f32::from(layout::paw::GOAT),
                4.,
                1.6,
                0.74,
            ]);
        }
        a.apply();
        b.apply();
        a.render(1024);
        let mut left = Vec::new();
        let mut right = Vec::new();
        for _ in 0..8 {
            b.render(128);
            left.extend(&b.left[..128]);
            right.extend(&b.right[..128]);
        }
        assert_eq!(&a.left[..1024], left.as_slice());
        assert_eq!(&a.right[..1024], right.as_slice());
        assert!(left
            .iter()
            .chain(&right)
            .all(|v: &f32| v.is_finite() && v.abs() <= 1.));
        assert!(left.iter().any(|v| v.abs() > 0.001));
        assert_ne!(left, right);
    }
    #[test]
    fn impact_charges_sound_once_and_stay_bounded_when_overlapping() {
        let render = |hits| {
            audio_init(48000, 32);
            audio_update();
            for i in 0..hits {
                audio_blast(3., if i % 2 == 0 { 0.8 } else { -0.8 });
            }
            let mut sound = Vec::new();
            for _ in 0..32 {
                assert_eq!(audio_render(128), 128);
                AUDIO.with_borrow(|g| sound.extend_from_slice(&g.left[..128]));
            }
            assert!(sound.iter().all(|v| v.is_finite() && v.abs() <= 1.));
            sound
        };
        let silent = render(0);
        let one = render(1);
        assert!(one.iter().zip(&silent).any(|(a, b)| (a - b).abs() > 0.001));
        assert_ne!(render(128), one);
    }

    #[test]
    fn repeated_and_interleaved_strike_frames_schedule_once() {
        let mut guest = Guest::empty();
        guest.init(44100, 13);
        control(&mut guest);
        for id in [37., 37., 0., 37., 38., 37., 38.] {
            guest.frame[10] = id;
            guest.apply();
        }
        assert_eq!(guest.seen_strikes, [37, 38]);
        assert_eq!(id_half(65535.) | (id_half(43981.) << 16), 0xabcd_ffff);
        guest.init(44100, 13);
        assert!(guest.seen_strikes.is_empty());
    }
    #[test]
    fn tagged_water_contacts_play_once_and_retire_after_overlapping() {
        let mut takes = Vec::new();
        for (tag, action) in [
            (0, WaterContact::Step),
            (layout::STROKE, WaterContact::Stroke),
            (layout::LANDING, WaterContact::Landing),
        ] {
            let mut observed = Guest::empty();
            let mut reference = Guest::empty();
            for guest in [&mut observed, &mut reference] {
                guest.init(48000, 19);
                guest.frame[layout::FIRE_END..layout::CONTACT_END]
                    .copy_from_slice(&[0., 2., 0.46, 5., 0.35]);
                guest.apply();
                guest.render(512);
                assert!(guest.left[..512]
                    .iter()
                    .chain(&guest.right[..512])
                    .all(|&v| v == 0.));
            }

            let tagged_id = f32::from(tag | 42);
            observed.frame[layout::FIRE_END] = tagged_id;
            observed.apply();
            reference
                .synth
                .as_mut()
                .unwrap()
                .water_contact(action, 2., 0.46, 5., 0.35);
            let mut pcm = Vec::new();
            for block in 0..12 {
                observed.render(512);
                reference.render(512);
                assert_eq!(&observed.left[..512], &reference.left[..512]);
                assert_eq!(&observed.right[..512], &reference.right[..512]);
                pcm.extend_from_slice(&observed.left[..512]);
                if block == 5 {
                    observed.frame[layout::FIRE_END] = 0.;
                    observed.apply();
                    observed.frame[layout::FIRE_END] = tagged_id;
                }
                observed.apply();
            }
            assert!(pcm.iter().any(|v| v.abs() > 0.001));
            assert!(takes.iter().all(|previous| *previous != pcm));
            takes.push(pcm);

            observed.frame[layout::FIRE_END] = f32::from(tag | 43);
            observed.apply();
            observed.render(1024);
            reference.render(1024);
            assert!(reference.left[..1024].iter().any(|v| v.abs() > 0.001));
            assert_ne!(&observed.left[..1024], &reference.left[..1024]);
            for _ in 0..48 {
                observed.apply();
                observed.render(MAX_FRAMES);
            }
            assert!(observed
                .left
                .iter()
                .chain(&observed.right)
                .all(|&v| v == 0.));
        }
    }
    #[test]
    fn water_controls_produce_spatial_water_without_weather_or_contact_events() {
        let mut guest = Guest::empty();
        guest.init(48000, 9);
        guest.frame[layout::CONTACT_END..layout::FALL_END]
            .copy_from_slice(&[1., 2., -0.8, 0., 0., 0.]);
        guest.apply();
        for _ in 0..15 {
            guest.render(2048);
        }
        let power = |samples: &[f32]| samples.iter().map(|x| x * x).sum::<f32>();
        assert!(power(&guest.left) > 3. * power(&guest.right));
        guest.frame[layout::CONTACT_END..].fill(0.);
        guest.apply();
        for _ in 0..40 {
            guest.render(2048);
        }
        assert!(guest.left.iter().all(|v| *v == 0.));
        guest.frame[layout::SKIFF_END..layout::WATER_END].copy_from_slice(&[1., 1.]);
        guest.apply();
        guest.render(2048);
        assert!(power(&guest.left) > 0.0001);
        assert!(guest.left.iter().all(|v| v.is_finite() && v.abs() < 0.96));
    }

    #[test]
    fn workshop_packet_repeats_and_short_clock_rollbacks_do_not_repeat_hammer_pcm() {
        let mut a = Guest::empty();
        let mut b = Guest::empty();
        for guest in [&mut a, &mut b] {
            guest.init(48000, 41);
            guest.frame[layout::WATER_END..layout::WATER_END + layout::FORGE_WIDTH]
                .copy_from_slice(&[41., 0., 3., 0.5, 300., 0.75, 0., 2., -0.5]);
            guest.apply();
            guest.render(2048);
            guest.frame[layout::WATER_END + 3] = 0.60;
            guest.apply();
        }
        a.apply();
        a.frame[layout::WATER_END + 3] = 0.45;
        a.apply();
        a.frame[layout::WATER_END + 3] = 0.62;
        a.apply();
        b.frame[layout::WATER_END + 3] = 0.62;
        b.apply();
        a.render(1024);
        b.render(1024);
        assert_eq!(a.left, b.left);
        assert_eq!(a.right, b.right);
        assert!(a.left.iter().any(|v| v.abs() > 0.01));
        // A completed workshop sends no source, leaving the final finite
        // impact and fire fade to retire naturally.
        a.frame[layout::WATER_END..].fill(0.);
        a.apply();
        for _ in 0..40 {
            a.render(2048);
        }
        assert!(a.left.iter().all(|v| v.abs() < 0.000001));
    }
    #[test]
    fn raw_guest_survives_uninitialized_and_invalid_controls() {
        let mut guest = Guest::empty();
        assert_eq!(guest.render(MAX_FRAMES + 1), MAX_FRAMES);
        assert!(guest.left.iter().all(|&v| v == 0.));
        guest.init(0, 1);
        guest.frame.fill(f32::NAN);
        guest.apply();
        guest.render(128);
        assert!(guest.left[..128].iter().all(|v| v.is_finite()));
        assert_eq!(audio_frame_len(), 114);
        assert_eq!(audio_max_frames(), MAX_FRAMES as u32);
        assert!(!audio_frame_ptr().is_null());
        assert!(!audio_left_ptr().is_null());
        assert!(!audio_right_ptr().is_null());
    }
}
