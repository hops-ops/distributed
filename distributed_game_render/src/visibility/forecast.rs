//! Bounded speculative work. Predict where a view will be in order to
//! schedule visual assets without joining a zone or changing simulation.

/// A short extrapolation in the ground plane. Coordinates may be local to
/// the current room. Rebase both the viewer and the candidate bounds when
/// that origin changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Forecast {
    /// Current rendered position.
    pub now: [f64; 2],
    /// Requested future position, in the same frame of reference.
    pub ahead: [f64; 2],
}

impl Forecast {
    /// Limit travel distance so bad samples or a fast vehicle cannot force
    /// an unbounded number of speculative requests. Nonfinite velocities
    /// disable extrapolation without interrupting ordinary drawing.
    #[must_use]
    pub fn new(now: [f64; 2], velocity: [f64; 2], seconds: f64, limit: f64) -> Self {
        let speed = velocity[0].hypot(velocity[1]);
        let ahead = if speed.is_finite() && speed > 0. {
            let dt = seconds.max(0.).min(limit.max(0.) / speed);
            std::array::from_fn(|i| now[i] + velocity[i] * dt)
        } else {
            now
        };
        Self { now, ahead }
    }

    /// Distances to a rectangle now and at the end of the forecast. A
    /// minimum of the two is useful for prefetch. Visibility and eviction
    /// still use the current distance.
    #[must_use]
    pub fn distances(self, center: [f64; 2], half: [f64; 2]) -> [f64; 2] {
        [self.now, self.ahead].map(|at| {
            let dx = ((at[0] - center[0]).abs() - half[0]).max(0.);
            let dy = ((at[1] - center[1]).abs() - half[1]).max(0.);
            dx.hypot(dy)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forecast_clamps_fast_crossings_and_is_invariant_under_an_origin_change() {
        for (from, cell) in [([18., 0.], [80., 0.]), ([-22., 0.], [40., 0.])] {
            let projected = Forecast::new(from, [100., 0.], 0.75, 20.);
            assert_eq!(projected.distances(cell, [20.; 2]), [42., 22.]);
            for velocity in [[0., 0.], [f64::NAN, 0.], [0., f64::INFINITY]] {
                assert_eq!(Forecast::new(from, velocity, 1., 20.).ahead, from);
            }
        }
    }
}
