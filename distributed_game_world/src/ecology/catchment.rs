//! Finite upstream routing on a regular terrain survey. A river can cross
//! sleeping zones. Replaying the delayed local hydrographs at their sources
//! gives the same result as advancing them there at the time of a storm.
use super::{seasonal_drainage, Runoff, MAX_RISE};

// A pulse reaches four adjacent basins before its remaining flow joins
// background drainage. The extra cells supply complete outlet slopes.
const REACH: usize = 4;
const SIDE: usize = 2 * REACH + 3;
const CELLS: usize = SIDE * SIDE;
const CENTRE: usize = CELLS / 2;
const TRANSFER: f32 = 0.72;
const SPEED: f64 = 5.;

#[derive(Clone, Debug)]
struct Source {
    point: [f64; 2],
    height: f32,
    delay: f64,
    weight: f32,
}

/// A reusable topographic survey of the sources feeding a point. Elevations
/// are normalized to 0…1. Rain, ice and liquid storage are sampled at the
/// contributing site and departure time, even if the outlet is warm and dry.
#[derive(Clone, Debug)]
pub struct Catchment {
    head: f32,
    area: f32,
    sites: Vec<Source>,
}

fn adjacent(i: usize) -> [usize; 4] {
    [i - 1, i + 1, i - SIDE, i + SIDE]
}

impl Catchment {
    /// Survey once when terrain becomes resident. Positions and spacing are
    /// in metres. A positive drop sends flow to each lower neighbour in
    /// proportion to its slope. A local minimum retains its own inflows.
    pub fn survey(point: [f64; 2], spacing: f64, height: impl Fn([f64; 2]) -> f32) -> Self {
        assert!(spacing.is_finite() && spacing > 0.);
        let position = |i: usize| {
            let offset = |u: usize| (u as i32 - (SIDE / 2) as i32) as f64 * spacing;
            [point[0] + offset(i % SIDE), point[1] + offset(i / SIDE)]
        };
        let terrain: [f32; CELLS] = std::array::from_fn(|i| height(position(i)).clamp(0., 1.));
        let mut sites = Vec::with_capacity(12);
        let mut area = 0.;
        let mut weights = [0.; CELLS];
        weights[CENTRE] = 1.;
        // Walk the drainage graph backwards. Add weights of paths that
        // reconverge at the same point and delay before sampling weather.
        for hop in 0..=REACH {
            let mut next = [0.; CELLS];
            for (i, &weight) in weights.iter().enumerate() {
                if weight <= 0. {
                    continue;
                }
                sites.push(Source {
                    point: position(i),
                    height: terrain[i],
                    delay: hop as f64 * spacing / SPEED,
                    weight,
                });
                area += weight;
                if hop == REACH {
                    continue;
                }
                for j in adjacent(i) {
                    let drop = terrain[j] - terrain[i];
                    if drop <= 0. {
                        continue;
                    }
                    let outlets: f32 = adjacent(j)
                        .into_iter()
                        .map(|k| (terrain[j] - terrain[k]).max(0.))
                        .sum();
                    next[j] += weight * TRANSFER * drop / outlets;
                }
            }
            weights = next;
        }
        // Scale regional elevation to the available head below the banks.
        let head = (terrain[CENTRE] - 0.5) * 0.128;
        Self { head, area, sites }
    }

    /// Evaluate the routed water response. The temperature closure receives
    /// the source altitude and time of precipitation or thaw, including times
    /// before the most recent storm at the source.
    pub fn sample(&self, seed: u32, seconds: f64, cold: impl Fn(f32, f64) -> f32) -> Runoff {
        self.route(|s| {
            let departure = seconds - s.delay;
            seasonal_drainage(seed, s.point, departure, |t| cold(s.height, t))
        })
    }

    fn route(&self, sample: impl Fn(&Source) -> Runoff) -> Runoff {
        let mut out = Runoff::default();
        for source in &self.sites {
            let local = sample(source);
            // Only liquid travels downstream. Do not move snow cover to
            // the warm plain with the meltwater from the mountain.
            if source.delay == 0. {
                out.snow = local.snow;
            }
            out.melt += local.melt * source.weight;
            out.storage += local.storage * source.weight;
            out.overflow += local.overflow * source.weight;
            out.rise += local.rise * source.weight;
        }
        // Broader valleys hold more water per unit of head. Increase
        // storage area sublinearly so a confluence can still overtop.
        let area = 1. + (self.area - 1.) * 0.67;
        out.storage = (out.storage / area).min(1.);
        out.overflow = (out.overflow / area).min(1.);
        out.melt = (out.melt / area).min(1.);
        out.rise = (out.rise / area + self.head).clamp(-0.04, MAX_RISE);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pulse(high: bool) -> Runoff {
        if high {
            Runoff {
                melt: 1.,
                snow: 1.,
                rise: 0.15,
                storage: 0.5,
                overflow: 0.6,
            }
        } else {
            Runoff::default()
        }
    }

    #[test]
    fn split_discharge_arrives_later_downslope_without_exporting_snow() {
        // The ridge has two equal outlets, east and west. All other
        // cells are level with the ridge and bring no extra supply.
        for x in [-40., 40.] {
            let catchment = Catchment::survey([x, 0.], 40., |p| {
                if p[1] == 0. && p[0].abs() == 40. {
                    0.3
                } else {
                    0.8
                }
            });
            let source = catchment
                .sites
                .iter()
                .find(|s| s.point == [0., 0.])
                .unwrap();
            assert!((source.weight - TRANSFER / 2.).abs() < 1e-6);
            assert_eq!(source.delay, 8.);
            let at = |t| catchment.route(|s| pulse(s.point == [0., 0.] && t == s.delay));
            assert_eq!(at(0.).melt, 0.);
            assert_eq!(at(8.).snow, 0.);
            assert!(at(8.).melt > 0. && at(8.).rise > at(0.).rise);
            assert_eq!(at(16.).overflow, 0.);
        }
    }

    #[test]
    fn a_watershed_divide_blocks_upstream_flow_and_limits_long_paths() {
        let slope = |[x, _]: [f64; 2]| 0.5 + (x * 0.001) as f32;
        let patch = Catchment::survey([0., 0.], 40., slope);
        assert_eq!(patch.sites.len(), REACH + 1);
        assert!(patch
            .sites
            .iter()
            .all(|s| s.point[0] >= 0. && s.delay == s.point[0] / SPEED));
        let divide = Catchment::survey([0., 0.], 40., |p| if p[0] == 80. { 0. } else { slope(p) });
        assert_eq!(divide.sites.len(), 2);
        assert_eq!(divide.route(|s| pulse(s.point[0] >= 80.)).melt, 0.);
    }
}
