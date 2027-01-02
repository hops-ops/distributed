//! A brief glint follows the actual cutting edge through the contact frames.
//! Sample the final hand after IK. Reproject the history into the moving
//! model to keep the trail in world space even during a turn or room cut.
use super::super::{
    mesh_from, Attribute, BufferAttribute, Material, Mesh, MeshBasicMaterial, Side, Vector3,
    ROOM_SIZE,
};
use super::{error, Arc, NodeKind, Object3D, Quaternion, Scene, FRAC_PI_2};
use game_sim::vesper::{Kit, SHIELD, SWORD};
use std::collections::VecDeque;

/// Where somebody stands in the world.
pub(super) fn origin(entity: &super::super::Drawn) -> Vector3 {
    Vector3::new(entity.rx as f64, 0., -f64::from(entity.ry)) * f64::from(ROOM_SIZE)
        + Vector3::new(entity.x.into(), entity.z.into(), -f64::from(entity.y))
}

struct Edge {
    age: f64,
    tip: Vector3,
    direction: Vector3,
}

pub(super) struct Trail {
    model: Object3D,
    hand: Object3D,
    practice_sword: Object3D,
    grip: Vector3,
    side: Vector3,
    direction: Vector3,
    samples: VecDeque<Edge>,
    mesh: Option<Object3D>,
    shield: (Object3D, Vector3),
    sparks: Option<Object3D>,
    feet: [Object3D; 2],
    streams: [Option<Object3D>; 2],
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
        let palm = grip * 0.071 - grip.cross(direction) * 0.034;
        let hand = find("right_hand")?;
        // A shield is strapped to the forearm. A sword intercepts the blow
        // on the strong half of the blade. Both use the fitted weapon basis.
        let shield = {
            let arm = offset("left_elbow")?;
            let fore = offset("left_hand")?;
            // The raw GLB is validated before the template installs its
            // coincident shield socket. In a spawned avatar the spark
            // origin follows the exact same pronation as the shield skin.
            let joint = find(crate::twist::SHIELD_TWIST_JOINT).or_else(|_| find("left_elbow"))?;
            (joint, fore * 0.57 + fore.cross(arm).normalize() * 0.207)
        };
        Ok(Self {
            shield,
            sparks: None,
            model,
            hand,
            practice_sword: find(super::template::SWORD_SOCKET).unwrap_or(hand),
            grip: palm,
            side: grip,
            direction,
            samples: VecDeque::new(),
            mesh: None,
            feet: [find("left_foot")?, find("right_foot")?],
            streams: [None; 2],
        })
    }

    // Skyweave stays visible in motion even when its garment is covered.
    // The two translucent ribbons follow the final ankle transforms and
    // turn into a longer wake as the character leans into flight. Allocate
    // each mesh only on first use, then update just its rigid transform.
    pub fn lift(
        &mut self,
        scene: &mut Scene,
        amount: f64,
        speed: f64,
        clock: f64,
    ) -> Result<(), String> {
        for (i, foot) in self.feet.into_iter().enumerate() {
            if amount < 0.025 {
                if let Some(id) = self.streams[i] {
                    scene.get_mut(id).map_err(error)?.visible = false;
                }
                continue;
            }
            if self.streams[i].is_none() {
                let mut positions = Vec::new();
                let mut colors = Vec::new();
                let mut indices = Vec::new();
                for strand in 0..3 {
                    let start = (positions.len() / 3) as u32;
                    for j in 0..=24 {
                        let t = f64::from(j) / 24.;
                        let angle = t * 3.9 + f64::from(strand) * 2.0944;
                        let (sin, cos) = angle.sin_cos();
                        let width = 0.019 + t * 0.013;
                        let fade = (1. - t).powi(2) * (t * 9.).min(1.);
                        let r = 0.065 + 0.065 * t;
                        let y = 0.046 - (0.63 - f64::from(strand) * 0.12) * t;
                        let hue = if strand == 1 {
                            [1., 0.76, 0.3]
                        } else {
                            [0.34, 0.93, 1.]
                        };
                        for (edge, color, opacity) in [
                            (-2.5, hue, 0.),
                            (-0.25, hue, 0.74),
                            (0., [0.97, 1., 1.], 1.),
                            (2.5, hue, 0.),
                        ] {
                            let x = r * cos + width * edge * sin;
                            let z = r * sin - width * edge * cos;
                            positions.extend([x as f32, y as f32, z as f32]);
                            colors.extend(color);
                            colors.push((fade * opacity) as f32);
                        }
                        if j != 24 {
                            for n in start + j * 4..start + j * 4 + 3 {
                                indices.extend([n, n + 1, n + 4, n + 4, n + 1, n + 5]);
                            }
                        }
                    }
                }
                draw(
                    scene,
                    self.model,
                    &mut self.streams[i],
                    positions,
                    colors,
                    indices,
                )?;
            }
            let (at, _) = self.transform(scene, foot, Vector3::new(0., -0.04, 0.03), Vector3::Y)?;
            let id = self.streams[i].ok_or("missing Skyweave trail")?;
            let node = scene.get_mut(id).map_err(error)?;
            node.visible = true;
            node.position = at;
            node.quaternion = Quaternion::from_rotation_x(speed * 1.39)
                * Quaternion::from_rotation_y(clock * 3.6 * if i == 0 { 1. } else { -1. });
            node.scale = Vector3::new(1., 1. + speed * 1.65, 1.) * amount;
            node.matrix_world_needs_update = true;
        }
        Ok(())
    }

    pub fn update(
        &mut self,
        scene: &mut Scene,
        entity: &super::super::Drawn,
        motion: &crate::locomotion::Motion,
        melee: &crate::melee::Melee,
        reduced: bool,
    ) -> Result<(), String> {
        let kit = Kit(entity.gear.unwrap_or_default());
        if reduced || entity.dead || (!kit.has(SWORD) && !kit.has(SHIELD)) {
            self.samples.clear();
            for mesh in [self.mesh, self.sparks].into_iter().flatten() {
                scene.get_mut(mesh).map_err(error)?.visible = false;
            }
            return Ok(());
        }
        if entity.held {
            return Ok(());
        }
        // The fixed gameplay range belongs to the server. The glint follows
        // the cutting edge or head made in vesper/equipment.mjs.
        let (reach, lateral, width) = match kit.get(SWORD) {
            2 => (0.939, -0.133, 0.50),
            3 => (0.709, 0.159, 0.27),
            4 => (0.656, 0.123, 0.19),
            5 => (0.72, 0., 0.23),
            _ => (0.913, 0., 0.52),
        };
        let point = self.grip + self.side * lateral + self.direction * reach;
        let age = motion.attack_time.unwrap_or(0.) - if melee.cut() == 3 { 0.026 } else { 0. };
        if let Some((kind @ (3 | 4), t)) = melee.contact().filter(|(_, t)| *t < 0.225) {
            let (joint, point) = if kit.has(SHIELD) {
                self.shield
            } else {
                (self.hand, self.grip + self.direction * (reach * 0.4))
            };
            let (center, _) = self.transform(scene, joint, point, Vector3::Z)?;
            self.impact(scene, center, t, kind == 4)?;
        } else if let Some(id) = self.sparks {
            scene.get_mut(id).map_err(error)?.visible = false;
        }
        if !kit.has(SWORD) || !(0.055..0.258).contains(&age) {
            if !self.samples.is_empty() {
                self.samples.clear();
                if let Some(mesh) = self.mesh {
                    scene.get_mut(mesh).map_err(error)?.visible = false;
                }
            }
            return Ok(());
        }
        let origin = origin(entity);
        let yaw = Quaternion::from_rotation_y(motion.heading + FRAC_PI_2);
        let (mut tip, direction) = self.transform(scene, self.hand, point, self.direction)?;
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
        self.ribbon(scene, age, width, origin, yaw, melee.cut())
    }

    fn ribbon(
        &mut self,
        scene: &mut Scene,
        age: f64,
        width: f64,
        origin: Vector3,
        yaw: Quaternion,
        cut: u8,
    ) -> Result<(), String> {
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
            let tint = match cut {
                3 => [1., 0.57, 0.15],
                2 => [0.67, 0.52, 1.],
                _ => [0.34, 0.88, 1.],
            };
            for (depth, color, alpha) in [
                (0., [0.8, 0.98, 1.], 0.),
                (0.024, [0.87, 1., 1.], 0.9),
                (0.065, tint, 0.46),
                (width, tint, 0.),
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

// The mat already places both models in one fixed frame. A replay seek
// starts a new ribbon. Impact sparks come only from resolved guard events.
impl super::Avatar {
    pub(in crate::render) fn reset_practice_trail(&mut self) {
        self.trail.samples.clear();
    }

    pub(in crate::render) fn practice_effects(
        &mut self,
        scene: &mut Scene,
        pose: &crate::sparring::Pose,
        reduced: bool,
    ) -> Result<(), String> {
        let trail = &mut self.trail;
        if let Some((elapsed, parry)) = pose
            .shield_impact
            .filter(|(t, _)| !reduced && (0.0..0.225).contains(t))
        {
            let (joint, at) = trail.shield;
            let (center, _) = trail.transform(scene, joint, at, Vector3::Z)?;
            trail.impact(scene, center, elapsed, parry)?;
        } else if let Some(mesh) = trail.sparks {
            scene.get_mut(mesh).map_err(error)?.visible = false;
        }
        let Some((age, cleave)) = pose
            .sweep
            .filter(|(t, _)| !reduced && (-0.135..0.14).contains(t))
        else {
            trail.samples.clear();
            if let Some(mesh) = trail.mesh {
                scene.get_mut(mesh).map_err(error)?.visible = false;
            }
            return Ok(());
        };
        // The bind-space point follows the same practice socket as the
        // blade skin, including the fitted hilt tilt.
        let point = trail.grip + trail.direction * 0.913;
        let (tip, direction) =
            trail.transform(scene, trail.practice_sword, point, trail.direction)?;
        trail
            .samples
            .retain(|s| s.age < age && age - s.age <= 0.085);
        trail.samples.push_back(Edge {
            age,
            tip,
            direction,
        });
        trail.ribbon(
            scene,
            age,
            0.43,
            Vector3::ZERO,
            Quaternion::IDENTITY,
            if cleave { 3 } else { 1 },
        )
    }
}
