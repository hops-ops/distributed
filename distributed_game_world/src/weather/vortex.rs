//! Analytic tornado track, life cycle, condensation, wind and debris.
//! Port of AllWeatherJS `src/weather/vortex.js` (MIT).
use glam::{dvec2, dvec3, DVec2, DVec3};
use std::{
    f64::consts::{FRAC_PI_2, SQRT_2, TAU},
    fmt,
};

const GRAVITY: f64 = 9.81;
const RHO: f64 = 1.15;
pub const FLARE: f64 = 2.3;

fn sat(x: f64) -> f64 {
    x.clamp(0., 1.)
}
fn ease(x: f64) -> f64 {
    x * x * (3. - 2. * x)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrackKey {
    pub time: f64,
    pub center: DVec2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LifeKey {
    pub time: f64,
    pub wind: f64,
    pub radius: f64,
    pub moisture: f64,
}
impl Default for LifeKey {
    fn default() -> Self {
        Self {
            time: 0.,
            wind: 70.,
            radius: 38.,
            moisture: 1.,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VortexConfig {
    pub path: Vec<TrackKey>,
    pub life: Vec<LifeKey>,
    pub cloud_base: f64,
    pub lean: DVec2,
    /// Lateral sway relative to radius.
    pub sway: f64,
    pub seed: u32,
}
impl Default for VortexConfig {
    fn default() -> Self {
        Self {
            path: vec![TrackKey::default()],
            life: vec![LifeKey::default()],
            cloud_base: 307.,
            lean: DVec2::ZERO,
            sway: 0.5,
            seed: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VortexError {
    InvalidPath,
    InvalidLife,
    InvalidColumn,
}
impl fmt::Display for VortexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {Self::InvalidPath=>"vortex path must contain finite, increasing keys",Self::InvalidLife=>"vortex life keys require increasing time, wind 0–160 m/s, radius 3–600 m and moisture 0.2–3",Self::InvalidColumn=>"vortex cloud base must be at least 20 m, with finite lean and nonnegative sway"})
    }
}
impl std::error::Error for VortexError {}

#[derive(Clone, Debug)]
pub struct Vortex {
    config: VortexConfig,
    phase: f64,
}

/// All parameters of the rotating column at one moment, in local world metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VortexState {
    pub center: DVec2,
    pub ground_y: f64,
    pub wind: f64,
    pub radius: f64,
    pub moisture: f64,
    pub time: f64,
    pub cloud_base: f64,
    pub lean: DVec2,
    /// Absolute lateral displacement scale in metres.
    pub sway: f64,
    pub phase: f64,
    pub dust: f64,
    /// Visible funnel tip height above ground. Zero means ground contact.
    pub tip: f64,
}

/// Stable column bend phase derived from the complete vortex seed.
pub fn seed_phase(seed: u32) -> f64 {
    f64::from(seed.wrapping_mul(0x9e37_79b9)) / 4294967296. * TAU
}

impl Vortex {
    pub fn new(config: VortexConfig) -> Result<Self, VortexError> {
        let path = &config.path;
        if path.is_empty()
            || path
                .iter()
                .any(|k| !k.time.is_finite() || !k.center.is_finite())
            || path.windows(2).any(|k| k[1].time <= k[0].time)
        {
            return Err(VortexError::InvalidPath);
        }
        let life = &config.life;
        if life.is_empty()
            || life.iter().any(|k| {
                !k.time.is_finite()
                    || !(0.0..=160.).contains(&k.wind)
                    || !(3.0..=600.).contains(&k.radius)
                    || !(0.2..=3.).contains(&k.moisture)
            })
            || life.windows(2).any(|k| k[1].time <= k[0].time)
        {
            return Err(VortexError::InvalidLife);
        }
        if !config.cloud_base.is_finite()
            || config.cloud_base < 20.
            || !config.lean.is_finite()
            || !config.sway.is_finite()
            || config.sway < 0.
        {
            return Err(VortexError::InvalidColumn);
        }
        let phase = seed_phase(config.seed);
        Ok(Self { config, phase })
    }

    pub fn config(&self) -> &VortexConfig {
        &self.config
    }

    fn slope(&self, j: usize) -> DVec2 {
        let path = &self.config.path;
        let a = path[j.saturating_sub(1)];
        let b = path[(j + 1).min(path.len() - 1)];
        (b.center - a.center) / (b.time - a.time)
    }

    fn position(&self, time: f64) -> DVec2 {
        let path = &self.config.path;
        if path.len() == 1 {
            return path[0].center;
        }
        let i = path
            .partition_point(|k| k.time <= time)
            .saturating_sub(1)
            .min(path.len() - 2);
        let (a, b) = (path[i], path[i + 1]);
        let d = b.time - a.time;
        let u = sat((time - a.time) / d);
        let u2 = u * u;
        let u3 = u2 * u;
        (2. * u3 - 3. * u2 + 1.) * a.center
            + (u3 - 2. * u2 + u) * d * self.slope(i)
            + (3. * u2 - 2. * u3) * b.center
            + (u3 - u2) * d * self.slope(i + 1)
    }

    /// Evaluate without terrain, using a level ground plane at y=0.
    pub fn at(&self, time: f64) -> Option<VortexState> {
        self.at_ground(time, |_| 0.)
    }

    /// Evaluate any moment independently of the frame clock. The supplied
    /// ground height is sampled at the instantaneous axis position.
    pub fn at_ground(&self, time: f64, ground_at: impl Fn(DVec2) -> f64) -> Option<VortexState> {
        if !time.is_finite() {
            return None;
        }
        let center = self.position(time);
        let y = ground_at(center);
        let ground_y = if y.is_finite() { y } else { 0. };
        if ground_y >= self.config.cloud_base {
            return None;
        }
        let keys = &self.config.life;
        let i = keys
            .partition_point(|k| k.time <= time)
            .saturating_sub(1)
            .min(keys.len().saturating_sub(2));
        let a = keys[i];
        let b = keys.get(i + 1).copied().unwrap_or(a);
        let u = if a.time == b.time {
            0.
        } else {
            ease(sat((time - a.time) / (b.time - a.time)))
        };
        let wind = a.wind + (b.wind - a.wind) * u;
        let radius = a.radius + (b.radius - a.radius) * u;
        let mut state = VortexState {
            center,
            ground_y,
            time,
            wind,
            radius,
            moisture: a.moisture + (b.moisture - a.moisture) * u,
            cloud_base: self.config.cloud_base,
            lean: self.config.lean,
            sway: self.config.sway * radius,
            phase: self.phase,
            dust: ease(sat((wind - 24.) / 34.)),
            tip: 0.,
        };
        state.tip = tip(&state);
        Some(state)
    }

    pub fn wind(&self, position: DVec3, time: f64) -> Option<Wind> {
        self.at(time).map(|state| wind_at(&state, position))
    }
}

/// Bent column axis, strongest-wind radius, speed and condensation radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    pub center: DVec2,
    pub radius: f64,
    pub wind: f64,
    pub funnel: f64,
}

// The source cutoff 1.5707 is deliberately below pi/2.
#[allow(clippy::approx_constant)]
pub fn column(p: &VortexState, height: f64) -> Column {
    let s = (height / (p.cloud_base - p.ground_y)).clamp(0., 1.4);
    let bow = s * (0.35 + 0.65 * s);
    let swing = p.sway * s * (1.35 - 0.5 * s);
    let center = p.center
        + p.lean * bow
        + swing
            * dvec2(
                (3.1 * s + 0.37 * p.time + p.phase).sin(),
                (2.6 * s - 0.29 * p.time + 1.7 * p.phase + 1.2).sin(),
            );
    let radius = p.radius * (1. + 1.1 * s);
    let wind = p.wind * (1. - 0.22 * s);
    let missing = GRAVITY * (p.cloud_base - p.ground_y - height).max(0.) / p.moisture;
    let angle = missing / (wind * wind).max(1e-6);
    let q = if angle < 1.5707 {
        1. / angle.tan().max(1e-5).sqrt()
    } else {
        0.
    };
    let funnel = radius * q / (1. + q * q / (FLARE * FLARE)).sqrt();
    Column {
        center,
        radius,
        wind,
        funnel,
    }
}

fn tip(p: &VortexState) -> f64 {
    if column(p, 0.).funnel > 0. {
        return 0.;
    }
    let (mut low, mut high) = (0., p.cloud_base - p.ground_y);
    for _ in 0..24 {
        let mid = (low + high) / 2.;
        if column(p, mid).funnel > 0. {
            high = mid;
        } else {
            low = mid;
        }
    }
    high
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    pub velocity: DVec3,
    pub pressure: f64,
}

/// Counterclockwise Vatistas swirl, low-level radial inflow, updraft ring and
/// cyclostrophic pressure deficit, evaluated analytically in m/s and pascals.
pub fn wind_at(p: &VortexState, position: DVec3) -> Wind {
    let h = (position.y - p.ground_y).max(0.);
    let c = column(p, h);
    let offset = dvec2(position.x, position.z) - c.center;
    let r = offset.length();
    let q = r / c.radius;
    let turn = SQRT_2 * c.wind * q / (1. + q.powi(4)).sqrt();
    let pull = -0.42 * c.wind * (-h / (0.9 * p.radius)).exp() * 2. * q / (1. + q * q);
    let e = if r > 1e-6 { offset / r } else { DVec2::ZERO };
    let y = 0.62
        * c.wind
        * (-(q - 0.85).powi(2) * 2.4).exp()
        * (1. - (-h / (0.5 * p.radius)).exp())
        * sat(1.5 - h / (p.cloud_base - p.ground_y));
    let velocity = dvec3(turn * e.y + pull * e.x, y, -turn * e.x + pull * e.y);
    let pressure = -RHO
        * c.wind
        * c.wind
        * if q < 1e-6 {
            FRAC_PI_2
        } else {
            (1. / (q * q)).atan()
        };
    Wind { velocity, pressure }
}

/// Turning-cloud deck parameters, corresponding to tornado.js `applyTo`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudVortex {
    pub center: DVec2,
    pub radius: f64,
    pub time: f64,
    pub rate: f64,
    pub weight: f64,
}
impl VortexState {
    pub fn cloud_vortex(&self) -> CloudVortex {
        CloudVortex {
            center: column(self, self.cloud_base - self.ground_y).center,
            radius: self.radius * 22.,
            time: self.time,
            rate: 0.06,
            weight: sat((self.wind - 8.) / 36.),
        }
    }
}

fn random(a: u32, b: u32) -> f64 {
    let mut x =
        a.wrapping_add(1).wrapping_mul(0x9e37_79b1) ^ b.wrapping_add(7).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 15)).wrapping_mul(0x2c1b_3c6d);
    x = (x ^ (x >> 12)).wrapping_mul(0x297a_2d39);
    f64::from(x ^ (x >> 15)) / 4294967296.
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Debris {
    pub position: DVec3,
    pub height: f64,
    pub heavy: f64,
    pub pick: f64,
    pub size: f64,
    pub spin_a: f64,
    pub spin_b: f64,
    pub appear: f64,
}

/// A seeded piece on its repeated short flight. `None` means the birth
/// moment's wind is too weak to lift that piece, or its time is invalid.
pub fn debris_at(
    vortex: &Vortex,
    index: u32,
    time: f64,
    now: &VortexState,
    ground_at: Option<&dyn Fn(DVec2) -> f64>,
) -> Option<Debris> {
    debris_sample(vortex.config.seed, index, time, now, |birth| {
        if let Some(ground) = ground_at {
            vortex.at_ground(birth, ground)
        } else {
            vortex.at(birth)
        }
    })
}

/// Seeded debris in an instantaneous host-supplied vortex. The birth life
/// parameters are held for this short flight while the column moves.
pub fn debris_at_state(seed: u32, index: u32, now: &VortexState) -> Option<Debris> {
    debris_sample(seed, index, now.time, now, |_| Some(*now))
}

fn debris_sample(
    seed: u32,
    index: u32,
    time: f64,
    now: &VortexState,
    birth: impl FnOnce(f64) -> Option<VortexState>,
) -> Option<Debris> {
    if !time.is_finite() {
        return None;
    }
    let id = seed.wrapping_mul(7919).wrapping_add(index);
    let life = 3.2 + 4.6 * random(id, 1);
    let clock = time / life + random(id, 2);
    let cycle = clock.floor();
    let u = clock - cycle;
    let age = u * life;
    let roll = |k| {
        random(
            id.wrapping_add(104729u32.wrapping_mul((cycle as i64 as u32) & 0xffff)),
            k,
        )
    };
    let start = birth(time - age)?;
    if roll(3) >= start.dust {
        return None;
    }
    let heavy = roll(4);
    let top = start.radius * (0.12 + 2.5 * roll(5).powf(2.2) * (1. - 0.6 * heavy));
    let height = top * 4. * u * (1. - u) * (1.25 - 0.5 * u);
    let spread = 0.75 + 0.5 * roll(6) + u * u * (0.5 + 2.6 * roll(7));
    let turns = start.wind * (0.82 - 0.35 * heavy) / start.radius * age / (1. + 0.9 * u * u);
    let angle = TAU * roll(8) + turns;
    let c = column(now, height);
    let r = now.radius * spread;
    let position = dvec3(
        c.center.x + r * angle.cos(),
        now.ground_y + height,
        c.center.y - r * angle.sin(),
    );
    Some(Debris {
        position,
        height,
        heavy,
        pick: roll(9),
        size: roll(10),
        spin_a: roll(11) * 6.3 + age * (2. + 7. * roll(12)),
        spin_b: roll(13) * 6.3 + age * (1. + 5. * roll(14)),
        appear: sat(u * 14.) * sat((1. - u) * 14.),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape() -> VortexConfig {
        VortexConfig {
            seed: 3,
            lean: dvec2(-90., -30.),
            path: vec![
                TrackKey {
                    time: 0.,
                    center: dvec2(150., -600.),
                },
                TrackKey {
                    time: 5.,
                    center: dvec2(90., -520.),
                },
                TrackKey {
                    time: 12.,
                    center: dvec2(20., -470.),
                },
            ],
            life: vec![
                LifeKey {
                    time: 0.,
                    wind: 26.,
                    radius: 30.,
                    moisture: 1.,
                },
                LifeKey {
                    time: 5.,
                    wind: 64.,
                    radius: 34.,
                    moisture: 1.,
                },
                LifeKey {
                    time: 12.,
                    wind: 84.,
                    radius: 44.,
                    moisture: 1.,
                },
            ],
            ..VortexConfig::default()
        }
    }
    #[test]
    fn snapshot_debris_matches_a_constant_track_and_uses_the_full_seed() {
        let seed = 0xd590_4af5;
        let vortex = Vortex::new(VortexConfig {
            seed,
            path: vec![TrackKey {
                time: 0.,
                center: dvec2(-40_000_000., 40_000_000.),
            }],
            life: vec![LifeKey {
                time: 0.,
                wind: 54.,
                radius: 9.8,
                moisture: 0.86,
            }],
            cloud_base: 63.,
            ..VortexConfig::default()
        })
        .unwrap();
        let t = 1_798_011_000.25;
        let state = vortex.at(t).unwrap();
        let mut varied = false;
        for i in 0..360 {
            let snapshot = debris_at_state(seed, i, &state);
            assert_eq!(snapshot, debris_at(&vortex, i, t, &state, None));
            varied |= snapshot != debris_at_state(seed ^ 0x8000_0000, i, &state);
        }
        assert!(varied);
        assert_ne!(seed_phase(seed), seed_phase(seed ^ 0x8000_0000));
    }

    #[test]
    fn vortex_matches_reference_and_is_independent_of_time_order() {
        let v = Vortex::new(shape()).unwrap();
        let p = v.at(7.3).unwrap();
        assert!(
            p.center
                .distance(dvec2(66.13593537414965, -499.74485665694846))
                < 1e-9
        );
        assert!((p.wind - 69.05865889212828).abs() < 1e-10);
        let c = column(&p, 60.);
        assert!(
            c.center
                .distance(dvec2(60.79681916328501, -499.625896701401))
                < 1e-9
        );
        assert!((c.funnel - 49.35338425710776).abs() < 1e-9);
        let w = wind_at(&p, dvec3(80., 10., -500.));
        assert!(
            w.velocity.distance(dvec3(
                -15.523400027972848,
                10.44208445377843,
                -35.424381768171095
            )) < 1e-9
        );
        assert!((w.pressure + 7734.402422996702).abs() < 1e-8);
        let now = v.at(11.).unwrap();
        let debris = debris_at(&v, 12, 11., &now, None).unwrap();
        assert!(
            debris.position.distance(dvec3(
                -15.927312875566773,
                7.226919343169777,
                -345.20849773777127
            )) < 1e-9
        );
        for i in 0..300 {
            v.at(i as f64 / 30.);
        }
        assert_eq!(v.at(7.3), Some(p));
        assert_eq!(debris_at(&v, 12, 11., &now, None), Some(debris));
        for key in &v.config().path {
            assert!(v.at(key.time).unwrap().center.distance(key.center) < 1e-9);
        }
        let speed = |t| (v.at(t + 1e-4).unwrap().center.x - v.at(t).unwrap().center.x) / 1e-4;
        assert!((speed(5.) - speed(5. - 1e-4)).abs() < 0.02);
        assert_eq!(v.at(99.).unwrap().center, dvec2(20., -470.));
    }
    #[test]
    fn condensation_wind_and_debris_have_reference_behavior() {
        let v = |wind, moisture| {
            Vortex::new(VortexConfig {
                life: vec![LifeKey {
                    wind,
                    moisture,
                    ..LifeKey::default()
                }],
                ..VortexConfig::default()
            })
            .unwrap()
        };
        let tip = |wind, moisture| v(wind, moisture).at(0.).unwrap().tip;
        assert!(tip(25., 1.) > tip(35., 1.) && tip(35., 1.) > tip(42., 1.) && tip(25., 1.) < 307.);
        assert_eq!(tip(80., 1.), 0.);
        assert!(tip(70., 0.3) > tip(70., 1.));
        assert_eq!(
            v(70., 0.3).wind(dvec3(50., 10., 0.), 0.),
            v(70., 1.).wind(dvec3(50., 10., 0.), 0.)
        );
        let p = v(70., 1.).at(0.).unwrap();
        let c = column(&p, 60.);
        let east = |r| wind_at(&p, dvec3(c.center.x + r, 60., c.center.y));
        assert!(east(c.radius).velocity.z < 0.);
        assert!((east(c.radius).velocity.z.abs() - c.wind).abs() < 1e-6);
        assert!(east(0.).pressure < east(c.radius).pressure && east(c.radius).pressure < 0.);
        assert_eq!(wind_at(&p, dvec3(30., 0., 0.)).velocity.y, 0.);
        let calm = v(20., 1.);
        let now = calm.at(3.).unwrap();
        assert!((0..100).all(|i| debris_at(&calm, i, 3., &now, None).is_none()));
        let windy = Vortex::new(shape()).unwrap();
        let now = windy.at(9.).unwrap();
        let later = windy.at(9.001).unwrap();
        let mut count = 0;
        for i in 0..200 {
            if let (Some(a), Some(b)) = (
                debris_at(&windy, i, 9., &now, None),
                debris_at(&windy, i, 9.001, &later, None),
            ) {
                count += 1;
                assert!(a.height >= 0.);
                if a.appear > 0. && b.appear > 0. {
                    assert!(a.position.distance(b.position) < 0.5);
                }
            }
        }
        assert!(count > 150);
        assert!(Vortex::new(VortexConfig {
            path: vec![],
            ..VortexConfig::default()
        })
        .is_err());
        assert!(windy.at(f64::NAN).is_none());
    }
}
