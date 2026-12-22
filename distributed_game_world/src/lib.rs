//! Pure world generation shared by native tools and Wasm clients.
//! Coordinates stay local to a tile so distant sites preserve their precision.
//! Games supply their own climate, terrain and exclusions.

/// Normalized environmental fields at a point, each in 0..=1.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    /// Regional altitude, independent of local collision height.
    pub elevation: f32,
    /// Long-term water availability.
    pub moisture: f32,
    /// Local variation at the scale of a stand of plants.
    pub patch: f32,
    /// Traffic or other disturbance that exposes soil.
    pub wear: f32,
}

/// Ground cover growth habit, from dry stalks to broad forest leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Habit {
    Tussock,
    SeedGrass,
    Rosette,
    Wildflower,
}

type Rgb = [f32; 3];

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    let u = ((x - lo) / (hi - lo)).clamp(0., 1.);
    u * u * (3. - 2. * u)
}

impl Site {
    fn alpine(self) -> f32 {
        smooth(0.60, 0.76, self.elevation)
    }
    fn arid(self) -> f32 {
        1. - smooth(0.27, 0.46, self.moisture)
    }
    fn wooded(self) -> f32 {
        smooth(0.54, 0.72, self.moisture)
    }

    /// Linear color. The same patch field controls foliage density and soil exposure.
    pub fn soil(self) -> Rgb {
        let meadow = mix([0.24, 0.38, 0.125], [0.108, 0.266, 0.155], self.wooded());
        let low = mix(meadow, [0.43, 0.26, 0.10], self.arid());
        let base = mix(low, [0.29, 0.32, 0.39], self.alpine());
        let soil = mix([0.42, 0.30, 0.18], [0.21, 0.15, 0.092], self.moisture);
        let bare = (self.wear * 0.8 + (0.52 - self.patch).max(0.)).min(1.);
        mix(base, soil, bare).map(|v| v * (1.22 - 0.42 * self.patch))
    }
}

/// A rooted plant in local metres. Secondary detail never changes its location.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plant {
    pub position: [f32; 3],
    pub habit: Habit,
    pub height: f32,
    pub leaf: Rgb,
    pub variant: u32,
}

/// Stable integer variation. Each sample and feature has its own key, so a
/// rejected candidate cannot shift a neighbouring plant or a later tile.
pub fn variation(mut key: u32) -> u32 {
    key ^= key >> 16;
    key = key.wrapping_mul(0x7feb352d);
    key ^= key >> 15;
    key = key.wrapping_mul(0x846ca68b);
    key ^ (key >> 16)
}

fn fraction(key: u32) -> f32 {
    (variation(key) >> 8) as f32 / 16_777_216.
}

/// Scatter one jittered candidate per stratum, in a square centred at zero.
/// The callback returns local ground height and environment or excludes a site.
/// Use the same strata count across detail levels to keep roots stable.
pub fn ground_cover(
    seed: u32,
    tile: [i32; 2],
    extent: f32,
    strata: u16,
    mut sample: impl FnMut(f32, f32) -> Option<(f32, Site)>,
) -> Vec<Plant> {
    let mut plants = Vec::new();
    if strata == 0 || !extent.is_finite() || extent <= 0. {
        return plants;
    }
    let key = variation(variation(seed ^ 0x76656731).wrapping_add(tile[0] as u32))
        .wrapping_add((tile[1] as u32).wrapping_mul(0x9e3779b9));
    let step = extent / f32::from(strata);
    for row in 0..strata {
        for col in 0..strata {
            let id = variation(key ^ (u32::from(row) << 16 | u32::from(col)));
            let position = |index: u16, salt| {
                (f32::from(index) + 0.1 + 0.8 * fraction(id ^ salt)) * step - extent * 0.5
            };
            let (x, z) = (position(col, 1), position(row, 2));
            let Some((ground, site)) = sample(x, z) else {
                continue;
            };
            let density = smooth(0.18, 0.78, site.patch)
                * (1. - site.wear)
                * (0.92 - 0.32 * site.arid())
                * (1. - 0.48 * site.alpine());
            if fraction(id ^ 3) >= density {
                continue;
            }
            let habit = if site.alpine() > 0.5 {
                Habit::Tussock
            } else if site.arid() > 0.5 {
                Habit::SeedGrass
            } else if site.wooded() > 0.5 {
                Habit::Rosette
            } else if fraction(id ^ 4) < 0.32 {
                Habit::Wildflower
            } else {
                Habit::Tussock
            };
            let (color, scale) = match habit {
                Habit::Rosette => ([0.24, 0.61, 0.29], 0.52),
                Habit::SeedGrass => ([0.82, 0.57, 0.18], 0.52),
                Habit::Wildflower => ([0.37, 0.61, 0.11], 0.42),
                Habit::Tussock => (
                    mix([0.44, 0.65, 0.13], [0.40, 0.56, 0.53], site.alpine()),
                    0.43,
                ),
            };
            plants.push(Plant {
                position: [x, ground, z],
                habit,
                variant: id,
                height: scale * (0.52 + 0.48 * fraction(id ^ 5)),
                leaf: mix(color, [0.85, 0.64, 0.16], 0.28 * fraction(id ^ 7))
                    .map(|v| v * (0.74 + 0.38 * fraction(id ^ 6))),
            });
        }
    }
    plants
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fertile() -> Site {
        Site {
            elevation: 0.4,
            moisture: 0.5,
            patch: 1.,
            wear: 0.,
        }
    }

    #[test]
    fn removing_a_trail_does_not_reseed_nearby_plants() {
        let grow = |trail: bool| {
            ground_cover(17, [-200_000_000, 39], 40., 32, |x, _| {
                (!trail || x.abs() > 2.).then_some((2., fertile()))
            })
        };
        let mut original = grow(false);
        assert!(original
            .iter()
            .all(|p| p.position[0].abs() < 20. && p.position[2].abs() < 20.));
        let before = original.len();
        original.retain(|p| p.position[0].abs() > 2.);
        assert!(!original.is_empty() && original.len() < before);
        assert_eq!(original, grow(true));
    }

    #[test]
    fn climate_and_wear_control_what_grows() {
        for (moisture, elevation, habit) in [
            (0.1, 0.2, Habit::SeedGrass),
            (0.9, 0.2, Habit::Rosette),
            (0.9, 0.9, Habit::Tussock),
        ] {
            let grow = |wear| {
                ground_cover(42, [1, -1], 12., 12, |_, _| {
                    Some((
                        0.,
                        Site {
                            moisture,
                            elevation,
                            wear,
                            ..fertile()
                        },
                    ))
                })
            };
            let plants = grow(0.);
            assert!(!plants.is_empty() && plants.iter().all(|p| p.habit == habit));
            assert!(grow(1.).is_empty());
        }
    }
}
