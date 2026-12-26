//! Secondary motion runs after the final joint pose. All positions are in
//! metres. Integrate in world space so a stationary upside-down character
//! still hangs down, and a moving head does not drag the tips rigidly.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion as Q, Vector3 as V};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Q, DVec3 as V};

// Match the rest spline in vesper/fibre.mjs. Point zero is the pinned tie.
// A high bend stiffness at the first link holds the ribbon out of the bun.
const REST: [V; 7] = [
    V::ZERO,
    V::new(0., 0.014, -0.077),
    V::new(0.002, -0.041, -0.129),
    V::new(-0.003, -0.120, -0.139),
    V::new(0.005, -0.201, -0.135),
    V::new(0.004, -0.282, -0.130),
    V::new(-0.005, -0.362, -0.145),
];
const STIFFNESS: [f64; 7] = [0., 2180., 270., 36., 11., 6., 3.];
pub(crate) mod drape;

#[derive(Clone, Copy, Default)]
pub(crate) struct Frame {
    pub tie: V,
    pub head: Q,
    pub shoulders: V,
    pub body: Q,
    pub floor: f64,
}

impl Frame {
    fn between(self, end: Self, t: f64) -> Self {
        Self {
            tie: self.tie.lerp(end.tie, t),
            head: self.head.slerp(end.head, t),
            shoulders: self.shoulders.lerp(end.shoulders, t),
            body: self.body.slerp(end.body, t),
            floor: self.floor + t * (end.floor - self.floor),
        }
    }

    fn guide(self, i: usize) -> V {
        self.tie + self.head * REST[i]
    }

    fn exclude(self, point: V) -> V {
        // The radii include room for the bundle, collar and shoulder pads.
        // Project onto the outer ellipsoid. Visual only, never a hit box.
        let skull = self.tie + self.head * V::new(0., -0.115, 0.091);
        let head = project(point, skull, self.head, V::new(0.126, 0.146, 0.144));
        let mut p = project(head, self.shoulders, self.body, V::new(0.274, 0.161, 0.171));
        p.y = p.y.max(self.floor + 0.023);
        p
    }
}

fn project(p: V, center: V, q: Q, radius: V) -> V {
    let local = q.inverse() * (p - center) / radius;
    if local.length_squared() >= 1. {
        return p;
    }
    center + q * (local.try_normalize().unwrap_or(V::NEG_Z) * radius)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Drivers {
    pub frame: Frame,
    pub wind: V,
    pub velocity: V,
    pub impact: V,
    pub wet: f64,
    pub style: u32,
    pub held: bool,
    pub enabled: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Shape {
    pub hair: V,
    pub cloth: V,
    pub knots: [V; 6],
}

impl Shape {
    /// A translation alone shears a bundle flat on a 90-degree bend. Rotate
    /// its cross sections onto the deformed tangent about each skinned knot.
    pub fn transport(&self, tie: V, head: Q, scale: V) -> [(Q, V); 6] {
        let center = |i| tie + head * (REST[i] * scale);
        let offset = |i: usize| if i == 0 { V::ZERO } else { self.knots[i - 1] };
        std::array::from_fn(|index| {
            let i = index + 1;
            let end = (i + 1).min(6);
            let a = center(end) - center(i - 1);
            let b = a + offset(end) - offset(i - 1);
            let rotation =
                Q::from_rotation_arc(a.normalize(), b.try_normalize().unwrap_or(a.normalize()));
            (rotation, offset(i) + center(i) - rotation * center(i))
        })
    }
}

#[derive(Default)]
struct Spring {
    x: V,
    v: V,
}

impl Spring {
    fn step(&mut self, h: f64, target: V, stiffness: f64, drag: f64, max: f64) {
        self.v += (target - self.x) * stiffness * h;
        self.v *= (-drag * h).exp();
        self.x = (self.x + self.v * h).clamp_length_max(max);
    }
}

#[derive(Default)]
pub(crate) struct Secondary {
    last: Option<Drivers>,
    points: [V; 7],
    velocity: [V; 7],
    wisps: Spring,
    hem: Spring,
    shape: Shape,
}

impl Secondary {
    pub fn sample(&mut self, now: Drivers, dt: f64) -> Shape {
        if !now.enabled || !dt.is_finite() {
            *self = Self::default();
            return self.shape;
        }
        if now.held || dt <= 0. {
            return self.shape;
        }
        let frame = now.frame;
        let before = self.last.replace(now);
        let Some(prev) = before.filter(|old| {
            old.style == now.style
                && old.frame.tie.distance(frame.tie) < 0.8
                && old.frame.body.dot(frame.body).abs() > 0.76
                && dt <= 0.101
        }) else {
            // Cut, respawn, camera LOD or recycled actor. Never smear a
            // previous player's hair through the next rendered character.
            *self = Self {
                last: Some(now),
                points: std::array::from_fn(|i| frame.guide(i)),
                velocity: [now.velocity; 7],
                ..Self::default()
            };
            return self.shape;
        };
        let wet = now.wet.clamp(0., 1.);
        let acceleration = ((now.velocity - prev.velocity) / dt).clamp_length_max(35.);
        let head_speed = ((frame.tie - prev.frame.tie) / dt - now.velocity).clamp_length_max(5.);
        let air = (now.wind - now.velocity).clamp_length_max(16.);
        let flow = (air * 0.85 - head_speed * 1.63 - acceleration * 0.083).clamp_length_max(12.);
        let count = (dt * 120.).ceil().clamp(1., 13.) as usize;
        let h = dt / count as f64;
        let impulse = now.impact.clamp_length_max(1.);
        self.wisps.v += impulse * 1.77;
        self.hem.v += impulse * 0.59;
        let wet_drag = 1. - 0.53 * wet;
        for step in 1..=count {
            let tuft = flow * wet_drag * 0.0032 + V::NEG_Y * wet * 0.009;
            self.wisps.step(h, tuft, 350., 11. + 9. * wet, 0.064);
            self.hem.step(
                h,
                (air - acceleration * 0.13) * wet_drag * 0.0035,
                184.,
                10. + 8. * wet,
                0.047,
            );
            if now.style == 4 {
                self.swing(
                    prev.frame.between(frame, step as f64 / count as f64),
                    &now,
                    h,
                    if step == 1 { impulse } else { V::ZERO },
                );
            }
        }
        let local = frame.body.inverse();
        self.shape.hair = local * self.wisps.x;
        self.shape.cloth = local * self.hem.x;
        if now.style == 4 {
            self.shape.knots =
                std::array::from_fn(|i| local * (self.points[i + 1] - frame.guide(i + 1)));
        }
        self.shape
    }

    fn swing(&mut self, frame: Frame, now: &Drivers, h: f64, impulse: V) {
        let previous = self.points;
        let wet = now.wet.clamp(0., 1.);
        self.points[0] = frame.tie;
        for i in 1..=6 {
            let k = STIFFNESS[i] * (1. - 0.31 * wet);
            let bend = (frame.guide(i) - self.points[i]) * k;
            let p = &mut self.velocity[i];
            let relative = (now.wind - *p).clamp_length_max(18.);
            let drag = relative * (0.63 + 0.13 * relative.length()) * (1. - 0.54 * wet);
            *p += (V::NEG_Y * 9.81 + bend + drag) * h + impulse * (0.62 + i as f64 * 0.21);
            *p = now.velocity + (*p - now.velocity) * (-(2.9 + wet * 3.7) * h).exp();
            self.points[i] += *p * h;
        }
        // Position-based length constraints, alternating directions to
        // avoid pushing all residual length error toward the same end.
        for pass in 0..8 {
            for j in 1..=6 {
                let i = if pass % 2 == 0 { 7 - j } else { j };
                let rest = REST[i] - REST[i - 1];
                let d = self.points[i] - self.points[i - 1];
                let error =
                    d - d.try_normalize().unwrap_or(frame.head * rest.normalize()) * rest.length();
                let share = if i == 1 {
                    0.
                } else if i == 2 {
                    0.18
                } else {
                    0.5
                };
                self.points[i - 1] += error * share;
                self.points[i] -= error * (1. - share);
            }
            // Resist folding back on itself after rapid direction changes.
            for i in 2..7 {
                let a = (self.points[i - 1] - self.points[i - 2]).normalize_or_zero();
                let b = self.points[i] - self.points[i - 1];
                let amount = (0.62 - a.dot(b.normalize_or_zero())).max(0.) * 0.47;
                self.points[i] += a * amount * b.length();
            }
            for p in &mut self.points[1..] {
                *p = frame.exclude(*p);
            }
        }
        for (i, old) in previous.iter().enumerate().skip(1) {
            self.velocity[i] = ((self.points[i] - *old) / h).clamp_length_max(18.);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stationary(turn: Q) -> Drivers {
        let tie = V::new(0., 1.717, -0.061);
        Drivers {
            frame: Frame {
                tie,
                head: turn,
                body: turn,
                shoulders: tie + turn * V::new(0., -0.39, 0.06),
                floor: 0.,
            },
            style: 4,
            enabled: true,
            ..Drivers::default()
        }
    }
    fn settle(input: Drivers, hz: usize) -> Secondary {
        let mut sim = Secondary::default();
        for _ in 0..hz * 3 {
            sim.sample(input, 1. / hz as f64);
        }
        sim
    }

    #[test]
    fn pinned_root_and_gravity_even_when_upside_down() {
        for rotation in [Q::IDENTITY, Q::from_rotation_z(std::f64::consts::PI)] {
            let input = stationary(rotation);
            let sim = settle(input, 60);
            assert_eq!(sim.points[0], input.frame.tie);
            assert!(sim.points[6].y < sim.points[0].y - 0.21, "{:?}", sim.points);
            for i in 1..=6 {
                let p = sim.points[i];
                assert!(input.frame.exclude(p).distance(p) < 1e-8);
                let error = p.distance(sim.points[i - 1]) - REST[i].distance(REST[i - 1]);
                assert!(error.abs() < 0.004, "link {i}: {error}");
            }
        }
    }

    #[test]
    fn a_turn_preserves_thickness_and_a_camera_cut_resets_the_tail() {
        let frame = stationary(Q::IDENTITY);
        let mut sim = settle(frame, 60);
        let tie = frame.frame.tie;
        let transforms = sim.shape.transport(tie, Q::IDENTITY, V::ONE);
        for (i, (q, t)) in transforms.into_iter().enumerate() {
            let p = tie + REST[i + 1];
            assert!((q * p + t).distance(sim.points[i + 1]) < 1e-8);
            assert!(((q * (p + V::X * 0.033) + t).distance(q * p + t) - 0.033).abs() < 1e-8);
        }
        let cut = stationary(Q::from_rotation_y(2.6));
        assert_eq!(sim.sample(cut, 0.016).knots, [V::ZERO; 6]);
    }

    #[test]
    fn gusts_water_impacts_and_hitches_stay_bounded() {
        let mut input = stationary(Q::IDENTITY);
        input.wind = V::X * 7.;
        let mut sim = settle(input, 30);
        let fine = settle(input, 120);
        assert!(sim.points[6].x > 0.12);
        assert!(sim.points[6].distance(fine.points[6]) < 0.025);
        input.wet = 1.;
        let heavy = settle(input, 60);
        assert!(heavy.points[6].x < sim.points[6].x);
        assert!(heavy.shape.cloth.x < sim.shape.cloth.x);
        input.impact = V::NEG_X;
        let hit = sim.sample(input, 0.034);
        assert!(hit.hair.x < 0.);
        input.held = true;
        assert_eq!(sim.sample(input, 0.1).knots, hit.knots);
        input.held = false;
        input.impact = V::ZERO;
        for i in 0..600 {
            let turn = Q::from_rotation_y(0.18 * i as f64);
            input.frame = stationary(turn).frame;
            input.velocity = turn * V::Z * 8.;
            let frame = sim.sample(input, [0.1, 0.006, 0.016][i % 3]);
            assert!(frame.knots.iter().all(|k| k.length() < 1.));
            assert!(frame.cloth.length() <= 0.048 && frame.hair.length() <= 0.065);
        }
        input.frame.tie.x += 15.;
        assert_eq!(sim.sample(input, 0.016).knots, [V::ZERO; 6]);
        input.enabled = false;
        assert_eq!(sim.sample(input, 0.016).cloth, V::ZERO);
    }
}
