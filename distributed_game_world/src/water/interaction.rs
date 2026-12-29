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
    dry_since: Option<f32>,
    swimming: bool,
    airborne: bool,
    landed: bool,
    side: bool,
}

const WADE_INTERVAL: f32 = 1. / 3.2;
const STROKE_INTERVAL: f32 = 0.92;
const DRY_REENTRY: f32 = 0.18;
// The 1.8 m player pose advances 4.8 radians per body-height and
// alternates feet every half turn. Shorten the stride at walking pace.
const RUN_STEP: f32 = std::f32::consts::PI * 1.8 / 4.8;

impl Walker {
    /// True when the most recent sample made a landing splash.
    pub fn was_landing(&self) -> bool {
        self.landed
    }

    /// Arm strokes displace surface water on a slower cadence than feet.
    /// Share the last contact with wading when the actor changes gait.
    pub fn stroke(&mut self, sample: WalkerSample, period: f32) -> Option<Impact> {
        self.contact(sample, period, true)
    }

    pub fn observe(&mut self, sample: WalkerSample, period: f32) -> Option<Impact> {
        self.contact(sample, period, false)
    }

    fn contact(&mut self, sample: WalkerSample, period: f32, swimming: bool) -> Option<Impact> {
        self.landed = false;
        let was_swimming = std::mem::replace(&mut self.swimming, swimming);
        let wet = sample.depth > 0.018
            && (swimming || (sample.lift <= 0.19 && sample.lift <= sample.depth + 0.025));
        let Some(previous) = self.previous.replace(sample) else {
            self.dry_since = (!wet).then_some(sample.time);
            self.airborne = !swimming && sample.lift > 0.24;
            return None;
        };
        let elapsed = sample.time - previous.time;
        let displacement = delta(sample.position, previous.position, period);
        let travel = displacement[0].hypot(displacement[1]);
        // Never reconstruct a step across a network correction, respawn
        // or the reappearance of an actor culled several frames ago.
        if elapsed <= 0. || elapsed > 0.35 || travel > 1.25 {
            self.stride = 0.;
            self.dry_since = (!wet).then_some(sample.time);
            self.airborne = false;
            if elapsed < 0. {
                self.last_contact = None;
            }
            return None;
        }
        if !wet {
            self.stride = 0.;
            self.dry_since.get_or_insert(sample.time);
            // Keep a jump armed through the last few centimetres of its
            // descent. Settling on dry ground clears it.
            self.airborne =
                !swimming && (sample.lift > 0.24 || (self.airborne && sample.lift > 0.025));
            return None;
        }
        let landing = std::mem::take(&mut self.airborne);
        let dry_since = self.dry_since.take();
        if was_swimming != swimming || dry_since.is_some() {
            self.stride = 0.;
        }
        let speed = (travel / elapsed).min(7.);
        let moving = travel > 0.0005 && speed >= 0.10;
        if !landing {
            if !moving {
                return None;
            }
            let scale = (sample.radius / 0.34).clamp(0.82, 1.3);
            let spacing = if swimming {
                1.80
            } else {
                (0.62 + 0.19 * speed).min(RUN_STEP)
            } * scale;
            self.stride = (self.stride + travel).min(spacing);
            let entering = dry_since
                .is_some_and(|t| self.last_contact.is_none() || sample.time - t >= DRY_REENTRY);
            let interval = if swimming && !entering {
                STROKE_INTERVAL
            } else {
                WADE_INTERVAL
            };
            let since = self.last_contact.map_or(f32::INFINITY, |t| sample.time - t);
            if since < interval || (!entering && self.stride < spacing) {
                return None;
            }
        }
        self.stride = 0.;
        self.last_contact = Some(sample.time);
        self.landed = landing;
        self.side = !self.side;
        let direction = if moving {
            displacement.map(|x| x / travel)
        } else {
            [0., 0.]
        };
        let depth = if swimming {
            sample.depth.min(0.30)
        } else {
            sample.depth
        };
        let radius = sample.radius + if swimming { 0.32 } else { 0. };
        let local = sample.priority == Priority::Local;
        let strength =
            (0.42 + depth * 1.23 + speed * 0.105 + if landing { 0.46 } else { 0. }).clamp(0., 2.4);
        let side = if self.side { 1. } else { -1. };
        let offset = radius * 0.35 * side;
        let position = [
            (sample.position[0] - direction[1] * offset).rem_euclid(period),
            (sample.position[1] + direction[0] * offset).rem_euclid(period),
        ];
        Some(Impact {
            position,
            born: sample.time,
            strength: strength
                * if local { 1. } else { 0.72 }
                * if swimming && !landing { 0.62 } else { 1. },
            velocity: direction.map(|x| x * speed),
            radius: (radius * 0.79 + 0.09).clamp(0.28, 0.76),
            silt: if swimming {
                0.
            } else if landing {
                0.52
            } else {
                0.28
            },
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

/// A drop shed above a surface. The horizontal position and velocity
/// use the same axes and phase period as a water impact.
#[derive(Clone, Copy, Debug)]
pub struct Droplet {
    pub position: [f32; 2],
    pub height: f32,
    /// Y is vertical, as in [SplashSample].
    pub velocity: [f32; 3],
    pub born: f32,
    pub radius: f32,
    pub opacity: f32,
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
        if !air && !self.ring {
            return None;
        }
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
                self.level + (vy * t - 0.5 * GRAVITY * t * t),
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
            self.insert(drop, event.born);
        }
    }

    /// Add one droplet released in the air. It falls to the given
    /// surface without disturbing the water or leaving a reentry ring.
    pub fn release(&mut self, drop: Droplet, floor: f32, priority: Priority) {
        let gap = drop.height - floor;
        if gap <= 0.
            || !gap.is_finite()
            || drop.radius <= 0.
            || !drop.radius.is_finite()
            || !drop.born.is_finite()
            || !drop.opacity.is_finite()
            || drop.opacity <= 0.
            || !drop
                .position
                .into_iter()
                .chain(drop.velocity)
                .all(f32::is_finite)
        {
            return;
        }
        let up = drop.velocity[1];
        let landing = (up * up + 2. * GRAVITY * gap).sqrt();
        let flight = if up < 0. {
            2. * gap / (landing - up)
        } else {
            (landing + up) / GRAVITY
        };
        if !flight.is_finite() || flight <= 0. {
            return;
        }
        if self.drops.len() == MAX_SPLASHES {
            self.advance(drop.born);
        }
        self.insert(
            Drop {
                origin: drop.position,
                level: drop.height,
                velocity: drop.velocity,
                born: drop.born,
                flight,
                radius: drop.radius,
                opacity: drop.opacity.min(1.),
                ring: false,
                priority,
            },
            drop.born,
        );
    }

    fn insert(&mut self, drop: Drop, time: f32) {
        let priority = drop.priority;
        if self.drops.len() < MAX_SPLASHES {
            self.drops.push(drop);
        } else if let Some(slot) = (0..MAX_SPLASHES)
            .filter(|&i| {
                self.drops[i].priority < priority
                    || (self.drops[i].priority == priority && self.drops[i].expires() - time < 0.12)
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
            let mut hits = Vec::new();
            for frame in 0..=24 {
                let time = frame as f32 * 0.10;
                let x = (1279.65 + time * 2.0).rem_euclid(1280.);
                if let Some(impact) = swimmer.stroke(
                    WalkerSample {
                        position: [x, 2.],
                        depth,
                        lift: depth - 1.,
                        radius: 0.34,
                        time,
                        priority: Priority::Local,
                    },
                    1280.,
                ) {
                    hits.push(impact);
                }
            }
            let [left, right] = hits.as_slice() else {
                panic!("expected two strokes, got {hits:?}");
            };
            assert!(left.position[1] > 2.2 && right.position[1] < 1.8);
            assert!(right.born - left.born >= STROKE_INTERVAL);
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
        for (x, t) in [(1279.55, 0.), (1279.8, 0.11), (0.27, 0.33)] {
            assert!(walker.observe(sample(x, t, 0.42, 0.), 1280.).is_none());
        }
        let foot = walker.observe(sample(0.65, 0.49, 0.42, 0.), 1280.).unwrap();
        assert!(delta(foot.position, [0.65, 7.], 1280.)[0].abs() < 0.10);
        assert!(foot.velocity[0] > 1. && foot.velocity[0] < 3.);
        for (x, t, depth, lift) in [
            (0.84, 0.53, -0.10, 0.),
            (1.30, 0.63, 0.42, 0.6),
            (1.30, 0.69, 0.42, 0.22),
        ] {
            assert!(walker.observe(sample(x, t, depth, lift), 1280.).is_none());
            assert!(!walker.was_landing());
        }
        // Feet cross into water on the observed landing, even when
        // horizontal motion is nearly zero.
        let landing = walker
            .observe(sample(1.30, 0.73, 0.42, 0.04), 1280.)
            .unwrap();
        assert!(walker.was_landing());
        assert_eq!(landing.velocity, [0.; 2]);
        // A held network sample must not trigger a step when the minimum
        // interval expires. Retain the stride until the next moving sample.
        for (x, t) in [(1.82, 0.80), (2.52, 0.94), (2.52, 1.06)] {
            assert!(walker.observe(sample(x, t, 0.42, 0.), 1280.).is_none());
            assert!(!walker.was_landing());
        }
        assert!(walker
            .observe(sample(2.62, 1.10, 0.42, 0.), 1280.)
            .is_some());
        assert!(walker.observe(sample(70., 1.12, 0.42, 0.), 1280.).is_none());
        assert!(walker.observe(sample(70., 1.17, 0.42, 0.), 1280.).is_none());
    }

    #[test]
    fn pace_preserves_running_and_slow_walking_across_frame_rates() {
        for fps in [20, 30, 60, 120] {
            for (speed, rates) in [(0.85, 0.9..1.3), (3., 2.4..3.3), (5., 2.4..3.3)] {
                let mut walker = Walker::default();
                let mut hits = Vec::new();
                for frame in 0..=8 * fps {
                    let time = frame as f32 / fps as f32;
                    let sample = WalkerSample {
                        position: [speed * time, 2.],
                        depth: 0.4,
                        lift: 0.,
                        radius: 0.34,
                        time,
                        priority: Priority::Local,
                    };
                    if let Some(contact) = walker.observe(sample, 1280.) {
                        hits.push(contact.born);
                    }
                }
                let rate = hits.len() as f32 / 8.;
                assert!(
                    rates.contains(&rate),
                    "{rate} Hz at {speed} m/s and {fps} FPS"
                );
                assert!(hits.windows(2).all(|p| p[1] - p[0] >= WADE_INTERVAL));
            }
        }
    }

    #[test]
    fn shore_jitter_cannot_retrigger_entry_but_returning_from_land_can() {
        let mut walker = Walker::default();
        let mut at = |time, depth| {
            walker.observe(
                WalkerSample {
                    position: [1.5 * time, 2.],
                    depth,
                    lift: 0.,
                    radius: 0.34,
                    time,
                    priority: Priority::Local,
                },
                1280.,
            )
        };
        assert!(at(0., -0.1).is_none());
        // Even at high refresh rates the first moving wet sample splashes.
        assert!(at(0.008, 0.03).is_some());
        for tick in 2..=60 {
            let depth = if tick % 2 == 0 { 0.015 } else { 0.022 };
            assert!(at(tick as f32 * 0.008, depth).is_none());
        }
        assert!(at(0.60, -0.1).is_none());
        assert!(at(0.78, -0.1).is_none());
        assert!(at(0.79, 0.08).is_some());
    }

    #[test]
    fn entering_swim_requires_an_arm_stroke_unless_the_actor_lands() {
        let mut walker = Walker::default();
        let sample = |x, time, depth, lift| WalkerSample {
            position: [x, 2.],
            depth,
            lift,
            radius: 0.34,
            time,
            priority: Priority::Local,
        };
        assert!(walker.observe(sample(0., 0., -0.1, 0.), 1280.).is_none());
        assert!(walker.observe(sample(0.2, 0.10, 0.6, 0.), 1280.).is_some());
        assert!(walker.stroke(sample(0.4, 0.20, 1.2, 0.17), 1280.).is_none());
        assert!(walker
            .observe(sample(0.5, 0.25, 0.6, 0.05), 1280.)
            .is_none());
        assert!(walker
            .observe(sample(0.7, 0.30, 0.6, 0.75), 1280.)
            .is_none());
        let splash = walker.stroke(sample(0.7, 0.45, 2.0, 0.97), 1280.).unwrap();
        assert!(walker.was_landing());
        assert_eq!(splash.silt, 0.);
        assert!(walker.stroke(sample(0.7, 0.60, 2.0, 0.97), 1280.).is_none());
        assert!(!walker.was_landing());
    }

    #[test]
    fn drops_can_fall_below_the_emitter_without_a_water_impact() {
        let mut spray = Splashes::default();
        let floor = -0.47;
        let release = Droplet {
            position: [1279.98, 7.],
            height: floor + 0.58,
            velocity: [1.5, 0., -0.3],
            born: 0.125,
            radius: 0.007,
            opacity: 0.8,
        };
        for up in [-1.2, 0., 1.35] {
            let mut drop = release;
            drop.velocity[1] = up;
            spray.release(drop, floor, Priority::Remote);
            let flight = spray.drops[0].flight;
            assert!(spray.samples(0., 1280.).next().is_none());
            let mut fell = false;
            for i in 0..120 {
                let dt = flight * (i as f32 / 120.);
                let p = spray.samples(drop.born + dt, 1280.).next().unwrap();
                assert_eq!(p.kind, SplashKind::Drop);
                assert!(p.height > floor && p.radius == drop.radius);
                assert!(
                    (p.height - (drop.height + up * dt - 0.5 * GRAVITY * dt * dt)).abs() < 1e-5
                );
                fell |= p.height < drop.height - 0.08 && p.position[0] < 1.;
            }
            assert!(fell);
            assert!(
                (drop.height + up * flight - 0.5 * GRAVITY * flight * flight - floor).abs() < 1e-5
            );
            assert!(spray.samples(drop.born + flight, 1280.).next().is_none());
            spray.advance(drop.born + flight);
            assert!(spray.drops.is_empty());
        }
        for h in [floor - 1., floor, f32::NAN] {
            spray.release(
                Droplet {
                    height: h,
                    ..release
                },
                floor,
                Priority::Local,
            );
        }
        assert!(spray.drops.is_empty());
        for _ in 0..2 * MAX_SPLASHES {
            spray.release(release, floor, Priority::Remote);
        }
        assert_eq!(spray.drops.len(), MAX_SPLASHES);
        spray.release(release, floor, Priority::Local);
        assert_eq!(
            spray
                .drops
                .iter()
                .filter(|p| p.priority == Priority::Local)
                .count(),
            1
        );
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
