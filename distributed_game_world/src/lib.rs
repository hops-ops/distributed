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
    Fern,
    Reed,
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
        let meadow = mix([0.26, 0.39, 0.13], [0.12, 0.29, 0.16], self.wooded());
        let low = mix(meadow, [0.45, 0.29, 0.12], self.arid());
        let base = mix(low, [0.30, 0.35, 0.32], self.alpine());
        let soil = mix([0.42, 0.30, 0.18], [0.21, 0.15, 0.092], self.moisture);
        let bare = (self.wear * 0.9 + (0.48 - self.patch).max(0.) * 1.4).min(1.);
        // A dark bed of organic matter under thick, sunlit foliage.
        mix(base, soil, bare).map(|v| v * (1.12 - 0.30 * self.patch))
    }
}

/// A rooted plant in local metres. Secondary detail never changes its location.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plant {
    pub position: [f32; 3],
    pub habit: Habit,
    pub height: f32,
    pub leaf: Rgb,
    pub flower: Rgb,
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
            let growth = smooth(0.16, 0.72, site.patch);
            let density = (0.12 + 0.86 * growth)
                * (1. - site.wear).powi(2)
                * (1. - 0.34 * site.arid())
                * (1. - 0.30 * site.alpine());
            if fraction(id ^ 3) >= density {
                continue;
            }
            let species = fraction(id ^ 4);
            let blossom = smooth(0.37, 0.74, site.patch);
            let habit = if site.alpine() > 0.5 {
                if species < 0.16 * blossom {
                    Habit::Wildflower
                } else {
                    Habit::Tussock
                }
            } else if site.arid() > 0.5 {
                if species < 0.13 * blossom {
                    Habit::Wildflower
                } else if species < 0.78 {
                    Habit::SeedGrass
                } else {
                    Habit::Tussock
                }
            } else if site.wooded() > 0.5 {
                if species < 0.48 * blossom {
                    Habit::Fern
                } else if species < 0.78 {
                    Habit::Rosette
                } else if species < 0.9 {
                    Habit::Wildflower
                } else {
                    Habit::Tussock
                }
            } else if species < 0.39 * blossom {
                Habit::Wildflower
            } else if species > 0.87 {
                Habit::SeedGrass
            } else {
                Habit::Tussock
            };
            let (color, scale) = match habit {
                Habit::Fern => ([0.24, 0.54, 0.13], 1.08),
                Habit::Rosette => ([0.22, 0.49, 0.27], 0.85),
                Habit::SeedGrass => (
                    mix([0.46, 0.59, 0.17], [0.71, 0.49, 0.16], site.arid()),
                    1.04,
                ),
                Habit::Wildflower => ([0.31, 0.53, 0.13], 0.88),
                Habit::Tussock => (
                    mix(
                        mix([0.38, 0.60, 0.11], [0.65, 0.49, 0.19], site.arid()),
                        [0.36, 0.56, 0.42],
                        site.alpine(),
                    ),
                    0.90,
                ),
                Habit::Reed => ([0.32, 0.51, 0.18], 1.15),
            };
            let flower = mix(
                mix([0.98, 0.49, 0.05], [0.82, 0.24, 0.15], site.arid()),
                [0.73, 0.49, 0.97],
                site.alpine().max(site.wooded()),
            );
            plants.push(Plant {
                position: [x, ground, z],
                habit,
                variant: id,
                height: scale * (0.55 + 0.40 * fraction(id ^ 5) + 0.15 * growth),
                leaf: mix(color, [0.78, 0.68, 0.20], 0.30 * fraction(id ^ 7))
                    .map(|v| v * (0.79 + 0.38 * fraction(id ^ 6))),
                flower,
            });
        }
    }
    plants
}

#[cfg(feature = "presentation")]
pub mod architecture;
#[cfg(feature = "presentation")]
pub mod botany;
#[cfg(feature = "presentation")]
pub mod caldera;
pub mod combustion;
pub mod ecology;
pub mod grass;
#[cfg(feature = "presentation")]
pub mod horizon;
pub mod masonry;
pub mod settlement;
#[cfg(feature = "presentation")]
pub mod sound;
#[cfg(feature = "presentation")]
pub mod surface;
pub mod water;
#[cfg(feature = "presentation")]
pub mod weather;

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
            (0.9, 0.2, Habit::Fern),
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
            assert!(plants.iter().filter(|p| p.habit == habit).count() >= plants.len() / 3);
            assert!(plants.iter().all(|p| p.height >= 0.4 && p.height <= 1.3));
            assert!(grow(1.).is_empty());
        }
    }
    #[test]
    fn stands_have_different_densities_and_biome_species() {
        let grow = |moisture, patch| {
            ground_cover(31, [4, -9], 40., 48, |_, _| {
                Some((
                    0.,
                    Site {
                        moisture,
                        patch,
                        ..fertile()
                    },
                ))
            })
        };
        let sparse = grow(0.5, 0.15);
        let meadow = grow(0.5, 0.9);
        let woodland = grow(0.9, 0.9);
        assert!(meadow.len() > sparse.len() * 5);
        assert!(meadow.iter().any(|p| p.habit == Habit::Wildflower));
        assert!(woodland.iter().any(|p| p.habit == Habit::Fern));
        assert!(woodland.iter().any(|p| p.habit == Habit::Rosette));
        assert!(meadow.iter().all(|p| p.habit != Habit::Fern));
    }
}
