//! One skinned draw per ground companion. Players share geometry and GPU
//! programs. Only the pose and transform change as each owner moves.
mod cues;
use super::*;
use crate::quadruped::{Animal, Breed, Motion, Root, Stride};
use distributed_game_three::three_rs_wasm::{
    material::MeshStandardMaterial, shadow::ShadowProgram,
};
use game_sim::mobpit::companion::{GroundPose, DOG, GOAT};

pub(super) struct Herd {
    ribbons: cues::Ribbons,
    material: Arc<Material>,
    shapes: [Option<Arc<BufferGeometry>>; 6],
}

pub(super) struct Walker {
    cue: Option<cues::Cue>,
    node: Object3D,
    kind: u8,
    detail: bool,
    gait: Motion,
    heading: f64,
    offset: Vector3,
    paws: [[f32; 4]; 4],
    face: Vector3,
}
/// Four nearest land animals. Each row contains a centre/scale, local
/// orientation/distance, and the four planted pad positions and weights.
/// A negative distance reserves the first row for a close camera shot.
pub(super) type Contacts = [[[f32; 4]; 6]; 4];
pub(super) const EMPTY: Contacts = [[[0.; 4]; 6]; 4];

pub(super) struct Frame<'a> {
    pub rooms: &'a HashMap<(i32, i32), RoomChunk>,
    pub distance: f64,
    pub visible: bool,
    pub dt: f64,
    pub reduced: bool,
}

impl Frame<'_> {
    /// Sample in room-local metres. A pad can cross before its owner
    /// does, so locate the room again for each point on its sole.
    fn ground(
        &self,
        entity: &Drawn,
        offset: Vector3,
        axis: glam::Vec2,
        scale: f32,
        at: glam::Vec2,
    ) -> Option<f32> {
        let delta = axis.rotate(glam::Vec2::new(at.x, -at.y)) * scale;
        let x = entity.x + offset.x as f32 + delta.x;
        let y = entity.y - offset.z as f32 + delta.y;
        let [rx, ry] = [x, y].map(|v| (v / ROOM_SIZE).round() as i32);
        let room = self.rooms.get(&(entity.rx + rx, entity.ry + ry))?;
        let floor = room.living.support(
            &room.terrain,
            x - rx as f32 * ROOM_SIZE,
            y - ry as f32 * ROOM_SIZE,
        )?;
        let dh = (floor - entity.z - offset.y as f32) / scale;
        (dh.abs() < 0.34).then_some(dh)
    }
}

impl Herd {
    pub async fn new(gpu: &GpuApp, climate: Option<&GpuBuffer>) -> Result<Self, String> {
        let skin = crate::quadruped::skin();
        let program = ShaderProgram::with_surface(
            gpu.renderer(),
            &[
                include_str!("sunlight.wgsl"),
                &skin,
                include_str!("quadruped-color.wgsl"),
            ]
            .join("\n"),
            &[
                super::around(climate),
                include_str!("quadruped-surface.wgsl"),
            ]
            .join("\n"),
            include_str!("raptor-output.wgsl"),
            climate.as_slice(),
            &[],
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut mat = MeshStandardMaterial::default();
        mat.properties.vertex_program = Some(Arc::new(program));
        mat.properties.side = Side::Double;
        mat.properties.vertex_colors = true;
        if climate.is_some() {
            let shadow = ShadowProgram::new(
                gpu.renderer(),
                &[
                    skin.as_str(),
                    "fn shade(s:VertexOut,c:vec4<f32>)->vec4<f32>{return c;}",
                ]
                .join("\n"),
            )
            .await
            .map_err(|e| e.to_string())?;
            mat.properties.shadow_program = Some(Arc::new(shadow));
        }
        Ok(Self {
            ribbons: cues::Ribbons::new(gpu).await?,
            material: Arc::new(Material::Standard(mat)),
            shapes: Default::default(),
        })
    }

    pub fn sync(
        &mut self,
        gpu: &mut GpuApp,
        body: &mut Body,
        e: &Drawn,
        frame: Frame<'_>,
    ) -> Result<(), String> {
        let kind = if frame.visible && !e.dead && e.drive == 0 && e.kind == ActorKind::Player {
            e.pet
        } else {
            0
        };
        if body.walker.as_ref().is_some_and(|w| w.kind != kind) {
            if let Some(old) = body.walker.take() {
                if let Some(cue) = old.cue {
                    gpu.dispose(cue.node).map_err(|e| e.to_string())?;
                }
                gpu.dispose(old.node).map_err(|e| e.to_string())?;
            }
        }
        if !(DOG..=GOAT).contains(&kind) {
            return Ok(());
        }
        let breed = Breed(kind);
        let step = GroundPose::unpack(e.pet_status, e.pet_offset);
        let [x, y, z] = step.offset.map(f64::from);
        let goal = Vector3::new(x, z, -y);
        let was_close = body.walker.as_ref().is_some_and(|w| w.detail);
        let detail = frame.distance < if was_close { 9. } else { 7.6 };
        let slot = &mut self.shapes[usize::from(kind - DOG) * 2 + usize::from(detail)];
        if slot.is_none() {
            let model = Animal::build(breed, detail);
            let mut mesh = attribute_mesh(model.positions, model.uv, model.indices)?;
            for (name, data, size) in [
                ("normal", model.normals, 3),
                ("uv1", model.chart, 2),
                ("uv2", model.fibre, 2),
            ] {
                let buffer = BufferAttribute::new(data, size, false).map_err(|e| e.to_string())?;
                mesh.set_attribute(name, Attribute::F32(buffer));
            }
            set_colors(&mut mesh, model.colors)?;
            *slot = Some(Arc::new(mesh));
        }
        let shape = slot.as_ref().ok_or("missing companion geometry")?;
        if body.walker.is_none() {
            let node = gpu
                .spawn_with_material(
                    body.root,
                    Arc::clone(shape),
                    Arc::clone(&self.material),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let seed = e.k.bytes().fold(0u8, u8::wrapping_add);
            body.walker = Some(Walker {
                node,
                cue: None,
                kind,
                detail,
                gait: Motion::new(breed, seed),
                heading: f64::from(step.yaw),
                offset: goal,
                paws: [[0.; 4]; 4],
                face: Vector3::ZERO,
            });
        }
        let Some(w) = body.walker.as_mut() else {
            return Ok(());
        };
        let dt = frame.dt.clamp(0., 0.12);
        let turn = f64::from(step.yaw) - w.heading;
        let striking = e.pet_status as u8 >> 5 != 0;
        let ease = 1. - (-dt * if striking { 33. } else { 17. }).exp();
        let limit = dt * if striking { 15. } else { 7.5 };
        w.heading += (turn.sin().atan2(turn.cos()) * ease).clamp(-limit, limit);
        if w.offset.distance(goal) > 2.8 {
            w.offset = goal;
        } else {
            w.offset += (goal - w.offset) * ease;
        }
        let scale = f64::from(breed.scale());
        let root = Root {
            xy: glam::DVec2::new(
                f64::from(e.rx) * f64::from(ROOM_SIZE) + f64::from(e.x) + w.offset.x,
                f64::from(e.ry) * f64::from(ROOM_SIZE) + f64::from(e.y) - w.offset.z,
            ),
            heading: w.heading as f32,
        };
        let axis = glam::Vec2::from_angle(root.heading);
        let sample = w.gait.sample(
            Stride {
                dt: dt as f32,
                speed: step.speed,
                level: e.pet_level,
                state: e.pet_status as u8,
                guarding: step.guard > 0,
                swimming: step.swimming,
                reduced: frame.reduced,
                root,
            },
            |point| {
                if detail {
                    frame.ground(e, w.offset, axis, breed.scale(), point)
                } else {
                    None
                }
            },
        );
        let mut pose = sample.rows;
        w.paws = sample.contacts;
        // The first two fractional bits select a coat. A third bit
        // keeps the focused pet visible at portrait distance.
        pose[0][1] += 0.25 * f32::from(e.pet_coat.min(2));
        if e.mine && e.pet_focus {
            pose[0][1] += 0.125;
            let [x, y, z] = sample.face(breed).map(f64::from);
            w.face = Quaternion::from_rotation_y(w.heading) * Vector3::new(x, y, z) * scale;
        }
        if !frame.reduced {
            self.ribbons.sync(gpu, body.root, w, e, &step, pose[0][2])?;
        } else if let Some(cue) = &w.cue {
            gpu.scene_mut()
                .get_mut(cue.node)
                .map_err(|e| e.to_string())?
                .visible = false;
        }
        let node = gpu.scene_mut().get_mut(w.node).map_err(|e| e.to_string())?;
        node.position = w.offset;
        node.quaternion = Quaternion::from_rotation_y(w.heading);
        node.scale = Vector3::splat(scale);
        node.cast_shadow = true;
        node.receive_shadow = true;
        node.matrix_world_needs_update = true;
        if let NodeKind::Mesh(m) = &mut node.kind {
            if w.detail != detail {
                m.geometry = Arc::clone(shape);
                w.detail = detail;
            }
            Arc::make_mut(&mut m.materials[0])
                .properties_mut()
                .vertex_uniforms = pose;
        }
        Ok(())
    }
}

impl Walker {
    // Project the presentation into the room containing the animal. Its
    // owner may already have crossed a room seam, jumped or boarded a boat.
    pub fn contact(&self, owner: &Drawn, at: Vector3) -> (Drawn, Vector3) {
        use game_sim::mobpit::{
            companion::POUNCE,
            living::{FOOT, SWIM},
        };
        let state = owner.pet_status as u8;
        let step = GroundPose::unpack(owner.pet_status, owner.pet_offset);
        let x = owner.x + self.offset.x as f32;
        let y = owner.y - self.offset.z as f32;
        let [rx, ry] = [x, y].map(|v| (v / ROOM_SIZE).round() as i32);
        (
            Drawn {
                k: format!("pet/{}/{}", self.kind, owner.k),
                kind: ActorKind::Companion,
                pet: self.kind,
                rx: owner.rx + rx,
                ry: owner.ry + ry,
                x: x - rx as f32 * ROOM_SIZE,
                y: y - ry as f32 * ROOM_SIZE,
                z: owner.z + self.offset.y as f32,
                travel: if step.swimming { SWIM } else { FOOT },
                airborne: state >> 5 == POUNCE && state & 31 > 15,
                face: self.heading as f32,
                ..Default::default()
            },
            at + self.offset,
        )
    }

    pub fn shade(&self, contacts: &mut Contacts, at: Vector3, distance: f64, focus: bool) {
        if distance > 15. {
            return;
        }
        let (sin, cos) = (self.heading as f32).sin_cos();
        let mut row = [
            [
                at.x as f32,
                at.y as f32,
                at.z as f32,
                Breed(self.kind).scale(),
            ],
            [cos, sin, if focus { -1. } else { distance as f32 }, 0.],
            self.paws[0],
            self.paws[1],
            self.paws[2],
            self.paws[3],
        ];
        for old in contacts {
            if old[0][3] == 0. {
                *old = row;
                break;
            }
            if old[1][2] > row[1][2] {
                std::mem::swap(old, &mut row);
            }
        }
    }

    pub fn portrait(&self, at: Vector3) -> Portrait {
        let scale = f64::from(Breed(self.kind).scale());
        let height = if self.kind == GOAT { 0.58 } else { 0.49 };
        Portrait {
            center: at + self.offset + Vector3::new(0., scale * height, 0.),
            face: at + self.offset + self.face,
            scale,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Portrait {
    center: Vector3,
    face: Vector3,
    pub scale: f64,
}

impl Portrait {
    pub const CLOSE: f64 = 0.41;

    /// Preserve the usual full-body orbit. Zooming past the old near
    /// limit eases the focus from the chest up to the moving head.
    pub fn target(&self, radius: f64) -> Vector3 {
        let t = ((1. - radius) / (1. - Self::CLOSE)).clamp(0., 1.);
        self.center + (self.face - self.center) * (t * t * (3. - 2. * t))
    }
}
