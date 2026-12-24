//! Continuous grass cover. Persistent conditions belong to the landscape.
//! Moving bodies leave a transient impression local to each viewer.
use crate::{smooth, Site};

pub mod contact;
#[cfg(feature = "presentation")]
pub mod spike;

/// Continuous grass colour and clumps shared by ribbons and distant terrain.
pub const CANOPY: &str = include_str!("grass/canopy.wgsl");

/// Progressive scattering, curvature, blade colour and coherent wind for WGSL.
pub const BLADES: &str = concat!(
    include_str!("grass/canopy.wgsl"),
    "\n",
    include_str!("grass/blades.wgsl")
);

/// Cross-sections from base to tip for successively coarser grass ribbons.
/// Append a single vertex at 1.0. The shader slides redundant pairs of
/// vertices onto the preceding surviving pair before a detail change.
pub const BLADE_ROWS: [&[f32]; 4] = [
    &[0., 0.25, 0.5, 0.75, 0.875],
    &[0., 0.5, 0.75],
    &[0., 0.5],
    &[0.],
];

/// Mean traits at a terrain sample, interpolated before varying each blade.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stand {
    /// Surviving fraction of candidate blades.
    pub cover: f32,
    /// Typical unbent blade length in metres.
    pub length: f32,
    /// Proportion of mature straw in the stand.
    pub straw: f32,
    /// Affinity for the cool, broader leaves of woodland grasses.
    pub shade: f32,
}

/// Dry mass of turf and its surface residue per square metre.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GrassFuel {
    pub green: f32,
    pub cured: f32,
    pub litter: f32,
}

/// The continuous annual cycle starts at the spring equinox. Its temporal
/// coefficients can be computed once and then applied to many stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Season {
    drying: f32,
    autumn: f32,
    winter_litter: f32,
}

impl Season {
    pub fn at(year: f32) -> Self {
        let phase = |peak: f32| 0.5 + 0.5 * ((year - peak) * std::f32::consts::TAU).cos();
        let growing = phase(0.21).powi(2);
        Self {
            drying: 0.57 * (1. - growing),
            autumn: 0.16 * phase(0.59).powi(4),
            winter_litter: 0.51 * phase(0.79).powi(4),
        }
    }

    /// Uniform coefficients for the matching blade projection in WGSL.
    pub fn parameters(self) -> [f32; 3] {
        [self.drying, self.autumn, self.winter_litter]
    }

    /// Peak flowering and exposure of green tips to the summer sun.
    /// As in [Self::at], the vernal equinox starts the year.
    pub fn flowering(year: f32) -> f32 {
        let year = year.rem_euclid(1.);
        smooth(0.02, 0.20, year) * (1. - smooth(0.52, 0.74, year))
    }

    fn senescent(self, straw: f32, shade: f32) -> f32 {
        (0.025 + 0.65 * straw + self.drying * (1. - 0.35 * shade) + self.autumn).clamp(0., 0.94)
    }

    fn falls(self, shade: f32) -> f32 {
        0.06 + self.winter_litter + 0.12 * shade
    }
}

impl Stand {
    /// Convert the same root traits used for blade density into surface fuel.
    /// Dry tissue is partitioned between stems and litter independently of
    /// current rain or snow.
    pub fn fuel(self, year: f32) -> GrassFuel {
        let season = Season::at(year);
        let grass = self.cover * (0.32 + 0.83 * self.length);
        let dead = grass * season.senescent(self.straw, self.shade);
        let fallen = dead * season.falls(self.shade);
        let old_thatch = self.cover * self.shade * (0.04 + 0.17 * self.length);
        GrassFuel {
            green: grass - dead,
            cured: dead - fallen,
            litter: fallen + old_thatch,
        }
    }

    /// Slope is rise per horizontal metre. Clearing and salt exposure are
    /// normalized. Floods, snow, fire and footprints act on live blades.
    pub fn survey(site: Site, slope: [f32; 2], clearing: f32, salt: f32) -> Self {
        let dry = site.arid();
        let high = site.alpine();
        let shade = site.wooded() * (1. - 0.7 * high);
        let vigor = smooth(0.18, 0.86, site.patch);
        let worn = smooth(0.08, 0.99, site.wear);
        let grade = slope[0] * slope[0] + slope[1] * slope[1];
        let soil = (1. - smooth(0.045, 0.38, salt))
            * (1. - smooth(0.48, 1.95, grade))
            * clearing.clamp(0., 1.)
            * (1. - worn);
        Self {
            cover: soil * (0.78 + 0.22 * vigor) * (1. - 0.33 * dry - 0.29 * high - 0.13 * shade),
            length: (0.40 + 0.32 * vigor)
                * (1. - 0.19 * dry - 0.35 * high - 0.13 * shade)
                * (0.3 + 0.7 * soil.sqrt()),
            straw: (dry * 0.84 + high * 0.16 + 0.21 * (1. - vigor)).min(1.),
            shade,
        }
    }
}

/// Distance curve for progressive sampling. The CPU requests a conservative
/// prefix per patch. Each root fades at its own eye distance so that changes
/// to the patch list never relocate the surviving blades.
#[derive(Clone, Copy, Debug)]
pub struct Density {
    /// Maximum blades per square metre.
    pub near: f32,
    /// Distance where half of the candidates remain.
    pub half: f32,
    /// Falloff exponent.
    pub power: f32,
    /// Stop drawing geometry at this distance in metres.
    pub reach: f32,
}

impl Density {
    /// Parameters for the matching GPU function.
    pub fn parameters(self) -> [f32; 4] {
        [self.near, self.half, self.power, self.reach]
    }

    /// Conservative candidate count per square metre before the final fade.
    pub fn at(self, distance: f32) -> f32 {
        if distance >= self.reach {
            return 0.;
        }
        self.near / (1. + (distance.max(0.) / self.half).powf(self.power))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Site = Site {
        elevation: 0.5,
        moisture: 0.5,
        patch: 0.7,
        wear: 0.,
    };

    #[test]
    fn turf_tracks_climate_and_leaves_bare_ground_exposed() {
        let plain = Stand::survey(PLAIN, [0.; 2], 1., 0.);
        let steppe = Stand::survey(
            Site {
                moisture: 0.15,
                ..PLAIN
            },
            [0.; 2],
            1.,
            0.,
        );
        let woodland = Stand::survey(
            Site {
                moisture: 0.8,
                ..PLAIN
            },
            [0.; 2],
            1.,
            0.,
        );
        let upland = Stand::survey(
            Site {
                elevation: 0.82,
                ..PLAIN
            },
            [0.; 2],
            1.,
            0.,
        );
        assert!(plain.cover > 0.85 && plain.length > 0.5);
        assert!(steppe.straw > 0.7 && steppe.cover < plain.cover);
        assert!(woodland.shade > 0.9 && upland.length < plain.length);
        for (wear, slope, clearance, salt) in [
            (1., [0.; 2], 1., 0.),
            (0., [1., -1.], 1., 0.),
            (0., [0.; 2], 0., 0.),
            (0., [0.; 2], 1., 1.),
        ] {
            assert_eq!(
                Stand::survey(Site { wear, ..PLAIN }, slope, clearance, salt).cover,
                0.
            );
        }
    }

    #[test]
    fn senescence_moves_mass_between_reservoirs_at_constant_dry_supply() {
        let stand = Stand::survey(PLAIN, [0.; 2], 1., 0.);
        let growing = stand.fuel(0.21);
        let dormant = stand.fuel(0.79);
        assert!(growing.green > growing.cured + growing.litter);
        assert!(dormant.cured + dormant.litter > dormant.green);
        assert!(dormant.litter > growing.litter * 3.);
        let total = |fuel: GrassFuel| fuel.green + fuel.cured + fuel.litter;
        assert!((total(growing) - total(dormant)).abs() < 1e-6);
        assert!((total(stand.fuel(0.)) - total(stand.fuel(1.))).abs() < 1e-6);
        assert_eq!(Stand::default().fuel(0.79), GrassFuel::default());
    }

    #[test]
    fn seasonal_coefficients_track_standing_straw_and_winter_litter() {
        let stand = Stand {
            cover: 0.87,
            length: 0.61,
            straw: 0.27,
            shade: 0.58,
        };
        assert_eq!(
            [0., 0.25, 0.75, 1.25, -0.75].map(Season::flowering),
            [0., 1., 0., 1., 1.]
        );
        let [spring, autumn, winter] = [0.21, 0.59, 0.79].map(|year| {
            let [drying, autumn, winter_litter] = Season::at(year).parameters();
            let senescent =
                (0.025 + 0.65 * stand.straw + drying * (1. - 0.35 * stand.shade) + autumn)
                    .clamp(0., 0.94);
            let fallen = senescent * (0.06 + winter_litter + 0.12 * stand.shade);
            let standing_straw = (senescent - fallen) / (1. - fallen);
            let fuel = stand.fuel(year);
            assert!((standing_straw - fuel.cured / (fuel.green + fuel.cured)).abs() < 1e-6);
            [standing_straw, fallen]
        });
        assert!(spring[0] < 0.2 && autumn[0] > 0.6);
        assert!(winter[1] > autumn[1] && autumn[1] > spring[1]);
    }

    #[test]
    fn ribbon_levels_only_remove_interior_rows() {
        for rows in BLADE_ROWS {
            assert_eq!(rows[0], 0.);
            assert!(rows
                .windows(2)
                .all(|pair| pair[0] < pair[1] && pair[1] < 1.));
        }
        for pair in BLADE_ROWS.windows(2) {
            assert!(pair[1].len() < pair[0].len());
            assert!(pair[1].iter().all(|row| pair[0].contains(row)));
        }
    }

    #[test]
    fn progressive_prefixes_shrink_towards_the_horizon() {
        let curve = Density {
            near: 720.,
            half: 10.,
            power: 2.7,
            reach: 38.,
        };
        assert_eq!(curve.at(10.), 360.);
        assert_eq!(curve.at(38.), 0.);
        let mut previous = curve.near;
        for i in 0..400 {
            let next = curve.at(i as f32 * 0.1);
            assert!((0. ..=previous).contains(&next));
            previous = next;
        }
    }
}
