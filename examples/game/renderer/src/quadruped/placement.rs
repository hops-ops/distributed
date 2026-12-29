//! Foot contacts are fixed to the room during stance. Transport the last
//! placement into the new body frame (including turns) before solving the
//! joints. Only a swinging foot is allowed to reach for its next landing.
use super::{mesh::ease, Breed};
use glam::{DVec2, Vec2};

#[derive(Clone, Copy, Default)]
pub(crate) struct Root {
    /// Room coordinates in metres, independent of camera rebasing.
    pub xy: DVec2,
    pub heading: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Travel {
    pub translation: Vec2,
    pub turn: f32,
    rotation: Vec2,
    pub reset: bool,
}

impl Root {
    pub(super) fn since(self, previous: &mut Option<Self>, breed: Breed) -> Travel {
        let last = previous.replace(self);
        let old = last.unwrap_or(self);
        let forward = Vec2::from_angle(self.heading);
        let delta = (self.xy - old.xy).as_vec2() / breed.scale();
        let translation = Vec2::new(forward.dot(delta), forward.perp_dot(-delta));
        let rotation = Vec2::from_angle(self.heading - old.heading);
        let turn = rotation.y.atan2(rotation.x);
        Travel {
            translation,
            turn,
            rotation,
            reset: last.is_none() || delta.length_squared() > 1. || turn.abs() > 1.4,
        }
    }
}

impl Travel {
    /// Direction each hip or shoulder is moving in the current body
    /// frame. During a pivot, front and rear steps go opposite ways.
    pub fn at(self, home: Vec2) -> Vec2 {
        self.translation + home - self.rotation.rotate(home)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Plane {
    pub height: f32,
    pub grade: Vec2,
}

impl Plane {
    /// The normal step limit rejects the sides of platforms. At full
    /// extension a paw or tail can reach far along a continuous ramp.
    /// Check halfway along the reach before accepting that height.
    pub(super) fn reachable(at: Vec2, read: &impl Fn(Vec2) -> Option<f32>) -> Option<f32> {
        let height = read(at)?;
        let rise = height.abs();
        if rise < 0.34
            || (rise < 0.10 + 0.95 * at.length()
                && read(at * 0.5).is_some_and(|middle| (middle - height * 0.5).abs() < 0.113))
        {
            Some(height)
        } else {
            None
        }
    }

    /// Sample a centre and four points across the load-bearing part of
    /// the sole. At a ridge lift the whole foot to the highest residual.
    /// A wall above a toe is not a support plane.
    pub fn fit(at: Vec2, read: &impl Fn(Vec2) -> Option<f32>) -> Self {
        let Some(center) = read(at) else {
            return Self::default();
        };
        let dx = Vec2::X * 0.054;
        let dz = Vec2::Y * 0.034;
        let sample = |v| {
            read(at + v)
                .filter(|h| (h - center).abs() < 0.105)
                .unwrap_or(center)
                - center
        };
        let (toe, heel) = (sample(dx), sample(-dx));
        let (out, inside) = (sample(dz), sample(-dz));
        let grade = Vec2::new((toe - heel) / (2. * dx.x), (out - inside) / (2. * dz.y))
            .clamp_length_max(0.87);
        let bump = (toe - grade.x * dx.x)
            .max(heel + grade.x * dx.x)
            .max(out - grade.y * dz.y)
            .max(inside + grade.y * dz.y)
            .max(0.);
        Self {
            height: center + bump,
            grade,
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Foot {
    at: Vec2,
    phase: f32,
    release: Vec2,
    raised: f32,
    gathering: f32,
    toe_off: f32,
    loose: bool,
    in_air: bool,
}

#[derive(PartialEq, Eq)]
pub(super) enum Goal {
    Stride,
    /// An attack or sit supplies the next placement. Release the
    /// pad before moving it and hold it on the ground after landing.
    Reach,
    /// In water the action supplies the entire trajectory.
    Free,
}

pub(super) struct Step {
    pub home: Vec2,
    pub advance: Vec2,
    pub lift: f32,
    pub phase: f32,
    pub stance: f32,
    pub stride: f32,
    pub dt: f32,
    pub goal: Goal,
    pub settle: bool,
}

impl Foot {
    /// A stride, a landing and a shuffle on the spot can all leave a
    /// print. Wait for a real lift before accepting another touchdown.
    pub fn touchdown(&mut self, reset: bool, lift: f32) -> bool {
        if reset {
            self.in_air = false;
        } else if lift > 0.019 {
            self.in_air = true;
        } else if lift < 0.005 {
            return std::mem::take(&mut self.in_air);
        }
        false
    }

    pub fn place(&mut self, travel: Travel, step: Step) -> (Vec2, f32) {
        let requested = step.home + step.advance;
        let planted = travel.rotation.rotate(self.at) - travel.translation;
        let previous = self.phase;
        let height = self.raised;
        self.phase = step.phase;
        let swing = (step.phase - step.stance) / (1. - step.stance);
        let moving = step.stride > 0.015;
        let free = step.goal != Goal::Stride || travel.reset;
        // Small changes in the walk/trot offset can run the phase slightly
        // backwards. Only a real wrap counts as a fresh touchdown.
        let landed = moving && (previous - step.phase > 0.5 || self.loose);
        let reach = (planted - step.home).abs();
        let side = step.home.x.signum();
        let flank = step.home.y.signum();
        // Landing near the edge of reach is fine if the shoulder is
        // about to travel over that foot. Only unload it on the way out.
        let inward = (self.at.x - planted.x) * side;
        let stretched = (inward < 0. && reach.x > 0.315)
            || (inward > 0. && planted.x * side < 0.083)
            || reach.y > 0.098
            || planted.y * flank < 0.052;
        if free || landed || step.settle || swing > 0. {
            self.toe_off = 0.;
        }
        if free {
            self.at = requested;
            self.raised = step.lift;
            self.gathering = 0.;
            self.release = Vec2::ZERO;
        } else if self.gathering > 0.
            || (step.settle && planted.distance_squared(step.home) > 0.0004)
        {
            // A stop can cut the stride in half. Gather diagonals in
            // succession; avoid dragging all four feet in at once.
            if self.gathering == 0. {
                self.release = planted - step.home;
            }
            self.gathering = (self.gathering + step.dt * 6.).min(1.);
            let s = self.gathering;
            self.at = step.home + self.release * ease(1., 0., s);
            self.raised = 4. * s * (1. - s) * (0.48 * self.release.length()).clamp(0.034, 0.075);
            if s >= 1. || !step.settle {
                self.gathering = 0.;
                self.release = Vec2::ZERO;
            }
        } else if swing > 0. && moving {
            // Carry any error from a turn or change of gait into the
            // beginning of the swing, then lose it before touchdown.
            if previous <= step.stance || previous > step.phase || self.loose {
                self.release = (planted - requested).clamp_length_max(0.22);
            }
            self.at = requested + self.release * ease(0.90, 0., swing);
            self.raised = step.lift.max(self.raised - step.dt * 1.65);
        } else if landed {
            self.at = requested;
            self.raised = 0.;
            self.release = Vec2::ZERO;
        } else if stretched || self.toe_off > 0. {
            // The outside limb reaches its limit before the inside one on
            // a tight turn. Lift the heel early and unload that pad before
            // allowing it to move relative to the ground.
            self.toe_off = (self.toe_off + step.dt * 8.).min(1.);
            self.at = planted.lerp(requested, ease(0., 1., self.toe_off) * 0.25);
            self.raised = 0.043 * ease(0., 0.7, self.toe_off);
        } else {
            self.at = planted;
            self.raised = (self.raised - step.dt * 0.95).max(0.);
        }
        self.loose = step.goal != Goal::Stride;

        if !travel.reset && step.goal != Goal::Free {
            // Touch down before all the weight transfers to a paw.
            // Preserve that point when speed changes move the phase.
            let clear = ease(0.011, 0.043, self.raised.max(height));
            // A transition can join a swing part way through its arc.
            // Limit how quickly the unloaded foot can catch up, allowing
            // for the body's own motion on a fast stride.
            let arc = 3.85 * step.dt + 2.11 * travel.at(step.home).length();
            self.at = planted + ((self.at - planted) * clear).clamp_length_max(arc);
        }
        if step.goal == Goal::Stride {
            // Lift a folding wrist as it runs out of room underneath the
            // chest. Keep opposing paws apart on a tight pivot or sprint.
            let along = self.at.x * side;
            let limit = step.home.x.abs() + 0.353;
            let tuck = (0.07 - along).max(along - limit);
            let outer = step.home.y.abs() + 0.109;
            let across = self.at.y * flank;
            let cross = (0.047 - across).max(across - outer);
            self.raised = self
                .raised
                .max(0.086 * ease(-0.010, 0.030, tuck))
                .max(0.05 * ease(-0.010, 0.021, cross));
            self.at.x = side * along.clamp(0.07, limit);
            self.at.y = flank * across.clamp(0.047, outer);
        }
        (self.at, self.raised)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quadruped::DOG;

    #[test]
    fn support_plane_covers_crests_and_ignores_wall_faces() {
        let floor = |v: Vec2| Some(0.01 + 0.41 * v.x - 0.37 * v.y);
        let plane = Plane::fit(Vec2::new(0.215, -0.107), &floor);
        assert!(plane.grade.abs_diff_eq(Vec2::new(0.41, -0.37), 1e-5));
        assert!((plane.height - 0.13774).abs() < 1e-5);
        let crest = Plane::fit(Vec2::ZERO, &|p| Some(p.x.abs() * 0.45));
        assert!((crest.height - 0.054 * 0.45).abs() < 1e-6);
        let wall = Plane::fit(Vec2::ZERO, &|p| Some(if p.x > 0.04 { 0.91 } else { 0. }));
        assert_eq!(wall.grade, Vec2::ZERO);
        assert_eq!(wall.height, 0.);
    }

    #[test]
    fn a_long_stride_can_follow_a_ramp_but_not_a_cliff() {
        // A full stride and the tip of an outstretched tail.
        for (x, height) in [(0.55, 0.45), (0.87, 0.71)] {
            let at = Vec2::new(x, 0.08);
            for sign in [-1., 1.] {
                let rise = sign * height;
                let ramp = |p: Vec2| Some(rise * p.x / at.x);
                assert_eq!(Plane::reachable(at, &ramp), Some(rise));
                for lip in [0.17, 0.42] {
                    assert_eq!(
                        Plane::reachable(at, &|p| Some(if p.x > lip { rise } else { 0. })),
                        None
                    );
                }
                assert_eq!(Plane::reachable(at, &|p| (p.x > 0.4).then_some(rise)), None);
                assert_eq!(
                    Plane::reachable(at * 0.25, &|p| Some(rise * p.x / (0.25 * at.x))),
                    None
                );
            }
        }
    }

    #[test]
    fn stance_survives_heading_wrap_and_a_room_seam() {
        let breed = Breed(DOG);
        let mut previous = None;
        let mut foot = Foot::default();
        let mut first = None;
        for frame in 0..13 {
            let t = frame as f32;
            let a = (t * 0.012 - 0.05).rem_euclid(std::f32::consts::TAU);
            let root = Root {
                xy: DVec2::new(39999.96 + f64::from(t) * 0.009, 100020.),
                heading: a,
            };
            let travel = root.since(&mut previous, breed);
            let (at, lift) = foot.place(
                travel,
                Step {
                    home: Vec2::new(0.266, 0.102),
                    advance: Vec2::X * 0.1,
                    lift: 0.,
                    phase: t * 0.03,
                    stance: 0.58,
                    stride: 1.,
                    dt: 1. / 60.,
                    goal: Goal::Stride,
                    settle: false,
                },
            );
            let world = root.xy
                + (Vec2::from_angle(a).rotate(Vec2::new(at.x, -at.y)) * breed.scale()).as_dvec2();
            assert!(first.get_or_insert(world).distance(world) < 0.00001);
            assert_eq!(lift, 0.);
        }
    }
}
