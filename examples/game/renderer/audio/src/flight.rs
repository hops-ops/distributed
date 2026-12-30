//! A procedural sound field in the AudioWorklet. Each tail number keeps its
//! own free-running shaft angle. A passing aircraft can cross either ear
//! without restarting the mixer, including during pilot handovers.
use super::{bounded, layout, FRAME_LEN};
use std::f32::consts::TAU;

fn noise(state: &mut u32) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    (*state >> 8) as f32 * (2. / 16777216.) - 1.
}

fn approach(value: &mut f32, desired: f32, alpha: f32) -> f32 {
    *value += (desired - *value) * alpha;
    *value
}

#[derive(Default)]
struct Motor {
    shaft: f32,
    core: f32,
    rpm: f32,
    torque: f32,
    turbine: f32,
    drive: f32,
    stall: f32,
    contact: f32,
    volume: f32,
    balance: f32,
    smooth: f32,
    buffeting: f32,
    roughness: f32,
    phase: u8,
    door: f32,
    grounded: bool,
    impact: f32,
    latch: f32,
    progress: f32,
    step: f32,
    clank: f32,
    descent: f32,
    tire: f32,
    scrub: f32,
    cushion: f32,
    wash: f32,
    // Shaft, torque, proximity, pan, Doppler and rolling noise.
    aim: [f32; 6],
}

impl Motor {
    fn update(&mut self, values: &[f32]) {
        let rpm = bounded(values[0], 0., 1.);
        let load = bounded(values[1], 0., 1.);
        let distance = bounded(values[2], 0., 2000.);
        let pan = bounded(values[3], -1., 1.);
        let radial = bounded(values[4], -81., 81.);
        let phase = bounded(values[5], 0., 6.) as u8;
        let door = bounded(values[6], 0., 1.);
        let grounded = values[7] > 0.;
        let speed = bounded(values[8], 0., 78.);
        let focus = values[9] > 0.;
        let progress = bounded(values[10], 0., 1.);
        let clearance = bounded(values[11], 0., 400.);
        let descent = bounded(-values[12], 0., 30.);
        self.drive = bounded(values[13], 0., 1.);
        self.stall = bounded(values[14], 0., 1.);
        let contact = bounded(values[15], 0., 1.);
        if contact > self.contact + 0.35 {
            self.impact = self.impact.max(contact);
        }
        self.contact = contact;
        // Tread contact comes from the same two foot plants as the IK
        // path. Crossing an interval once also works on a slow frame.
        if phase == self.phase && (phase == 1 || phase == 5) {
            for mark in [0.409, 0.55] {
                if (self.progress < mark) != (progress < mark) {
                    self.step = 1.;
                    self.clank = 0.;
                }
            }
        }
        self.progress = progress;
        self.cushion = (1. - clearance / 12.).max(0.) * (0.47 + 0.53 * load);
        let volume = if focus {
            1.
        } else {
            (18. / (18. + distance)).powi(2)
        };
        let doppler = if focus { 1. } else { 343. / (343. + radial) };
        if self.phase != phase && phase == 6 {
            self.impact = 1.;
        } else if !self.grounded && grounded && phase == 3 && self.phase == 3 {
            self.impact = self.impact.max((0.21 + 0.061 * self.descent).min(0.62));
            self.tire = (speed / 35.).min(1.);
        }
        self.descent = descent;
        if (self.door < 0.10 && door >= 0.10)
            || (self.door > 0.04 && door <= 0.04)
            || (self.phase == 2 && phase == 3)
        {
            self.latch = 1.;
        }
        self.phase = phase;
        self.door = door;
        self.grounded = grounded;
        let engine = if phase == 6 { 0. } else { rpm };
        let rolling = if grounded { (speed / 28.).min(1.) } else { 0. };
        self.aim = [
            engine,
            load,
            volume,
            if focus { 0. } else { pan },
            doppler,
            rolling,
        ];
    }

    fn sample(&mut self, dt: f32, rotor: bool, random: f32) -> [f32; 2] {
        let [rpm, power, volume, pan, doppler, wheel] = self.aim;
        let speed = approach(&mut self.rpm, rpm, dt * 35.);
        let load = approach(&mut self.torque, power, dt * 23.);
        let drive = approach(&mut self.turbine, self.drive, dt * 21.);
        let gain = approach(&mut self.volume, volume, dt * 22.);
        let pan = approach(&mut self.balance, pan, dt * 20.);
        // Discard distant contacts while inaudible. Keep new local
        // transients during the initial gain ramp.
        if gain < 0.001 && volume < 0.001 {
            self.impact = 0.;
            self.latch = 0.;
            self.step = 0.;
            self.tire = 0.;
            return [0.; 2];
        }
        if speed < 0.001
            && self.impact < 0.0001
            && self.latch < 0.0001
            && self.step < 0.0001
            && self.tire < 0.0001
            && wheel == 0.
        {
            return [0.; 2];
        }
        let fan = approach(&mut self.smooth, random, (dt * 3520.).min(1.));
        let rumble = approach(&mut self.buffeting, fan, dt * 470.);
        let breath = approach(&mut self.roughness, rumble, dt * 38.);
        let rpm = if rotor { 5.86 } else { 36.75 };
        let hz = rpm * speed * doppler * (1. + (0.008 + 0.145 * (1. - speed)) * breath);
        self.shaft = (self.shaft + hz * dt).fract();
        let angle = self.shaft * TAU;
        let voice = if rotor {
            // Four pressure fronts. The advancing and retreating edges have
            // opposite polarity. The turbine spools independently of blade load.
            self.core = (self.core + dt * doppler * (223. + 1215. * drive + 109. * load)).fract();
            let compressor = self.core * TAU;
            let hit = angle * 4. + (angle * 2.).sin() * 0.053;
            let chop = (hit.sin() * 0.5 + 0.5).powi(8);
            let thump = chop * hit.cos() * (0.558 + 0.44 * load)
                + 0.068 * (2. * hit).sin()
                + 0.03 * (5. * hit).sin();
            let tail = 0.021 * (angle * 20. + 0.27 * angle.sin()).sin();
            let hot = 0.012 * compressor.sin()
                + 0.006 * (compressor * 2.).sin()
                + 0.017 * (angle * 51.).sin();
            let blade =
                thump * (0.36 + 0.77 * speed) + tail + (rumble - breath) * (0.73 + 1.7 * chop);
            // Air reflected from the deck strengthens the low pulses
            // in hover, then rolls off as the helicopter climbs.
            let ground = approach(&mut self.wash, self.cushion, dt * 7.6);
            let reflected = ground * (rumble - breath) * (0.83 + 1.54 * chop);
            blade
                + reflected
                + drive * (hot + 0.029 * (random - fan) + fan * (0.135 + 0.109 * load))
        } else {
            // A six-cylinder four-stroke fires three times per turn. Amplitude
            // and idle roughness follow manifold load, even before the roll.
            let firing = angle * 3. + 0.15 * angle.sin() + breath * (2.1 - load);
            let pressure = 0.129 * firing.sin()
                + 0.075 * (2. * firing + 0.31).sin()
                + 0.04 * (4. * firing).sin();
            let case =
                0.052 * angle.sin() + 0.044 * (angle * 2.).sin() + 0.028 * (angle * 5.).sin();
            let buzz = 0.021 * (firing * 7. + 0.35 * (3. * angle).sin()).sin();
            // A windmilling prop still moves air, but no cylinders fire.
            let combustion = (case + pressure + buzz) * (drive * 4.).min(1.);
            (combustion + fan * 0.146 + rumble * 0.466) * (0.8 + 0.27 * load)
                + self.stall * ((rumble - breath) * 3.5 + fan * 0.22)
        };
        let impact = (rumble * 4.6 + fan * 0.66 + 0.135 * random) * self.impact;
        let handle = (fan * 0.69 + random * 0.081 + rumble * 1.48) * self.latch;
        self.impact *= 1. - dt * 5.2;
        self.latch *= 1. - dt * 40.;
        let tread = if self.step > 0.0001 {
            self.clank = (self.clank + dt * (177. + 25. * self.step)).fract();
            self.step *= 1. - dt * 19.;
            let resonance = self.clank * TAU;
            self.step
                * (0.092 * resonance.sin()
                    + 0.061 * (resonance * 3.).sin()
                    + 1.72 * rumble
                    + 0.46 * fan
                    + 0.047 * random)
        } else {
            0.
        };
        self.tire *= 1. - dt * 11.;
        let wheels = if rotor {
            0.
        } else {
            // Brief rubber scrub as the tire spins up, then the lower
            // uneven tire note left by seams in the runway pavement.
            let chirp = if self.tire > 0.0001 {
                self.scrub = (self.scrub + dt * (420. + self.tire * 709. + fan * 462.)).fract();
                self.tire * (0.115 * (self.scrub * TAU).sin() + fan * 0.34)
            } else {
                0.
            };
            chirp + wheel * (rumble * 1.28 + fan * 0.11)
        };
        let tone = voice * speed.sqrt() * (0.77 + 0.23 * load) + wheels + impact + handle + tread;
        let sample = tone * gain;
        [sample * (1. - pan * 0.75), sample * (1. + pan * 0.75)]
    }
}

/// Broad spray outside, with individual impacts on the canopy inside.
/// A fresh hit excites a short, damped resonance local to that pane.
#[derive(Default)]
struct Pane {
    hiss: f32,
    pulse: f32,
    phase: f32,
    pitch: f32,
}

impl Pane {
    fn sample(&mut self, dt: f32, noise: f32, rain: f32, cabin: f32, flow: f32) -> f32 {
        let spray = approach(&mut self.hiss, noise, (dt * 12500.).min(1.));
        let rate = rain * (36. + 109. * flow);
        if noise > 1. - 2. * dt * rate {
            self.pulse = 0.034 + 0.062 * self.phase;
            self.pitch = 1270. + 1750. * self.hiss.abs();
            self.phase = 0.;
        }
        self.phase = (self.phase + dt * self.pitch).fract();
        self.pulse *= 1. - dt * 445.;
        let drop = self.pulse * ((TAU * self.phase).sin() + 0.66 * noise);
        let outside = rain * (0.042 + 0.039 * flow) * (noise * 0.54 + spray * 0.83);
        outside * (1. - cabin * 0.689) + drop * (0.135 + cabin)
    }
}

pub(super) struct Mixer {
    dt: f32,
    motor: [Motor; 4],
    random: u32,
    cabin: f32,
    target: f32,
    rain: f32,
    wet: f32,
    panes: [Pane; 2],
    wind: f32,
    airflow: f32,
    stereo: [[f32; 5]; 2],
    pressure: [f32; 3],
    flow_target: [f32; 3],
    step: f32,
    stride: f32,
    foot: f32,
    heel: f32,
}

impl Mixer {
    pub fn new(rate: u32) -> Self {
        Self {
            dt: 1. / (rate.clamp(8000, 192000) as f32),
            motor: Default::default(),
            random: 0x3d6b8a1,
            cabin: 0.,
            target: 0.,
            rain: 0.,
            wet: 0.,
            panes: Default::default(),
            wind: 0.,
            airflow: 0.,
            stereo: Default::default(),
            pressure: [0.; 3],
            flow_target: [0.; 3],
            step: 0.,
            stride: 0.,
            foot: 0.,
            heel: 0.,
        }
    }
    pub fn update(&mut self, frame: &[f32; FRAME_LEN]) {
        self.target = bounded(frame[0], 0., 1.);
        self.airflow = bounded(frame[1], 0., 1.5);
        self.flow_target = [
            bounded(frame[layout::WING_LOAD], 0., 1.),
            bounded(frame[layout::PASS_HEIGHT], 0., 1.),
            bounded(frame[layout::SLIP], -1., 1.),
        ];
        self.stride = bounded(frame[2], 0., 8.);
        self.rain = bounded(frame[layout::CABIN_RAIN], 0., 1.);
        for (i, motor) in self.motor.iter_mut().enumerate() {
            let a = layout::ENGINE_START + layout::ENGINE_WIDTH * i;
            motor.update(&frame[a..a + layout::ENGINE_WIDTH]);
        }
    }
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let dt = self.dt;
        for (l, r) in left.iter_mut().zip(right) {
            let mut mix = [0.; 2];
            for (id, motor) in self.motor.iter_mut().enumerate() {
                let [a, b] = motor.sample(dt, id % 2 == 0, noise(&mut self.random));
                mix[0] += a;
                mix[1] += b;
            }
            self.step += dt * self.stride / (0.69 + self.stride * 0.13);
            if self.step >= 1. {
                self.step -= 1.;
                self.foot = 1.;
            }
            let footstep =
                approach(&mut self.heel, noise(&mut self.random), dt * 1_531.) * 0.55 * self.foot;
            self.foot *= 1. - dt * 25.;
            let cabin = approach(&mut self.cabin, self.target, dt * 11.);
            let air = approach(&mut self.wind, self.airflow, dt * 5.);
            let wet = approach(&mut self.wet, self.rain, dt * 14.);
            for (pressure, target) in self.pressure.iter_mut().zip(self.flow_target) {
                approach(pressure, target, dt * 9.);
            }
            let [load, low_pass, slip] = self.pressure;
            let dynamic = air * air;
            for (side, buf) in [l, r].into_iter().enumerate() {
                let [pass, low, rush, pulse, hiss] = &mut self.stereo[side];
                let rand = noise(&mut self.random);
                let rain = if wet > 0.0001 {
                    self.panes[side].sample(dt, rand, wet, cabin, air)
                } else {
                    0.
                };
                // The air brightens on a dive. Pulling hard buffets the
                // canopy and the ground reflects a low, broad rush. Give
                // the windward side of the cabin more of the high band.
                let wind = approach(rush, rand, dt * (1640. + 680. * air));
                let deep = approach(low, wind, dt * 313.);
                let flutter = approach(pulse, deep, dt * (86. + 45. * load));
                let edge = approach(hiss, rand, dt * (3540. + 1570. * air)) - wind;
                let side_flow = 1. + if side == 0 { -slip } else { slip } * 0.55;
                let airframe = (0.051 + air * 0.33) * (wind * 0.52 + deep * 1.82)
                    + dynamic
                        * (edge * (0.35 + 0.31 * load) * side_flow
                            + flutter * (load * 2.74 + low_pass * 2.17));
                let outside = mix[side] + footstep + airframe;
                let inside = approach(pass, outside, (dt * 4291.).min(1.));
                let out = outside * (1. - 0.89 * cabin) + inside * 0.54 * cabin + rain;
                *buf = out / (1. + 0.71 * out.abs());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dives_low_passes_and_load_change_the_wind_without_clipping() {
        for rate in [8000, 48000, 96000] {
            let energy = |speed, turn, deck, slip| {
                let mut mixer = Mixer::new(rate);
                let mut frame = [0.; FRAME_LEN];
                frame[1] = speed;
                frame[layout::WING_LOAD] = turn;
                frame[layout::PASS_HEIGHT] = deck;
                frame[layout::SLIP] = slip;
                mixer.update(&frame);
                let mut l = vec![0.; rate as usize];
                let mut r = l.clone();
                mixer.render(&mut l, &mut r);
                [l, r].map(|v| {
                    assert!(v.iter().all(|x| x.is_finite() && x.abs() <= 1.));
                    v[v.len() / 2..].iter().map(|x| x * x).sum::<f32>()
                })
            };
            let level = energy(1., 0., 0., 0.)[0];
            assert!(energy(1.39, 0., 0., 0.)[0] > level * 1.5);
            assert!(energy(1., 0., 1., 0.)[0] > level * 1.25);
            let [left, right] = energy(1.4, 1., 1., 1.);
            assert!(right > left && left > level);
        }
    }

    #[test]
    fn rain_on_both_panes_rises_and_fades_without_disturbing_the_motor_clock() {
        for rate in [8000, 48000, 96000] {
            let mut wet = Mixer::new(rate);
            let mut clear = Mixer::new(rate);
            let mut frame = [0.; FRAME_LEN];
            frame[0] = 1.;
            frame[1] = 0.74;
            for level in [0., 1., 0.] {
                frame[layout::CABIN_RAIN] = level;
                wet.update(&frame);
                frame[layout::CABIN_RAIN] = 0.;
                clear.update(&frame);
                let mut a = vec![0.; rate as usize];
                let mut b = a.clone();
                let mut l = a.clone();
                let mut r = a.clone();
                clear.render(&mut a, &mut b);
                wet.render(&mut l, &mut r);
                let start = a.len() * 3 / 4;
                for (dry, wet) in [(&a, &l), (&b, &r)] {
                    assert!(wet.iter().all(|v| v.is_finite() && v.abs() < 1.));
                    let peak = dry[start..]
                        .iter()
                        .zip(&wet[start..])
                        .map(|(x, y)| (x - y).abs())
                        .fold(0_f32, f32::max);
                    assert_eq!(peak > 0.01, level > 0.);
                }
            }
        }
    }

    #[test]
    fn feet_and_tires_trigger_once_per_contact_even_with_repeated_snapshots() {
        let mut engine = Motor::default();
        let mut v = [0.; layout::ENGINE_WIDTH];
        v[5] = 1.;
        engine.update(&v);
        for progress in [0.48, 0.61] {
            v[10] = progress;
            engine.update(&v);
            assert_eq!(engine.step, 1.);
            engine.step = 0.;
            engine.update(&v);
            assert_eq!(engine.step, 0.);
        }
        v[5] = 3.;
        v[8] = 31.;
        v[12] = -4.;
        engine.update(&v);
        v[7] = 1.;
        v[12] = 0.;
        engine.update(&v);
        assert!(engine.tire > 0.8 && engine.impact > 0.42);
        engine.impact = 0.;
        engine.update(&v);
        assert_eq!(engine.impact, 0.);
    }

    #[test]
    fn a_distant_contact_does_not_play_when_the_listener_approaches() {
        let mut engine = Motor {
            impact: 1.,
            latch: 1.,
            step: 1.,
            tire: 1.,
            ..Default::default()
        };
        let mut frame = [0.; layout::ENGINE_WIDTH];
        frame[2] = 1000.;
        engine.update(&frame);
        assert_eq!(engine.sample(1. / 48000., false, 0.5), [0.; 2]);
        frame[2] = 1.;
        engine.update(&frame);
        for _ in 0..16 {
            assert_eq!(engine.sample(1. / 48000., false, 0.5), [0.; 2]);
        }
    }

    #[test]
    fn running_engines_have_distinct_pulses_stereo_placement_and_cabin_attenuation() {
        fn clip(slot: usize, inside: bool) -> Vec<f32> {
            let mut mixer = Mixer::new(48000);
            let mut f = [0.; FRAME_LEN];
            f[0] = f32::from(inside);
            let ix = layout::ENGINE_START + slot * layout::ENGINE_WIDTH;
            f[ix..ix + 10].copy_from_slice(&[1., 0.8, 1., 0.71, 0., 3., 0., 0., 11., 0.]);
            f[ix + 13] = 1.;
            mixer.update(&f);
            let mut left = vec![0.; 24000];
            let mut right = left.clone();
            mixer.render(&mut left, &mut right);
            assert!(left
                .iter()
                .chain(&right)
                .all(|x| x.is_finite() && x.abs() <= 1.));
            assert!(energy(&right) > energy(&left) * 1.5);
            right
        }
        fn energy(v: &[f32]) -> f32 {
            v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32
        }
        let turbine = clip(0, false);
        let prop = clip(1, false);
        assert!(energy(&turbine) > 0.002);
        assert!(energy(&prop) > 0.002);
        assert!(energy(&clip(1, true)) < energy(&prop) * 0.81);
        assert!(turbine.iter().zip(&prop).any(|(x, y)| (x - y).abs() > 0.3));
    }
}
