//! A saltwater shoreline follows the nearby marine shelf. River and pool
//! depth alone cannot paint a beach. The two-interval halo lets sand reach
//! dry land and gives neighbouring tiles the same answer at their boundary.
use crate::{mix, smooth, Site};

/// Leave a gently shelving beach between the continent and the reef.
/// This profile is applied only to the marine signal. Rivers still cut
/// through an exposed strand, and deep ocean and uplands are unchanged.
pub(super) fn foreshore(marine: f32) -> f32 {
    let beach = smooth(-0.14, 0.08, marine) * (1. - smooth(0.12, 0.245, marine));
    marine - 0.107 * beach
}

/// A tidal apron around a headland, rock or dry foundation. A long
/// depositional tail forms in its lee, with shorter scallops on the
/// shoulders. Adjacent sites can share the same prevailing swell.
#[derive(Clone, Copy, Debug)]
pub struct TidalApron {
    lee: [f32; 2],
    shear: f32,
    island: bool,
}

impl TidalApron {
    pub fn new(key: u32) -> Self {
        let bits = crate::variation(key);
        // Half-integer components keep the normal well defined even for
        // keys whose variation is zero. No platform-dependent angle math.
        let x = (bits & 65535) as f32 - 32767.5;
        let y = (bits >> 16) as f32 - 32767.5;
        let length = (x * x + y * y).sqrt();
        Self {
            lee: [x / length, y / length],
            shear: crate::fraction(key ^ 0x2f93_431b) * 2. - 1.,
            island: false,
        }
    }

    /// Individual exposed footings bend the regional depositional tail
    /// around a different bed shape. Keep the common lee direction but
    /// vary the side where sediment builds up and the bank is scoured.
    pub fn around_foundation(mut self, key: u32) -> Self {
        let turn = (crate::fraction(key ^ 0x1395_cfeb) * 2. - 1.) * 0.72;
        let [x, y] = self.lee;
        let bent = [x - y * turn, y + x * turn];
        // These components are bounded unit-vector rotations. Use the
        // identical f32 sequence on native and Wasm, just as in new().
        // Platform hypot implementations can differ by a final bit that
        // propagates into the collision floor and its prediction trace.
        let length = (bent[0] * bent[0] + bent[1] * bent[1]).sqrt();
        self.lee = bent.map(|n| n / length);
        self.shear = crate::fraction(key ^ 0x8f19_2c6b) * 2. - 1.;
        self.island = true;
        self
    }

    /// Effective distance in metres from the protected footprint. Supply
    /// the displacement from its centre, measured centre distance, radius
    /// and a 0..1 marine exposure. Apply before the final bank grade pass.
    /// Both the dry interior and the offshore bed are invariant.
    pub fn clearance(self, [x, y]: [f32; 2], distance: f32, radius: f32, exposure: f32) -> f32 {
        let rim = distance - radius;
        if rim <= 0. || rim >= 5.8 || exposure <= 0. || distance <= 0. {
            return rim;
        }
        let [dx, dy] = self.lee;
        let u = (dx * x + dy * y) / distance;
        let v = (dx * y - dy * x) / distance;
        // Directional harmonics stay continuous across the back of the
        // bank. Different sized rocks shelter different lengths of sand.
        let broad = u * u - v * v;
        let fingers = u * (u * u - 3. * v * v);
        let cross = 4. * u * v * broad;
        let spacing = (radius * 0.34).clamp(0.35, 1.);
        let tail = if self.island {
            // A sheltered point, unequal shoulders and two scoured coves.
            // The broad lobes survive the final half-metre grade survey.
            // The positive bound is the same as the ordinary apron, so
            // an island can never grow further into a navigation lane.
            let scallop = fingers * broad - 2. * u * v * v * broad;
            let side = v * (1. - u * u) * self.shear;
            (0.46 * u
                + 0.22 * broad
                + (0.24 + 0.11 * spacing) * fingers
                + (0.16 + 0.16 * self.shear) * cross
                + 0.15 * scallop
                + 0.25 * side
                - 0.14)
                .clamp(-0.72, 0.60)
        } else {
            (0.28 * u
                + 0.24 * broad
                + 0.21 * fingers
                + cross * (0.16 * self.shear + 0.19 * spacing)
                - 0.09)
                .clamp(-0.46, 0.60)
        };
        let taper = rim.min(2.25) * (1. - smooth(2.25, 5.8, rim));
        rim - tail * taper * exposure.min(1.)
    }
}

#[cfg(feature = "presentation")]
mod outcrops;
#[cfg(feature = "presentation")]
mod wrack;

/// Exposure to the open sea near the intertidal zone. Positions are metres
/// about the centre of a square tile. The host determines the sea datum.
pub struct Coast {
    extent: f32,
    steps: usize,
    exposure: Vec<f32>,
}
impl Coast {
    /// The callback receives tile-local positions, including a two-sample
    /// margin outside this tile. Return the marine fraction, e.g. the
    /// `sea` field of [super::WaterSample]. Resolve adjacent samples before
    /// rounding coordinates to preserve agreement in distant regions.
    pub fn survey(extent: f32, mut sea: impl FnMut([f32; 2]) -> f32) -> Self {
        let steps = (extent / 2.5).ceil().clamp(1., 64.) as usize;
        let side = steps + 5;
        let axis = |i: usize| ((i as f32 - 2.) / steps as f32 - 0.5) * extent;
        let mut field = Vec::with_capacity(side * side);
        let mut marine = false;
        for y in 0..side {
            for x in 0..side {
                let s = sea([axis(x), axis(y)]).clamp(0., 1.);
                field.push(s);
                marine |= s > 0.;
            }
        }
        let mut exposure = Vec::new();
        if marine {
            exposure.reserve((steps + 1).pow(2));
            for y in 0..=steps {
                for x in 0..=steps {
                    let mut reach = 0_f32;
                    for j in 0..5 {
                        for i in 0..5 {
                            let d2 = (i as f32 - 2.).powi(2) + (j as f32 - 2.).powi(2);
                            let amount = field[(y + j) * side + x + i];
                            reach = reach.max(amount * (1. - 0.12 * d2));
                        }
                    }
                    exposure.push(smooth(0.025, 0.60, reach));
                }
            }
        }
        Self {
            extent,
            steps,
            exposure,
        }
    }

    /// Bilinear sampling keeps the upper line of deposition continuous.
    pub fn exposure(&self, [x, z]: [f32; 2]) -> f32 {
        if self.exposure.is_empty() {
            return 0.;
        }
        let axis = |p: f32| {
            let u = (p / self.extent + 0.5).clamp(0., 1.) * self.steps as f32;
            let i = u as usize;
            (i, (i + 1).min(self.steps), u - i as f32)
        };
        let (i, ii, u) = axis(x);
        let (j, jj, v) = axis(z);
        let row = |y| {
            let start: usize = y * (self.steps + 1);
            (1. - u) * self.exposure[start + i] + u * self.exposure[start + ii]
        };
        (1. - v) * row(j) + v * row(jj)
    }

    /// Fraction of exposed mineral sand at the dry ground sample. The
    /// same irregular strandline controls soil colour and grass recruitment.
    pub fn sand(&self, p: [f32; 2], height_above_datum: f32, patch: f32) -> f32 {
        if self.exposure.is_empty() || !(-1.3..=1.1).contains(&height_above_datum) {
            return 0.;
        }
        let top = 0.74 + 0.44 * (patch - 0.5);
        let band =
            smooth(-1.30, -0.28, height_above_datum) * (1. - smooth(0.22, top, height_above_datum));
        self.exposure(p) * band
    }

    /// Dry linear pigment. The host can add moving wetness, foam and
    /// glints independently without regenerating the exposed sand field.
    pub fn pigment(&self, p: [f32; 2], height_above_datum: f32, site: Site) -> [f32; 3] {
        let soil = site.soil();
        let sand = self.sand(p, height_above_datum, site.patch);
        if sand == 0. {
            return soil;
        }
        // Shell-rich sand on an exposed shelf, darker fine minerals on
        // the low strand. A dry ridge survives above the strandline.
        let silt = smooth(-0.14, 0.42, height_above_datum);
        let mineral = mix([0.64, 0.48, 0.26], [0.97, 0.82, 0.53], silt);
        let warm = 0.82 + 0.24 * site.patch - 0.08 * site.moisture;
        mix(soil, mineral.map(|v| v * warm), sand)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidal_tails_grade_outward_and_preserve_both_ends_of_the_shelf() {
        for seed in [0, 5, 422, u32::MAX] {
            let apron = TidalApron::new(seed);
            let mut min = 3_f32;
            let mut max = 0_f32;
            for angle in 0..72 {
                let (x, y) = (angle as f32 * std::f32::consts::TAU / 72.).sin_cos();
                let mut last = f32::NEG_INFINITY;
                for step in 0..=168 {
                    let r = step as f32 * 0.05;
                    let sample = |wet| apron.clearance([x * r, y * r], r, 2., wet);
                    let d = sample(1.);
                    assert_eq!(sample(0.), r - 2.);
                    assert!(d > last, "reversed at {r} along {x},{y}");
                    assert!((sample(0.5) - (d + r - 2.) * 0.5).abs() < 1e-5);
                    if !(2. ..7.8).contains(&r) {
                        assert_eq!(d, r - 2.);
                    }
                    if step == 80 {
                        min = min.min(d);
                        max = max.max(d);
                    }
                    last = d;
                }
            }
            assert!(min < 1.1 && max > 2.5);
        }
    }

    #[test]
    fn individual_foundations_have_scoured_sides_and_distinct_shells() {
        let common = TidalApron::new(382);
        let mut contours = Vec::new();
        for key in [0, 17, 45, 1221, u32::MAX] {
            let apron = common.around_foundation(key);
            let mut contour = Vec::new();
            for angle in 0..72 {
                let (x, y) = (angle as f32 * std::f32::consts::TAU / 72.).sin_cos();
                let mut last = f32::NEG_INFINITY;
                let mut waterline = None;
                for step in 0..=168 {
                    let r = step as f32 * 0.05;
                    let rim = r - 2.;
                    let d = apron.clearance([x * r, y * r], r, 2., 1.);
                    assert!(d > last);
                    assert!(d >= rim - 1.35 - 1e-5);
                    if !(2. ..7.8).contains(&r) {
                        assert_eq!(d, rim);
                    }
                    if d >= 0.48 / 0.42 && waterline.is_none() {
                        waterline = Some(r);
                    }
                    last = d;
                }
                contour.push(waterline.unwrap());
            }
            let min = contour.iter().copied().fold(f32::INFINITY, f32::min);
            let max = contour.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            assert!(max - min > 0.75, "{key}: {min}..{max}");
            contours.push(contour);
        }
        assert!(contours.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn the_intertidal_shelf_recedes_without_reversing_the_seaward_grade() {
        // A fold would cut an isolated strip of dry land across the swash
        // zone. Deep water and the upper bank retain the surveyed profile.
        let mut previous = foreshore(-0.5);
        for i in -499..=500 {
            let signal = i as f32 * 0.001;
            let graded = foreshore(signal);
            assert!(
                graded > previous && graded <= signal,
                "{signal} -> {graded}"
            );
            if !(-0.14..0.245).contains(&signal) {
                assert_eq!(graded, signal);
            }
            previous = graded;
        }
        assert!(foreshore(0.08) < 0. && foreshore(0.12) > 0.);
    }

    #[test]
    fn only_marine_sand_crosses_the_shoreline_and_halo() {
        let site = Site {
            wear: 0.,
            elevation: 0.25,
            moisture: 0.4,
            patch: 0.8,
        };
        let inland = Coast::survey(40., |_| 0.);
        assert_eq!(inland.pigment([0.; 2], 0., site), site.soil());
        // The source starts beyond the tile cut on the other side.
        let shelf = |x: f32, z: f32| if x >= 22.5 && z > -9. { 1. } else { 0. };
        let west = Coast::survey(40., |[x, z]| shelf(x, z));
        let east = Coast::survey(40., |[x, z]| shelf(x + 40., z));
        assert!(west.exposure([20., 0.]) > 0.95);
        assert_eq!(west.exposure([10., 0.]), 0.);
        assert_ne!(west.pigment([20., 0.], 0.1, site), site.soil());
        for h in [-2., 1.2] {
            assert_eq!(west.pigment([20., 0.], h, site), site.soil());
        }
        for i in 0..=80 {
            let z = i as f32 * 0.5 - 20.;
            assert_eq!(
                west.pigment([20., z], 0.14, site),
                east.pigment([-20., z], 0.14, site)
            );
        }
    }
}
