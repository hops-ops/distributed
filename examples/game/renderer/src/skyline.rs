//! How high the land around an eye reaches. What fades in the distance needs to
//! know whether a mountain is behind it or the sky.

pub(crate) mod pages;

/// Ways around in which it is looked at, as in climate.wgsl.
const WAYS: usize = 64;
/// How far off that begins (m): nothing closer has faded.
const NEAR: f32 = 50.;

pub(crate) type Rims = [[f32; 4]; WAYS / 4];

/// Heights on a square grid, row by row, with its lines at the same places both ways.
pub(crate) struct Land {
    heights: Vec<f32>,
    axis: Vec<f32>,
    // First candidate interval for each metre of the sheet. Its fine
    // and coarse patches share an axis, but have different spacings.
    intervals: Vec<usize>,
}

impl Land {
    pub fn new(axis: Vec<f32>, heights: Vec<f32>) -> Self {
        debug_assert_eq!(heights.len(), axis.len() * axis.len());
        let start = axis[0].floor() as i32;
        let end = axis[axis.len() - 1].ceil() as i32;
        let intervals = (start..end)
            .map(|m| {
                axis.partition_point(|&line| line <= m as f32)
                    .saturating_sub(1)
            })
            .collect();
        Self {
            heights,
            axis,
            intervals,
        }
    }

    fn interval(&self, v: f32) -> Option<(usize, f32)> {
        let start = self.axis[0];
        if v < start || v >= self.axis[self.axis.len() - 1] {
            return None;
        }
        let mut i = self.intervals[(v.floor() - start.floor()) as usize];
        // Use the actual lines for interpolation, including fractional
        // boundaries and any sub-metre spacing.
        while self.axis[i + 1] <= v {
            i += 1;
        }
        let from = self.axis[i];
        Some((i, (v - from) / (self.axis[i + 1] - from)))
    }

    /// The height at a place, or nothing past the edge.
    fn at(&self, place: [f32; 2]) -> Option<f32> {
        let side = self.axis.len();
        let ((i, u), (j, v)) = (self.interval(place[0])?, self.interval(place[1])?);
        let row = |j: usize| {
            let k = i + j * side;
            self.heights[k] + u * (self.heights[k + 1] - self.heights[k])
        };
        Some(row(j) + v * (row(j + 1) - row(j)))
    }

    /// How steeply an eye at a place and a height looks up to the highest land,
    /// from the x axis on toward y. Less than -1 where all of it is level.
    pub fn rims(&self, [x, y]: [f32; 2], high: f32) -> Rims {
        let mut rims: Rims = [[-2.; 4]; _];
        for (k, rim) in rims.as_flattened_mut().iter_mut().enumerate() {
            let (sin, cos) = (k as f32 / WAYS as f32 * std::f32::consts::TAU).sin_cos();
            let mut far = NEAR;
            while let Some(height) = self.at([x + far * cos, y + far * sin]) {
                if height > 0. {
                    *rim = rim.max((height - high) / far);
                }
                far *= 1.08;
            }
        }
        rims
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metre_index_matches_the_exact_grid_across_changes_in_spacing() {
        let axis = vec![-12.3, -4., -0.8, -0.52, -0.4, 0.1, 2., 6.25];
        let land = Land::new(axis.clone(), vec![0.; axis.len() * axis.len()]);
        for v in (-1300..700)
            .map(|i| i as f32 / 100.)
            .chain(axis.iter().copied())
        {
            let expected = axis.windows(2).enumerate().find_map(|(i, w)| {
                (w[0] <= v && v < w[1]).then(|| (i, (v - w[0]) / (w[1] - w[0])))
            });
            assert_eq!(land.interval(v), expected, "at {v}");
        }
    }

    #[test]
    fn a_hill_stands_before_the_sky_only_where_it_is() {
        // 100 m east and 20 m south of the middle, 40 m high, on level ground.
        // Around it the lines are closer together.
        let lines = |from: i32, to: i32, spacing: f32| (from..to).map(move |k| k as f32 * spacing);
        let axis: Vec<f32> = lines(-40, -10, 8.)
            .chain(lines(-40, 80, 2.))
            .chain(lines(20, 41, 8.))
            .collect();
        let hill = |y: f32, x: f32| (40. - (x - 100.).hypot(y - 20.)).max(0.);
        let heights = axis
            .iter()
            .flat_map(|&y| axis.iter().map(move |&x| hill(y, x)))
            .collect();
        let land = Land::new(axis, heights);
        let rims = land.rims([0., 0.], 1.7);
        let rim = |way: f32| {
            let k = (way / 360. * WAYS as f32).round() as usize % WAYS;
            rims.as_flattened()[k]
        };
        assert!((0.3..0.45).contains(&rim(11.3)), "{}", rim(11.3));
        assert_eq!([90., 180., 270.].map(rim), [-2.; 3]);
        // From behind it one sees it the other way.
        let back = land.rims([200., 20.], 1.7);
        assert!(back.as_flattened()[WAYS / 2] > 0.3);
        assert_eq!(back.as_flattened()[0], -2.);
    }
}
