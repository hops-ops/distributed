//! A yard drill is not a second account. The Warden is a mechanical target
//! built and posed in metres, +Z forward like Carry. Its joints and projected
//! shadow fit in one small storage buffer shared with the training shader.
mod shell;
pub use shell::build;

use crate::{firearms::carry::Carry, locomotion::bend};
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as Vector3;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

const HIPS: usize = 0;
const CHEST: usize = 1;
const HEAD: usize = 2;
// Shoulder, forearm, hand, then thigh, shin, shoe. Right, then left.
const ARM: [usize; 2] = [3, 6];
const LEG: [usize; 2] = [9, 12];
const JOINTS: usize = 15;

/// Matches Motor in training.wgsl. The last three rows hold six floor
/// points in room coordinates, ordered by adjacent pairs of joints.
pub type Palette = [[f32; 4]; 2 + 2 * JOINTS + 3];

#[derive(Default)]
pub struct Warden {
    last: Option<Vec2>,
    walk: Vec2,
    fallen: f32,
    health: f32,
    hit: f32,
}

pub struct Step {
    pub at: [f32; 2],
    pub facing: f32,
    pub gait: [f32; 2],
    pub carry: Carry,
    pub hp: f32,
    pub dt: f32,
    pub reduced: bool,
}

fn joint(out: &mut Palette, id: usize, p: Vec3, q: Quat, scale: f32) {
    out[2 + 2 * id] = q.to_array();
    out[3 + 2 * id] = [p.x, p.y, p.z, scale];
}

// The same pole solver as the skinned players. The small telescoping
// cylinders keep both ends seated even at full extension or high aim.
fn limb(out: &mut Palette, id: usize, a: Vec3, b: Vec3, pole: Vec3, lengths: [f32; 2]) {
    let v = |p: Vec3| Vector3::from_array(p.as_dvec3().to_array());
    let (upper, _) = bend(lengths[0].into(), lengths[1].into(), v(b - a), v(pole));
    let elbow = a + Vec3::from_array(upper.to_array().map(|n| n as f32)) * lengths[0];
    for (i, (start, end)) in [(a, elbow), (elbow, b)].into_iter().enumerate() {
        let axis = end - start;
        let turn = Quat::from_rotation_arc(Vec3::NEG_Y, axis.normalize_or(Vec3::NEG_Y));
        joint(out, id + i, start, turn, axis.length() / lengths[i]);
    }
}

impl Warden {
    pub fn pose(&mut self, s: Step) -> Palette {
        let mut out = [[0.; 4]; 2 + 2 * JOINTS + 3];
        let at = Vec2::from_array(s.at);
        let travel = at - self.last.replace(at).unwrap_or(at);
        let dt = s.dt.clamp(0.001, 0.10);
        let following = 1. - (-dt * 19.).exp();
        let forward = Vec2::from_angle(s.facing);
        let left = forward.perp();
        // A reset to the start box is not a stride.
        if travel.length() > 1. || (self.health <= 0. && s.hp > 0.) {
            self.fallen = 0.;
            self.walk = Vec2::ZERO;
            self.hit = 0.;
        } else {
            let velocity = Vec2::new(travel.dot(left), travel.dot(forward)) / dt;
            self.walk = self
                .walk
                .lerp((velocity / 1.8).clamp_length_max(1.), following);
        }
        if s.hp <= 0. {
            self.fallen += (1. - self.fallen) * (1. - (-dt * 8.).exp());
        }
        self.hit = if s.hp < self.health && !s.reduced {
            1.
        } else {
            self.hit * (-dt * 12.).exp()
        };
        self.health = s.hp;
        let carry = s.carry;
        let aim = carry.aim as f32;
        let reload = carry.reload as f32;
        let kick = carry.kick as f32;
        let dropped = self.fallen;
        out[0] = [at.x, at.y, 1., self.hit];
        out[1] = [aim, reload, if s.reduced { 0. } else { kick }, 1. - dropped];

        let [cycle, reach] = s.gait;
        let bounce = self.walk.length() * (cycle * TAU * 2.).cos();
        let hips = Vec3::new(0., 0.876 - 0.014 * bounce - 0.49 * dropped, -0.02);
        let twist = Quat::from_rotation_y(-0.15 - 0.16 * aim)
            * Quat::from_rotation_x(0.048 + 0.92 * dropped - kick * 0.09);
        let chest = hips + Vec3::Y * 0.10;
        let head = chest + twist * Vec3::new(0., 0.62, 0.016);
        let nod =
            Quat::from_rotation_x(-0.54 * carry.pitch as f32 + 1.18 * dropped + 0.16 * reload);
        joint(&mut out, HIPS, hips, Quat::IDENTITY, 1.);
        joint(&mut out, CHEST, chest, twist, 1.);
        joint(&mut out, HEAD, head, nod, 1.);

        let (grip, turn) = carry.transform();
        let wrists = carry.wrists();
        let mut shoes = [Vec3::ZERO; 2];
        for (i, side) in [-1., 1.].into_iter().enumerate() {
            let shoulder = chest + twist * Vec3::new(side * 0.207, 0.412, 0.);
            let grip_at = Vec3::from_array(wrists[i].to_array().map(|n| n as f32));
            let rest = hips + Vec3::new(side * 0.24, -0.12, 0.29);
            let wrist = grip_at.lerp(rest, dropped);
            limb(
                &mut out,
                ARM[i],
                shoulder,
                wrist,
                Vec3::new(side * 0.55, -1., -0.43),
                [0.294, 0.288],
            );
            let q = Quat::from_array(turn.to_array().map(|n| n as f32));
            joint(&mut out, ARM[i] + 2, wrist, q, 1.);
            let phase = (cycle + 0.5 * i as f32).fract();
            let swing = (phase - 0.5).max(0.) * 2.;
            let along = if phase < 0.5 {
                0.5 - phase * 2.
            } else {
                -0.5 * (swing * PI).cos()
            };
            let step = self.walk * along * reach;
            let lift = 0.139 * self.walk.length() * (swing * PI).sin();
            let shoe = Vec3::new(side * 0.131 + step.x, 0.075 + lift, step.y + 0.05 * side);
            let upper = hips + Vec3::X * (side * 0.098);
            limb(
                &mut out,
                LEG[i],
                upper,
                shoe,
                Vec3::new(side * 0.25, 0., 1.),
                [0.407, 0.422],
            );
            let q = Quat::from_rotation_y(side * 0.12) * Quat::from_rotation_x(lift * 2.65);
            joint(&mut out, LEG[i] + 2, shoe, q, 1.);
            shoes[i] = shoe;
        }

        // Project once per frame. Two vec2s per record fit in a WGSL vec4.
        let cast =
            |p: Vec3| at + p.x * left + p.z * forward + p.y * Vec2::from_array(super::light::SLOPE);
        let muzzle = grip + turn * Vector3::Z * (f64::from(carry.kit.sockets().muzzle) * 0.001);
        let end = Vec3::from_array(muzzle.to_array().map(|n| n as f32)).lerp(head, dropped);
        for (slot, [a, b]) in out[2 + 2 * JOINTS..].iter_mut().zip([
            [head, hips],
            shoes,
            [chest + twist * Vec3::Y * 0.37, end],
        ]) {
            let (a, b) = (cast(a), cast(b));
            *slot = [a.x, a.y, b.x, b.y];
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firearms::Kit;
    use game_sim::mobpit::arms::regions::{regions, Stance};

    fn fixture() -> Step {
        Step {
            at: [-4., 5.],
            facing: 0.,
            gait: [0., 0.],
            carry: Carry {
                kit: Kit::checked(4, 0, 3).unwrap(),
                ..Carry::default()
            },
            hp: 100.,
            dt: 1. / 60.,
            reduced: false,
        }
    }

    fn origin(out: &Palette, id: usize) -> Vec3 {
        let [x, y, z, _] = out[3 + 2 * id];
        Vec3::new(x, y, z)
    }

    #[test]
    fn one_indexed_draw_reaches_every_motor_and_keeps_the_head_in_the_scoring_zone() {
        let (m, uv) = build();
        let out = Warden::default().pose(fixture());
        assert!(m.indices.len() / 3 < 5000);
        assert_eq!(m.positions.len(), m.colors.len());
        assert_eq!(m.positions.len() / 3, uv.len() / 2);
        let mut used = [false; JOINTS];
        for face in m.indices.as_chunks::<3>().0 {
            let joint = uv[2 * face[0] as usize + 1];
            assert!(face.iter().all(|i| uv[2 * (*i as usize) + 1] == joint));
            used[joint as usize] = true;
        }
        assert!(used.into_iter().all(|v| v));
        let head = regions(Stance::Standing, 1.74, 0.).capsules[0];
        let centre = origin(&out, HEAD);
        assert!((centre.y - (head.a[2] + head.b[2]) * 0.5).abs() < 0.02);
        assert!((centre.z - head.a[0]).abs() < 0.02);
        let mut bounds = [f32::INFINITY, f32::NEG_INFINITY];
        for (xyz, uv) in m
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .zip(uv.as_chunks::<2>().0)
        {
            let id = uv[1] as usize;
            let q = Quat::from_array(out[2 + 2 * id]);
            let mut p = Vec3::from_slice(xyz);
            p.y *= out[3 + 2 * id][3];
            let world = origin(&out, id) + q * p;
            assert!(world.is_finite() && world.distance(Vec3::Y * 0.9) < 1.25);
            bounds[0] = bounds[0].min(world.y);
            bounds[1] = bounds[1].max(world.y);
        }
        assert!(
            bounds[0].abs() < 0.006 && (bounds[1] - 1.74).abs() < 0.03,
            "{bounds:?}"
        );
    }

    #[test]
    fn wrists_follow_the_same_carbine_during_aim_kick_and_reload() {
        let mut actor = Warden::default();
        for i in 0..240 {
            let mut step = fixture();
            step.at[0] += i as f32 * 0.055;
            step.facing = i as f32 * 0.059;
            step.gait = [(i as f32 * 0.04).fract(), 0.82];
            step.carry.aim = f64::from(i > 30 && i < 160);
            step.carry.reload = f64::from(i > 160);
            step.carry.kick = f64::from(i % 15 == 0);
            step.carry.pitch = (i as f64 * 0.04).sin() * 0.53;
            let wrists = step.carry.wrists();
            let out = actor.pose(step);
            assert!(out.iter().flatten().all(|v| v.is_finite()));
            for id in 0..JOINTS {
                assert!(Quat::from_array(out[2 + 2 * id]).is_normalized());
            }
            for (hand, arm) in wrists.into_iter().zip(ARM) {
                let wrist = origin(&out, arm + 2);
                assert!(wrist.as_dvec3().distance(hand) < 1e-5);
                let forearm = origin(&out, arm + 1);
                let q = Quat::from_array(out[2 + 2 * (arm + 1)]);
                let scale = out[3 + 2 * (arm + 1)][3];
                assert!((forearm - q * Vec3::Y * 0.288 * scale).distance(wrist) < 0.001);
            }
        }
    }

    #[test]
    fn a_reset_clears_damage_motion_and_lights_before_the_next_drill() {
        let mut actor = Warden::default();
        let rest = actor.pose(fixture());
        let mut hurt = fixture();
        hurt.hp = 40.;
        assert_eq!(actor.pose(hurt)[0][3], 1.);
        for _ in 0..60 {
            actor.pose(Step {
                hp: 0.,
                ..fixture()
            });
        }
        let down = actor.pose(Step {
            hp: 0.,
            ..fixture()
        });
        assert!(down[1][3] < 0.01 && origin(&down, HEAD).y < 0.96);
        assert_eq!(rest, actor.pose(fixture()));
        assert_eq!(
            actor.pose(Step {
                hp: 50.,
                reduced: true,
                ..fixture()
            })[0][3],
            0.
        );
    }
}
