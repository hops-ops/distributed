//! The wardrobe scales a model after the shared, metre-space solver runs.
//! Invert that transform at contacts so a bigger jacket, taller shoulder
//! or longer stride cannot carry the grip or a planted shoe with the hip.
use super::{smooth, spacing, Body, Equipment, Pose, Q, V};
use crate::{anatomy::Limb, locomotion::bend};

#[derive(Clone, Copy)]
pub(super) struct Model {
    hip: V,
    scale: V,
}

impl Model {
    pub(super) fn new(rig: &Body<'_>, pose: &Pose, scale: V) -> Self {
        Self {
            hip: (rig.rest + pose.frame.hips).with_y(0.),
            scale,
        }
    }

    pub(super) fn local(self, point: V) -> V {
        self.hip + (point - self.hip) / self.scale
    }

    pub(super) fn world(self, point: V) -> V {
        // paired_pose cancels horizontal scaling of the pelvis itself.
        self.hip + (point - self.hip) * self.scale
    }
}

pub(super) fn fit_outfits(rigs: &[Body<'_>; 2], actors: &mut [Pose; 2], scales: [V; 2]) {
    if actors.iter().any(|p| p.knocked_out) {
        return;
    }
    let models = [0, 1].map(|i| Model::new(&rigs[i], &actors[i], scales[i]));
    // Read both original poses before moving either arm.
    let shapes = std::array::from_fn::<_, 2, _>(|i| spacing::inner(&rigs[i], &actors[i]));
    for (i, pose) in actors.iter_mut().enumerate() {
        let rig = &rigs[i];
        let model = models[i];
        for side in 0..2 {
            if pose.equipment == Equipment::None {
                let arm = rig.arm(pose, side);
                let point = arm.hand + arm.wrist * arm.grip;
                let gap = shapes[1 - i]
                    .iter()
                    .flatten()
                    .map(|part| part.closest(point).distance(point) - part.radius)
                    .fold(f64::INFINITY, f64::min);
                // A continuous weight across adjacent capsules, without
                // switching targets as a palm slides from shoulder to arm.
                let weight = 1. - smooth((gap - 0.055) / 0.16);
                let adjust = (models[1 - i].world(point) - model.world(point)) / model.scale;
                let shift = adjust.clamp_length_max(0.24) * weight;
                if shift.length_squared() > 1e-10 {
                    let reach = arm.hand - arm.socket;
                    let goal = reach + shift;
                    // Parallel transport the bend plane. Reusing the old
                    // elbow as a fixed pole can flip a near-straight arm.
                    let turn = Q::from_rotation_arc(
                        reach.normalize(),
                        goal.normalize_or(reach.normalize()),
                    );
                    let (a, b) = bend(
                        rig.arms.upper[side].length(),
                        rig.arms.fore[side].length(),
                        goal,
                        turn * (arm.elbow - arm.socket),
                    );
                    rig.place_arm(pose, side, arm, a, b);
                }
            }
            let weight = 1. - smooth((pose.soles[side].y - 0.015) / 0.095);
            if weight <= 0. || (model.scale.x == 1. && model.scale.z == 1.) {
                continue;
            }
            let leg = rig.legs[side];
            let k = 14 + 4 * side;
            let q = &pose.frame.q;
            let span = q[0] * q[k] * (leg.thigh + q[k + 1] * leg.shin);
            let ankle = rig.rest + pose.frame.hips + q[0] * leg.socket + span;
            let delta = (ankle - model.world(ankle)).with_y(0.) / model.scale;
            rig.set_ankle(pose, side, span + delta.clamp_length_max(0.068) * weight);
            Limb::leg(leg).constrain(&mut pose.frame.q[k..k + 3]);
        }
        rig.floor(pose);
    }
}
