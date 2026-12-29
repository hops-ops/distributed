//! One skinned draw per ground companion. Players share geometry and GPU
//! programs. Only the pose and transform change as each owner moves.
use super::companion_cues::{Cue, Ribbons, Signal};
use super::*;
use crate::quadruped::{Animal, Breed, Exposure, Motion, Stride, Track};
use distributed_game_three::three_rs_wasm::{
    material::MeshStandardMaterial, shadow::ShadowProgram,
};
use game_sim::mobpit::companion::{GroundPose, DOG, GOAT};

pub(super) struct Herd {
    pub(super) material: Arc<Material>,
    shapes: [Option<Arc<BufferGeometry>>; 6],
}

pub(super) struct Walker {
    cues: [Option<Cue>; 2],
    node: Object3D,
    kind: u8,
    detail: bool,
    gait: Motion,
    track: Track,
    offset: Vector3,
    paws: [[f32; 4]; 4],
    landed: [bool; 4],
    spray: crate::quadruped::Spray,
    seed: u8,
    face: Vector3,
    rise: f64,
}
/// Four nearest land animals. Each row contains a centre/scale, local
/// orientation/distance, and the four planted pad positions and weights.
/// A negative distance reserves the first row for a close camera shot.
pub(super) type Contacts = [[[f32; 4]; 6]; 4];
pub(super) const EMPTY: Contacts = [[[0.; 4]; 6]; 4];

pub(super) struct Frame<'a> {
    pub rooms: &'a HashMap<(i32, i32), RoomChunk>,
    /// Eye relative to the owner, in render coordinates.
    pub eye: Vector3,
    pub visible: bool,
    pub dt: f64,
    pub reduced: bool,
    pub rain: f32,
}

/// The owner, the pet and the four feet can occupy different rooms.
/// Rebase the pet and any sample from its skin with the same convention.
fn locate(owner: &Drawn, offset: Vector3, delta: glam::Vec2) -> ((i32, i32), [f32; 3]) {
    let x = owner.x + offset.x as f32 + delta.x;
    let y = owner.y - offset.z as f32 + delta.y;
    let [rx, ry] = [x, y].map(|v| (v / ROOM_SIZE).round() as i32);
    (
        (owner.rx + rx, owner.ry + ry),
        [
            x - rx as f32 * ROOM_SIZE,
            y - ry as f32 * ROOM_SIZE,
            owner.z + offset.y as f32,
        ],
    )
}

impl Frame<'_> {
    fn exposure(&self, owner: &Drawn, offset: Vector3, breed: Breed) -> Exposure {
        let (key, [x, y, z]) = locate(owner, offset, glam::Vec2::ZERO);
        let Some(room) = self.rooms.get(&key) else {
            return Exposure {
                rain: self.rain,
                depth: 0.,
            };
        };
        let sheltered = self.rain > 0.
            && room
                .ruin
                .as_ref()
                .is_some_and(|roof| roof.shelters([x, y, z + 0.45 * breed.scale()]));
        Exposure {
            rain: if sheltered { 0. } else { self.rain },
            // Use the displayed root. Platforms and frozen water already
            // carry it above the surface even in a deep basin.
            depth: (room.stage([x, y]) - z) / breed.scale(),
        }
    }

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
        let (key, [x, y, z]) = locate(entity, offset, delta);
        let room = self.rooms.get(&key)?;
        let floor = room.living.support(&room.terrain, x, y)?;
        Some((floor - z) / scale)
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
                include_str!("fibre.wgsl"),
                include_str!("charm-color.wgsl"),
                include_str!("quadruped-contact.wgsl"),
                include_str!("quadruped-color.wgsl"),
                include_str!("quadruped-face.wgsl"),
                include_str!("quadruped-tack.wgsl"),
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
        // The one-frame warm-up has no pose. Use a valid skeleton there too.
        mat.properties.vertex_uniforms[0][0] = f32::from(DOG);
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
            material: Arc::new(Material::Standard(mat)),
            shapes: Default::default(),
        })
    }

    pub fn sync(
        &mut self,
        gpu: &mut GpuApp,
        ribbons: &Ribbons,
        body: &mut Body,
        e: &Drawn,
        frame: Frame<'_>,
    ) -> Result<(), String> {
        let kind = if frame.visible { e.companion() } else { 0 };
        if body.walker.as_ref().is_some_and(|w| w.kind != kind) {
            if let Some(old) = body.walker.take() {
                for cue in old.cues.into_iter().flatten() {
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
        let owner = glam::DVec3::new(
            f64::from(e.rx) * f64::from(ROOM_SIZE) + f64::from(e.x),
            f64::from(e.ry) * f64::from(ROOM_SIZE) + f64::from(e.y),
            f64::from(e.z),
        );
        let was_close = body.walker.as_ref().is_some_and(|w| w.detail);
        // A charging animal can be eight metres closer to the lens
        // than its owner, or running away on the other side.
        let [x, y, z] = step.offset.map(f64::from);
        let distance = frame.eye.distance(Vector3::new(x, z, -y));
        let detail = (e.mine && e.pet_focus) || distance < if was_close { 9. } else { 7.6 };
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
                cues: [None, None],
                kind,
                detail,
                gait: Motion::new(breed, seed),
                track: Track::new(owner, &step),
                offset: Vector3::ZERO,
                paws: [[0.; 4]; 4],
                landed: [false; 4],
                spray: Default::default(),
                seed,
                face: Vector3::ZERO,
                rise: 0.,
            });
        }
        let Some(w) = body.walker.as_mut() else {
            return Ok(());
        };
        let dt = frame.dt.clamp(0., 0.12);
        let offset = w.track.follow(owner, &step, e.pet_status as u8, dt);
        w.offset = Vector3::new(offset.x, offset.z, -offset.y);
        let scale = f64::from(breed.scale());
        let root = w.track.root;
        let rotation = Quaternion::from_rotation_y(f64::from(root.heading));
        let axis = glam::Vec2::from_angle(root.heading);
        // On an ascent the spring may still be below a platform's
        // sloping surface. Lift the entire rendered animal with it.
        if !step.swimming {
            if let Some(rise) = frame.ground(e, w.offset, axis, 1., glam::Vec2::ZERO) {
                if (0.0..0.28).contains(&rise) {
                    w.offset.y += f64::from(rise);
                }
            }
        }
        let sample = w.gait.sample(
            Stride {
                dt: dt as f32,
                speed: step.speed,
                level: e.pet_level,
                state: e.pet_status as u8,
                guarding: step.guard > 0,
                swimming: step.swimming,
                descent: w.track.descent(),
                exposure: frame.exposure(e, w.offset, breed),
                reduced: frame.reduced,
                root,
                owner: -offset.as_vec3(),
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
        w.landed = sample.landed;
        w.spray = sample.spray;
        // The first two fractional bits select a coat. A third bit
        // keeps the focused pet visible at portrait distance.
        pose[0][1] += 0.25 * f32::from(e.pet_coat.min(2)) + crate::charm::packed(e.pet_charm);
        // Follow the jump without bobbing on ordinary strides.
        w.rise = f64::from((pose[1][0] + pose[1][1] - 0.19).max(0.) * 0.5);
        if e.mine && e.pet_focus {
            pose[0][1] += 0.125;
            let [x, y, z] = sample.face(breed).map(f64::from);
            w.face = rotation * Vector3::new(x, y, z) * scale;
        }
        let signals = if frame.reduced {
            [None, None]
        } else {
            w.signals(e, &step, &sample)
        };
        for (slot, mark) in w.cues.iter_mut().zip(signals) {
            ribbons.sync(gpu, body.root, slot, e, mark)?;
        }
        let node = gpu.scene_mut().get_mut(w.node).map_err(|e| e.to_string())?;
        node.position = w.offset;
        node.quaternion = rotation;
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
    // The guard can overlap a bite. Only a confirmed strike leaves
    // a contact mark, at the room position of the jaw, brow or paw.
    fn signals(
        &self,
        e: &Drawn,
        step: &GroundPose,
        pose: &crate::quadruped::Pose,
    ) -> [Option<Signal>; 2] {
        use game_sim::mobpit::companion::{strike_reach, CHARGE, FLIGHT, GUARD, POUNCE, STRIKE};
        let state = e.pet_status as u8;
        let action = state >> 5;
        let ward = (step.guard > 0).then(|| Signal {
            action: GUARD,
            progress: if action == GUARD { pose.progress } else { 1. },
            time: pose.rows[0][2],
            heading: f64::from(step.yaw),
            ..Signal::default()
        });
        let contact = matches!(action, STRIKE | CHARGE | POUNCE) && (state & 31) <= FLIGHT / 2;
        let hit = contact.then(|| {
            let [x, y, z] = step.offset.map(f64::from);
            let heading = f64::from(step.yaw);
            let reach = f64::from(strike_reach(self.kind));
            Signal {
                action,
                heading,
                progress: 2. * pose.progress - 1.,
                scale: Breed(self.kind).scale(),
                time: pose.rows[0][2],
                at: Vector3::new(x + heading.cos() * reach, z, -y - heading.sin() * reach),
                ..Signal::default()
            }
        });
        [ward, hit]
    }

    // Project the presentation into the room containing the animal. Its
    // owner may already have crossed a room seam, jumped or boarded a boat.
    pub fn contact(&self, owner: &Drawn, at: Vector3) -> (Drawn, Vector3) {
        use game_sim::mobpit::{
            companion::POUNCE,
            living::{FOOT, SWIM},
        };
        let state = owner.pet_status as u8;
        let step = GroundPose::unpack(owner.pet_status, owner.pet_offset);
        let ((rx, ry), [x, y, z]) = locate(owner, self.offset, glam::Vec2::ZERO);
        (
            Drawn {
                k: format!("pet/{}/{}", self.kind, owner.k),
                kind: ActorKind::Companion,
                pet: self.kind,
                rx,
                ry,
                x,
                y,
                z,
                travel: if step.swimming { SWIM } else { FOOT },
                airborne: self.track.descent() > 0. || (state >> 5 == POUNCE && state & 31 > 15),
                face: self.track.root.heading,
                ..Default::default()
            },
            at + self.offset,
        )
    }

    pub fn droplets(
        &self,
    ) -> impl Iterator<Item = distributed_game_world::water::interaction::Droplet> {
        self.spray
            .drops(Breed(self.kind), self.seed, self.track.root.heading)
    }

    pub fn footfalls(
        &self,
        local: bool,
        pet: &Drawn,
        rooms: &HashMap<(i32, i32), RoomChunk>,
        env: &mut Environment,
    ) {
        use crate::audio_layout::paw;
        let voice = match self.kind {
            DOG => paw::DOG,
            GOAT => paw::GOAT,
            _ => paw::CAT,
        };
        if local {
            env.footfalls.listen(voice);
            if let Some(force) = self.spray.swish() {
                env.footfalls.add(paw::SHAKE, force, self.offset);
            }
        }
        if !self.landed.contains(&true) {
            return;
        }
        let axis = glam::Vec2::from_angle(self.track.root.heading);
        let scale = Breed(self.kind).scale();
        for (i, [x, h, z, _]) in self.paws.into_iter().enumerate() {
            if !self.landed[i] {
                continue;
            }
            let delta = axis.rotate(glam::Vec2::new(x, -z)) * scale;
            let (key, mut point) = locate(pet, Vector3::ZERO, delta);
            point[2] += h * scale;
            let Some(room) = rooms.get(&key) else {
                continue;
            };
            let printed = env.tracks.companion(pet, room, point, i % 2 == 1, &env.air);
            let force = self.gait.step_force(i);
            if local && force > 0. {
                let surface = if room.stage([point[0], point[1]]) > point[2] + 0.025 {
                    paw::WADE
                } else if !printed {
                    paw::FIRM
                } else if env.air.frost > 0.05 {
                    paw::SNOW
                } else {
                    paw::LOOSE
                };
                let offset = Vector3::new(delta.x.into(), (h * scale).into(), -f64::from(delta.y));
                env.footfalls.add(surface, force, self.offset + offset);
            }
        }
    }

    pub fn shade(
        &self,
        contacts: &mut Contacts,
        at: Vector3,
        distance: f64,
        local: bool,
        focus: bool,
    ) {
        if distance > 15. {
            return;
        }
        let (sin, cos) = self.track.root.heading.sin_cos();
        // Keep the local animal first for the grass sightline. The
        // remaining contact shadows still go to the closest peers.
        let rank = if focus {
            -2.
        } else if local {
            -1.
        } else {
            distance as f32
        };
        let mut row = [
            [
                at.x as f32,
                at.y as f32,
                at.z as f32,
                Breed(self.kind).scale(),
            ],
            [cos, sin, rank, self.rise as f32],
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
            center: at + self.offset + Vector3::new(0., scale * (height + self.rise), 0.),
            face: at + self.offset + self.face,
            full: 1.72 * scale,
            close: 1.72 * scale * Portrait::CLOSE,
        }
    }
}
