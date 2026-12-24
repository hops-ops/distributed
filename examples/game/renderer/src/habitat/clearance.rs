//! Horizontal masks shared with the finished settlement and cultivation survey.
//! Footings and fields need conservative clearance on the meadow lattice.
//! Paving uses that lattice only to reject surveyed points. Exact roots
//! and the material shoulder share the pavement tile mask in WebGPU.
use super::fields::FieldPlan;
use crate::{architecture::SettlementPlan, wall_layout::wall_pieces};
use game_sim::{
    arena::HALF,
    mobpit::{living::Sites, PitRoomLayout},
};

const PAVING_TILE: f32 = 0.5;
const SIDE: usize = (2. * HALF / PAVING_TILE) as usize;
const MARGIN: f32 = 0.36;
const FEATHER: f32 = 0.48;
const REACH: f32 = MARGIN + FEATHER;
// A circular footing or a field need not align to the paving grid.
// Reserve at least one sample diagonal so every contributing corner
// is bare for a root inside the footprint.
const EXTRA: f32 = PAVING_TILE * std::f32::consts::SQRT_2 - MARGIN;

fn feather(distance: f32) -> f32 {
    let t = ((distance - MARGIN) / FEATHER).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy)]
enum Footprint {
    Circle { center: [f32; 2], radius: f32 },
    Rect { min: [f32; 2], max: [f32; 2] },
}

impl Footprint {
    fn rect(center: [f32; 2], half: [f32; 2]) -> Self {
        Self::Rect {
            min: [center[0] - half[0], center[1] - half[1]],
            max: [center[0] + half[0], center[1] + half[1]],
        }
    }

    fn distance(self, p: [f32; 2]) -> f32 {
        match self {
            Self::Circle { center, radius } => (p[0] - center[0]).hypot(p[1] - center[1]) - radius,
            Self::Rect { min, max } => {
                let dx = (min[0] - p[0]).max(p[0] - max[0]).max(0.);
                let dz = (min[1] - p[1]).max(p[1] - max[1]).max(0.);
                dx.hypot(dz)
            }
        }
    }
}

/// Copy the paving grid once to reject occupied meadow survey points.
/// The GPU mask later tests individual roots inside the same squares.
struct Paving {
    tiles: Vec<bool>,
}

impl Paving {
    fn new(covers: impl Fn([f32; 2]) -> bool) -> Self {
        Self {
            tiles: (0..SIDE * SIDE)
                .map(|tile| {
                    covers([
                        -HALF + PAVING_TILE * (tile % SIDE) as f32 + PAVING_TILE * 0.5,
                        -HALF + PAVING_TILE * (tile / SIDE) as f32 + PAVING_TILE * 0.5,
                    ])
                })
                .collect(),
        }
    }

    fn covers(&self, p: [f32; 2]) -> bool {
        if p.into_iter().any(|v| !(-HALF..HALF).contains(&v)) {
            return false;
        }
        let [x, y] = p.map(|v| ((v + HALF) / PAVING_TILE) as usize);
        self.tiles[y * SIDE + x]
    }
}

pub(super) struct Clearings<'a> {
    paving: Paving,
    footprints: Vec<Footprint>,
    fields: &'a FieldPlan,
}

impl<'a> Clearings<'a> {
    pub(super) fn new(
        layout: &'a PitRoomLayout,
        settlement: &'a SettlementPlan,
        sites: &'a Sites,
        fields: &'a FieldPlan,
    ) -> Self {
        // Every settlement recipe, including a promoted authored house,
        // fits within its authoritative site. This footprint also contains
        // the buttress roots and the plinths below monuments and hearths.
        let mut footprints: Vec<_> = layout
            .obstacles
            .iter()
            .map(|o| Footprint::Circle {
                center: [o.x, o.y],
                radius: o.r,
            })
            .collect();

        // The constructed ramps and platforms are paved over their full
        // rectangles, including the far bank of a crossing.
        footprints.extend(layout.ramps.iter().map(|p| Footprint::Rect {
            min: [p.x0, p.y0],
            max: [p.x1, p.y1],
        }));
        footprints.extend(layout.platforms.iter().map(|p| Footprint::Rect {
            min: [p.x0, p.y0],
            max: [p.x1, p.y1],
        }));
        footprints.extend(wall_pieces(layout.open).into_iter().map(|wall| {
            Footprint::rect(
                [wall.x as f32, wall.y as f32],
                [wall.width as f32 * 0.5, wall.depth as f32 * 0.5],
            )
        }));

        if let Some(garden) = sites.garden {
            // The working pad includes its borders and cultivated samples.
            footprints.push(Footprint::rect(
                garden.center,
                if garden.east_west {
                    [2.6, 1.8]
                } else {
                    [1.8, 2.6]
                },
            ));
        }

        // The smithy's radial masonry foundation extends beyond its smaller
        // physics cylinder. The living tree has a similarly wider root base.
        for (center, radius) in [(sites.smithy, 1.22), (sites.tree, 0.49)] {
            if let Some(center) = center {
                footprints.push(Footprint::Circle { center, radius });
            }
        }
        footprints.extend(
            sites
                .ledge()
                .map(|(center, radius, _)| Footprint::Circle { center, radius }),
        );

        Self {
            paving: Paving::new(|p| settlement.roads.covers(p)),
            footprints,
            fields,
        }
    }

    pub(super) fn cover(&self, p: [f32; 2]) -> f32 {
        if self.paving.covers(p) {
            return 0.;
        }
        let mut distance = REACH;
        for footprint in &self.footprints {
            distance = distance.min(footprint.distance(p) - EXTRA);
            if distance <= MARGIN {
                return 0.;
            }
        }

        // The field owns its private parcel rectangles. Its margin query
        // is monotone, so locate the edge only if it is in feather range.
        if self.fields.contains(p, MARGIN + EXTRA) {
            return 0.;
        }
        if self.fields.contains(p, distance + EXTRA) {
            let (mut lo, mut hi) = (MARGIN, distance);
            for _ in 0..5 {
                let mid = (lo + hi) * 0.5;
                if self.fields.contains(p, mid + EXTRA) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            distance = lo;
        }
        feather(distance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paving_clears_only_occupied_survey_points() {
        let paving = Paving::new(|[x, z]| (0. ..0.5).contains(&x) && (0. ..0.5).contains(&z));
        assert!(paving.covers([0.25, 0.25]));
        assert!(paving.covers([0., 0.]));
        assert!(!paving.covers([0.5, 0.25]));
        assert!(!paving.covers([-0.02, 0.25]));
        assert!(!paving.covers([HALF, 0.25]));
    }

    #[test]
    fn footing_shapes_preserve_the_land_around_their_edges() {
        let disk = Footprint::Circle {
            center: [2., 2.],
            radius: 1.,
        };
        assert_eq!(feather(disk.distance([3.2, 2.])), 0.);
        assert_eq!(feather(disk.distance([4., 2.])), 1.);
        let pad = Footprint::rect([2., 2.], [2., 1.]);
        assert_eq!(feather(pad.distance([4.2, 2.])), 0.);
        assert_eq!(feather(pad.distance([2., 4.])), 1.);
    }
}
