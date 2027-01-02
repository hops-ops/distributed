//! A bounded stereo effects bus for the field arms.
//!
//! A cue schedules several short voices in sample time. Only the cue handler
//! computes filters and envelope coefficients. Voices use filtered noise,
//! swept oscillators or short embedded contacts. A damped delay network
//! gives the reports a shared space. Ear cues bypass both that room and the
//! wounded/suppressed shelf. No I/O or per-quantum allocation.
use super::{bounded, MAX_FRAMES};
use std::f32::consts::TAU;

mod cues;
mod returns;
#[cfg(test)]
mod tests;
use cues::Paint;

const VOICES: usize = 96;
// 0.60 ms at the highest supported rate (192 kHz), rounded up.
const MAX_DELAY: usize = 116;
type Stereo = [f32; 2];

fn random(state: &mut u32) -> f32 {
    let mut s = *state;
    s ^= s << 13;
    s ^= s >> 17;
    s ^= s << 5;
    *state = s;
    (s as i32) as f32 * (1. / 2147483648.)
}

#[derive(Clone, Copy)]
enum Timbre {
    Low,
    Band,
    High,
    /// A high-passed pressure release whose upper cutoff falls to this Hz.
    Hiss(f32),
    Sine(f32),
    Pcm(&'static [u8]),
}

struct Voice {
    wait: usize,
    remaining: usize,
    noise: u32,
    // Coefficients and history of a transposed direct form II biquad.
    filter: [f32; 5],
    state: [f32; 2],
    clip: &'static [u8],
    phase: f32,
    step: f32,
    sweep: f32,
    gain: f32,
    attack: f32,
    rise: f32,
    sustain: usize,
    decay: f32,
    cutoff: f32,
    low: f32,
    lr: Stereo,
    send: f32,
    dry: bool,
    priority: f32,
    far_ear: usize,
    lag: usize,
    shadow: f32,
    shadow_cut: f32,
}

impl Voice {
    fn sample(&mut self) -> f32 {
        let x = if !self.clip.is_empty() {
            let value = crate::companion::pcm(self.clip, self.phase);
            self.phase += self.step;
            value
        } else if self.step > 0. {
            // Parabolic sine with a correction term. Phase wraps at ±1.
            self.phase += self.step;
            if self.phase >= 1. {
                self.phase -= 2.;
            }
            self.step *= self.sweep;
            let p = 4. * self.phase * (1. - self.phase.abs());
            p * (0.775 + 0.225 * p.abs())
        } else {
            self.cutoff *= self.sweep;
            let white = random(&mut self.noise);
            let [a, b, c, d, e] = self.filter;
            let y = white * a + self.state[0];
            self.state = [white * b - y * d + self.state[1], white * c - y * e];
            y
        };
        self.attack = (self.attack + self.rise).min(1.);
        if self.sustain > 0 {
            self.sustain -= 1;
        } else {
            self.gain *= self.decay;
        }
        self.low += self.cutoff * (x - self.low);
        self.low * self.gain * self.attack
    }
}

struct Tap {
    ring: Vec<f32>,
    at: usize,
    low: f32,
}

impl Tap {
    fn read(&mut self, filter: f32) -> f32 {
        self.low += filter * (self.ring[self.at] - self.low);
        self.low
    }
    fn write(&mut self, x: f32) {
        self.ring[self.at] = x;
        self.at += 1;
        if self.at == self.ring.len() {
            self.at = 0;
        }
    }
}

struct Room {
    taps: [Tap; 4],
    filter: f32,
}

impl Room {
    fn new(rate: f32) -> Self {
        Self {
            taps: [0.0297, 0.0371, 0.0411, 0.0539].map(|delay| Tap {
                ring: vec![0.; (delay * rate) as usize | 1],
                at: 0,
                low: 0.,
            }),
            filter: 1. - (-TAU * 3600. / rate).exp(),
        }
    }

    fn step(&mut self, [l, r]: Stereo) -> Stereo {
        let [a, b, c, d] = self.taps.each_mut().map(|t| t.read(self.filter));
        // Orthonormal Hadamard matrix, with 0.69 loop gain.
        let k = 0.345;
        self.taps[0].write(l + k * (a + b + c + d));
        self.taps[1].write(r + k * (a - b + c - d));
        self.taps[2].write(0.65 * r + k * (a + b - c - d));
        self.taps[3].write(-0.65 * l + k * (a - b - c + d));
        [a + 0.62 * c - 0.45 * d, b + 0.58 * d + 0.42 * c]
    }
}

#[derive(Default, Clone, Copy)]
struct Mix {
    direct: Stereo,
    room: Stereo,
    ears: Stereo,
}

pub(super) struct Mixer {
    rate: f32,
    seed: u32,
    voices: Vec<Voice>,
    recent_paws: [u32; 8],
    street_takes: [u8; 24 + 14],
    work: Vec<Mix>,
    // Per-voice delay offsets share one preallocated stereo accumulation
    // buffer, including carry between AudioWorklet quanta.
    delayed: Vec<Stereo>,
    room: Room,
    returns: returns::Returns,
    tail: usize,
    low: Stereo,
    shelf: f32,
    target: f32,
    glide: f32,
    cut: f32,
    duck: f32,
    send: f32,
    restore: f32,
    volume: f32,
    level: f32,
    level_step: f32,
}

/// Parameters for one field event, before distance attenuation.
pub(super) struct Cue {
    pub id: u32,
    pub kind: u32,
    pub gain: f32,
    pub pan: f32,
    pub metres: f32,
    pub enclosure: f32,
    pub blocked: bool,
    /// Fraction of the source direction behind the listener.
    pub rear: f32,
}

impl Mixer {
    pub fn new(rate: u32, seed: u32) -> Self {
        let rate = rate.clamp(8000, 192000) as f32;
        Self {
            rate,
            seed: seed.max(1),
            voices: Vec::with_capacity(VOICES),
            recent_paws: [0; 8],
            street_takes: [u8::MAX; 24 + 14],
            work: vec![Mix::default(); MAX_FRAMES],
            delayed: vec![[0.; 2]; MAX_FRAMES + MAX_DELAY],
            room: Room::new(rate),
            returns: returns::Returns::new(rate),
            tail: 0,
            low: [0.; 2],
            shelf: 1.,
            target: 1.,
            glide: 1. - (-25. / rate).exp(),
            cut: 1. - (-TAU * 1800. / rate).exp(),
            duck: 0.,
            send: 0.,
            restore: (-7. / rate).exp(),
            volume: 1.,
            level: 1.,
            level_step: 1. / (0.006 * rate),
        }
    }

    pub fn listen(&mut self, injured: f32, suppressed: f32, volume: f32) {
        let db = (-10. * bounded(injured, 0., 1.) - 6. * bounded(suppressed, 0., 1.)).max(-12.);
        self.target = 10_f32.powf(db / 20.);
        self.volume = bounded(volume, 0., 1.);
        // Idle blocks skip rendering. A change in silence must already
        // apply to the pressure front of the next shot.
        if self.tail == 0 {
            self.level = self.volume;
            self.shelf = self.target;
        }
    }

    pub fn space(&mut self, distances: [f32; 3]) {
        self.returns.probe(distances, self.tail == 0);
    }

    /// The owner’s paw and hoof contacts arrive over the same short
    /// history as road impacts. Ignore repeats even if a slot changed or
    /// a busy street temporarily left no space in the control frame.
    pub fn footfalls(&mut self, packet: &[f32]) {
        use crate::layout::{paw, IMPACT_WIDTH};
        for &[id, material, force, metres, pan] in packet.as_chunks::<IMPACT_WIDTH>().0 {
            let code = (-material) as u8;
            let animal = code & !paw::SURFACE;
            let surface = code & paw::SURFACE;
            if -material != f32::from(code)
                || !matches!(animal, paw::DOG | paw::CAT | paw::GOAT)
                || surface > paw::SHAKE
                || !(1. ..=16_777_215.).contains(&id)
                || id.fract() != 0.
                || self.recent_paws.contains(&(id as u32))
            {
                continue;
            }
            self.recent_paws.rotate_right(1);
            self.recent_paws[0] = id as u32;
            // Drop this step before it would steal an existing voice.
            if self.voices.len() > VOICES - 10 {
                continue;
            }
            let gain = bounded(force, 0., 1.) * if surface == paw::SHAKE { 1. } else { 0.66 };
            // Use the same roll-off and early reflections as the player's steps.
            if let Some(mut paint) = self.spatial(&Cue {
                id: 14,
                kind: 0,
                gain,
                pan,
                metres,
                enclosure: 0.,
                blocked: false,
                rear: 0.,
            }) {
                paint.paw(animal, surface);
            }
        }
    }

    pub fn cue(&mut self, c: Cue) {
        if let Some(mut paint) = self.spatial(&c) {
            paint.play(c.id, c.kind);
        }
    }

    fn spatial(&mut self, c: &Cue) -> Option<Paint<'_>> {
        let distance = bounded(c.metres, 0., 1501.);
        let pan = bounded(c.pan, -1., 1.);
        let room = bounded(c.enclosure, 0., 1.);
        // Meridian sound-space distances. Scale the suppressed report's
        // reference distance as well as its level.
        let reference = match c.id {
            1 if (c.kind >> 8) & 3 == 1 => 5.6,
            1 => 14.,
            20 => 20.,
            32 => 17.,
            // A sleeve or a breath falls away sooner than the weight
            // of a landing. Keep the close exchange at arm's length.
            35..=37 => 1.65,
            38 => 1.15,
            39 => 3.6,
            40 => 1.1,
            41 => 1.8,
            _ => 3.,
        };
        let mut level = bounded(c.gain, 0., 1.5)
            * if c.id == 14 {
                (1. - (distance - 1.5).max(0.) / 23.5).max(0.)
            } else {
                reference / distance.max(reference)
            };
        let rear = bounded(c.rear, 0., 1.);
        let cutoff = if c.blocked {
            level *= 0.6;
            650.
        } else {
            18000. / (1. + distance * 0.022 + rear * 3.3)
        };
        if level < 0.001 {
            return None;
        }
        let pitch = 1. + random(&mut self.seed) * 0.047;
        let rate = self.rate;
        let side = if distance > 0. { pan.abs() } else { 0. };
        // Half a cycle of interaural delay can cancel a narrow warning in
        // mono. Limit the delay for those cues, retaining level and treble
        // differences. Every layer of one event shares its arrival time.
        let delay_limit = match c.id {
            31 => 0.000055,                // Warden radio
            13 if c.kind == 1 => 0.000033, // ringing metal
            19 | 22 | 32 => 0.000042,      // pin, near miss, steel target
            _ => 0.00060,
        };
        Some(Paint {
            mix: self,
            level,
            // The muzzle carries much further than the action and brass.
            mechanism: (2.5 / distance.max(2.5)) / (reference / distance.max(reference)),
            // Spatial voices reach the far ear later and darker. Keep a
            // little crossfeed even when a sound is directly to one side.
            pan: if distance > 0. { pan * 0.86 } else { pan },
            lag: (rate * (0.00060 * side).min(delay_limit)).round() as usize,
            shadow_cut: 1. - (-TAU * 16500. / ((1. + 5. * side) * rate)).exp(),
            pitch,
            room,
            // The hit marker is immediate. Steel plates and the street
            // fight itself are sources in the world, even at short range.
            delay: if matches!(c.id, 32 | 35..=41) {
                distance / 343.
            } else {
                (distance - 60.).max(0.) / 343.
            },
            cutoff: 1. - (-TAU * cutoff / rate).exp(),
            dry: matches!(c.id, 25..=30),
        })
    }

    fn add(&mut self, v: Voice) {
        if self.voices.len() < VOICES {
            self.voices.push(v);
        } else if let Some(quiet) = self
            .voices
            .iter_mut()
            .min_by(|a, b| a.priority.total_cmp(&b.priority))
        {
            if quiet.priority < v.priority {
                *quiet = v;
            }
        }
        self.tail = (self.rate * 1.45) as usize;
    }

    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.tail == 0 && self.voices.is_empty() {
            return;
        }
        let work = &mut self.work[..left.len()];
        work.fill(Mix::default());
        let delayed = &mut self.delayed;
        self.voices.retain_mut(|v| {
            let skip = v.wait.min(work.len());
            v.wait -= skip;
            let count = (work.len() - skip).min(v.remaining);
            for (j, mix) in work[skip..skip + count].iter_mut().enumerate() {
                let x = v.sample();
                let [l, r] = v.lr.map(|g| x * g);
                if v.dry {
                    mix.ears[0] += l;
                    mix.ears[1] += r;
                } else {
                    if v.lag == 0 {
                        mix.direct[0] += l;
                        mix.direct[1] += r;
                    } else {
                        let near = 1 - v.far_ear;
                        let pair = [l, r];
                        mix.direct[near] += pair[near];
                        v.shadow += v.shadow_cut * (pair[v.far_ear] - v.shadow);
                        delayed[skip + j + v.lag][v.far_ear] += v.shadow;
                    }
                    mix.room[0] += l * v.send;
                    mix.room[1] += r * v.send;
                }
            }
            v.remaining -= count;
            if v.sustain == 0 && v.wait == 0 {
                v.priority *= v.decay.powi(count as i32);
            }
            v.remaining > 0
        });
        for (n, ((mix, l), r)) in work.iter().zip(left).zip(right).enumerate() {
            let direct = [mix.direct[0] + delayed[n][0], mix.direct[1] + delayed[n][1]];
            let early = self.returns.step(direct);
            let wet = self.room.step(mix.room);
            self.shelf += (self.target - self.shelf) * self.glide;
            // A live fader takes at most six milliseconds to reach an
            // exact mute. The slower hearing response stays independent.
            self.level += (self.volume - self.level).clamp(-self.level_step, self.level_step);
            self.duck += (self.send - self.duck) * self.glide.min(1.) * 7.;
            self.send *= self.restore;
            for (i, out) in [l, r].into_iter().enumerate() {
                let sample = direct[i] + early[i] + wet[i];
                self.low[i] += (sample - self.low[i]) * self.cut;
                let voice = self.low[i] + (sample - self.low[i]) * self.shelf;
                let input = *out * (1. - self.duck) + voice + mix.ears[i];
                // A soft knee above -6 dB leaves the quiet parts unchanged.
                let over = (input.abs() - 0.5).max(0.);
                let mixed = if over > 0. {
                    input.signum() * (0.5 + over / (1. + over / 0.48))
                } else {
                    input
                };
                // Set the level after compression so the slider scales
                // peaks and tails equally. At zero pass the ambience through.
                *out += (mixed - *out) * self.level;
            }
        }
        delayed.copy_within(work.len()..work.len() + MAX_DELAY, 0);
        delayed[MAX_DELAY..MAX_DELAY + work.len()].fill([0.; 2]);
        if self.voices.is_empty() {
            self.tail = self.tail.saturating_sub(work.len());
        }
    }
}

fn filter(shape: Timbre, hz: f32, q: f32, rate: f32) -> [f32; 5] {
    let (sin, cos) = (TAU * hz.min(rate * 0.44) / rate).sin_cos();
    let alpha = sin / (2. * q);
    let a = 1. / (1. + alpha);
    let b = match shape {
        Timbre::Low => [(1. - cos) * 0.5, 1. - cos, (1. - cos) * 0.5],
        Timbre::High | Timbre::Hiss(_) => [(1. + cos) * 0.5, -1. - cos, (1. + cos) * 0.5],
        Timbre::Band => [alpha, 0., -alpha],
        Timbre::Sine(_) | Timbre::Pcm(_) => return [0.; 5],
    };
    [
        b[0] * a,
        b[1] * a,
        b[2] * a,
        -2. * cos * a,
        (1. - alpha) * a,
    ]
}
