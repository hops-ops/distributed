//! Position the four pads, then solve the legs from their moving mounts
//! once the body has settled on the contact planes.
use super::super::placement::{Goal, Step};
use super::*;
use std::f32::consts::PI;

type Point = [f32; 2];
type Leg = [Point; 4];
#[derive(Default, Clone, Copy)]
pub(super) struct Placement {
    at: Vec2,
    pub(super) plane: Plane,
    lift: f32,
    curl: f32,
    fold: f32,
}

impl Placement {
    // The scapula travels part of the way with the pad. Solve the
    // remaining reach from the hip or shoulder on the moving spine.
    const GLIDE: f32 = 0.14;

    /// Estimate the height at which this pair can still touch down.
    /// The lowest planted paw matters more than an airborne neighbour.
    pub(super) fn support(
        pair: &[Self],
        leg: Leg,
        walking: f32,
        floor: &impl Fn(Vec2) -> Option<f32>,
    ) -> f32 {
        let [hip, elbow, hock, toe] = leg;
        let base = (pair[0].plane.height + pair[1].plane.height) * 0.46;
        let reach = len(hip, elbow) + len(elbow, hock) + len(hock, toe) + 0.04;
        let limit = |p: Self| {
            let dx = (1. - Self::GLIDE) * (p.at.x - toe[0]) + toe[0] - hip[0];
            let extension = (reach * reach - dx * dx).max(0.).sqrt();
            p.plane.height + p.lift + toe[1] + extension - hip[1]
        };
        let low = limit(pair[0]).min(limit(pair[1]));
        // A foot at full extension may already have passed the lip
        // of a ramp. Bias the estimate back under its shoulder or hip.
        let base = base - 0.82 * (base - low).clamp(0., 0.072) * walking;
        let bias = 0.53 * walking * ease(0.02, 0.077, base.abs());
        if bias > 0. {
            let under = floor(Vec2::new(hip[0], 0.)).unwrap_or_default();
            base + bias * (under - base)
        } else {
            base
        }
    }

    /// If the terrain falls away under a moving foot, release the pad
    /// before it pulls the shoulder or pelvis out of the torso.
    fn release(&mut self, leg: Leg, mount: Vec2, walking: f32) {
        if walking <= 0. {
            return;
        }
        let [hip, elbow, hock, toe] = leg;
        let length = len(hip, elbow) + len(elbow, hock) + len(hock, toe) + 0.068;
        let dx = self.at.x - mount.x;
        let reach = (length * length - dx * dx).max(0.).sqrt();
        let shortage = mount.y - reach - toe[1] - self.plane.height - self.lift;
        self.lift += shortage.max(0.) * walking;
    }

    /// Orient the sole about the contact point on a bank. Once airborne
    /// it curls around the carpus or hock instead. Solve from that pad
    /// back to the shoulder or hip, keeping all three lengths fixed.
    fn solve(self, leg: Leg, hind: bool, leap: f32, lower: f32, mount: Vec2) -> (Leg, Vec2) {
        let [hip, elbow, hock, toe] = leg;
        let Self {
            at,
            lift,
            plane,
            curl,
            fold,
        } = self;
        // Clear the shelf, then spend only the height still available
        // below the shoulder. Adding the full arc to an uphill step
        // can take the wrist above its own shoulder.
        let room = mount.y - plane.height - hock[1] - 0.098;
        let lift = lift.min(room.max(0.024));
        let up = (lift - leap * 0.651).max(0.);
        let grade = plane.grade * ease(0.1, 0.01, lift) + Vec2::X * curl;
        let cos = (1. + curl * curl).sqrt().recip();
        let pad = Vec2::new(
            at.x + hock[1] * curl * cos,
            plane.height + lift + toe[1] + hock[1] * (1. - cos),
        );
        let axis = Vec2::from(hock) - Vec2::from(toe);
        let joint = Vec2::new(
            at.x + axis.x - 0.25 * up + 0.018 * curl + leap * if hind { 0.036 } else { -0.022 },
            plane.height + lift + hock[1] + 0.17 * up - 0.017 * leap,
        );
        // Measure from the rotated pad centre. A sitting hock folds back
        // along the ground without lengthening the metatarsals as the paw
        // comes forward.
        let normal = (1. + grade.length_squared()).sqrt().recip();
        let centre = pad - toe[1] * Vec2::new(grade.x * normal, 1. - normal);
        let length = axis.length();
        let mut line = joint - centre;
        if fold > 0. {
            let rest = Vec2::new(-length, 0.01 - grade.x * length);
            line = line.lerp(rest, fold * (0.48 + 0.52 * lower));
        }
        let a = len(hip, elbow);
        let b = len(elbow, hock);
        let reach = a + b - 0.004;
        // Unfold the wrist before the scapula needs to glide. Keep a
        // little bend at full extension and at a tight tuck on a ledge.
        let mut axis = line.normalize_or(Vec2::Y);
        let needed = mount - centre;
        let excess = (needed - length * axis).length() - reach;
        if excess > 0. {
            let turn = excess / (0.038 + excess);
            axis = axis
                .lerp(needed.normalize_or(Vec2::Y), turn)
                .normalize_or(axis);
        }
        let wrist = centre + length * axis;
        let mut up = mount - wrist;
        up.y = up.y.max(0.061);
        let extension = up.length().clamp(0.35 * reach, reach);
        let start = wrist + extension * up.normalize_or(Vec2::Y);
        let hinge = knee(start.to_array(), wrist.to_array(), a, b, hind);
        (
            [start.to_array(), hinge, wrist.to_array(), pad.to_array()],
            grade,
        )
    }
}
pub(super) fn len([x, y]: Point, b: Point) -> f32 {
    (x - b[0]).hypot(y - b[1])
}

fn knee([x, y]: Point, end: Point, a: f32, b: f32, hind: bool) -> Point {
    let (dx, dy) = (end[0] - x, end[1] - y);
    let d = dx.hypot(dy).max(0.0001);
    let t = ((a * a - b * b + d * d) / (2. * d)).clamp(0., a);
    let h = (a * a - t * t).max(0.).sqrt() * if hind { 1. } else { -1. };
    [x + (dx * t - dy * h) / d, y + (dy * t + dx * h) / d]
}

pub(super) fn pad(phase: f32, length: f32, stance: f32, height: f32) -> Point {
    let reach = length * stance * 0.5;
    if phase < stance {
        return [reach - phase * length, 0.];
    }
    let u = (phase - stance) / (1. - stance);
    let lift = (u * PI).sin().max(0.);
    // Recover one stride in world space. Subtract the distance the
    // shoulder travels so heel and toe meet stance at ground speed.
    let advance = u * u * (3. - 2. * u) - u * (1. - stance);
    [length * advance - reach, height * lift.powf(1.24)]
}

// Keep alternating strokes even at a gallop. The hind pair starts
// just ahead of the opposite forepaw. Push down and back, then
// tuck the wrist and recover forward close to the chest.
fn paddle(wave: f32, hind: bool, side: f32) -> (Vec2, f32) {
    let stroke = wave + if hind { TAU * 0.61 } else { 0. } + side * PI;
    let (s, c) = stroke.sin_cos();
    let sweep = if hind {
        Vec2::new(-0.056 + 0.144 * c, 0.14 - 0.075 * s - 0.021 * c)
    } else {
        Vec2::new(0.057 + 0.173 * c, 0.154 - 0.09 * s - 0.026 * c)
    };
    (sweep, -0.25 + 0.34 * s + 0.07 * c)
}

fn write_leg(slots: &mut [[f32; 4]], [a, b, c, d]: Leg) {
    slots[0] = [a[0], a[1], b[0], b[1]];
    slots[1] = [c[0], c[1], d[0], d[1]];
}

impl Motion {
    pub(super) fn place_feet(
        &mut self,
        cycle: &Cycle,
        floor: &impl Fn(Vec2) -> Option<f32>,
    ) -> [Placement; 4] {
        let Cycle {
            pivot,
            running,
            length,
            wave,
            moving,
            lower,
            travel,
            distance,
            ..
        } = *cycle;
        let input = &cycle.input;
        let dt = input.dt;
        let beat = &cycle.beat;
        let leap = beat.leap;
        let cat = self.breed.0 == CAT;
        let goat = self.breed.0 == GOAT;
        let stride = length * moving;
        let dropping = input.descent > 0.;
        let tuck_air = ease(0., 0.36, input.descent);
        let mut poses = [Placement::default(); 4];
        // As the walk resolves into diagonal pairs, shorten the
        // overlap. The forefoot leaves room for the hind toes to land.
        let walking = ease(2.16, 0.67, self.speed) * (1. - pivot);
        let stance = (if cat { 0.418 } else { 0.446 }) + 0.171 * walking - 0.16 * running;
        let stance = stance + (0.53 - stance) * pivot;
        let opening = (1. - walking) * 0.032 * (1. - pivot);
        for (i, plant) in poses.iter_mut().enumerate() {
            let hind = i >= 2;
            let other = (i % 2) as f32;
            let toe = self.breed.leg(hind)[3];
            // The order shifts continuously from four beats to diagonal
            // pairs. The gallop leads with one forelimb; goats bound.
            let walk = if hind { 0.75 } else { 0. } + other * 0.5;
            let trot = if hind { 0.5 } else { 0. } + other * 0.5;
            let reach = if goat { 0.07 } else { 0.155 };
            let gallop = if hind { 0.525 } else { 0. } + other * reach;
            let offset = trot + (walk - trot) * walking + (gallop - trot) * running;
            let phase = (self.phase + offset).fract();
            let clearance = if goat {
                0.114
            } else if cat {
                0.077
            } else {
                0.091
            };
            let [along, up] = pad(
                phase,
                length,
                stance,
                clearance * (1. - 0.39 * pivot) + 0.096 * running,
            );
            let water = self.water;
            let placement = if hind {
                (length * stance * 0.5 + 0.096 + toe[0]).max(opening)
            } else {
                opening
            };
            let range = along + placement * toe[0].signum();
            let land = Vec2::new(range, up);
            let (gait, paddle_curl) = if water > 0.0001 {
                let (sweep, curl) = paddle(wave, hind, other);
                (land.lerp(sweep, water), curl * water)
            } else {
                (land, 0.)
            };
            let gait = gait * moving;
            let reach = beat.foot(hind, other, gait);
            let rake = if i == 0 { beat.rake } else { 0. };
            // Tuck one hock at a time while the forelegs bear weight.
            // The same curve runs backwards on standing. The pad rises
            // before moving and settles after it is under the pelvis.
            let tuck_time = self.sit - 0.432 * other;
            let attacking = beat.extension > 0. || beat.plant > 0. || rake > 0.;
            let tuck = hind && lower > 0. && tuck_time > 0.025 && !attacking && water <= 0.02;
            let goal = if water > 0.02 {
                Goal::Free
            } else if attacking || tuck || dropping {
                Goal::Reach
            } else {
                Goal::Stride
            };
            let mut fold = 0.;
            let mut target = reach;
            if dropping {
                // Reach for the landing with the forelegs. Leave the
                // hind feet above the lip while the hips clear it.
                target = if hind {
                    Vec2::new(-0.093 * tuck_air, 0.056 + 0.093 * tuck_air)
                } else {
                    Vec2::new(0.067 + 0.089 * tuck_air, 0.021 + 0.074 * tuck_air)
                };
            } else if tuck {
                fold = ease(0.127, 0.39, tuck_time);
                let swing = ease(0.025, 0.133, tuck_time) * ease(0.498, 0.384, tuck_time);
                // On a quick push-off the chest has already passed over
                // the paw. Don't pull it forward into the trailing wrist.
                target.x = reach.x * (1. - fold) + (0.284 - 0.154 * moving) * fold;
                target.y = reach.y.max(0.059 * swing);
            }
            let home = Vec2::new(toe[0], (1. - 2. * other) * self.breed.half_track());
            let settle = self.rest > if hind == (other == 0.) { 0.12 } else { 0.305 };
            let mut advance = Vec2::X * target.x;
            if goal == Goal::Stride && pivot > 0. {
                // Reach into the turn. Keep left and right pads on their
                // own sides while the hips and shoulders counterstep.
                let step = travel.at(home) / distance.max(1e-6);
                let reach = (step * along * moving).clamp_length_max(0.142);
                let flank = home.y.signum();
                let width = (reach.y * flank).clamp(0.054 - home.y.abs(), 0.093);
                advance = advance.lerp(Vec2::new(reach.x, width * flank), pivot);
            }
            let (at, height) = self.feet[i].place(
                travel,
                Step {
                    home,
                    advance,
                    lift: target.y,
                    phase,
                    stance,
                    stride,
                    dt,
                    goal,
                    settle: settle && lower == 0.,
                },
            );
            let plane = if input.swimming || leap > 0.3 {
                Plane::default()
            } else {
                let support = Plane::fit(at, floor);
                if dropping && support.height < 0. {
                    Plane::default()
                } else {
                    support
                }
            };
            let swing = ((phase - stance) / (1. - stance)).clamp(0., 1.);
            let curl = -0.54
                * (swing * PI * 1.43).sin()
                * (1. - water)
                * (1. - beat.extension)
                * (1. - beat.plant)
                * (1. - rake)
                + paddle_curl
                - 0.45 * rake
                - (if hind { 0.41 } else { 0.18 }) * leap;
            *plant = Placement {
                at,
                lift: height,
                plane,
                curl: curl * ease(0.01, 0.065, height),
                fold,
            };
        }
        poses
    }

    pub(super) fn solve_legs(
        &mut self,
        cycle: Cycle,
        body: Support,
        mut poses: [Placement; 4],
        glance: Vec2,
        mut pose: [[f32; 4]; 16],
        ground: GroundContact,
    ) -> Pose {
        let Cycle {
            shake,
            beat,
            lower,
            travel,
            input,
            ..
        } = cycle;
        let Support {
            front,
            rear,
            gait,
            back,
            ..
        } = body;
        let dropping = input.descent > 0.;
        let leap = beat.leap;
        let mut contacts = [[0.; 4]; 4];
        for hind in [false, true] {
            let rest = self.breed.leg(hind);
            let [hip, _, _, toe] = rest;
            let base = if hind { 2 } else { 0 };
            for side in 0..2 {
                let i = base + side;
                let foot = &mut poses[i];
                let at = foot.at;
                let advance = at.x - toe[0] - 0.284 * foot.fold;
                let expression = [
                    glance.x,
                    glance.y,
                    self.bank + 0.23 * shake.shoulders,
                    self.turn,
                ][i];
                let rise = if hind { rear } else { front };
                // The pelvis comes forward under the ribcage on sitting.
                // Match the shortened spine in the vertex shader.
                // On a steep ascent, sit back a little to open the
                // angle at the knee without sliding a planted pad.
                let tuck = if hind {
                    0.107 - foot.fold * 0.035 * ease(0.4, 0.8, foot.plane.grade.x)
                } else {
                    -0.055
                };
                let mount = Vec2::new(
                    hip[0] + Placement::GLIDE * advance + tuck * lower,
                    hip[1] + rise + self.bank * at.y,
                ) + back.shift(hip.into(), !hind);
                foot.release(rest, mount, gait);
                let load = if dropping {
                    0.
                } else {
                    ease(0.11, 0., foot.lift)
                };
                contacts[i] = [at.x + 0.014, foot.plane.height, at.y, load];
                let (leg, grade) = foot.solve(rest, hind, leap, lower, mount);
                pose[12 + i] = [at.y, grade.x, grade.y, expression];
                write_leg(&mut pose[4 + i * 2..], leg);
            }
        }
        Pose {
            rows: pose,
            spray: shake.spray,
            contacts,
            ground,
            landed: std::array::from_fn(|i| {
                self.feet[i].touchdown(travel.reset || input.swimming, poses[i].lift)
            }),
            progress: beat.t,
        }
    }
}
