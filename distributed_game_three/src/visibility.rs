//! Visibility and residency operate on rendered geometry. Neither requires an
//! entity subscription or a live copy of the authoritative room.
//!
//! Build a [`Hierarchy`] once per static mesh, with conservative [`Bounds`]
//! including deformation. Reuse it as long as the mesh lives. [`GridMeshlet`]
//! supplies two watertight index lists for terrain. Keep the coarse vertices
//! resident and submit requests for the extra vertices to [`PageTable`].

mod forecast;
mod grid;
mod pages;

pub use forecast::Forecast;
pub use grid::GridMeshlet;
pub use pages::{PageRequest, PageTable, UploadStats};

use std::ops::Range;

/// An axis-aligned box in any consistent coordinate system. The caller must
/// include all displacement, including wind and vertex shader animation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    /// Least coordinate on each axis.
    pub min: [f64; 3],
    /// Greatest coordinate on each axis.
    pub max: [f64; 3],
}

impl Bounds {
    /// Smallest box enclosing both inputs.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|i| self.min[i].min(other.min[i])),
            max: std::array::from_fn(|i| self.max[i].max(other.max[i])),
        }
    }

    /// Dot the closest corner with the camera's forward direction. This is
    /// the denominator for perspective projection, including off-axis boxes.
    #[must_use]
    pub fn near_depth(self, eye: [f64; 3], forward: [f64; 3]) -> f64 {
        let mut depth = 0.;
        for i in 0..3 {
            let at = if forward[i] < 0. {
                self.max[i]
            } else {
                self.min[i]
            };
            depth += (at - eye[i]) * forward[i];
        }
        depth
    }

    /// Project a world-space geometric error in pixels using the nearest
    /// depth. A straddling box gets the finest available detail.
    #[must_use]
    pub fn projected_error(
        self,
        eye: [f64; 3],
        forward: [f64; 3],
        focal_pixels: f64,
        error: f64,
    ) -> f64 {
        if error <= 0. {
            return 0.;
        }
        let depth = self.near_depth(eye, forward);
        if depth <= 0. {
            return f64::MAX;
        }
        error * focal_pixels / depth
    }
}

/// Choose the coarsest level within a pixel error budget. Level zero is
/// the original surface. Supply projected errors relative to that surface
/// for levels 1..=N in increasing order. Retain the previous choice between
/// 85% and 100% of the threshold to avoid oscillation while moving.
///
/// When no valid budget or error is available, use the original surface.
#[must_use]
pub fn screen_lod(previous: usize, errors: &[f64], threshold: f64) -> usize {
    if !threshold.is_finite() || threshold <= 0. || errors.iter().any(|&e| !e.is_finite() || e < 0.)
    {
        return 0;
    }
    let mut level = previous.min(errors.len());
    while level > 0 && errors[level - 1] > threshold {
        level -= 1;
    }
    while level < errors.len() && errors[level] < 0.85 * threshold {
        level += 1;
    }
    level
}

// A compact binary tree over consecutive leaf ranges. Both children of each
// branch are adjacent. A short tail of leaves fits in one linear scan.
const LINEAR: usize = 6;

#[derive(Debug)]
struct Branch {
    bounds: Bounds,
    leaves: Range<usize>,
    children: Option<usize>,
}

/// A static hierarchy that retains the original draw order. Put spatially
/// nearby meshlets together before building it, e.g. tiles in Morton order
/// or strips in row order. Rejection of a branch skips the entire range.
#[derive(Debug, Default)]
pub struct Hierarchy {
    branches: Vec<Branch>,
    leaves: Vec<Bounds>,
}

impl Hierarchy {
    /// Own the given boxes, whose indices identify the source meshlets.
    #[must_use]
    pub fn new(leaves: Vec<Bounds>) -> Self {
        let mut tree = Self {
            branches: Vec::with_capacity(4 * leaves.len() / LINEAR + 1),
            leaves,
        };
        if let Some(&first) = tree.leaves.first() {
            tree.branches.push(Branch {
                bounds: first,
                leaves: 0..tree.leaves.len(),
                children: None,
            });
            tree.partition(0);
        }
        tree
    }

    fn partition(&mut self, id: usize) -> Bounds {
        let range = self.branches[id].leaves.clone();
        let bounds = if range.len() <= LINEAR {
            let mut bounds = self.leaves[range.start];
            for i in range.skip(1) {
                bounds = bounds.union(self.leaves[i]);
            }
            bounds
        } else {
            let at = self.branches.len();
            self.branches[id].children = Some(at);
            let mid = range.start + range.len() / 2;
            for leaves in [range.start..mid, mid..range.end] {
                self.branches.push(Branch {
                    bounds: self.leaves[leaves.start],
                    leaves,
                    children: None,
                });
            }
            self.partition(at).union(self.partition(at + 1))
        };
        self.branches[id].bounds = bounds;
        bounds
    }

    /// Box enclosing all leaves, or none for an empty source.
    #[must_use]
    pub fn bounds(&self) -> Option<Bounds> {
        self.branches.first().map(|b| b.bounds)
    }

    /// Visit every visible leaf in source order. The predicate must be
    /// conservative: rejecting a box must also reject every box inside it.
    pub fn visit(&self, visible: impl Fn(Bounds) -> bool, mut emit: impl FnMut(usize, Bounds)) {
        if !self.branches.is_empty() {
            self.visit_node(0, &visible, &mut emit);
        }
    }

    fn visit_node(
        &self,
        id: usize,
        visible: &impl Fn(Bounds) -> bool,
        emit: &mut impl FnMut(usize, Bounds),
    ) {
        let branch = &self.branches[id];
        if !visible(branch.bounds) {
            return;
        }
        if let Some(left) = branch.children {
            self.visit_node(left, visible, emit);
            self.visit_node(left + 1, visible, emit);
        } else {
            for i in branch.leaves.clone() {
                let bounds = self.leaves[i];
                if visible(bounds) {
                    emit(i, bounds);
                }
            }
        }
    }

    /// Smallest contiguous draw range including every visible leaf. A mesh
    /// with one index buffer can skip both ends without changing draw order.
    #[must_use]
    pub fn span(&self, visible: impl Fn(Bounds) -> bool) -> Range<usize> {
        // Nearby strips often touch both ends. Preserve the two-test
        // fast path without descending either side of the hierarchy.
        let Some(&head) = self.leaves.first() else {
            return 0..0;
        };
        let first = if visible(head) {
            0
        } else if let Some(first) = self.edge(0, &visible, false) {
            first
        } else {
            return 0..0;
        };
        let last = self.leaves.len() - 1;
        if first == last || visible(self.leaves[last]) {
            first..self.leaves.len()
        } else {
            first..self.edge(0, &visible, true).unwrap_or(first) + 1
        }
    }

    /// Whether any leaf intersects the query.
    #[must_use]
    pub fn intersects(&self, visible: impl Fn(Bounds) -> bool) -> bool {
        self.edge(0, &visible, false).is_some()
    }

    fn edge(&self, id: usize, visible: &impl Fn(Bounds) -> bool, last: bool) -> Option<usize> {
        let branch = self.branches.get(id)?;
        if !visible(branch.bounds) {
            return None;
        }
        if let Some(left) = branch.children {
            let side = usize::from(last);
            self.edge(left + side, visible, last)
                .or_else(|| self.edge(left + 1 - side, visible, last))
        } else {
            let mut leaves = branch.leaves.clone();
            let hit = |i: &usize| visible(self.leaves[*i]);
            if last {
                leaves.rfind(hit)
            } else {
                leaves.find(hit)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> Bounds {
        let at = [x, y, 0.];
        Bounds { min: at, max: at }
    }

    #[test]
    fn screen_error_holds_near_a_threshold_and_handles_a_change_of_scale() {
        let mut level = 0;
        for (pair, expected) in [
            ([1.8, 12.], 0),
            ([1.5, 10.], 1),
            ([1.98, 13.], 1),
            ([0.2, 1.6], 2),
            ([0.25, 1.99], 2),
            ([3., 24.], 0),
        ] {
            level = screen_lod(level, &pair, 2.);
            assert_eq!(level, expected);
        }
        assert_eq!(screen_lod(1, &[f64::NAN], 2.), 0);
        assert_eq!(screen_lod(2, &[], 2.), 0);
    }

    #[test]
    fn hierarchy_preserves_indices_and_matches_scanning_even_with_empty_or_partial_branches() {
        for n in [0, 1, LINEAR, LINEAR + 1, 57, 193] {
            let leaves: Vec<_> = (0..n)
                .map(|i| point((i % 19) as f64, ((i * 31) % 73) as f64))
                .collect();
            let tree = Hierarchy::new(leaves.clone());
            for x in -10..30 {
                let hit = |b: Bounds| {
                    b.min[0] <= f64::from(x + 3) && b.max[0] >= f64::from(x) && b.max[1] > 13.
                };
                let scan: Vec<_> = leaves
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| hit(**b))
                    .collect();
                let mut hits = vec![];
                tree.visit(hit, |i, b| {
                    assert_eq!(leaves[i], b);
                    hits.push(i);
                });
                assert_eq!(hits, scan.iter().map(|(i, _)| *i).collect::<Vec<_>>());
                assert_eq!(tree.intersects(hit), !scan.is_empty());
                assert_eq!(
                    tree.span(hit),
                    match (hits.first(), hits.last()) {
                        (Some(&start), Some(&last)) => start..last + 1,
                        _ => 0..0,
                    }
                );
            }
        }
    }

    #[test]
    fn hierarchy_skips_entire_offscreen_regions() {
        let leaves = (0..1024).map(|i| point(i as f64, 0.)).collect();
        let tree = Hierarchy::new(leaves);
        let tested = std::cell::Cell::new(0);
        let mut hits = vec![];
        tree.visit(
            |bounds| {
                tested.set(tested.get() + 1);
                bounds.min[0] < 5.
            },
            |i, _| hits.push(i),
        );
        assert_eq!(hits, [0, 1, 2, 3, 4]);
        assert!(tested.get() < 32);
    }

    #[test]
    fn projected_error_tracks_camera_depth_and_resolution_even_off_axis() {
        let bounds = point(4., 200.).union(point(8., 201.));
        assert_eq!(
            bounds.projected_error([0.; 3], [1., 0., 0.], 400., 0.5),
            50.
        );
        assert_eq!(
            bounds.projected_error([12., 0., 0.], [-1., 0., 0.], 800., 0.5),
            100.
        );
        assert_eq!(
            bounds.projected_error([5., 0., 0.], [-1., 0., 0.], 800., 0.5),
            f64::MAX
        );
        assert_eq!(
            bounds.projected_error([5., 0., 0.], [-1., 0., 0.], 800., 0.),
            0.
        );
    }
}
