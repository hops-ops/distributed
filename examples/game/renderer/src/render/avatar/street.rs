//! A street encounter temporarily drives the resident's existing skeleton.
//! Blend from the last displayed frame, including fingers and twist bones,
//! so starting or ending a move never inserts a separate idle pose.
use super::super::{BufferGeometry, Vector3};
use super::{dynamics::anchor, error, Arc, Avatar, NodeKind, Object3D, Quaternion, Scene};
use crate::locomotion::transition::{Root, Turn};

#[derive(Default)]
pub(super) struct Street {
    pub active: bool,
    pub time: f64,
    transition: Option<Transition>,
    sleeves: [[f32; 4]; 2],
    shield: Option<(Object3D, Arc<BufferGeometry>)>,
}

pub(super) struct Transition {
    mount: Object3D,
    hips: Object3D,
    turn: Turn,
    joints: Vec<(Object3D, Vector3, Quaternion)>,
    sleeves: [[f32; 4]; 2],
}

fn roots(scene: &Scene, mount: Object3D, hips: Object3D) -> Result<(Root, Root), String> {
    let node = scene.get(mount).map_err(error)?;
    let outer = Root {
        at: node.position,
        q: node.quaternion,
    };
    let (at, q) = anchor(scene, hips, Some(mount), Vector3::ZERO)?;
    Ok((outer, Root { at, q }))
}

impl Transition {
    pub(super) fn capture(avatar: &Avatar, scene: &Scene, active: bool) -> Result<Self, String> {
        let mut ids = avatar.practice_joints(scene)?;
        // The sword tilt and shield pronation socket are part of the pose as
        // well. Do not visit the accessory meshes mounted below the sockets.
        let count = ids.len();
        for i in 0..count {
            for &child in scene.get(ids[i]).map_err(error)?.children() {
                if scene.get(child).map_err(error)?.name.starts_with("Socket_") {
                    ids.push(child);
                }
            }
        }
        let mount = avatar.mount;
        let hips = avatar.travel.hips;
        let (outer, inner) = roots(scene, mount, hips)?;
        let joints = ids
            .into_iter()
            .filter(|id| *id != hips)
            .map(|id| {
                let node = scene.get(id).map_err(error)?;
                Ok((id, node.position, node.quaternion))
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            mount,
            hips,
            turn: Turn::new(outer.compose(inner), active),
            joints,
            sleeves: avatar.street.sleeves,
        })
    }
}

impl Street {
    pub(super) fn begin(&mut self, active: bool, transition: Option<Transition>) {
        self.active = active;
        self.transition = transition;
    }

    pub(super) fn advance(&mut self, dt: f64, age: u8, rising: bool) {
        self.time = crate::sparring::street::fall_time(self.time, dt, age, rising);
        if let Some(transition) = &mut self.transition {
            if transition.turn.advance(dt) {
                self.transition = None;
            }
        }
    }

    pub(super) fn joints(&mut self, scene: &mut Scene) -> Result<(), String> {
        if let Some(transition) = &mut self.transition {
            let (outer, inner) = roots(scene, transition.mount, transition.hips)?;
            let pose = transition.turn.fit(outer, inner);
            let weight = transition.turn.weight;
            let mount = scene.get_mut(transition.mount).map_err(error)?;
            mount.position = pose.at;
            mount.quaternion = pose.q;
            mount.matrix_world_needs_update = true;
            for &(id, position, rotation) in &transition.joints {
                let node = scene.get_mut(id).map_err(error)?;
                node.position = position.lerp(node.position, weight);
                node.quaternion = rotation.slerp(node.quaternion, weight);
                node.matrix_world_needs_update = true;
            }
        }
        Ok(())
    }

    // Sleeve controls are measured before the skin splits the arm twist.
    // Fade them over the same interval as the visible shoulder and elbow.
    pub(super) fn sleeves(&mut self, mut next: [[f32; 4]; 2]) -> [[f32; 4]; 2] {
        if let Some(transition) = &self.transition {
            for (target, from) in next
                .as_flattened_mut()
                .iter_mut()
                .zip(transition.sleeves.as_flattened())
            {
                *target = from + (*target - from) * transition.turn.weight as f32;
            }
        }
        self.sleeves = next;
        next
    }

    pub(super) fn fit_shield(
        &mut self,
        scene: &mut Scene,
        shown: &[Object3D],
        body: &crate::sparring::Body<'_>,
    ) -> Result<(), String> {
        if self.shield.is_some() {
            return Ok(());
        }
        for &id in shown {
            let node = scene.get_mut(id).map_err(error)?;
            if node.name != "shield_2_Leather" {
                continue;
            }
            let NodeKind::Mesh(mesh) = &mut node.kind else {
                continue;
            };
            let original = mesh.geometry.clone();
            let geometry = Arc::make_mut(&mut mesh.geometry);
            let Some(super::super::Attribute::F32(p)) = geometry.attributes.get_mut("position")
            else {
                return Err("missing street shield brackets".into());
            };
            crate::sparring::fit_straps(body, p.array_mut());
            geometry.bounding_box = None;
            geometry.bounding_sphere = None;
            self.shield = Some((id, original));
        }
        Ok(())
    }

    pub(super) fn restore_shield(&mut self, scene: &mut Scene) -> Result<(), String> {
        if let Some((id, original)) = self.shield.take() {
            if let NodeKind::Mesh(mesh) = &mut scene.get_mut(id).map_err(error)?.kind {
                mesh.geometry = original;
            }
        }
        Ok(())
    }
}
