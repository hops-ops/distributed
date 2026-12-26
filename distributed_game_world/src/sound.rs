//! Deterministic streaming stereo environmental synthesis. No browser or
//! audio device is owned here. Hosts supply environmental controls and read
//! PCM in their own audio callback or scheduled buffers.
mod ambience;
mod cues;
mod fire;
mod forge;
mod water;
mod weather;

pub use ambience::{WaterAudio, WaterfallAudio};
pub use cues::{render_fire_sound, FireBurst, FireCue, FireSoundOptions};
pub use fire::{FireProfile, FireSynth};
pub use forge::ForgeAudio;
pub use water::WaterContact;
pub use weather::{WeatherAudio, WeatherMixer};

const TAU: f64 = std::f64::consts::TAU;
fn pole(hz: f64, rate: f64) -> f64 {
    1. - (-TAU * hz.min(rate * 0.46) / rate).exp()
}
fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
fn finite(x: f32, low: f32, high: f32) -> f32 {
    if x.is_finite() {
        x.clamp(low, high)
    } else {
        low
    }
}

#[derive(Clone, Copy)]
struct Rng(u32);
impl Rng {
    fn new(seed: u32) -> Self {
        Self(if seed == 0 { 0x7bd4914f } else { seed })
    }
    fn named(seed: u32, name: &str) -> Self {
        let mut x = seed ^ 0x72bd7e51;
        for c in name.encode_utf16() {
            x = (x ^ u32::from(c)).wrapping_mul(16777619);
        }
        Self(if x == 0 { 0x9e3779b9 } else { x })
    }
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / 4294967296.
    }
    fn noise(&mut self) -> f64 {
        2. * self.next() - 1.
    }
    fn wait(&mut self) -> f64 {
        -self.next().max(1e-6).ln()
    }
}

#[derive(Clone, Copy)]
struct Resonator {
    a: f64,
    b: f64,
    gain: f64,
    current: f64,
    previous: f64,
}
impl Resonator {
    fn new(hz: f64, bandwidth: f64, rate: f64) -> Self {
        let r = (-std::f64::consts::PI * bandwidth / rate).exp();
        let w = TAU * hz.min(rate * 0.4) / rate;
        Self {
            a: 2. * r * w.cos(),
            b: -r * r,
            gain: w.sin() * (1. - r * r).sqrt(),
            current: 0.,
            previous: 0.,
        }
    }
    fn next(&mut self, input: f64) -> f64 {
        let v = self.gain * input + self.a * self.current + self.b * self.previous;
        self.previous = self.current;
        self.current = v;
        v
    }
}

/// Soft shared output limiter preserves quiet signals and summing headroom.
fn limit(x: f64) -> f32 {
    let over = x.abs() - 0.72;
    if over <= 0. {
        x as f32
    } else {
        (x.signum() * (0.72 + 0.24 * over / (0.24 + over))) as f32
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FireSource {
    pub id: u32,
    pub profile: FireProfile,
    pub intensity: f32,
    pub wind: f32,
    pub drive: f32,
    pub distance: f32,
    pub pan: f32,
    pub gain: f32,
}

struct FireVoice {
    source: FireSource,
    synth: FireSynth,
    gain: f64,
    pan: f64,
    filter: f64,
    target_gain: f64,
    target_filter: f64,
    low: [f64; 2],
    fade: f64,
    retired: bool,
    follow: [f64; 5],
    ratio: f64,
    phase: f64,
    previous: [f64; 2],
    following: [f64; 2],
    primed: bool,
}
impl FireVoice {
    fn acoustic(source: FireSource, rate: f64) -> [f64; 2] {
        let intensity = f64::from(source.intensity);
        let response = intensity.powf(0.82) * (0.25 + 0.75 * intensity);
        let gain = response * f64::from(source.gain) / (1. + f64::from(source.distance) * 0.018);
        let cutoff = pole(
            16000. / (1. + f64::from(source.distance) * 0.012) + f64::from(source.wind) * 1800.,
            rate,
        );
        [gain, cutoff]
    }
    fn new(source: FireSource, seed: u32, rate: u32) -> Self {
        // Fire energy mostly lies below 12 kHz. The source's compact
        // live-buffer mode uses 24 kHz; interpolate the continuous generator
        // to the actual audio clock rather than duplicating a sampled loop.
        let live_rate = rate.min(24000);
        let rate_f64 = f64::from(rate);
        let [target_gain, target_filter] = Self::acoustic(source, rate_f64);
        Self {
            source,
            synth: FireSynth::new(
                source.profile,
                seed,
                live_rate,
                source.intensity,
                source.wind,
            ),
            gain: 0.,
            pan: source.pan as f64,
            filter: target_filter,
            target_gain,
            target_filter,
            low: [0.; 2],
            fade: 0.,
            retired: false,
            follow: [0.045, 0.085, 0.065, 0.09, 0.11].map(|t| 1. - (-1. / (rate_f64 * t)).exp()),
            ratio: f64::from(live_rate) / rate_f64,
            phase: 0.,
            previous: [0.; 2],
            following: [0.; 2],
            primed: false,
        }
    }
    fn retarget(&mut self, source: FireSource, rate: f64) {
        self.source = source;
        self.retired = false;
        [self.target_gain, self.target_filter] = Self::acoustic(source, rate);
    }
    fn excitation(&mut self) -> [f64; 2] {
        self.synth.next(
            self.source.intensity as f64,
            self.source.wind as f64,
            self.source.drive as f64,
        )
    }
    fn next(&mut self) -> [f64; 2] {
        let target = if self.retired { 0. } else { 1. };
        self.fade = mix(self.fade, target, self.follow[usize::from(self.retired)]);
        self.gain = mix(self.gain, self.target_gain, self.follow[2]);
        self.pan = mix(self.pan, self.source.pan as f64, self.follow[3]);
        self.filter = mix(self.filter, self.target_filter, self.follow[4]);
        let sample = if self.ratio == 1. {
            self.excitation()
        } else {
            if !self.primed {
                self.previous = self.excitation();
                self.following = self.excitation();
                self.primed = true;
            }
            let sample =
                std::array::from_fn(|i| mix(self.previous[i], self.following[i], self.phase));
            self.phase += self.ratio;
            if self.phase >= 1. {
                self.phase -= 1.;
                self.previous = self.following;
                self.following = self.excitation();
            }
            sample
        };
        for (slot, value) in self.low.iter_mut().zip(sample) {
            *slot += self.filter * (value - *slot);
        }
        let scale = self.gain * self.fade;
        [
            self.low[0] * scale * (1. - self.pan).sqrt(),
            self.low[1] * scale * (1. + self.pan).sqrt(),
        ]
    }
}
struct CueVoice {
    left: Vec<f32>,
    right: Vec<f32>,
    cursor: usize,
}

/// Combined weather, local fire and water splash mixer. Only the nearest audible sources
/// selected by the host are retained, with short fades across source changes.
pub struct Soundscape {
    rate: u32,
    seed: u32,
    weather: WeatherMixer,
    fire: Vec<FireVoice>,
    cues: Vec<CueVoice>,
    next_cue: u32,
    water: water::WaterMixer,
    ambience: ambience::Ambience,
    hammers: forge::Hammers,
}
impl Soundscape {
    pub fn new(sample_rate: u32, seed: u32) -> Self {
        let rate = sample_rate.clamp(8000, 192000);
        Self {
            rate,
            seed,
            weather: WeatherMixer::new(rate, seed, WeatherAudio::default()),
            fire: Vec::with_capacity(12),
            cues: Vec::with_capacity(16),
            next_cue: 0,
            water: water::WaterMixer::new(rate, seed),
            ambience: ambience::Ambience::new(rate, seed),
            hammers: forge::Hammers::new(rate, seed),
        }
    }
    /// Prepare one bounded workshop impact sample before the hammering stage.
    pub fn prepare_hammer(&mut self) {
        self.hammers.prepare();
    }
    /// Play one of the shared thermal hammer schedule's eight impacts.
    pub fn hammer(&mut self, strike: usize, distance: f32, pan: f32) {
        self.hammers.play(strike, distance, pan);
    }

    pub fn set_water(&mut self, state: WaterAudio) {
        self.ambience.update(state);
    }
    pub fn set_weather(&mut self, state: WeatherAudio) {
        self.weather.update(state);
    }
    pub fn set_fire_sources(&mut self, sources: &[FireSource]) {
        for voice in &mut self.fire {
            voice.retired = true;
        }
        for input in sources.iter().take(6) {
            let source = FireSource {
                intensity: finite(input.intensity, 0., 1.),
                wind: finite(input.wind, 0., 1.),
                drive: finite(input.drive, 0., 2.),
                distance: finite(input.distance, 0., 100000.),
                pan: finite(input.pan, -1., 1.),
                gain: finite(input.gain, 0., 1.),
                ..*input
            };
            if let Some(voice) = self
                .fire
                .iter_mut()
                .find(|v| v.source.id == source.id && v.source.profile == source.profile)
            {
                voice.retarget(source, f64::from(self.rate));
                continue;
            }
            if self.fire.len() >= 12 {
                if let Some(i) = self.fire.iter().position(|v| v.retired && v.fade < 0.1) {
                    self.fire.swap_remove(i);
                } else {
                    continue;
                }
            }
            self.fire.push(FireVoice::new(
                source,
                self.seed ^ source.id.rotate_left(13),
                self.rate,
            ));
        }
    }
    /// Trigger a local water contact. Strength controls impact energy, depth
    /// is in metres, speed is in metres per second and pan spans left to right.
    /// An empty or dry contact is silent.
    pub fn splash(&mut self, strength: f32, depth_m: f32, speed_m_s: f32, pan: f32) {
        self.water_contact(WaterContact::Step, strength, depth_m, speed_m_s, pan);
    }
    /// Select the movement that displaced the water. Units match [Self::splash].
    pub fn water_contact(
        &mut self,
        action: WaterContact,
        strength: f32,
        depth_m: f32,
        speed_m_s: f32,
        pan: f32,
    ) {
        self.water.splash(action, strength, depth_m, speed_m_s, pan);
    }
    pub fn thunder(&mut self, delay_seconds: f32, distance_m: f32, pan: f32, strength: f32) {
        self.weather
            .strike(delay_seconds, distance_m, pan, strength);
    }
    pub fn cue(
        &mut self,
        profile: FireProfile,
        cue: FireCue,
        strength: f32,
        distance_m: f32,
        pan: f32,
    ) {
        if self.cues.len() >= 16 || strength <= 0. {
            return;
        }
        self.next_cue = self.next_cue.wrapping_add(1);
        let [left, right] = cues::burst(
            profile,
            self.seed.wrapping_add(self.next_cue.wrapping_mul(7919)),
            self.rate,
            finite(strength, 0., 1.),
            finite(distance_m, 0., 100000.),
            finite(pan, -1., 1.),
            cue,
        );
        self.cues.push(CueVoice {
            left,
            right,
            cursor: 0,
        });
    }
    fn next(&mut self) -> [f32; 2] {
        let mut sample = self.weather.next();
        for voice in &mut self.fire {
            let v = voice.next();
            sample[0] += v[0];
            sample[1] += v[1];
        }
        self.fire.retain(|v| !v.retired || v.fade > 0.0001);
        let mut i = self.cues.len();
        while i > 0 {
            i -= 1;
            let c = &mut self.cues[i];
            sample[0] += f64::from(c.left[c.cursor]);
            sample[1] += f64::from(c.right[c.cursor]);
            c.cursor += 1;
            if c.cursor >= c.left.len() {
                self.cues.swap_remove(i);
            }
        }
        self.water.mix_into(&mut sample);
        self.hammers.mix_into(&mut sample);
        self.ambience.mix_into(&mut sample);
        [limit(sample[0]), limit(sample[1])]
    }
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        assert_eq!(left.len(), right.len());
        for (l, r) in left.iter_mut().zip(right) {
            [*l, *r] = self.next();
        }
    }
    pub fn render_interleaved(&mut self, out: &mut [f32]) {
        assert!(out.len().is_multiple_of(2));
        for pair in out.as_chunks_mut::<2>().0 {
            *pair = self.next();
        }
    }
}

#[cfg(test)]
mod tests;
