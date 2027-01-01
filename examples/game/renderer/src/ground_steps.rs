//! Continuous ground distance, sampled at alternating footfalls.

#[derive(Clone, Copy)]
pub(crate) struct Step {
    pub at: [f64; 2],
    pub heading: f32,
    pub left: bool,
}

/// One physical sole in room coordinates (x, north, height). Take the
/// horizontal centre of the footprint and the lower of its two pivots,
/// so a heel strike isn't rejected just because the toe is still raised.
#[derive(Clone, Copy)]
pub(crate) struct Shoe {
    pub at: [f32; 3],
    pub heading: f32,
    pub length: f32,
    pub left: bool,
}

impl Shoe {
    pub fn from_pivots(heel: [f32; 3], toe: [f32; 3], left: bool) -> Option<Self> {
        if heel.iter().chain(&toe).any(|v| !v.is_finite()) {
            return None;
        }
        let [dx, dy, dz]: [f32; 3] = std::array::from_fn(|i| toe[i] - heel[i]);
        let across = dx.hypot(dy);
        let length = across.hypot(dz);
        if across < 0.07 || !(0.12..0.65).contains(&length) {
            return None;
        }
        Some(Self {
            at: [
                (heel[0] + toe[0]) * 0.5,
                (heel[1] + toe[1]) * 0.5,
                heel[2].min(toe[2]),
            ],
            heading: dy.atan2(dx),
            length: length.clamp(0.18, 0.48),
            left,
        })
    }
}

#[derive(Default)]
pub(crate) struct StepClock {
    last: Option<[f64; 2]>,
    travelled: f64,
    left: bool,
}

impl StepClock {
    /// Sample the crossing of a stride, even when motion is interpolated
    /// between authority packets. A discontinuity starts a fresh walk.
    pub fn advance(&mut self, at: [f64; 2], stride: f32, dt: f32, grounded: bool) -> Option<Step> {
        if !at.iter().all(|v| v.is_finite()) || !grounded || !dt.is_finite() || dt > 0.25 {
            self.last = None;
            self.travelled = 0.;
            return None;
        }
        let last = self.last.replace(at)?;
        let delta = [at[0] - last[0], at[1] - last[1]];
        let gone = delta[0].hypot(delta[1]);
        let max_step = f64::from((20. * dt + 0.35).clamp(0.45, 3.));
        if gone > max_step {
            self.travelled = 0.;
            return None;
        }
        let stride = f64::from(stride);
        if gone == 0. || self.travelled + gone < stride {
            self.travelled += gone;
            return None;
        }
        let fraction = ((stride - self.travelled) / gone).clamp(0., 1.);
        self.travelled = (self.travelled + gone) % stride;
        self.left = !self.left;
        Some(Step {
            at: std::array::from_fn(|i| last[i] + fraction * delta[i]),
            heading: delta[1].atan2(delta[0]) as f32,
            left: self.left,
        })
    }
}

/// A damp sole continues to mark a drier surface after leaving a puddle.
#[derive(Default)]
pub(crate) struct Sole {
    wet: f32,
}

impl Sole {
    pub fn sample(&mut self, wet: f32, dt: f32) {
        self.wet = (self.wet - dt.clamp(0., 0.25) * 0.19).max(wet);
    }

    pub fn step(&mut self) -> bool {
        let damp = self.wet > 0.24;
        self.wet = (self.wet - 0.09).max(0.);
        damp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posed_heel_strike_uses_the_lower_pivot_and_direction_of_the_shoe() {
        let shoe = Shoe::from_pivots([8., -2., 0.02], [8., -1.7, 0.12], true).unwrap();
        assert!((shoe.at[1] + 1.85).abs() < 1e-6);
        assert_eq!(shoe.at[2], 0.02);
        assert_eq!(shoe.heading, std::f32::consts::FRAC_PI_2);
        assert!(shoe.left);
        assert!((shoe.length - 0.3_f32.hypot(0.1)).abs() < 1e-6);
        assert!(Shoe::from_pivots([0.; 3], [0.; 3], false).is_none());
    }

    #[test]
    fn shared_tread_shape_and_parallax_shader_validate() {
        use naga::valid::{Capabilities, ValidationFlags, Validator};
        let source = [
            include_str!("render/climate.wgsl"),
            include_str!("render/tread_shape.wgsl"),
            include_str!("render/tread.wgsl"),
        ]
        .join("\n");
        let shader = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&shader)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    }

    #[test]
    fn walks_alternate_at_consistent_world_distances_across_a_room_edge() {
        for fps in [30, 60, 120] {
            let mut clock = StepClock::default();
            let mut steps = Vec::new();
            for frame in 0..=fps * 3 {
                let x = 19. + f64::from(frame) * 2. / f64::from(fps);
                if let Some(step) = clock.advance([x, 2.], 0.5, 1. / fps as f32, true) {
                    steps.push(step);
                }
            }
            assert_eq!(steps.len(), 12);
            for (i, step) in steps.into_iter().enumerate() {
                assert!((step.at[0] - (19.5 + i as f64 * 0.5)).abs() < 1e-5);
                assert_eq!(step.left, i % 2 == 0);
                assert_eq!(step.heading, 0.);
            }
        }
    }

    #[test]
    fn no_steps_at_rest_across_teleports_or_disconnected_ground() {
        let mut clock = StepClock::default();
        for _ in 0..60 {
            assert!(clock.advance([1., 1.], 0.5, 0.016, true).is_none());
        }
        assert!(clock.advance([1.4, 1.], 0.5, 0.016, true).is_none());
        assert!(clock.advance([12., 1.], 0.5, 0.016, true).is_none());
        assert!(clock.advance([12.3, 1.], 0.5, 0.016, true).is_none());
        assert!(clock.advance([12.4, 1.], 0.5, 0.016, false).is_none());
        assert!(clock.advance([12.5, 1.], 0.5, 0.016, true).is_none());
        assert!(clock.advance([12.8, 1.], 0.5, 0.016, true).is_none());
    }

    #[test]
    fn damp_sole_drains_over_steps_and_elapsed_time() {
        let mut sole = Sole::default();
        assert!(!sole.step());
        sole.sample(1., 0.016);
        for _ in 0..4 {
            sole.sample(0., 0.25);
            assert!(sole.step());
        }
        for _ in 0..8 {
            sole.sample(0., 0.25);
            sole.step();
        }
        assert!(!sole.step());
    }
}
