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
    contact: (Object3D, Vector3),
    sparks: Option<Object3D>,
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
        let hand = find("right_hand")?;
        let shield = nodes
            .iter()
            .any(|id| scene.get(*id).is_ok_and(|n| n.name.starts_with("Shield_")));
        // A shield is strapped to the forearm. A sword intercepts the blow
        // on the strong half of the blade. Both use the fitted weapon basis.
        let contact = if shield {
            let arm = offset("left_elbow")?;
            let fore = offset("left_hand")?;
            (
                find("left_elbow")?,
                fore * 0.58 + fore.cross(arm).normalize() * 0.24,
            )
        } else {
            (hand, tip - direction * 0.55)
        };
        Ok(Self {
            contact,
            sparks: None,
            model,
            hand,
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
        melee: &crate::melee::Melee,
        reduced: bool,
    ) -> Result<(), String> {
        if reduced || entity.dead {
            self.samples.clear();
            for mesh in [self.mesh, self.sparks].into_iter().flatten() {
                scene.get_mut(mesh).map_err(error)?.visible = false;
            }
            return Ok(());
        }
        if entity.held {
            return Ok(());
        }
        let age = motion.attack_time.unwrap_or(0.) - if melee.cut() == 3 { 0.026 } else { 0. };
        if let Some((kind @ (3 | 4), t)) = melee.contact().filter(|(_, t)| *t < 0.225) {
            let (center, _) = self.transform(scene, self.contact.0, self.contact.1, Vector3::Z)?;
            self.impact(scene, center, t, kind == 4)?;
        } else if let Some(id) = self.sparks {
            scene.get_mut(id).map_err(error)?.visible = false;
        }
        if !(0.055..0.258).contains(&age) {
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
        let (mut tip, direction) = self.transform(scene, self.hand, self.tip, self.direction)?;
        tip = origin + yaw * tip;
        self.samples
            .retain(|s| s.age < age && age - s.age <= 0.085 && tip.distance_squared(s.tip) < 10.);
        if age < 0.19 {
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
            let tint = match melee.cut() {
                3 => [1., 0.57, 0.15],
                2 => [0.67, 0.52, 1.],
                _ => [0.34, 0.88, 1.],
            };
            for (depth, color, alpha) in [
                (0., [0.8, 0.98, 1.], 0.),
                (0.024, [0.87, 1., 1.], 0.9),
                (0.065, tint, 0.46),
                (0.52, tint, 0.),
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
        draw(
            scene,
            self.model,
            &mut self.mesh,
            positions,
            colors,
            indices,
        )
    }

    fn transform(
        &self,
        scene: &Scene,
        joint: Object3D,
        mut tip: Vector3,
        mut direction: Vector3,
    ) -> Result<(Vector3, Vector3), String> {
        let mut current = Some(joint);
        while let Some(id) = current {
            if id == self.model {
                break;
            }
            let joint = scene.get(id).map_err(error)?;
            tip = joint.position + joint.quaternion * tip;
            direction = joint.quaternion * direction;
            current = joint.parent();
        }
        Ok((tip, direction))
    }

    // Thin tapered shards. A successful timed beat throws a longer fan of
    // sparks than a held block. No particles until a contact is confirmed.
    fn impact(
        &mut self,
        scene: &mut Scene,
        center: Vector3,
        t: f64,
        parry: bool,
    ) -> Result<(), String> {
        let count = if parry { 17 } else { 9 };
        let mut positions = Vec::with_capacity(count * 12);
        let mut colors = Vec::with_capacity(count * 16);
        let mut indices = Vec::with_capacity(count * 6);
        let fade = 1. - t / 0.225;
        for i in 0..count {
            let (s, c) = (i as f64 * 2.4).sin_cos();
            let axis = Vector3::new(c, s, 0.2 + 0.34 * (i % 3) as f64).normalize();
            let delta = Vector3::new(-s, c, 0.) * (0.012 * fade);
            let speed = (1. + 0.34 * (i % 5) as f64) * if parry { 1.52 } else { 0.86 };
            let head = center + axis * (0.046 + speed * t) - Vector3::Y * (3.1 * t * t);
            let span = axis * (0.052 * speed * fade);
            let warm = if parry {
                [1., 0.67, 0.16]
            } else {
                [0.51, 0.83, 1.]
            };
            for (point, color, opacity) in [
                (head + span * 0.35, [1., 1., 1.], 1.),
                (head + delta, warm, 0.92),
                (head - span, warm, 0.),
                (head - delta, warm, 0.92),
            ] {
                positions.extend(point.to_array().map(|v| v as f32));
                colors.extend(color);
                colors.push((fade * opacity) as f32);
            }
            let j = i as u32 * 4;
            indices.extend([j, j + 1, j + 2, j, j + 2, j + 3]);
        }
        draw(
            scene,
            self.model,
            &mut self.sparks,
            positions,
            colors,
            indices,
        )
    }
}

fn draw(
    scene: &mut Scene,
    model: Object3D,
    mesh_id: &mut Option<Object3D>,
    positions: Vec<f32>,
    colors: Vec<f32>,
    indices: Vec<u32>,
) -> Result<(), String> {
    let uv = vec![0.; positions.len() / 3 * 2];
    let mut strip = mesh_from(positions, uv, indices)?;
    strip.set_attribute(
        "color",
        Attribute::F32(BufferAttribute::new(colors, 4, false).map_err(error)?),
    );
    if let Some(id) = *mesh_id {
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
        scene.add(model, id).map_err(error)?;
        *mesh_id = Some(id);
    }
    Ok(())
}
