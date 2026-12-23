//! Rain and melt water pass through a chain of linked upland tarns,
//! floodplains and estuaries. Cache one periodic hydrograph per shower
//! intensity/temperature so an inactive catchment needs no update loop.
use super::{ease, rain_at, Front, PERIOD, SPEED, WIDTH};
use crate::water::hydraulics::{Connection, Reservoir, WaterNetwork};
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
    fn mix(self, b: Self, t: f32) -> Self {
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

fn response(index: usize) -> Vec<Runoff> {
    // A table entry represents half a second. Scaling areas and travel
    // times together integrates ten entries per real solver second.
    let lateral = (index % CELLS) as f64 * std::f64::consts::TAU / (CELLS as f64 * 0.107);
    let frozen = index >= CELLS;
    let basin = |floor, area| Reservoir {
        floor,
        area,
        volume: 0.,
        source: 0.,
    };
    let mut system = WaterNetwork::new(
        vec![basin(1., 1.9), basin(0., 2.4), basin(-1., 1.6)],
        vec![
            Connection::new(0, 1, 1.015, 2.1, 0.35),
            Connection::new(1, 2, 0.02, 1.9, 0.55),
        ],
    );
    let mut snow = 0_f64;
    let mut out = Vec::with_capacity(STEPS);
    for turn in 0..3 {
        for i in 0..STEPS {
            let time = (i as f64 * 0.5 + PERIOD / 2.).rem_euclid(PERIOD) - PERIOD / 2.;
            let precip = f64::from(rain_at(
                1.,
                [time * SPEED, 0.],
                [1., 0.],
                WIDTH,
                [0., lateral],
            ));
            let mut liquid = precip;
            if frozen {
                snow += precip * 0.5;
                liquid = 0.;
            }
            let melt = snow.min(ease((time - 12.) / 34.) * 0.27);
            snow -= melt;
            let water = liquid + 2. * melt;
            let old = system.bodies[1].level();
            system.bodies[0].source = water * 0.48;
            system.bodies[1].source = liquid * 0.14;
            system.bodies[2].source = -system.bodies[2].volume * 1.4;
            system.advance(0.05);
            let upper = system.bodies[0].level() - 1.;
            let lake = system.bodies[1].level();
            let tail = system.bodies[2].level() + 1.;
            if turn == 2 {
                out.push(Runoff {
                    snow: (snow / 24.).clamp(0., 1.) as f32,
                    melt: (melt / 0.27) as f32,
                    storage: ((upper + lake) * 1.9).clamp(0., 1.) as f32,
                    overflow: (tail * 8. + (lake - old).max(0.) * 24.).clamp(0., 1.) as f32,
                    rise: (lake * 0.72 + upper * 0.14 + tail * 0.18) as f32,
                });
            }
        }
    }
    out
}

fn hydrograph(front: Front, cold: f32) -> Runoff {
    static TABLE: [OnceLock<Vec<Runoff>>; 2 * CELLS] = [const { OnceLock::new() }; 2 * CELLS];
    let phase = front.phase * 2.;
    let r = (front.lateral.abs() * 0.107).rem_euclid(std::f64::consts::TAU)
        * (CELLS as f64 / std::f64::consts::TAU);
    let read = |index: usize| {
        let lookup = |i: usize| {
            let table = TABLE[i].get_or_init(|| response(i));
            let j = phase as usize % STEPS;
            table[j].mix(table[(j + 1) % STEPS], phase.fract() as f32)
        };
        let a = index % CELLS;
        if cold <= 0. {
            return lookup(a);
        }
        if cold >= 1. {
            return lookup(a + CELLS);
        }
        lookup(a).mix(lookup(a + CELLS), cold)
    };
    read(r as usize).mix(read(r as usize + 1), r.fract() as f32)
}

/// Sample a watershed. The cold fraction belongs to the contributing
/// headwaters. Snow delays the crest. The long spatial gradient supplies
/// a head difference even between short showers.
pub fn drainage(seed: u32, point: [f64; 2], seconds: f64, cold: f32) -> Runoff {
    let front = Front::at(seed, point, seconds);
    let mut result = hydrograph(front, cold);
    let p = (point[0] * 0.0081 + point[1] * 0.0053 + f64::from(seed % 37)).sin();
    let q = (point[1] * 0.017 - point[0] * 0.0095).cos();
    result.rise = (result.rise + (0.031 * p + 0.016 * q) as f32).clamp(-0.04, MAX_RISE);
    result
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
    fn rain_and_thaw_fill_spill_and_drain_connected_basins() {
        for i in [0, 1, 3, CELLS, CELLS + 1, CELLS + 3] {
            let series = response(i);
            let when = |f: fn(&Runoff) -> f32| {
                series
                    .iter()
                    .enumerate()
                    .max_by(|a, b| f(a.1).total_cmp(&f(b.1)))
                    .unwrap()
                    .0
            };
            let crest = when(|r| r.rise);
            let maximum = series[crest];
            assert!(maximum.overflow > 0.04);
            assert!(
                maximum.rise > series[STEPS - 60].rise + 0.026,
                "{i} {crest} {maximum:?}"
            );
            assert!((series[0].rise - series[STEPS - 1].rise).abs() < 0.01);
            if i >= CELLS {
                assert!(series[0].snow > 0. && series[STEPS - 60].snow == 0.);
                assert!(crest > when(|r| r.snow) && crest < 180);
                assert!(series.iter().any(|s| s.melt > 0.));
            }
        }
    }
}
