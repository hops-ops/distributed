//! A brief glint follows the actual cutting edge through the contact frames.
//! Sample the final hand after IK. Reproject the history into the moving
//! model to keep the trail in world space even during a turn or room cut.
use super::super::{
    mesh_from, Attribute, BufferAttribute, Material, Mesh, MeshBasicMaterial, Side, Vector3,
    ROOM_SIZE,
};
use super::{error, Arc, NodeKind, Object3D, Quaternion, Scene, FRAC_PI_2};
use std::collections::VecDeque;

struct Edge {
    age: f64,
    tip: Vector3,
    direction: Vector3,
}

pub(super) struct Trail {
    model: Object3D,
    hand: Object3D,
    tip: Vector3,
    direction: Vector3,
    samples: VecDeque<Edge>,
    mesh: Option<Object3D>,
}

impl Trail {
    pub fn new(scene: &Scene, model: Object3D, nodes: &[Object3D]) -> Result<Self, String> {
        let find = |name: &str| {
            nodes
                .iter()
                .copied()
                .find(|id| scene.get(*id).is_ok_and(|n| n.name == name))
                .ok_or_else(|| format!("missing blade joint {name}"))
        };
        let offset = |name| scene.get(find(name)?).map(|j| j.position).map_err(error);
        // Same knuckle basis and dimensions as Vesper's fitted sword.
        let grip = offset("right_hand_middle_1")?.normalize();
        let edge = offset("right_hand_index_1")? - offset("right_hand_pinky_1")?;
        let direction = (edge - grip * edge.dot(grip)).normalize();
        let tip = grip * 0.071 - grip.cross(direction) * 0.034 + direction * 0.913;
        Ok(Self {
            model,
            hand: find("right_hand")?,
            tip,
            direction,
            samples: VecDeque::new(),
            mesh: None,
        })
    }

    pub fn update(
        &mut self,
        scene: &mut Scene,
        entity: &super::super::Drawn,
        motion: &crate::locomotion::Motion,
    ) -> Result<(), String> {
        if entity.held {
            return Ok(());
        }
        let age = motion.attack_time.unwrap_or(0.);
        if entity.dead || !(0.074..0.248).contains(&age) {
            if !self.samples.is_empty() {
                self.samples.clear();
                if let Some(mesh) = self.mesh {
                    scene.get_mut(mesh).map_err(error)?.visible = false;
                }
            }
            return Ok(());
        }
        let origin = Vector3::new(entity.rx as f64, 0., -f64::from(entity.ry))
            * f64::from(ROOM_SIZE)
            + Vector3::new(entity.x.into(), entity.z.into(), -f64::from(entity.y));
        let yaw = Quaternion::from_rotation_y(motion.heading + FRAC_PI_2);
        let mut current = Some(self.hand);
        let (mut tip, mut direction) = (self.tip, self.direction);
        while let Some(id) = current {
            if id == self.model {
                break;
            }
            let joint = scene.get(id).map_err(error)?;
            tip = joint.position + joint.quaternion * tip;
            direction = joint.quaternion * direction;
            current = joint.parent();
        }
        tip = origin + yaw * tip;
        self.samples
            .retain(|s| s.age < age && age - s.age <= 0.085 && tip.distance_squared(s.tip) < 10.);
        if age < 0.176 {
            self.samples.push_back(Edge {
                age,
                tip,
                direction: yaw * direction,
            });
        }
        if self.samples.len() < 2 {
            if let Some(mesh) = self.mesh {
                scene.get_mut(mesh).map_err(error)?.visible = false;
            }
            return Ok(());
        }
        let count = self.samples.len();
        let mut positions = Vec::with_capacity(count * 12);
        let mut colors = Vec::with_capacity(count * 16);
        let mut indices = Vec::with_capacity((count - 1) * 18);
        for (i, sample) in self.samples.iter().enumerate() {
            let fade = (1. - (age - sample.age) / 0.085).powi(2);
            for (depth, color, alpha) in [
                (0., [0.8, 0.98, 1.], 0.),
                (0.024, [0.87, 1., 1.], 0.9),
                (0.052, [0.34, 0.88, 1.], 0.34),
                (0.48, [0.09, 0.42, 0.75], 0.),
            ] {
                let p = yaw.inverse() * (sample.tip - origin - sample.direction * (depth * fade));
                positions.extend(p.to_array().map(|v| v as f32));
                colors.extend(color);
                colors.push((fade * alpha) as f32);
            }
            if i > 0 {
                let start = (i as u32 - 1) * 4;
                for j in start..start + 3 {
                    indices.extend([j, j + 1, j + 4, j + 4, j + 1, j + 5]);
                }
            }
        }
        let mut strip = mesh_from(positions, vec![0.; count * 8], indices)?;
        strip.set_attribute(
            "color",
            Attribute::F32(BufferAttribute::new(colors, 4, false).map_err(error)?),
        );
        if let Some(id) = self.mesh {
            let node = scene.get_mut(id).map_err(error)?;
            if let NodeKind::Mesh(m) = &mut node.kind {
                m.geometry = Arc::new(strip);
            }
            node.visible = true;
        } else {
            let mut mat = MeshBasicMaterial::default();
            mat.properties.transparent = true;
            mat.properties.vertex_colors = true;
            mat.properties.depth_write = false;
            mat.properties.side = Side::Double;
            let mesh = Mesh::new(Arc::new(strip), Arc::new(Material::Basic(mat)));
            let id = scene.insert(NodeKind::Mesh(mesh));
            scene.add(self.model, id).map_err(error)?;
            self.mesh = Some(id);
        }
        Ok(())
    }
}
