//! Rain and melt water pass through a chain of linked upland tarns,
//! floodplains and estuaries. Cache one periodic hydrograph per shower
//! intensity and reconstruct retained snow from its own temperature history.
mod snow;
use super::{rain_at, Front, PERIOD, SPEED, WIDTH};
use crate::water::hydraulics::{Connection, Reservoir, WaterNetwork};
pub(super) use snow::Pack;
use std::sync::OnceLock;

pub const MAX_RISE: f32 = 0.26;
const STEPS: usize = PERIOD as usize * 2;
const CELLS: usize = 8;

#[derive(Default, Debug, Clone, Copy)]
pub struct Runoff {
    pub snow: f32,
    pub melt: f32,
    pub storage: f32,
    pub overflow: f32,
    /// Elevation relative to the low-water datum, in metres.
    pub rise: f32,
}

impl Runoff {
    /// Interpolate two surveyed sites or successive points on a hydrograph.
    pub fn mix(self, b: Self, t: f32) -> Self {
        let blend = |x: f32, y: f32| x + (y - x) * t;
        Self {
            snow: blend(self.snow, b.snow),
            melt: blend(self.melt, b.melt),
            storage: blend(self.storage, b.storage),
            overflow: blend(self.overflow, b.overflow),
            rise: blend(self.rise, b.rise),
        }
    }
}

/// Three interconnected reservoirs, with the dry reference at the two
/// spillway sills. Ten game seconds correspond to one solver second.
fn reservoirs() -> WaterNetwork {
    let basin = |floor, area, depth| Reservoir {
        floor,
        area,
        volume: depth * area,
        source: 0.,
    };
    WaterNetwork::new(
        vec![
            basin(1., 1.9, 0.015),
            basin(0., 2.4, 0.02),
            basin(-1., 1.6, 0.),
        ],
        vec![
            Connection::new(0, 1, 1.015, 2.1, 0.35),
            Connection::new(1, 2, 0.02, 1.9, 0.55),
        ],
    )
}

fn step(system: &mut WaterNetwork, rain: f64, melt: f64) -> Runoff {
    let old = system.bodies[1].level();
    system.bodies[0].source = (rain + melt) * 0.48;
    system.bodies[1].source = rain * 0.14;
    system.bodies[2].source = -system.bodies[2].volume * 1.4;
    system.advance(0.05);
    let upper = system.bodies[0].level() - 1.;
    let lake = system.bodies[1].level();
    let tail = system.bodies[2].level() + 1.;
    Runoff {
        storage: ((upper + lake) * 1.9).clamp(0., 1.) as f32,
        overflow: (tail * 8. + (lake - old).max(0.) * 24.).clamp(0., 1.) as f32,
        rise: (lake * 0.72 + upper * 0.14 + tail * 0.18) as f32,
        ..Runoff::default()
    }
}

struct Hydrograph {
    response: Vec<Runoff>,
    // Cumulative precipitation, including the point at the end of the
    // period. Differences integrate a whole interval without stepping it.
    prefix: Vec<f64>,
}

impl Hydrograph {
    fn new(index: usize) -> Self {
        let lateral = index as f64 * std::f64::consts::TAU / (CELLS as f64 * 0.107);
        let mut prefix = Vec::with_capacity(STEPS + 1);
        prefix.push(0.);
        for i in 0..STEPS {
            let t = (i as f64 * 0.5 + 0.25 + PERIOD / 2.).rem_euclid(PERIOD) - PERIOD / 2.;
            let rain = rain_at(1., [t * SPEED, 0.], [1., 0.], WIDTH, [0., lateral]);
            prefix.push(prefix[i] + f64::from(rain) * 0.5);
        }
        let mut system = reservoirs();
        let mut response = vec![Runoff::default(); STEPS];
        for _ in 0..3 {
            for (i, interval) in prefix.windows(2).enumerate() {
                response[(i + 1) % STEPS] = step(&mut system, (interval[1] - interval[0]) * 2., 0.);
            }
        }
        Self { response, prefix }
    }
    fn cached(index: usize) -> &'static Self {
        static TABLE: [OnceLock<Hydrograph>; CELLS] = [const { OnceLock::new() }; CELLS];
        TABLE[index % CELLS].get_or_init(|| Self::new(index % CELLS))
    }
    fn total(&self, phase: f64) -> f64 {
        let t = phase * 2.;
        let cycles = (t / STEPS as f64).floor();
        let sample = (t - cycles * STEPS as f64).clamp(0., STEPS as f64);
        let i = (sample as usize).min(STEPS - 1);
        let base = self.prefix[i];
        base + (sample - i as f64) * (self.prefix[i + 1] - base) + self.prefix[STEPS] * cycles
    }
    fn water(&self, phase: f64) -> Runoff {
        let t = phase * 2.;
        let j = t as usize % STEPS;
        self.response[j].mix(self.response[(j + 1) % STEPS], t.fract() as f32)
    }
}

struct Rain {
    a: &'static Hydrograph,
    b: &'static Hydrograph,
    fraction: f32,
    phase: f64,
}

impl Rain {
    fn new(front: Front) -> Self {
        let site = (front.lateral.abs() * 0.107).rem_euclid(std::f64::consts::TAU)
            * (CELLS as f64 / std::f64::consts::TAU);
        Self {
            a: Hydrograph::cached(site as usize),
            b: Hydrograph::cached(site as usize + 1),
            fraction: site.fract() as f32,
            phase: front.phase,
        }
    }

    fn amount(&self, age: f64, span: f64) -> f32 {
        let t = self.phase - age;
        let f = |g: &Hydrograph| (g.total(t) - g.total(t - span)) as f32;
        let a = f(self.a);
        (a + self.fraction * (f(self.b) - a)).max(0.)
    }

    fn water(&self) -> Runoff {
        self.a
            .water(self.phase)
            .mix(self.b.water(self.phase), self.fraction)
    }
}

fn dry() -> Runoff {
    Runoff {
        rise: 0.02 * 0.72 + 0.015 * 0.14,
        storage: (0.02 + 0.015) * 1.9,
        ..Runoff::default()
    }
}

/// Measure how fast a sustained thaw fills the linked reservoirs. Adjacent
/// differences of this step response are the weights for the melt released
/// in each preceding six-second interval. The convolution is a bounded
/// approximation of the nonlinear weirs, independent of residency.
fn thaw_weights() -> &'static [Runoff; snow::COUNT] {
    static WEIGHTS: OnceLock<[Runoff; snow::COUNT]> = OnceLock::new();
    WEIGHTS.get_or_init(|| {
        let mut system = reservoirs();
        let mut previous = dry();
        std::array::from_fn(|_| {
            let mut water = previous;
            for _ in 0..(snow::INTERVAL * 2.) as usize {
                water = step(&mut system, 0., f64::from(snow::RATE));
            }
            let delta = Runoff {
                rise: water.rise - previous.rise,
                overflow: water.overflow - previous.overflow,
                storage: water.storage - previous.storage,
                ..Runoff::default()
            };
            previous = water;
            delta
        })
    })
}

/// Local tarn, lake and outlet response. The sampler supplies the frozen
/// fraction of precipitation at a given instant, with 1 for a frozen site.
/// It must work at earlier times, including times before the first visit.
pub fn seasonal_drainage(
    seed: u32,
    point: [f64; 2],
    seconds: f64,
    cold_at: impl Fn(f64) -> f32,
) -> Runoff {
    let rain = Rain::new(Front::at(seed, point, seconds));
    let pack = Pack::sample(&rain, seconds, &cold_at);
    let mut out = dry().mix(rain.water(), pack.fraction);
    out.snow = pack.snow;
    out.melt = pack.melt;
    if pack.releases.iter().any(|&m| m > 0.) {
        for (release, response) in pack.releases.iter().zip(thaw_weights()) {
            let amount = release / (snow::INTERVAL * snow::RATE);
            out.rise += amount * response.rise;
            out.storage += amount * response.storage;
            out.overflow += amount * response.overflow;
        }
    }
    out.rise = out.rise.clamp(0., MAX_RISE);
    out.storage = out.storage.clamp(0., 1.);
    out.overflow = out.overflow.clamp(0., 1.);
    out
}

/// Local response at constant temperature. For changing snow lines use
/// [seasonal_drainage]. A permanently frozen site never releases meltwater.
pub fn drainage(seed: u32, point: [f64; 2], seconds: f64, cold: f32) -> Runoff {
    if cold <= 0. {
        let mut out = Rain::new(Front::at(seed, point, seconds)).water();
        out.rise = out.rise.min(MAX_RISE);
        return out;
    }
    seasonal_drainage(seed, point, seconds, |_| cold)
}
/// Symmetric bilinear patch shared by a heightfield, predictor and shader.
/// Order is (--), (+-), (-+), (++). All values are absolute elevations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterField(pub [f32; 4]);

impl WaterField {
    pub fn at(self, uv: [f32; 2]) -> f32 {
        let [a, b, c, d] = self.0;
        let [u, v] = uv;
        (a * (1. - u) + b * u) * (1. - v) + (c * (1. - u) + d * u) * v
    }
    /// Steepest descent, in metres per metre.
    pub fn downhill(self, uv: [f32; 2], extent: f32) -> [f32; 2] {
        let [a, b, c, d] = self.0;
        let [u, v] = uv;
        [
            ((a - b) * (1. - v) + (c - d) * v) / extent,
            ((a - c) * (1. - u) + (b - d) * u) / extent,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rain_fills_spills_and_drains_connected_basins() {
        for index in 0..CELLS {
            let g = Hydrograph::cached(index);
            let series = &g.response;
            let maximum = series
                .iter()
                .max_by(|a, b| a.rise.total_cmp(&b.rise))
                .unwrap();
            assert!(maximum.overflow > 0.04);
            assert!(
                maximum.rise > series[STEPS - 60].rise + 0.026,
                "{index} {maximum:?}"
            );
            assert!((series[0].rise - series[STEPS - 1].rise).abs() < 0.01);
            let mass = g.total(PERIOD) - g.total(0.);
            for t in [-2.5 * PERIOD, -0.01, 0., 11., 179.99, 6.7 * PERIOD] {
                assert!((g.total(t + PERIOD) - g.total(t) - mass).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn a_frozen_source_does_not_release_last_storm_as_rain_at_the_end_of_the_tail() {
        let seed = 145;
        let point = [-7056., 1279.];
        for second in 0..PERIOD as usize {
            let frozen = drainage(seed, point, second as f64, 1.);
            assert_eq!(frozen.snow, 1.);
            assert_eq!(frozen.melt, 0.);
            assert_eq!(frozen.rise, dry().rise);
            assert_eq!(frozen.overflow, 0.);
        }
    }

    #[test]
    fn snow_survives_storms_then_drains_in_clear_weather() {
        let seed = 145;
        let point = [-7056., 1279.];
        let peak = Front::at(seed, point, 0.).peak_in();
        let spring = peak + 3. * PERIOD + 36.;
        let at = |t| seasonal_drainage(seed, point, t, |s| f32::from(s < spring));
        let ice = at(spring);
        assert!(ice.snow > 0.9 && ice.melt == 0.);
        for n in 0..3 {
            let t = peak + f64::from(n) * PERIOD + 88.;
            assert_eq!(at(t).melt, 0.);
            assert!(at(t).snow > 0.9);
        }
        let clear = at(spring + 36.);
        assert_eq!(Front::at(seed, point, spring + 36.).rain, 0.);
        assert!(clear.snow < ice.snow && clear.melt > 0.8, "{clear:?}");
        assert!(clear.storage > ice.storage && clear.rise > ice.rise + 0.04);
        assert!(clear.overflow > 0.05);
        let drained = at(spring + 122.);
        assert_eq!(drained.snow, 0.);
        assert_eq!(drained.melt, 0.);
        assert!(drained.rise < clear.rise);
    }

    #[test]
    fn warming_rain_on_snow_is_bounded_and_continuous_across_the_front_wrap() {
        let seed = 81;
        let p = [23., 42.];
        let peak = Front::at(seed, p, 0.).peak_in();
        let mut previous = None::<Runoff>;
        for i in -320..800 {
            let t = peak + f64::from(i) * 0.25;
            let r = seasonal_drainage(seed, p, t, |s| {
                ((peak + 8. - s) * 0.03).clamp(0., 1.) as f32
            });
            for v in [r.snow, r.melt, r.storage, r.overflow] {
                assert!((0. ..=1.).contains(&v), "{r:?}");
            }
            assert!((0. ..=MAX_RISE).contains(&r.rise));
            if let Some(last) = previous {
                assert!((last.rise - r.rise).abs() < 0.008, "{t} {last:?} {r:?}");
            }
            previous = Some(r);
        }
    }
}
