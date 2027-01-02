//! Confirmed firearm pose in the avatar's local frame (+Z forward, +X left).
//! All peers, including the capsule fallback, use these same grip transforms.
use super::Kit;
use crate::{
    locomotion::bend,
    melee::{align, Rig},
    motion_bank::Frame,
};
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion as Q, Vector3 as V};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Q, DVec3 as V};

#[derive(Default, Clone, Copy)]
pub struct Carry {
    pub kit: Kit,
    pub pitch: f64,
    pub lean: f64,
    pub crouch: f64,
    pub crawl: f64,
    pub aim: f64,
    pub lowered: f64,
    pub reload: f64,
    pub kick: f64,
}

impl Carry {
    pub fn read(arms: u32, ammo: u32) -> Option<Self> {
        let stance = arms >> 13 & 3;
        Some(Self {
            kit: Kit::checked((arms & 15) as u8, (arms >> 4) as u8, ammo >> 28)?,
            pitch: f64::from(arms >> 18 & 255) / 85. - 1.5,
            lean: (f64::from(arms >> 15 & 7) - 3.).clamp(-3., 3.) / 3.,
            crouch: f64::from(stance == 1),
            crawl: f64::from(stance == 2),
            aim: f64::from(arms >> 12 & 1),
            lowered: f64::from(stance == 3 || arms & (1 << 30) != 0),
            reload: f64::from(arms >> 28 & 1),
            kick: f64::from(arms >> 26 & 3) / 3.,
        })
    }

    pub fn follow(&mut self, target: Self, dt: f64) {
        let t = 1. - (-dt * 17.).exp();
        self.kit = target.kit;
        self.pitch += (target.pitch - self.pitch) * t;
        self.lean += (target.lean - self.lean) * t;
        self.crouch += (target.crouch - self.crouch) * t;
        self.crawl += (target.crawl - self.crawl) * t;
        self.aim += (target.aim - self.aim) * t;
        self.lowered += (target.lowered - self.lowered) * t;
        self.reload += (target.reload - self.reload) * t;
        self.kick = self.kick.max(target.kick) * (-dt * 11.).exp();
    }

    /// The next rocket is not in the tube yet.
    pub fn empty(self) -> bool {
        self.kit.slot == 9 && self.reload > 0.5
    }

    pub fn transform(self) -> (V, Q) {
        let turn = Q::from_rotation_y(self.lowered * 0.55 + self.reload * 0.37)
            * Q::from_rotation_x(
                -self.pitch - self.kick * 0.08 + self.lowered * 0.43 - self.reload * 0.45
                    + (1. - self.aim) * 0.1,
            )
            * Q::from_rotation_z(self.lean * 0.12 - self.reload * 0.7);
        // A tube lies on the shoulder beside the head, in both stances.
        let launcher = self.kit.slot == 9;
        let (side, up, raise) = if launcher {
            (-0.19, 1.47, 0.02)
        } else {
            (-0.132 + self.aim * 0.053, 1.353, 0.108)
        };
        let pivot = V::new(
            side - self.lean * 0.39,
            up + self.aim * raise
                - self.crouch * 0.36
                - self.crawl * 0.90
                - self.lowered * 0.092
                - self.reload * 0.09,
            self.crawl * 0.32 - self.crouch * 0.02,
        );
        let reach = match self.kit.slot {
            2 => 0.45,
            9 => 0.19,
            _ => 0.256,
        };
        (pivot + turn * V::Z * (reach - 0.053 * self.kick), turn)
    }

    pub fn wrists(self) -> [V; 2] {
        let (at, q) = self.transform();
        let support = if self.kit.slot == 2 {
            V::new(0.06, -0.083, -0.04)
        } else {
            V::new(
                0.037,
                if self.kit.slot == 9 { -0.006 } else { -0.043 },
                f64::from(self.kit.sockets().support) / 1000. - 0.06,
            )
        };
        [
            at + q * V::new(-0.028, -0.059, -0.088),
            at + q * support.lerp(V::new(0.06, -0.15, 0.065), self.reload),
        ]
    }

    /// Blend the spine into the line of aim, then solve each two-bone chain
    /// after locomotion so the support hand stays on the actual fore-end.
    pub fn pose(self, rig: &Rig, frame: &mut Frame, hips: &mut V, stature: V) {
        let low = self.crouch * 0.36 + self.crawl * 0.75;
        hips.y -= low;
        hips.x -= self.lean * 0.13;
        hips.z -= self.crawl * 0.08 + self.crouch * 0.105;
        frame.q[0] = Q::from_rotation_x(self.crawl * 1.4) * frame.q[0].slerp(Q::IDENTITY, 0.65);
        let bend_spine = 0.11 + 0.135 * self.crouch - self.crawl * 0.45 - self.pitch * 0.36;
        let spine_turn = Q::from_rotation_z(self.lean * 0.21)
            * Q::from_rotation_y(-0.075)
            * Q::from_rotation_x(bend_spine / 3.);
        for joint in &mut frame.q[1..=3] {
            *joint = spine_turn * joint.slerp(Q::IDENTITY, 0.84);
        }
        let head = Q::from_rotation_y(0.115)
            * Q::from_rotation_x(-0.55 * (bend_spine + self.crawl * 1.40 + self.pitch * 0.82));
        frame.q[4] = head;
        frame.q[5] = head;
        let (_, turn) = self.transform();
        for (side, target) in self.wrists().into_iter().enumerate() {
            let joint = 6 + 4 * side;
            let sign = if side == 0 { -1. } else { 1. };
            frame.q[joint] = Q::from_rotation_y(-sign * 0.24);
            let mut parent = Q::IDENTITY;
            let mut socket = *hips;
            for (i, offset) in [0, 1, 2, 3, joint].into_iter().zip(rig.chain[side]) {
                parent *= frame.q[i];
                socket += parent * offset;
            }
            let upper = rig.upper[side];
            let fore = rig.fore[side];
            let (a, b) = bend(
                upper.length(),
                fore.length(),
                target / stature - socket,
                V::new(sign * 0.75, -1., -0.36),
            );
            let arm = align(upper, fore, a, b);
            let elbow = align(fore, upper, b, a);
            let mirror = V::new(-sign, 1., 1.);
            let thumb = if side == 0 {
                V::Y
            } else {
                V::new(0.27, 0.9, 0.)
            };
            let wrist = align(
                rig.knuckle * mirror,
                rig.blade * mirror,
                turn * V::new(-sign * 0.32, 0.16, 1.),
                turn * thumb,
            );
            frame.q[joint + 1] = parent.inverse() * arm;
            frame.q[joint + 2] = arm.inverse() * elbow;
            frame.q[joint + 3] = elbow.inverse() * wrist;
        }
    }
}
