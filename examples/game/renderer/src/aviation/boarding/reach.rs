//! Solve each grip in the moving chest frame. The chain is taken from the
//! live skeleton, including all three spine joints and the clavicle.
use super::{arch, ramp, seat, v, Climb, Ignition, Kind, V};
use crate::aviation::{collective, lever_angle, pivot, Part};
use crate::locomotion::bend;
use crate::melee::Rig;
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Quaternion as Q;
use game_sim::mobpit::airfield::Pilot;
#[cfg(not(target_arch = "wasm32"))]
use glam::DQuat as Q;

pub struct Posture {
    pub spine: Q,
    pub neck: Q,
    pub gaze: Q,
    path: Climb,
    start: f64,
    ignition: Ignition,
    pilot: Pilot,
    stick: Q,
}

impl Posture {
    pub fn new(path: Climb, pilot: Pilot, ignition: Ignition, stick: Q) -> Self {
        let t = path.t;
        let start = ramp(0.735, 0.954, t) * ignition.reach;
        let duck = path.duck();
        let latch = ramp(0., 0.127, t) * (1. - ramp(0.169, 0.331, t));
        let closing = ramp(0.575, 0.688, t) * (1. - ramp(0.786, 0.959, t));
        let orientation = crate::aviation::attitude::rotation(pilot);
        let pitch = (orientation * V::X).y;
        let bank = -(orientation * V::Z).y;
        let lean = 0.492 * duck
            + 0.035 * ramp(0.4, 0.85, t)
            + 0.438 * start
            + 0.249 * latch
            + 0.085 * closing;
        let twist = 0.135 * latch - 0.332 * closing - 0.027 * start;
        let roll =
            0.124 * arch(ramp(0.201, 0.411, t)) - 0.104 * closing - 0.102 * bank - 0.207 * start;
        Self {
            path,
            ignition,
            start,
            pilot,
            stick,
            spine: Q::from_rotation_y(twist / 3.)
                * Q::from_rotation_x(lean / 3.)
                * Q::from_rotation_z(roll / 3.),
            neck: Q::from_rotation_x(-0.281 * duck + 0.13 * latch),
            gaze: Q::from_rotation_x(
                0.22 * pitch + 0.129 * start + 0.202 * latch + 0.142 * closing,
            ) * Q::from_rotation_y(
                -0.24 * bank + 0.393 * start - 0.399 * closing - 0.205 * latch,
            ),
        }
    }

    fn control(&self, s: f64) -> V {
        let kind = self.path.kind;
        let heli = kind == Kind::Helicopter;
        let power = heli && s > 0.;
        let grip = if power {
            let pin = pivot(kind, Part::Collective);
            pin + Q::from_rotation_z(lever_angle(self.pilot.power)) * (collective() - pin)
        } else {
            let pin = pivot(kind, Part::Stick);
            pin + self.stick
                * (seat(kind)
                    + v(
                        if heli { 0.4 } else { 0.36 },
                        0.208,
                        if heli { 0. } else { -s * 0.17 },
                    )
                    - pin)
        };
        let key = if s > 0. { self.start } else { 0. };
        grip.lerp(pivot(kind, Part::Starter), key) + v(-0.045, 0.115, -0.056) * arch(key)
    }

    /// Rotate the wrist as the pilot changes between a horizontal
    /// latch, a vertical handle and a flight control. Store the grasp
    /// offset in hand space so it stays inside the curled fingers.
    fn grip(&self, arm: &Arm, from: V) -> Q {
        let s = arm.side;
        let t = self.path.t;
        let key = if s > 0. { self.start } else { 0. };
        let power = self.path.heli() && s > 0.;
        let panel = if power {
            v(-0.39, -0.74, 0.57)
        } else {
            v(-s * 0.48, 0.18, 0.86)
        };
        let upright = if power { V::Z } else { V::Y };
        let thumb = upright.lerp(Q::from_rotation_z(self.ignition.angle) * V::Y, key);
        let controls = if s > 0. {
            ramp(0.604, 0.79, t)
        } else {
            ramp(0.866, 0.997, t)
        };
        let latch = if s > 0. {
            V::Y
        } else {
            V::X.lerp(V::Y, ramp(0.184, 0.385, t))
        };
        let thumb = latch.lerp(thumb, controls);
        let palm = panel.lerp(v(0.25, -0.25, 0.94), key);
        let direction = from
            .normalize_or(V::Z)
            .lerp(palm, controls)
            .normalize_or(V::Z);
        let aim = Q::from_rotation_arc(arm.knuckle.normalize(), direction);
        let across = aim * arm.edge;
        let roll = direction
            .dot(across.cross(thumb))
            .atan2(across.dot(thumb) - direction.dot(across) * direction.dot(thumb));
        Q::from_axis_angle(direction, roll) * aim
    }

    pub fn solve(&self, arm: &Arm, at: V, scale: V) -> [Q; 4] {
        let side = usize::from(arm.side > 0.);
        let rig = arm.rig;
        let target = self.path.hand(arm.side, self.control(arm.side));
        let local = Q::from_rotation_y(-self.path.yaw()) * (target - at);
        let goal = v(-local.z, local.y, local.x) / scale;
        let [low, middle, high, neck, socket] = rig.chain[side];
        let chest = self.spine * self.spine * self.spine;
        let to_clavicle = low + self.spine * (middle + self.spine * high);
        let relative = chest.inverse() * (goal - to_clavicle) - neck;
        let grasp = self.grip(arm, relative - socket);
        let wrist = relative - grasp * arm.station();
        let (a, b) = (rig.upper[side], rig.fore[side]);
        // The clavicle protracts as the arm extends. Keep the elbow
        // slightly bent at full reach and never stretch the bones.
        let distance = (wrist - socket).length();
        let stretch = ramp(
            a.length() + b.length() - 0.083,
            a.length() + b.length() + 0.073,
            distance,
        );
        let forward = Q::from_rotation_arc(socket.normalize(), wrist.normalize_or(V::Z));
        let clavicle = Q::IDENTITY.slerp(forward, stretch * 0.51);
        let pole = v(arm.side * 0.71, -1., -0.1);
        let (upper, fore) = bend(a.length(), b.length(), wrist - clavicle * socket, pole);
        let shoulder = Q::from_rotation_arc(a.normalize(), upper);
        let elbow = Q::from_rotation_arc(b.normalize(), fore);
        let loose = if arm.side > 0. {
            arch(ramp(0.517, 0.797, self.path.t))
        } else {
            arch(ramp(0.224, 0.517, self.path.t))
        };
        let wrist_turn =
            (elbow.inverse() * grasp).slerp(Q::from_rotation_y(arm.side * 0.106), loose * 0.86);
        [
            clavicle,
            clavicle.inverse() * shoulder,
            shoulder.inverse() * elbow,
            wrist_turn,
        ]
    }
}

pub struct Arm<'a> {
    pub rig: &'a Rig,
    pub side: f64,
    pub knuckle: V,
    pub edge: V,
}

impl Arm<'_> {
    fn station(&self) -> V {
        let axis = self.knuckle.normalize();
        let across = (self.edge - axis * self.edge.dot(axis)).normalize();
        axis * 0.071 + axis.cross(across) * (self.side * 0.034)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        motion_bank::{Frame, NAMES},
        rig_fixture,
    };
    #[test]
    fn the_grab_rail_arm_clears_the_first_person_camera() {
        for name in ["kael", "lyra"] {
            let (rig, rest, _) = rig_fixture::player(name);
            let mirror = v(-1., 1., 1.);
            let arm = Arm {
                rig: &rig,
                side: 1.,
                knuckle: rig.knuckle * mirror,
                edge: rig.blade * mirror,
            };
            for kind in [Kind::Helicopter, Kind::Plane] {
                let [x, z] = kind.door();
                let mut path = Climb {
                    kind,
                    t: 0.,
                    from: v(x.into(), 0., z.into()),
                };
                for scale in [V::ONE, v(0.885, 0.934, 0.903), v(1.154, 1.088, 1.13)] {
                    for tick in 15..=51 {
                        path.t = tick as f64 / 100.;
                        let at = path.hips(rest.y * scale.y);
                        let body =
                            Posture::new(path, Pilot::default(), Ignition::default(), Q::IDENTITY);
                        let mut pose = Frame {
                            hips: V::ZERO,
                            q: [Q::IDENTITY; NAMES.len()],
                        };
                        pose.q[1..=3].fill(body.spine);
                        pose.q[10..14].copy_from_slice(&body.solve(&arm, at, scale));
                        let (p, q) = rig_fixture::hand(&rig, 1, &pose, V::ZERO);
                        let local = |point: V| {
                            let r = point * scale;
                            at + Q::from_rotation_y(path.yaw()) * v(r.z, r.y, -r.x)
                        };
                        let wrist = local(p);
                        let elbow = local(p - q * pose.q[13].inverse() * rig.fore[1]);
                        let (eye, _, _) = path.view();
                        let v = elbow - wrist;
                        let closest =
                            wrist + v * ((eye - wrist).dot(v) / v.length_squared()).clamp(0., 1.);
                        let distance = closest
                            .distance(eye)
                            .min(local(p + q * arm.station()).distance(eye));
                        // Allow room for the open fingers and camera near plane.
                        assert!(
                            distance > 0.17,
                            "{name} {kind:?} {scale:?} at {tick}% came within {distance:.3} m"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn both_pilots_grasp_the_latch_jamb_pull_and_controls() {
        for name in ["kael", "lyra"] {
            let (rig, rest, _) = rig_fixture::player(name);
            for kind in [Kind::Helicopter, Kind::Plane] {
                let [x, z] = kind.door();
                let mut path = Climb {
                    kind,
                    t: 0.,
                    from: v(x.into(), 0., z.into()),
                };
                let pilot = Pilot::default();
                let off = Ignition::default();
                let turn = Ignition {
                    reach: 1.,
                    angle: 1.28,
                };
                let cold = Ignition {
                    reach: 1.,
                    angle: 0.,
                };
                for (side, interval, ignition) in [
                    (0, 16..=18, off),
                    (0, 53..=87, off),
                    (1, 27..=37, off),
                    (1, 49..=51, off),
                    (0, 100..=100, off),
                    (1, 100..=100, off),
                    (0, 100..=100, cold),
                    (1, 100..=100, cold),
                    (1, 100..=100, turn),
                ] {
                    let sign = if side == 0 { -1. } else { 1. };
                    let mirror = v(-sign, 1., 1.);
                    let arm = Arm {
                        rig: &rig,
                        side: sign,
                        knuckle: rig.knuckle * mirror,
                        edge: rig.blade * mirror,
                    };
                    for tick in interval {
                        path.t = tick as f64 * 0.01;
                        for scale in [V::ONE, v(0.885, 0.934, 0.903), v(1.154, 1.088, 1.13)] {
                            let at = path.hips(rest.y * scale.y);
                            let body = Posture::new(path, pilot, ignition, Q::IDENTITY);
                            assert!(body.neck.is_finite() && body.gaze.is_finite());
                            let mut pose = Frame {
                                hips: V::ZERO,
                                q: [Q::IDENTITY; NAMES.len()],
                            };
                            pose.q[1..=3].fill(body.spine);
                            let index = 6 + 4 * side;
                            pose.q[index..index + 4].copy_from_slice(&body.solve(&arm, at, scale));
                            let (p, q) = rig_fixture::hand(&rig, side, &pose, V::ZERO);
                            let point = (p + q * arm.station()) * scale;
                            let world =
                                at + Q::from_rotation_y(path.yaw()) * v(point.z, point.y, -point.x);
                            let target = path.hand(sign, body.control(sign));
                            let error = world.distance(target);
                            assert!(error<0.012,"{name} {kind:?} hand {side} at {tick}% size {scale:?} start {} missed by {error:.4} m", ignition.reach);
                        }
                    }
                }
            }
        }
    }
}
