//! Shared, position-addressed weather and surface processes. There is no
//! notion of active rooms here. Hosts supply horizontal world metres and
//! elapsed seconds on one clock, including when a region wakes from storage.

mod catchment;
mod runoff;
pub mod woodland;
pub use catchment::Catchment;
pub use runoff::{drainage, seasonal_drainage, Runoff, WaterField, MAX_RISE};

/// Visible cultivation state for one plot. The host defines its seed
/// catalogue and the time to maturity independently of botanical meshes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Planting {
    /// Persistent variety. Zero keeps the plot's original seeded crop.
    pub seed: u8,
    /// Seconds in which the freshly harvested bed accepts a new variety.
    pub remaining: u8,
    /// True for the first growth cycle from seed, as opposed to regrowth.
    pub sown: bool,
}

impl Planting {
    /// Age a cached view without re-opening the planting window. Only a
    /// new harvest can make a bed available again.
    pub fn after_sleep(self, elapsed: u32, mature: bool) -> Self {
        Self {
            seed: self.seed,
            remaining: if mature {
                0
            } else {
                self.remaining.saturating_sub(elapsed.min(255) as u8)
            },
            sown: !mature && self.sown,
        }
    }
}

/// Period of a succession of fronts, in accelerated game seconds.
pub const PERIOD: f64 = 192.;
pub const SPEED: f64 = 3.6;
pub const WIDTH: f32 = 98.;
pub const SPACING: f64 = SPEED * PERIOD;
pub const LANE: f64 = 4. * std::f64::consts::TAU / 0.107;

fn ease(x: f64) -> f64 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Rain sampled at the ground. Distinct cells within one moving band carry
/// different amounts of moisture. The cross-axis is reflection symmetric.
pub fn rain_at(peak: f32, front: [f64; 2], heading: [f64; 2], width: f32, point: [f64; 2]) -> f32 {
    let cell = front_axes(front, heading, point);
    rain_cell(peak, width, cell)
}

/// Distances parallel to the travel direction and across a front, in metres.
pub fn front_axes(front: [f64; 2], heading: [f64; 2], point: [f64; 2]) -> [f64; 2] {
    let [x, y] = [point[0] - front[0], point[1] - front[1]];
    [
        x * heading[0] + y * heading[1],
        y * heading[0] - x * heading[1],
    ]
}

/// The nearest band and lane of the shared live weather lattice. A local
/// storm preview deliberately keeps its unwrapped, single front instead.
pub fn wrap_front_axes([across, along]: [f64; 2]) -> [f64; 2] {
    let wrap = |v: f64, span: f64| {
        let half = span * 0.5;
        if (-half..half).contains(&v) {
            v
        } else {
            (v + half).rem_euclid(span) - half
        }
    };
    [wrap(across, SPACING), wrap(along, LANE)]
}

pub fn live_rain_at(
    peak: f32,
    front: [f64; 2],
    heading: [f64; 2],
    width: f32,
    point: [f64; 2],
) -> f32 {
    rain_cell(
        peak,
        width,
        wrap_front_axes(front_axes(front, heading, point)),
    )
}

fn rain_cell(peak: f32, width: f32, [across, along]: [f64; 2]) -> f32 {
    let across = across / f64::from(width.max(1.));
    let envelope = 1. - ease((across.abs() - 0.16) / 0.84);
    peak.clamp(0., 1.)
        * (envelope * (0.62 + 0.38 * (along.abs() * 0.107 + across * 1.6).cos())) as f32
}

/// A section of a moving weather front in an inertial horizontal frame.
/// The centre is on the leading line. The vortex follows the same line.
#[derive(Clone, Copy, Debug)]
pub struct Front {
    pub centre: [f64; 2],
    pub heading: [f64; 2],
    pub vortex: [f64; 2],
    pub width: f32,
    pub strength: f32,
    pub rain: f32,
    pub wind: [f32; 2],
    pub vortex_speed: f32,
    pub id: u32,
    /// Time after the core passed, modulo one period.
    pub phase: f64,
    lateral: f64,
}

impl Front {
    /// Synthesise the same weather at every owner of a world-space point.
    /// Reduce time before the multiply to retain sub-metre precision on
    /// distant and long lived shards. Rain goes to zero at a band change.
    pub fn at(seed: u32, point: [f64; 2], seconds: f64) -> Self {
        let [x, y] = point;
        let [u, v] = Self::bearing(seed);
        let lead =
            seconds.rem_euclid(PERIOD) * SPEED + f64::from(crate::fraction(seed ^ 197)) * SPACING;
        let diff = lead - (x * u + y * v);
        let offset = (diff + SPACING * 0.5).rem_euclid(SPACING) - SPACING * 0.5;
        let raw = y * u - x * v + f64::from(crate::fraction(seed ^ 533)) * LANE;
        let lateral = (raw + LANE * 0.5).rem_euclid(LANE) - LANE * 0.5;
        let centre = [x + u * offset + v * lateral, y + v * offset - u * lateral];
        let column = ((raw - lateral) / LANE).round() as i32;
        let row = (seconds / PERIOD).floor() as i64 + ((diff - offset) / SPACING).round() as i64;
        // At the time wrap the apparent offset in the band lattice shifts by -1.
        let id = crate::variation(seed ^ (column as u32).wrapping_mul(105929) ^ row as u32);
        let sway = (seconds * 0.17 + f64::from(crate::fraction(id)) * 21.).sin() * 9.;
        let vortex = [centre[0] - v * sway, centre[1] + u * sway];
        let radius = (x - vortex[0]).hypot(y - vortex[1]);
        let swirl = ease((35. - radius) / 29.) * (44. + 18. * f64::from(crate::fraction(id)));
        let rain = rain_at(1., centre, [u, v], WIDTH, point);
        let strength = ease((155. - offset.abs()) / 110.) as f32;
        let wind = 2.8 + f64::from(strength * 10. + rain * 4.) + (seconds * 0.55).sin() * 0.8;
        let rotation = swirl / radius.max(6.);
        Self {
            centre,
            heading: [u, v],
            vortex,
            width: WIDTH,
            strength,
            rain,
            wind: [
                (u * wind - (y - vortex[1]) * rotation) as f32,
                (v * wind + (x - vortex[0]) * rotation) as f32,
            ],
            vortex_speed: swirl as f32,
            id,
            phase: (offset / SPEED).rem_euclid(PERIOD),
            lateral,
        }
    }

    pub fn bearing(seed: u32) -> [f64; 2] {
        let sign = |mask| if seed & mask == 0 { -1. } else { 1. };
        [0.8 * sign(32), 0.6 * sign(4)]
    }

    /// The next local peak, useful to plan a crossing or a weather preview.
    pub fn peak_in(self) -> f64 {
        (-self.phase).rem_euclid(PERIOD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_rain_field_is_invariant_to_the_observers_band_and_lane() {
        for seed in [43, 0, u32::MAX, 1092] {
            let t = 1_798_011_322.125;
            let origin = Front::at(seed, [39_999_123., -39_998_502.], t);
            let [u, v] = origin.heading;
            let at = |across: f64, along: f64| {
                [
                    origin.centre[0] + across * u - along * v,
                    origin.centre[1] + across * v + along * u,
                ]
            };
            for offset in [-10., 0., 10.] {
                for lane in [-2., -1., 0., 1., 2.] {
                    for band in [-1., 0., 1.] {
                        let point = at(
                            0.45 * f64::from(WIDTH) + band * SPACING,
                            lane * LANE + LANE * 0.5 + offset,
                        );
                        let want = Front::at(seed, point, t).rain;
                        let from_origin =
                            live_rain_at(1., origin.centre, origin.heading, WIDTH, point);
                        assert!((from_origin - want).abs() < 0.00001);
                        let observer =
                            Front::at(seed, at(-12., lane * LANE + LANE * 0.5 - offset), t);
                        assert!(
                            (live_rain_at(1., observer.centre, observer.heading, WIDTH, point)
                                - want)
                                .abs()
                                < 0.00001
                        );
                    }
                }
            }
            let other = at(SPACING + 0.45 * f64::from(WIDTH), 0.);
            assert!(live_rain_at(1., origin.centre, origin.heading, WIDTH, other) > 0.1);
            assert_eq!(rain_at(1., origin.centre, origin.heading, WIDTH, other), 0.);
        }
    }

    #[test]
    fn fronts_cross_owner_and_clock_boundaries_without_jumping() {
        for seed in [43, u32::MAX, 1092, 0] {
            for t in [0., 192., 1_795_000_320.] {
                let p = [17., -201.];
                let near = Front::at(seed, p, t - 0.001);
                let far = Front::at(seed, p, t + 0.001);
                assert_eq!(near.id, far.id);
                assert!((near.rain - far.rain).abs() < 0.001);
                assert!((near.vortex[0] - far.vortex[0]).abs() < 0.02);
                let peak = Front::at(seed, p, t + far.peak_in());
                assert!(peak.rain > 0.23 && peak.strength > 0.99);
                let other = Front::at(seed, [19., -201.], t + far.peak_in());
                assert!((other.centre[1] - peak.centre[1]).abs() < 0.00001);
            }
        }
    }
}
