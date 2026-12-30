//! Bounded forward lighting. A frame owns a compact set of visible lights.
//! The GPU builds a list per screen tile and depth slice, plus one list per
//! tile for media between the eye and the first surface. Every fragment
//! selects its own depth, including fragments of translucent geometry.
//!
//! Build a [`Frame`] after positioning the camera. [`Frame::candidates`] is
//! the CPU counterpart of the fragment lookup. [`Mode::Exhaustive`] uses the
//! same visible lights without pruning, suitable for evaluating a new shader.
//! Individual bins that overflow always take this exhaustive path.

mod projection;
use projection::{Box3, Projection};
use std::cmp::Ordering;

/// GPU storage and CPU staging are bounded even with a very large source scene.
pub const MAX_LIGHTS: usize = 4096;
/// Maximum indices per cell. Additional lights trigger the full-list path.
pub const CELL_CAPACITY: usize = 512;
/// Number of screen tiles in X and Y and bins in positive eye depth.
/// A further plane with the same tile resolution is reserved for air.
pub const GRID: [usize; 3] = [20, 12, 15];
/// Width of a depth slice in metres. The last slice extends to infinity.
pub const DEPTH_STEP: f32 = 8.;

const TILES: usize = GRID[0] * GRID[1];
const CELLS: usize = TILES * (GRID[2] + 1);
// One count word, then two 12-bit indices with four culling bits each.
const CELL_WORDS: usize = 1 + CELL_CAPACITY.div_ceil(2);
const _: () = assert!(MAX_LIGHTS <= 1 << 12);
/// Bytes for the view-projection matrix and the light count, stride, cap and direct flag.
pub const HEADER_BYTES: usize = 80;
/// Bytes per selected light including its projected tile and slice bounds.
pub const LIGHT_BYTES: usize = 80;
/// Storage used by a single grid on the device, including the overflow counts.
pub const STORAGE_BYTES: usize = HEADER_BYTES + MAX_LIGHTS * LIGHT_BYTES + CELLS * CELL_WORDS * 4;

/// Selection for the current view. Lights in each list keep source order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u32)]
pub enum Mode {
    /// Select by tile and depth. Tiny sets go directly to the fragment.
    #[default]
    Clustered,
    /// Bypass the grid and let the shader check every visible light.
    Exhaustive,
    /// A one-entry bin to exercise exhaustive fallback in tests and captures.
    ForceOverflow,
}

/// Emitter orientation and shape. Directions point from the lamp into the scene.
#[derive(Clone, Copy, Debug, Default)]
pub enum Shape {
    /// Omnidirectional, with a small core radius to avoid a singularity.
    #[default]
    Point,
    /// Smooth spotlight with inner and outer half angles expressed as cosines.
    Spot {
        /// Unit direction.
        direction: [f32; 3],
        /// Inner cone cosine, greater than the outer cosine.
        inner: f32,
        /// Outer cone cosine.
        outer: f32,
    },
    /// One-sided source, e.g. an illuminated window.
    Rectangle {
        /// Outward unit normal.
        normal: [f32; 3],
        /// Half width and height in metres.
        half: [f32; 2],
    },
}

/// A finite light in the same coordinate system as the rendered meshes.
#[derive(Clone, Copy, Debug)]
pub struct LocalLight {
    /// Scene position, in metres.
    pub position: [f32; 3],
    /// Maximum reach of direct **and reflected** light, in metres.
    pub range: f32,
    /// Maximum perpendicular reach in participating media, up to `range`.
    /// Zero omits this source from the air pass.
    pub air_range: f32,
    /// Linear RGB power.
    pub power: [f32; 3],
    /// A light applies when at least one bit matches the receiver.
    pub layers: u32,
    /// Angular distribution.
    pub shape: Shape,
    /// Application parameters passed through to the shader as `light.custom`.
    pub custom: [f32; 2],
}

impl LocalLight {
    /// An omnidirectional emitter on all layers, with no glow in air.
    #[must_use]
    pub const fn point(position: [f32; 3], range: f32, power: [f32; 3]) -> Self {
        Self {
            position,
            range,
            air_range: 0.,
            power,
            layers: u32::MAX,
            shape: Shape::Point,
            custom: [0.; 2],
        }
    }

    fn valid(self) -> bool {
        let axis = |v: [f32; 3]| (v.into_iter().map(|c| c * c).sum::<f32>() - 1.).abs() <= 1.0e-3;
        let shape = match self.shape {
            Shape::Point => true,
            Shape::Spot {
                direction,
                inner,
                outer,
            } => axis(direction) && outer >= -1. && inner <= 1. && outer < inner,
            Shape::Rectangle { normal, half } => {
                axis(normal) && half.iter().all(|v| v.is_finite() && *v > 0.)
            }
        };
        shape
            && self.position.into_iter().all(f32::is_finite)
            && self.range.is_finite()
            && self.range > 0.
            && (0.0..=self.range).contains(&self.air_range)
            && self.layers != 0
            && self.power.iter().all(|p| p.is_finite() && *p >= 0.)
            && self.power.iter().any(|p| *p > 0.)
            && self.custom.into_iter().all(f32::is_finite)
    }
}

#[derive(Clone, Copy, Debug)]
struct Visible {
    light: LocalLight,
    surface: Box3,
    air: Box3,
    score: f32,
}

impl Visible {
    fn project(&mut self, view: &Projection) {
        let center = view.center(self.light.position);
        self.surface = view.bounds(center, self.light.range).unwrap_or(Box3::EMPTY);
        debug_assert_ne!(self.surface, Box3::EMPTY);
        if self.light.air_range > 0. {
            self.air = view
                .bounds(center, self.light.air_range)
                .unwrap_or(Box3::EMPTY);
        }
    }

    fn pack(&self, data: &mut Vec<u8>) {
        let lamp = self.light;
        let (axis, shape, size) = match lamp.shape {
            Shape::Point => ([0.; 3], 0_u32, [0.; 2]),
            Shape::Spot {
                direction,
                inner,
                outer,
            } => (direction, 1, [inner, outer]),
            Shape::Rectangle { normal, half } => (normal, 2, half),
        };
        // Append all five WGSL vectors at once, including integer fields.
        let [x, y, z] = lamp.position.map(f32::to_le_bytes);
        let [r, g, b] = lamp.power.map(f32::to_le_bytes);
        let [dx, dy, dz] = axis.map(f32::to_le_bytes);
        let [shape0, shape1] = size.map(f32::to_le_bytes);
        let [u, v] = lamp.custom.map(f32::to_le_bytes);
        let [x0, y0, z0, _, x1, y1, z1, _] = self.surface.words();
        let [left, bottom, _, _, right, top, _, _] = self.air.words();
        let words = [
            [x, y, z, lamp.range.to_le_bytes()],
            [r, g, b, lamp.layers.to_le_bytes()],
            [dx, dy, dz, shape.to_le_bytes()],
            [shape0, shape1, u, v],
            [
                [x0, y0, z0, 0],
                [x1, y1, z1, 0],
                [left, bottom, right, top],
                lamp.air_range.to_le_bytes(),
            ],
        ];
        data.extend_from_slice(words.as_flattened().as_flattened());
    }
}

/// Occupancy of the geometric candidate lists, before evaluating the materials.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Occupancy {
    /// Nonempty cells.
    pub lit: u32,
    /// Largest candidate count.
    pub peak: u32,
    /// Cells that require the entire visible set.
    pub overflows: u32,
}

impl Occupancy {
    fn count(counts: &[u16], capacity: usize) -> Self {
        let mut occupancy = Self::default();
        for &v in counts {
            occupancy.lit += u32::from(v != 0);
            occupancy.peak = occupancy.peak.max(u32::from(v));
            occupancy.overflows += u32::from(usize::from(v) > capacity);
        }
        occupancy
    }
}

/// Per-view counters. Occupancy is computed from the exact integer bounds
/// submitted to the GPU, on demand without stalling the graphics queue.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Stats {
    /// Sources supplied before frustum, validity and budget checks.
    pub sources: u32,
    /// Lights visible and selected.
    pub active: u32,
    /// Visible lights omitted by the explicit scene budget.
    pub rejected: u32,
    /// Surface and transparent clusters.
    pub surface: Occupancy,
    /// Depth-independent lists for air.
    pub air: Occupancy,
    /// Byte count of the uniform header and active light data.
    pub upload_bytes: u32,
    /// True when the renderer bypasses cluster assignment.
    pub direct: bool,
}

/// The reusable CPU staging area for one view.
#[derive(Default)]
pub struct Frame {
    view: Projection,
    lights: Vec<Visible>,
    scores: Vec<f32>,
    sources: u32,
    rejected: u32,
    mode: Mode,
    fade_budget: bool,
    data: Vec<u8>,
}

impl Frame {
    /// Soften lights close to the score cutoff when a scene budget is active.
    /// This keeps similar lamps from popping as the camera moves. The default
    /// preserves exact power for every selected source.
    #[must_use]
    pub fn with_budget_fade() -> Self {
        Self {
            fade_budget: true,
            ..Self::default()
        }
    }

    /// Project finite light bounds into a column-major view-projection matrix.
    /// Standard perspective uses positive clip W as distance in metres.
    /// `budget = 0` selects the device maximum. When over budget the most
    /// luminous per squared distance from the eye survive. Ties retain input
    /// order. Supply the eye in the same coordinate system as the lights.
    pub fn prepare(
        &mut self,
        view_projection: [f32; 16],
        eye: [f32; 3],
        sources: impl IntoIterator<Item = LocalLight>,
        budget: usize,
        mode: Mode,
    ) {
        self.view = Projection::new(view_projection);
        self.lights.clear();
        self.mode = mode;
        self.sources = 0;
        self.rejected = 0;
        let budget = if budget == 0 {
            MAX_LIGHTS
        } else {
            budget.min(MAX_LIGHTS)
        };
        let mut cutoff = 0_f32;
        for light in sources {
            self.sources = self.sources.saturating_add(1);
            let center = self.view.center(light.position);
            if !self.view.visible(center, light.range) || !light.valid() {
                continue;
            }
            let distance2: f32 = light
                .position
                .into_iter()
                .zip(eye)
                .map(|(p, e)| (p - e).powi(2))
                .sum();
            let score = light.power.into_iter().fold(0., f32::max) / (9. + distance2);
            // After a trim, at least `budget` earlier sources beat or tie
            // this cutoff. Later ties can never replace an earlier source.
            if self.rejected > 0 && score <= cutoff {
                self.rejected += 1;
                continue;
            }
            self.lights.push(Visible {
                light,
                surface: Box3::EMPTY,
                air: Box3::EMPTY,
                score,
            });
            if self.lights.len() == 2 * budget {
                cutoff = cutoff.max(self.trim(budget));
            }
        }
        cutoff = cutoff.max(self.trim(budget));
        if self.rejected > 0 && self.fade_budget {
            self.soften(cutoff);
        }
        self.data.clear();
        self.data
            .reserve(HEADER_BYTES + LIGHT_BYTES * self.lights.len());
        self.data
            .extend_from_slice(view_projection.map(f32::to_le_bytes).as_flattened());
        let header = [
            self.lights.len() as u32,
            CELL_WORDS as u32,
            self.capacity() as u32,
            u32::from(self.direct()),
        ];
        self.data
            .extend_from_slice(header.map(u32::to_le_bytes).as_flattened());
        // Only survivors need actual tile intervals for surfaces and air.
        for light in &mut self.lights {
            light.project(&self.view);
            light.pack(&mut self.data);
        }
        debug_assert_eq!(
            self.data.len(),
            HEADER_BYTES + LIGHT_BYTES * self.lights.len()
        );
    }

    // Return the strongest rejected score across each bounded staging batch.
    fn trim(&mut self, budget: usize) -> f32 {
        if self.lights.len() <= budget {
            return 0.;
        }
        self.rejected += (self.lights.len() - budget) as u32;
        // Partition just the scores, then keep the first qualifying ties.
        // This preserves input order without sorting or moving whole lamps
        // during selection.
        self.scores.clear();
        self.scores.extend(self.lights.iter().map(|v| v.score));
        let (kept, cutoff, _) = self
            .scores
            .select_nth_unstable_by(budget, |a, b| b.total_cmp(a));
        let mut tied = kept
            .iter()
            .filter(|s| s.to_bits() == cutoff.to_bits())
            .count();
        self.lights
            .retain(|lamp| match lamp.score.total_cmp(cutoff) {
                Ordering::Greater => true,
                Ordering::Equal if tied > 0 => {
                    tied -= 1;
                    true
                }
                _ => false,
            });
        *cutoff
    }

    fn soften(&mut self, cutoff: f32) {
        let brightest = self.lights.iter().map(|v| v.score).fold(0., f32::max);
        let width = (brightest - cutoff).min(0.5 * cutoff);
        // A field of equally bright sources has no fade interval.
        if width > 1.0e-5 * cutoff {
            for v in &mut self.lights {
                let t = ((v.score - cutoff) / width).clamp(0., 1.);
                let gain = t * t * (3. - 2. * t);
                v.light.power = v.light.power.map(|p| p * gain);
            }
        }
    }

    fn capacity(&self) -> usize {
        if self.mode == Mode::ForceOverflow {
            1
        } else {
            CELL_CAPACITY
        }
    }

    /// Little-endian header followed by the selected light records, excluding
    /// unused capacity and assignment scratch space. Empty until [`Self::prepare`].
    #[must_use]
    pub fn packed(&self) -> &[u8] {
        &self.data
    }

    /// Whether GPU assignment can be skipped for this view.
    #[must_use]
    pub fn direct(&self) -> bool {
        self.mode == Mode::Exhaustive || (self.mode == Mode::Clustered && self.lights.len() <= 8)
    }

    /// Current number of lights uploaded, after selection.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lights.len()
    }

    /// No light can contribute to this frame.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lights.is_empty()
    }

    /// A nonempty set of lights can contribute to the air pass.
    #[must_use]
    pub fn has_air(&self) -> bool {
        self.lights.iter().any(|lamp| lamp.air != Box3::EMPTY)
    }

    /// Counterpart of the GPU lookup. Returns a superset of contributing lights
    /// on these layers, preserving input order. Apply exact range and shape tests
    /// before shading. An air query uses a point on the camera ray.
    pub fn candidates(
        &self,
        point: [f32; 3],
        layers: u32,
        air: bool,
    ) -> impl Iterator<Item = &LocalLight> {
        let cell = self.view.cell(point);
        let covered = move |v: &Visible| (if air { v.air } else { v.surface }).contains(cell, air);
        let full = self.direct()
            || self.view.center(point)[2] <= 0.
            || self
                .lights
                .iter()
                .filter(|v| covered(v))
                .nth(self.capacity())
                .is_some();
        self.lights.iter().filter_map(move |v| {
            (v.light.layers & layers != 0
                && (!air || v.light.air_range > 0.)
                && (full || covered(v)))
            .then_some(&v.light)
        })
    }

    /// Compute occupancy on request, never as part of GPU submission.
    #[must_use]
    pub fn stats(&self) -> Stats {
        let mut counts = [0_u16; CELLS];
        for lamp in &self.lights {
            lamp.surface.visit(&mut counts, false);
            lamp.air.visit(&mut counts, true);
        }
        let (surface, air) = counts.split_at(TILES * GRID[2]);
        Stats {
            sources: self.sources,
            active: self.lights.len() as u32,
            rejected: self.rejected,
            surface: Occupancy::count(surface, self.capacity()),
            air: Occupancy::count(air, self.capacity()),
            upload_bytes: self.data.len() as u32,
            direct: self.direct(),
        }
    }
}

#[cfg(test)]
mod tests;
