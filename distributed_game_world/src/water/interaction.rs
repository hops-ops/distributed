//! Metric impact ring buffer, sediment advection, current around stones,
//! refraction and multi-point buoyancy. Host entity identities and collision
//! remain owned by the game simulation.
use super::spectral::{SeaState, Spectrum};

pub const MAX_IMPACTS: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
pub struct Impact {
    pub position: [f32; 2],
    pub born: f32,
    pub strength: f32,
    pub velocity: [f32; 2],
    pub radius: f32,
    pub silt: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    #[default]
    Remote,
    Local,
    Strike,
}

pub struct Impacts {
    events: [Impact; MAX_IMPACTS],
    priorities: [Priority; MAX_IMPACTS],
    cursor: usize,
}
impl Default for Impacts {
    fn default() -> Self {
        Self {
            events: [Impact {
                born: -100.,
                ..Impact::default()
            }; MAX_IMPACTS],
            priorities: [Priority::Remote; MAX_IMPACTS],
            cursor: 0,
        }
    }
}
impl Impacts {
    pub fn push(&mut self, event: Impact) {
        self.events[self.cursor] = event;
        self.priorities[self.cursor] = Priority::Remote;
        self.cursor = (self.cursor + 1) % MAX_IMPACTS;
    }
    /// Place a contact into the existing fixed GPU-sized history. A crowd
    /// cannot erase fresh player footsteps or combat strikes.
    pub fn push_prioritized(&mut self, event: Impact, priority: Priority) -> bool {
        let age = |i: usize| event.born - self.events[i].born;
        let free = (0..MAX_IMPACTS).find(|&i| self.events[i].strength <= 0. || age(i) >= 3.2);
        let replace = || {
            (0..MAX_IMPACTS)
                .filter(|&i| {
                    self.priorities[i] < priority
                        || (age(i) > 0.13 && (self.priorities[i] == priority || age(i) > 2.4))
                })
                .min_by(|&a, &b| {
                    self.priorities[a]
                        .cmp(&self.priorities[b])
                        .then_with(|| self.events[a].born.total_cmp(&self.events[b].born))
                })
        };
        let Some(slot) = free.or_else(replace) else {
            return false;
        };
        self.events[slot] = event;
        self.priorities[slot] = priority;
        true
    }
    pub fn events(&self) -> &[Impact; MAX_IMPACTS] {
        &self.events
    }
    pub fn local_force(&self, position: [f32; 2], time: f32, period: f32) -> f32 {
        self.events
            .iter()
            .filter(|e| time >= e.born && time - e.born < 0.12)
            .map(|e| {
                let [x, z] = delta(position, e.position, period);
                e.strength * (-(x * x + z * z) / (e.radius.max(0.2).powi(2) * 2.)).exp()
            })
            .sum()
    }
}

pub fn delta(a: [f32; 2], b: [f32; 2], period: f32) -> [f32; 2] {
    std::array::from_fn(|i| {
        let d = a[i] - b[i];
        d - period * (d / period).round()
    })
}

/// Presentation-only gait sample. The caller owns the true position and
/// ground contact; distance is measured on the periodic water lattice.
#[derive(Clone, Copy, Debug)]
pub struct WalkerSample {
    pub position: [f32; 2],
    pub depth: f32,
    pub lift: f32,
    pub radius: f32,
    pub time: f32,
    pub priority: Priority,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Walker {
    previous: Option<WalkerSample>,
    stride: f32,
    last_contact: Option<f32>,
    side: bool,
}
impl Walker {
    /// Swimmers displace a shallow layer with alternate arm strokes. Bed
    /// depth has no bearing on the strength of a stroke or its sediment.
    /// Share contact history with the last wading step on either bank.
    pub fn stroke(&mut self, mut sample: WalkerSample, period: f32) -> Option<Impact> {
        sample.depth = sample.depth.min(0.30);
        sample.lift = 0.;
        sample.radius += 0.32;
        let mut impact = self.observe(sample, period)?;
        impact.strength *= 0.62;
        impact.silt = 0.;
        Some(impact)
    }

    pub fn observe(&mut self, sample: WalkerSample, period: f32) -> Option<Impact> {
        let previous = self.previous.replace(sample)?;
        let elapsed = sample.time - previous.time;
        let displacement = delta(sample.position, previous.position, period);
        let travel = displacement[0].hypot(displacement[1]);
        // Never reconstruct a step across a network correction, respawn
        // or the reappearance of an actor culled several frames ago.
        if elapsed <= 0. || elapsed > 0.35 || travel > 1.25 {
            self.stride = 0.;
            return None;
        }
        let wet = |s: WalkerSample| s.depth > 0.018 && s.lift <= 0.19 && s.lift <= s.depth + 0.025;
        if !wet(sample) {
            self.stride = 0.;
            return None;
        }
        let entering = !wet(previous);
        if entering {
            self.stride = 0.;
        }
        self.stride += travel;
        let local = sample.priority == Priority::Local;
        let spacing = (sample.radius * 0.87 + if local { 0.12 } else { 0.31 }).clamp(0.39, 0.95);
        let since = self.last_contact.map_or(100., |t| sample.time - t);
        let landing = entering && previous.lift > 0.19 && previous.lift > sample.lift;
        if !landing
            && !(entering && travel > 0.022)
            && (travel < 0.001 || self.stride < spacing || since < if local { 0.11 } else { 0.26 })
        {
            return None;
        }
        self.stride = 0.;
        self.last_contact = Some(sample.time);
        self.side = !self.side;
        let speed = (travel / elapsed).min(7.);
        let direction = if travel > 0.001 {
            displacement.map(|x| x / travel)
        } else {
            [0., 0.]
        };
        let strength =
            (0.42 + sample.depth * 1.23 + speed * 0.105 + if landing { 0.46 } else { 0. })
                .clamp(0., 2.4);
        let side = if self.side { 1. } else { -1. };
        let offset = sample.radius * 0.35 * side;
        let position = [
            (sample.position[0] - direction[1] * offset).rem_euclid(period),
            (sample.position[1] + direction[0] * offset).rem_euclid(period),
        ];
        Some(Impact {
            position,
            born: sample.time,
            strength: strength * if local { 1. } else { 0.72 },
            velocity: direction.map(|x| x * speed),
            radius: (sample.radius * 0.79 + 0.09).clamp(0.28, 0.76),
            silt: if landing { 0.52 } else { 0.28 },
        })
    }
}

pub const MAX_SPLASHES: usize = 256;
const GRAVITY: f32 = 9.81;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplashKind {
    Drop,
    Ring,
}

#[derive(Clone, Copy, Debug)]
pub struct SplashSample {
    pub position: [f32; 2],
    pub height: f32,
    /// Horizontal axes match the water phase lattice. Y is vertical.
    pub velocity: [f32; 3],
    pub radius: f32,
    pub alpha: f32,
    pub age: f32,
    pub kind: SplashKind,
}

#[derive(Clone, Copy, Debug)]
struct Drop {
    origin: [f32; 2],
    level: f32,
    velocity: [f32; 3],
    born: f32,
    flight: f32,
    radius: f32,
    opacity: f32,
    ring: bool,
    priority: Priority,
}
impl Drop {
    fn expires(self) -> f32 {
        self.born + self.flight + if self.ring { 0.24 } else { 0. }
    }
    fn sample(self, time: f32, period: f32) -> Option<SplashSample> {
        let age = time - self.born;
        if age < 0. || time >= self.expires() {
            return None;
        }
        let air = age < self.flight;
        let t = age.min(self.flight);
        let [vx, vy, vz] = self.velocity;
        // Closed-form ballistic arc with a short, decaying horizontal
        // drift. Neither the frame rate nor a floating-origin shift
        // changes the landing point.
        let friction = (1. - (-t * 0.7).exp()) / 0.7;
        let position = [
            (self.origin[0] + vx * friction).rem_euclid(period),
            (self.origin[1] + vz * friction).rem_euclid(period),
        ];
        let (height, velocity, radius, alpha, progress, kind) = if air {
            (
                self.level + (vy * t - 0.5 * GRAVITY * t * t).max(0.),
                [
                    vx * (-t * 0.7).exp(),
                    vy - GRAVITY * t,
                    vz * (-t * 0.7).exp(),
                ],
                self.radius,
                self.opacity * (0.74 + 0.26 * (1. - t / self.flight)),
                age / self.flight,
                SplashKind::Drop,
            )
        } else {
            let progress = ((age - self.flight) / 0.24).clamp(0., 1.);
            (
                self.level,
                [0.; 3],
                self.radius * (2. + progress * 5.),
                self.opacity * 0.34 * (1. - progress).powi(2),
                progress,
                SplashKind::Ring,
            )
        };
        Some(SplashSample {
            position,
            height,
            velocity,
            radius,
            alpha,
            age: progress,
            kind,
        })
    }
}

/// Bounded ballistic particles. Local actions may replace distant droplets,
/// while remote crowds cannot evict the player's active splash.
pub struct Splashes {
    drops: Vec<Drop>,
    sequence: u32,
}
impl Default for Splashes {
    fn default() -> Self {
        Self {
            drops: Vec::with_capacity(MAX_SPLASHES),
            sequence: 0,
        }
    }
}
impl Splashes {
    pub fn clear(&mut self) {
        self.drops.clear();
    }
    pub fn advance(&mut self, time: f32) {
        self.drops.retain(|p| p.expires() > time);
    }
    pub fn samples(&self, time: f32, period: f32) -> impl Iterator<Item = SplashSample> + '_ {
        self.drops
            .iter()
            .filter_map(move |p| p.sample(time, period))
    }
    pub fn emit(&mut self, event: Impact, level: f32, priority: Priority) {
        if event.strength <= 0. || !level.is_finite() {
            return;
        }
        self.advance(event.born);
        let strength = event.strength.clamp(0.15, 4.);
        let count = match priority {
            Priority::Remote => (5. + strength * 2.).min(10.) as usize,
            Priority::Local => (12. + strength * 5.).min(24.) as usize,
            Priority::Strike => (17. + strength * 5.).min(37.) as usize,
        };
        self.sequence = self.sequence.wrapping_add(1);
        let seed = crate::variation(
            self.sequence
                ^ event.position[0].to_bits().rotate_left(7)
                ^ event.position[1].to_bits(),
        );
        let speed = event.velocity[0].hypot(event.velocity[1]).min(7.);
        let random = |i: usize, salt: u32| {
            (crate::variation(seed ^ ((i as u32).wrapping_mul(0x9e3779b9)) ^ salt) >> 8) as f32
                / 16_777_216.
        };
        for i in 0..count {
            let a = i as f32 * 2.399963 + random(i, 0x12) * 0.42;
            let direction = [a.cos(), a.sin()];
            let radial = event.radius * (0.08 + 0.44 * random(i, 0x72));
            let outward = (0.38 + 1.48 * random(i, 0x5d)) * strength.sqrt();
            let up = (0.85 + 1.65 * random(i, 0x73)) * strength.sqrt();
            let radius = (0.013 + 0.018 * random(i, 0x931)) * strength.sqrt().min(1.6);
            let drop = Drop {
                origin: [
                    event.position[0] + direction[0] * radial,
                    event.position[1] + direction[1] * radial,
                ],
                level,
                velocity: [
                    direction[0] * outward + event.velocity[0] * 0.15,
                    up + speed * 0.025,
                    direction[1] * outward + event.velocity[1] * 0.15,
                ],
                born: event.born + 0.046 * random(i, 0xafd),
                flight: 2. * (up + speed * 0.025) / GRAVITY,
                radius,
                opacity: 0.65 + 0.25 * random(i, 0x819),
                ring: i % 3 == 0,
                priority,
            };
            if self.drops.len() < MAX_SPLASHES {
                self.drops.push(drop);
            } else if let Some(slot) = (0..MAX_SPLASHES)
                .filter(|&i| {
                    self.drops[i].priority < priority
                        || (self.drops[i].priority == priority
                            && self.drops[i].expires() - event.born < 0.12)
                })
                .min_by(|&a, &b| {
                    self.drops[a]
                        .priority
                        .cmp(&self.drops[b].priority)
                        .then_with(|| self.drops[a].expires().total_cmp(&self.drops[b].expires()))
                })
            {
                self.drops[slot] = drop;
            }
        }
    }
}

/// A stationary landing makes a circular packet. A moving foot transfers
/// some momentum to the packet and stretches it along the travel axis.
/// Keep the same metric and decay as the client's sea_contacts shader.
pub fn ripple(event: Impact, point: [f32; 2], time: f32, period: f32) -> f32 {
    let age = time - event.born;
    if !(0. ..3.2).contains(&age) {
        return 0.;
    }
    let [x, z] = delta(point, event.position, period);
    let [vx, vz] = event.velocity;
    let drift = 0.043 * age / (age + 0.18);
    let (dx, dz) = (x - vx * drift, z - vz * drift);
    let along = dx * vx + dz * vz;
    let elongation = 0.29 * along / (8. + vx * vx + vz * vz);
    let distance = (dx * (dx - vx * elongation) + dz * (dz - vz * elongation)).sqrt();
    let r = distance - age * 2.5;
    event.strength * 0.031 * (-age * 1.98 - r * r * 3.).exp() * (r * 12.).cos()
}

/// Near-bed sediment clouds advected by current and spreading anisotropically
/// along the direction of an impact (WateryJS sediment.js).
pub fn sediment(event: Impact, point: [f32; 2], time: f32, current: [f32; 2], period: f32) -> f32 {
    let age = time - event.born;
    if !(0. ..3.1).contains(&age) {
        return 0.;
    }
    let [mut x, mut z] = delta(point, event.position, period);
    let travel = 0.16 * age / (age + 0.17);
    let [vx, vz] = event.velocity;
    x -= 0.5 * age * current[0] + travel * vx;
    z -= 0.5 * age * current[1] + travel * vz;
    let along = x * vx + z * vz;
    let area = event.radius.max(0.015).powi(2) + 0.044 * age;
    let d2 = x * x + z * z - along * along / (0.7 + vx * vx + vz * vz);
    let ramp = |v: f32| {
        let t = v.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let suspended = ramp(age / 0.12) * ramp((3.1 - age) / 0.95) / (1. + 1.5 * age);
    event.silt * event.strength * suspended * (-d2 / area).exp()
}

/// Deep-water Kelvin wake envelope, with its 19.47-degree half-angle.
pub fn kelvin_wake(behind: f32, lateral: f32, speed: f32, time: f32) -> f32 {
    let angle = 0.3535534;
    if behind <= 0. || lateral.abs() > behind * angle || speed < 0.15 {
        return 0.;
    }
    let k = 9.81 / (speed * speed).max(0.1);
    let arm = (lateral.abs() / (behind * angle)).clamp(0., 1.);
    ((behind * k + arm * arm * 4. - time * 0.7).cos())
        * (1. - arm).sqrt()
        * (-behind * 0.1).exp()
        * speed
        * 0.025
}

/// Potential flow around a circular boulder. Alternating, decaying vortices
/// in the lee create the asymmetric wake where foam spirals off the stone.
pub fn stone_current(
    point: [f32; 2],
    centre: [f32; 2],
    radius: f32,
    speed: f32,
    time: f32,
) -> [f32; 2] {
    let x = point[0] - centre[0];
    let z = point[1] - centre[1];
    let d2 = (x * x + z * z).max(radius * radius);
    let a = radius * radius / d2.powi(2);
    let mut u = speed * (1. - a * (x * x - z * z));
    let mut v = -2. * speed * a * x * z;
    if x > radius {
        let shed = (-((z / radius.max(0.1)).powi(2)) * 0.8 - (x / radius.max(0.1)) * 0.35).exp();
        u -= speed * 0.35 * shed;
        v += speed * 0.42 * shed * (time * speed * 3. - x * 2. / radius.max(0.1)).sin();
    }
    [u, v]
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HullPose {
    pub heave: f32,
    pub pitch: f32,
    pub roll: f32,
    pub wet_fraction: f32,
}

/// Nine probes on a virtual hull. Surface positions are synchronous with the
/// spectrum clock; the driver can smooth the resulting pose as desired.
pub fn buoyancy(
    spectrum: &Spectrum,
    position: [f32; 2],
    heading: f32,
    hull: [f32; 3],
    time: f32,
    state: SeaState,
) -> HullPose {
    let [half_length, half_width, draft] = hull;
    let (s, c) = heading.sin_cos();
    let mut samples = [[0.; 3]; 3];
    let mut wet = 0.;
    for (z, row) in samples.iter_mut().enumerate() {
        for (x, value) in row.iter_mut().enumerate() {
            let along = (x as f32 - 1.) * half_length;
            let across = (z as f32 - 1.) * half_width;
            *value = spectrum
                .probe(
                    position[0] + along * c - across * s,
                    position[1] + along * s + across * c,
                    time,
                    state,
                )
                .height;
            if *value > -draft {
                wet += 1. / 9.;
            }
        }
    }
    let heave = samples.iter().flatten().sum::<f32>() / 9.;
    let pitch =
        (samples.iter().map(|r| r[2] - r[0]).sum::<f32>() / (6. * half_length.max(0.01))).atan();
    let roll = (samples[2]
        .iter()
        .zip(samples[0])
        .map(|(a, b)| a - b)
        .sum::<f32>()
        / (6. * half_width.max(0.01)))
    .atan();
    HullPose {
        heave,
        pitch,
        roll,
        wet_fraction: wet,
    }
}

/// Unpolarised Fresnel reflectance, including total internal reflection.
pub fn reflectance(cosine: f32, n1: f32, n2: f32) -> f32 {
    let c = cosine.abs().min(1.);
    let eta = n1 / n2;
    let s2 = eta * eta * (1. - c * c);
    if s2 >= 1. {
        return 1.;
    }
    let t = (1. - s2).sqrt();
    let rs = (n1 * c - n2 * t) / (n1 * c + n2 * t);
    let rp = (n2 * c - n1 * t) / (n2 * c + n1 * t);
    0.5 * (rs * rs + rp * rp)
}

pub fn extinction(path: f32, absorption: [f32; 3]) -> [f32; 3] {
    absorption.map(|a| (-path.max(0.) * a.max(0.)).exp())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optical_fresnel_and_extinction() {
        assert!((reflectance(1., 1., 1.333) - 0.02037).abs() < 0.0001);
        assert_eq!(reflectance(0.2, 1.333, 1.), 1.);
        let t = extinction(2., [1.5, 0.3, 0.15]);
        assert!(t[0] < t[1] && t[1] < t[2]);
    }
    #[test]
    fn impact_tracks_wrap_and_expire() {
        let e = Impact {
            position: [1279.8, 4.],
            born: 0.,
            strength: 1.,
            radius: 0.3,
            ..Impact::default()
        };
        assert!(ripple(e, [0.2, 4.], 0.16, 1280.) > 0.01);
        assert_eq!(ripple(e, [0.2, 4.], 4., 1280.), 0.);
    }
    #[test]
    fn a_moving_impact_carries_momentum_through_the_phase_wrap() {
        let mut event = Impact {
            position: [1279.75, 0.],
            strength: 1.,
            ..Impact::default()
        };
        let fore = [0.5, 0.];
        let aft = [1279., 0.];
        assert_eq!(
            ripple(event, fore, 0.2, 1280.),
            ripple(event, aft, 0.2, 1280.)
        );
        event.velocity = [6., 0.];
        let crest = ripple(event, fore, 0.2, 1280.);
        assert!(crest > 0.015 && crest > ripple(event, aft, 0.2, 1280.));
        event.velocity = [-6., 0.];
        assert_eq!(crest, ripple(event, aft, 0.2, 1280.));
    }
    #[test]
    fn crowd_contacts_cannot_displace_fresh_local_or_strike_history() {
        let mut history = Impacts::default();
        let event = |born: f32, strength: f32| Impact {
            born,
            strength,
            radius: 0.4,
            ..Impact::default()
        };
        for _ in 0..MAX_IMPACTS {
            assert!(history.push_prioritized(event(0., 0.5), Priority::Remote));
        }
        for _ in 0..4 {
            assert!(history.push_prioritized(event(0., 1.25), Priority::Local));
        }
        assert!(history.push_prioritized(event(0., 3.), Priority::Strike));
        for i in 0..100 {
            history.push_prioritized(event(0.2 + i as f32 * 0.01, 0.5), Priority::Remote);
        }
        assert_eq!(
            history
                .events()
                .iter()
                .filter(|e| e.strength == 1.25)
                .count(),
            4
        );
        assert!(history.events().iter().any(|e| e.strength == 3.));
        assert_eq!(history.events().len(), MAX_IMPACTS);
        assert!(history.push_prioritized(event(3.3, 0.5), Priority::Remote));
    }

    #[test]
    fn paddling_crosses_room_boundaries_without_stirring_the_bed() {
        let strokes = |depth: f32| {
            let mut swimmer = Walker::default();
            let mut move_to = |x: f32, time: f32| {
                swimmer.stroke(
                    WalkerSample {
                        position: [x, 2.],
                        depth,
                        lift: depth - 1.,
                        radius: 0.34,
                        time,
                        priority: Priority::Local,
                    },
                    1280.,
                )
            };
            assert!(move_to(1279.65, 0.).is_none());
            let left = move_to(0.42, 0.22).unwrap();
            assert!(move_to(0.42, 0.36).is_none());
            let right = move_to(1.15, 0.45).unwrap();
            assert!(left.position[1] > 2.2 && right.position[1] < 1.8);
            assert!(move_to(70., 0.65).is_none());
            assert_eq!(left.silt, 0.);
            assert_eq!(right.silt, 0.);
            left.strength
        };
        assert_eq!(strokes(1.3), strokes(20.));
    }

    #[test]
    fn footsteps_cross_zero_phase_and_remain_quiet_on_dry_bed_or_teleport() {
        let mut walker = Walker::default();
        let sample = |x: f32, t: f32, depth: f32, lift: f32| WalkerSample {
            position: [x, 7.],
            depth,
            lift,
            radius: 0.34,
            time: t,
            priority: Priority::Local,
        };
        assert!(walker
            .observe(sample(1279.8, 0., 0.42, 0.), 1280.)
            .is_none());
        assert!(walker
            .observe(sample(0.06, 0.10, 0.42, 0.), 1280.)
            .is_none());
        let foot = walker.observe(sample(0.25, 0.20, 0.42, 0.), 1280.).unwrap();
        assert!(delta(foot.position, [0.25, 7.], 1280.)[0].abs() < 0.10);
        assert!(foot.velocity[0] > 1. && foot.velocity[0] < 3.);
        assert!(walker
            .observe(sample(0.65, 0.30, -0.10, 0.), 1280.)
            .is_none());
        assert!(walker
            .observe(sample(0.98, 0.40, 0.42, 0.6), 1280.)
            .is_none());
        // Feet cross into water on the observed landing, even when
        // horizontal motion is nearly zero.
        assert!(walker
            .observe(sample(0.98, 0.50, 0.42, 0.04), 1280.)
            .is_some());
        // A held network sample must not trigger a step when the minimum
        // interval expires. Retain the stride until the next moving sample.
        assert!(walker.observe(sample(1.5, 0.57, 0.42, 0.), 1280.).is_none());
        assert!(walker.observe(sample(1.5, 0.62, 0.42, 0.), 1280.).is_none());
        assert!(walker.observe(sample(1.6, 0.63, 0.42, 0.), 1280.).is_some());
        assert!(walker.observe(sample(70., 0.65, 0.42, 0.), 1280.).is_none());
        assert!(walker.observe(sample(70., 0.70, 0.42, 0.), 1280.).is_none());
    }

    #[test]
    fn spray_is_deterministic_bounded_ballistic_and_expires() {
        let event = Impact {
            position: [1279.95, 4.],
            born: 0.,
            strength: 1.8,
            velocity: [3., 0.],
            radius: 0.4,
            ..Impact::default()
        };
        let mut spray = Splashes::default();
        spray.emit(event, -0.48, Priority::Local);
        let first = spray.drops[0];
        let mid = first
            .sample(first.born + first.flight * 0.5, 1280.)
            .unwrap();
        let landing = first
            .sample(first.born + first.flight + 0.01, 1280.)
            .unwrap();
        assert!(mid.height > -0.48 && mid.kind == SplashKind::Drop);
        assert!(landing.kind == SplashKind::Ring && landing.height == -0.48);
        assert!(delta(landing.position, event.position, 1280.)[0].abs() < 2.0);
        let mut duplicate = Splashes::default();
        duplicate.emit(event, -0.48, Priority::Local);
        assert_eq!(spray.drops[0].origin, duplicate.drops[0].origin);
        for _ in 0..300 {
            spray.emit(event, -0.48, Priority::Remote);
        }
        assert_eq!(spray.drops.len(), MAX_SPLASHES);
        assert!(spray.drops.iter().any(|d| d.priority == Priority::Local));
        spray.emit(event, -0.48, Priority::Strike);
        assert!(spray.drops.iter().any(|d| d.priority == Priority::Strike));
        spray.advance(3.);
        assert!(spray.samples(3., 1280.).next().is_none());
        assert!(spray.drops.is_empty());
    }
    #[test]
    fn hull_and_boulder_current() {
        let sea = Spectrum::new(6138);
        let p = buoyancy(&sea, [0., 0.], 0., [1., 0.5, 0.1], 1., SeaState::HARBOR);
        assert!(
            p.heave.is_finite() && p.pitch.is_finite() && (0. ..=1.1).contains(&p.wet_fraction)
        );
        let u = stone_current([1., 0.], [0., 0.], 1., 2., 0.);
        assert!(u[0].abs() < 1e-5);
    }
}
