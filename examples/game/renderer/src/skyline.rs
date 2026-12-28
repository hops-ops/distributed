//! How high the land around an eye reaches. What fades in the distance needs to
//! know whether a mountain is behind it or the sky.

/// Ways around in which it is looked at, as in climate.wgsl.
const WAYS: usize = 64;
/// How far off that begins (m): nothing closer has faded.
const NEAR: f32 = 50.;

pub(crate) type Rims = [[f32; 4]; WAYS / 4];

/// Heights on a square grid around the origin, row by row.
pub(crate) struct Land {
    pub heights: Vec<f32>,
    pub spacing: f32,
}

impl Land {
    /// The height at a place, or nothing past the edge.
    fn at(&self, place: [f32; 2]) -> Option<f32> {
        let side = self.heights.len().isqrt();
        let p = place.map(|v| v / self.spacing + 0.5 * (side - 1) as f32);
        if p.iter().any(|v| !(0. ..(side - 1) as f32).contains(v)) {
            return None;
        }
        let [i, j] = p.map(|v| v as usize);
        let [u, v] = p.map(f32::fract);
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
    fn a_hill_stands_before_the_sky_only_where_it_is() {
        // 100 m east and 20 m south of the middle, 40 m high, on level ground.
        let (side, spacing) = (81, 8.);
        let axis = |k: usize| (k as f32 - 40.) * spacing;
        let hill = |k: usize| {
            let away = (axis(k % side) - 100.).hypot(axis(k / side) - 20.);
            (40. - away).max(0.)
        };
        let land = Land {
            heights: (0..side * side).map(hill).collect(),
            spacing,
        };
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
