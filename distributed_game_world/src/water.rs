//! Regional drainage and open-water exposure, independent of tile layout.

#[derive(Clone, Copy)]
pub struct WaterSample {
    pub depth: f32,
    pub sea: f32,
    pub flow: f32,
}

/// Supply a continuous unit noise field sampled at this site, keyed by
/// (channel, wavelength in metres). Depth is signed, in metres. The other
/// channels describe sea exposure and river current on a unit scale.
pub fn sample(n: impl Fn(u32, i32) -> f32) -> WaterSample {
    survey(n).water
}

/// Regional drainage and the signed cut used to shape a sandy coast.
/// Keep channel membership independent of the tide and coastal sediment.
#[derive(Clone, Copy)]
pub struct Survey {
    pub water: WaterSample,
    pub foreshore_depth: f32,
}

/// Signed channel centreline. Its zero contour follows the river bed,
/// so its local gradient supplies a cross-channel direction even at the
/// bottom of the channel where the unsigned flow mask is flat.
pub fn channel_signal(n: impl Fn(u32, i32) -> f32) -> f32 {
    0.68 * n(204, 64) + 0.25 * n(205, 32) + 0.07 * n(206, 8) - 0.5
}

/// Sample both signals in one evaluation of the noise fields. Use
/// `water.depth` to connect rivers and coves before grading the foreshore.
pub fn survey(n: impl Fn(u32, i32) -> f32) -> Survey {
    // A continental-scale water table, broken up by shoals and coastal inlets.
    let continental = 0.72 * n(234, 256) + 0.20 * n(235, 64) + 0.08 * n(236, 16);
    let sea = (0.34 - continental) * 3.0;
    // The narrow contour of this drainage field snakes across room boundaries.
    // Finer features split and reconnect the channel at its shallower edges.
    let river = (0.038 - channel_signal(&n).abs()) * 4.8;
    // Water retained in smaller closed basins between the larger waterways.
    let basin = (0.31 - (0.72 * n(207, 16) + 0.28 * n(208, 8))) * 1.7;
    Survey {
        water: WaterSample {
            depth: sea.max(river).max(basin),
            sea: (sea * 4.0).clamp(0.0, 1.0),
            flow: (river * 5.0).clamp(0.0, 1.0),
        },
        foreshore_depth: coast::foreshore(sea).max(river).max(basin),
    }
}

#[cfg(feature = "presentation")]
pub mod boats;
#[cfg(feature = "presentation")]
pub mod breaker;
pub mod coast;
pub mod hydraulics;
#[cfg(feature = "presentation")]
pub mod ice;
#[cfg(feature = "presentation")]
pub mod interaction;
#[cfg(feature = "presentation")]
pub mod optics;
pub mod shore;
#[cfg(feature = "presentation")]
pub mod spectral;
pub mod spring;

/// A level water table and the heightfield incised underneath it. The survey
/// field is a signed shoreline coordinate. A zero crossing is always the
/// waterline, irrespective of the scale or depth of the basin.
#[derive(Clone, Copy, Debug)]
pub struct Basin {
    /// Distance between the plain and the free surface, in metres.
    pub bank: f32,
    /// Maximum depth below the free surface.
    pub depth: f32,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Basin {
    pub fn level(self) -> f32 {
        -self.bank
    }

    pub fn minimum(self) -> f32 {
        -(self.bank + self.depth)
    }

    /// Metres removed from the terrain at a site. The shoulders and bed
    /// flatten gradually. A common derivative at zero avoids a ledge at the shore.
    pub fn incision(self, signal: f32) -> f32 {
        if signal < 0. {
            self.bank * 2. * smooth(0.5 + 1.65 * signal / self.bank)
        } else {
            self.bank + self.depth * (2. * smooth(0.5 + 1.65 * signal / self.depth) - 1.)
        }
    }

    /// Height of the playable bed. Clearance is measured outwards from
    /// support footprints, ledges, and the lips of terrain holes.
    pub fn carve(self, ground: f32, signal: f32, clearance: f32) -> f32 {
        let drop = self.incision(signal).min(0.42 * clearance.max(0.));
        ground - drop
    }

    /// Signed depth above a measured bed, also useful for the wet-sand band.
    pub fn depth_above(self, bed: f32) -> f32 {
        self.level() - bed
    }
}

/// Maximum rise along either axis of a triangulated drainage field. A
/// diagonal in the steepest plane has grade at most sqrt(2) times this.
#[derive(Clone, Copy, Debug)]
pub struct BankGrade {
    pub rise: f32,
}

impl BankGrade {
    /// Samples required beyond a patch to make it independent of chunking.
    /// Beyond this distance even the highest point cannot reach the lowest.
    pub fn halo(self, elevation_span: f32) -> usize {
        (elevation_span / self.rise).ceil() as usize
    }

    /// Bound steep steps to either side of a watercourse. The low and high
    /// envelopes are the minimum and maximum possible grades propagated from
    /// each point in the grid. Their separable Manhattan distance transform
    /// requires four linear sweeps regardless of the slope or the tile size.
    /// Projecting natural grade (zero) into that interval preserves the exact
    /// original where walkable and keeps level foundations at zero. Missing
    /// samples do not seed the sweeps and stay missing.
    pub fn smooth(self, heights: &mut [f32], width: usize, supported: impl Fn(usize) -> bool) {
        assert!(width > 0 && heights.len().is_multiple_of(width) && self.rise > 0.);
        let mut envelope: Vec<[f32; 3]> = heights
            .iter()
            .enumerate()
            .map(|(i, &h)| {
                if h.is_finite() {
                    // A raised foundation is also a lower bound. Its influence
                    // falls away at precisely the same maximum grade.
                    [-h, h, if h > 0. && supported(i) { h } else { 0. }]
                } else {
                    [f32::NEG_INFINITY; 3]
                }
            })
            .collect();
        let propagate = |dst: &mut [f32; 3], src: [f32; 3]| {
            for (out, value) in dst.iter_mut().zip(src) {
                *out = out.max(value - self.rise);
            }
        };
        for row in envelope.chunks_exact_mut(width) {
            for x in 1..width {
                let from = row[x - 1];
                propagate(&mut row[x], from);
            }
            for x in (0..width - 1).rev() {
                let from = row[x + 1];
                propagate(&mut row[x], from);
            }
        }
        if envelope.is_empty() {
            return;
        }
        for i in width..envelope.len() {
            let from = envelope[i - width];
            propagate(&mut envelope[i], from);
        }
        for i in (0..envelope.len() - width).rev() {
            let from = envelope[i + width];
            propagate(&mut envelope[i], from);
        }
        for (h, [neg_low, high, support]) in heights.iter_mut().zip(envelope) {
            if h.is_finite() {
                *h = support.clamp(-neg_low, high);
            }
        }
    }
}

/// A shared inlet joins two wet approaches. Distances along the passage are
/// relative to the shared boundary, so generating either tile first is safe.
#[derive(Clone, Copy, Debug)]
pub struct Inlet {
    pub half_width: f32,
    pub reach: f32,
    pub strength: f32,
}
impl Inlet {
    /// Horizontal distance from the centre of the channel to a point
    /// or to the edge of a reserved foundation around that point.
    pub fn setback(self, distance: f32, across: f32, radius: f32) -> f32 {
        let end = (distance.abs() - self.reach).max(0.);
        (end * end + across * across).sqrt() - radius
    }

    /// Blend into the natural watercourse after crossing the threshold.
    pub fn survey(self, distance: f32, across: f32) -> f32 {
        let width = self.half_width;
        let side = across.abs() / width;
        let end = (distance.abs() - self.reach).max(0.) / (width * 1.4);
        self.strength * (1. - (side * side + end * end).sqrt())
    }
}

#[cfg(test)]
mod basin_tests {
    use super::*;

    #[test]
    fn banks_have_a_bounded_grade_without_raising_the_plain_or_filling_holes() {
        let grade = BankGrade { rise: 0.3 };
        let mut rows = [
            1.8,
            0.1,
            -1.2,
            0.,
            0.4,
            0.15,
            -0.1,
            -0.32,
            -0.5,
            0.,
            0.,
            f32::NEG_INFINITY,
        ];
        grade.smooth(&mut rows, 4, |_| false);
        assert_eq!(rows[3], 0.);
        assert_eq!(rows[11], f32::NEG_INFINITY);
        for (i, &h) in rows.iter().enumerate() {
            for next in [i + 1, i + 4] {
                if next >= rows.len() || (next == i + 1 && next % 4 == 0) || !rows[next].is_finite()
                {
                    continue;
                }
                assert!((h - rows[next]).abs() <= 0.30001);
            }
        }
        let mut gradual = [0., -0.18, -0.42, -0.52, 0.18, 0., -0.23, -0.44];
        let original = gradual;
        grade.smooth(&mut gradual, 4, |_| false);
        assert_eq!(gradual, original);
        let mut raised = [0.9, 0.9, 0., 0., 0., -0.7];
        grade.smooth(&mut raised, 6, |i| i < 2);
        assert_eq!(raised[1], 0.9);
        assert!(raised
            .windows(2)
            .all(|pair| (pair[1] - pair[0]).abs() <= 0.30001));
    }

    #[test]
    fn the_bed_is_bounded_and_intersects_the_level_at_zero() {
        let basin = Basin {
            bank: 0.48,
            depth: 0.72,
        };
        let mut before = 0.;
        for i in -500..=500 {
            let s = i as f32 * 0.002;
            let bed = basin.carve(0., s, f32::INFINITY);
            assert!((basin.minimum()..=0.).contains(&bed));
            assert!(bed <= before && before - bed <= 0.0101);
            assert_eq!(basin.depth_above(bed).total_cmp(&0.), s.total_cmp(&0.));
            assert_eq!(basin.carve(0., s, 0.), 0.);
            before = bed;
        }
        assert_eq!(before, basin.minimum());
    }
}
