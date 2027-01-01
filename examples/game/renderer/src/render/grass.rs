//! A single compute pass evaluates the visible roots. Four blade meshes
//! and one flowering spike reuse its result, without a per-blade scene node or CPU matrix.
use super::*;
use crate::habitat::grass::{slot, HALF_DIAGONAL, PAGE_BYTES, WIDTH};
use crate::room_window::MAX_ROOMS;
use distributed_game_three::three_rs_wasm::{compute::ComputeKernel, math::Sphere};
use distributed_game_world::grass::{
    contact::{Contact, Imprint, SIZE, STEP},
    spike::{Form, Spike},
    Density, BLADES, BLADE_ROWS,
};

// Distances at which the shader has completely merged the redundant rows.
const MERGE: [f32; 3] = [5.5, 12., 22.];
const WORKGROUP: usize = 64;
const GROUPS: usize = 6144;
const _: () = assert!(WORKGROUP == 64);
const CAPACITY: usize = WORKGROUP * GROUPS;
/// The most flowering heads that one workgroup grows, as in grow.wgsl.
const HEADS: usize = 2;
// drawIndexedIndirect takes five 32-bit words. The compute pass fills
// instance_count for each ribbon level and the flowering heads.
const COMMAND_BYTES: usize = 5 * 4;
const COMMANDS: usize = BLADE_ROWS.len() + 1;
const WARNINGS: usize = game_sim::mobpit::MAX_MOBS * MAX_ROOMS;
const STARTS_OFFSET: usize = 48;
const SIDES_OFFSET: usize = STARTS_OFFSET + 16;
const ROOMS_OFFSET: usize = SIDES_OFFSET + 4 * 16;
const WARNING_OFFSET: usize = ROOMS_OFFSET + MAX_ROOMS * 48;
const FRAME_BYTES: usize = WARNING_OFFSET + 16 * (1 + WARNINGS);
const CURVES: [Density; 3] = [
    Density {
        near: 380.,
        half: 7.6,
        power: 2.85,
        reach: 27.,
    },
    Density {
        near: 740.,
        half: 9.4,
        power: 2.78,
        reach: 36.,
    },
    Density {
        near: 980.,
        half: 10.8,
        power: 2.85,
        reach: 37.,
    },
];
const _: () = assert!(SIZE == 128);

/// How many times closer the blades of a lawn stand this far from the eye (m), as
/// in grow.wgsl.
fn crowd(distance: f32) -> f32 {
    1. + 3. / (1. + (distance / 4.).powi(2))
}

/// Even the one-triangle horizon blade has a point. All levels keep the
/// same root, lateral basis, tip position and order within the field.
fn ribbon(level: usize, rows: &[f32]) -> Result<BufferGeometry, String> {
    let mut uv = Vec::new();
    let mut indices = Vec::new();
    for (i, &t) in rows.iter().enumerate() {
        let row = 2 * i as u32;
        uv.extend([-1., t, 1., t]);
        indices.extend([row, row + 1, row + 2]);
        if i + 1 < rows.len() {
            indices.extend([row + 1, row + 3, row + 2]);
        }
    }
    uv.extend([0., 1.]);
    let position = [level as f32, -1., 0.].repeat(rows.len() * 2 + 1);
    geometry(position, uv, indices)
}

fn geometry(position: Vec<f32>, uv: Vec<f32>, indices: Vec<u32>) -> Result<BufferGeometry, String> {
    let mut geometry = BufferGeometry::default();
    for (name, data, count) in [("position", position, 3), ("uv", uv, 2)] {
        geometry.set_attribute(
            name,
            Attribute::F32(BufferAttribute::new(data, count, false).map_err(|e| e.to_string())?),
        );
    }
    geometry.set_index(Some(indices));
    Ok(geometry)
}

/// Share the index list across all seed heads. The second coordinate of
/// each vertex addresses a row of a local position per head and their lighting.
/// Negative values still designate the detached windblown husk.
fn flowers(gpu: &GpuApp) -> Result<(BufferGeometry, GpuBuffer, u32), String> {
    let heads = Form::ALL.map(Spike::grow);
    let mut table = Vec::new();
    for i in 0..heads[0].positions.len() / 3 {
        for head in &heads {
            let row = &head.positions[i * 3..i * 3 + 3];
            for value in row.iter().chain([&head.traits[i * 2]]) {
                table.extend(value.to_le_bytes());
            }
        }
    }
    let variants =
        GpuBuffer::new(gpu.renderer(), &table, BufferAccess::Read).map_err(|e| e.to_string())?;
    let [mut ear, ..] = heads;
    for (i, uv) in ear.traits.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        if uv[1] >= 0. {
            uv[1] = i as f32;
        }
    }
    let triangles = (ear.indices.len() / 3) as u32;
    Ok((
        geometry(ear.positions, ear.traits, ear.indices)?,
        variants,
        triangles,
    ))
}

struct Visible {
    key: u32,
    near: f32,
    groups: usize,
    level: usize,
}

struct Warning {
    id: u32,
    center: [f32; 2],
    radius: f32,
    strength: f32,
    active: bool,
}

pub(super) struct Grass {
    kernel: ComputeKernel,
    pub(super) batches: Vec<Object3D>,
    spike: Object3D,
    spike_triangles: u32,
    commands: GpuBuffer,
    reset: [u8; COMMAND_BYTES * COMMANDS],
    frame: GpuBuffer,
    meadow: GpuBuffer,
    blocks: GpuBuffer,
    block_data: Vec<u8>,
    tracks: GpuBuffer,
    work: Vec<Visible>,
    bytes: Vec<u8>,
    bodies: Vec<Contact>,
    warnings: Vec<Warning>,
    footprint: Imprint,
    step_serial: u32,
    quality: u8,
    software: bool,
    form: u8,
    length: f32,
    wind: f32,
    interaction: bool,
    pub stats: [u32; 8],
}

impl Grass {
    pub async fn new(
        gpu: &mut GpuApp,
        climate: &GpuBuffer,
        scorch: &GpuBuffer,
        verge: &GpuBuffer,
        software: bool,
    ) -> Result<Self, String> {
        let buffer = |size, access| {
            GpuBuffer::zeroed(gpu.renderer(), size as u64, access).map_err(|e| e.to_string())
        };
        let frame = buffer(FRAME_BYTES, BufferAccess::Uniform)?;
        let meadow = buffer(PAGE_BYTES * MAX_ROOMS, BufferAccess::Read)?;
        let blocks = buffer(GROUPS * 4, BufferAccess::Read)?;
        let tracks = buffer(SIZE * SIZE * 4, BufferAccess::Read)?;
        // Each adjacent pair of ribbon levels shares one candidate range.
        // The tail beyond CAPACITY is reserved for flowering heads.
        let stems = buffer((CAPACITY + HEADS * GROUPS) * 48, BufferAccess::ReadWrite)?;
        let commands = buffer(COMMAND_BYTES * COMMANDS, BufferAccess::ReadWrite)?;
        let common = [
            include_str!("climate.wgsl"),
            BLADES,
            &include_str!("grass/frame.wgsl").replace("WARNING_CAPACITY", &WARNINGS.to_string()),
            &format!("const LAWN:f32={:?};", game_sim::mobpit::meadow::LAWN),
        ]
        .join("\n");
        let compute = [
            common.replace("@group(1)", "@group(0)").as_str(),
            include_str!("fire_ground.wgsl"),
            include_str!("grass/verge.wgsl"),
            include_str!("grass/grow.wgsl"),
            include_str!("grass/pack.wgsl"),
        ]
        .join("\n");
        let (ear, variants, spike_triangles) = flowers(gpu)?;
        let lighting = if software {
            include_str!("compact/grass.wgsl")
        } else {
            concat!(
                include_str!("sunlight.wgsl"),
                "\n",
                include_str!("air.wgsl"),
                "\n",
                include_str!("grass/shade.wgsl")
            )
        };
        let draw = [common.as_str(), include_str!("grass/draw.wgsl"), lighting].join("\n");
        let inputs = [
            climate, &frame, scorch, &meadow, &blocks, &tracks, &stems, verge, &commands,
        ];
        let outputs = [climate, &frame, &stems, &variants];
        let (kernel, shader) = futures_util::try_join!(
            ComputeKernel::new(gpu.renderer(), &compute, &inputs),
            ShaderProgram::with_projection(
                gpu.renderer(),
                &draw,
                &outputs,
                &[],
                include_str!("grass/project.wgsl"),
            ),
        )
        .map_err(|e| e.to_string())?;
        let mut material = MeshBasicMaterial::default();
        material.properties.side = Side::Double;
        // It has the colour of what is behind the grass, see draw.wgsl.
        material.properties.fog = false;
        material.properties.vertex_program = Some(Arc::new(shader));
        let material = Arc::new(Material::Basic(material));
        let group = gpu.insert_group();
        let mut reset = [0; COMMAND_BYTES * COMMANDS];
        let mut mesh =
            |level: usize, mut shape: BufferGeometry, name: String| -> Result<Object3D, String> {
                let offset = level * COMMAND_BYTES;
                reset[offset..offset + 4]
                    .copy_from_slice(&(shape.draw_count() as u32).to_le_bytes());
                shape.gpu_indirect = Some(commands.buffer.clone());
                shape.indirect_offset = offset;
                let node = gpu
                    .spawn_with_material(
                        group,
                        Arc::new(shape),
                        Arc::clone(&material),
                        Default::default(),
                    )
                    .map_err(|e| e.to_string())?;
                let object = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
                object.name = name;
                object.receive_shadow = true;
                object.frustum_culled = false;
                object.visible = false;
                Ok(node)
            };
        let mut batches = Vec::new();
        for (level, rows) in BLADE_ROWS.into_iter().enumerate() {
            batches.push(mesh(
                level,
                ribbon(level, rows)?,
                format!("Grass · {} segments", rows.len()),
            )?);
        }
        let spike = mesh(BLADE_ROWS.len(), ear, "Grass · flowering heads".into())?;
        Ok(Self {
            spike,
            spike_triangles,
            commands,
            reset,
            kernel,
            batches,
            frame,
            meadow,
            blocks,
            block_data: Vec::with_capacity(GROUPS * 4),
            tracks,
            work: Vec::with_capacity(1024),
            bytes: Vec::with_capacity(SIZE * SIZE * 4),
            bodies: Vec::new(),
            warnings: Vec::new(),
            footprint: Imprint::default(),
            step_serial: 0,
            quality: 2,
            software,
            form: 0,
            length: 1.,
            wind: 1.,
            interaction: true,
            stats: [0; 8],
        })
    }

    /// Preserve the CPU budget counter without stalling for GPU readback.
    pub fn candidates(&self, geometry: &BufferGeometry) -> Option<u32> {
        if geometry.gpu_indirect.as_ref()? != &self.commands.buffer {
            return None;
        }
        let level = geometry.indirect_offset / COMMAND_BYTES;
        Some(if level == BLADE_ROWS.len() {
            (self.stats[0] + self.stats[1]) * HEADS as u32 / WORKGROUP as u32
        } else {
            self.stats[level]
        })
    }

    pub fn settings(&mut self, quality: u8, height: f32, wind: f32, interaction: bool, form: u8) {
        if (quality == 0 && self.quality > 0) || interaction != self.interaction {
            self.footprint.clear();
        }
        self.quality = quality.min(3);
        self.form = if usize::from(form) <= Form::GRASSES.len() {
            form
        } else {
            0
        };
        if height.is_finite() {
            self.length = height.clamp(0.5, 1.6);
        }
        if wind.is_finite() {
            self.wind = wind.clamp(0., 2.);
        }
        self.interaction = interaction;
    }

    pub fn rebase(&mut self, shift: Option<[f32; 2]>) {
        if let Some(delta) = shift {
            self.footprint.shift(delta);
            for warning in &mut self.warnings {
                warning.center[0] += delta[0];
                warning.center[1] += delta[1];
            }
        } else {
            self.footprint.clear();
            self.warnings.clear();
        }
        self.bodies.clear();
    }

    pub fn begin(&mut self) {
        self.bodies.clear();
        for warning in &mut self.warnings {
            warning.active = false;
        }
    }

    pub fn actor(&mut self, entity: &Drawn, position: Vector3, room: &RoomChunk) {
        use game_sim::mobpit::living::{FOOT, MODE};
        if self.quality == 0 || entity.dead {
            return;
        }
        let id = entity.k.bytes().fold(2166136261_u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(16777619)
        });
        // Always uncover the authority's damage warning, even if the player
        // disabled footprints. This leaves the original draped ring and its
        // height/ice reachability mask in sole control of what gets painted.
        // The fight is centred at the lane anchor. Clear the full length
        // once for both athletes so ground holds remain visible.
        let fight = matches!(entity.fight, Some((_, 0, _)));
        if fight || (entity.kind == ActorKind::Mob && entity.state == 2 && entity.tele_radius > 0.)
        {
            let warning = Warning {
                id,
                center: [position.x as f32, position.z as f32],
                radius: if fight {
                    3.8
                } else {
                    entity.tele_radius as f32 + 0.30
                },
                strength: 1.,
                active: true,
            };
            if let Some(old) = self.warnings.iter_mut().find(|w| w.id == id) {
                *old = warning;
            } else {
                self.warnings.push(warning);
            }
        }
        if !self.interaction
            || (entity.travel & MODE != FOOT && entity.drive == 0)
            || entity.airborne
            || entity.kind == ActorKind::Ghost
            || !room
                .terrain
                .surface(entity.x, entity.y)
                .is_some_and(|(h, _)| (entity.z - h).abs() < 0.35)
        {
            return;
        }
        if let Some(kind) = game_sim::mobpit::street::Drive(entity.drive).kind() {
            let track = crate::traffic::tyres::half_track(kind);
            let [dx, dy] = game_sim::mobpit::street::Drive(entity.drive).axis();
            let radius = 0.10 + 1.6 * f32::from(kind.tread_mm()) * 0.001;
            for (axle_index, axle) in [-0.5, 0.5].into_iter().enumerate() {
                let axle = axle * kind.chassis().axles;
                for (index, side) in [-track, track].into_iter().enumerate() {
                    self.bodies.push(Contact {
                        id: id.wrapping_add((axle_index * 2 + index) as u32),
                        radius,
                        position: [
                            position.x as f32 - axle * dx + side * dy,
                            position.z as f32 + axle * dy + side * dx,
                        ],
                    });
                    if track == 0. {
                        break;
                    }
                }
            }
            return;
        }
        // The chest and haunches part a short strip along the animal.
        if entity.kind == ActorKind::Companion {
            let (s, c) = entity.face.sin_cos();
            let cat = entity.pet == game_sim::mobpit::companion::CAT;
            for (i, d) in [-0.22, 0.31].into_iter().enumerate() {
                let d = if cat { d * 0.63 } else { d };
                self.bodies.push(Contact {
                    id: id.wrapping_add(i as u32),
                    position: [position.x as f32 + d * c, position.z as f32 - d * s],
                    radius: if cat { 0.68 } else { 0.79 },
                });
            }
            return;
        }
        self.bodies.push(Contact {
            id,
            position: [position.x as f32, position.z as f32],
            radius: if entity.kind == ActorKind::Mob {
                mob_radius(entity.tier) as f32 + 0.45
            } else {
                // Leave the edge of the trail to the alternating feet.
                0.37
            },
        });
    }

    /// A single footfall bends stems outwards around the shoe. Its unique
    /// contact id prevents the imprint from sweeping between alternating feet.
    pub fn step(&mut self, step: &tracks::Landing, at: Vector3, entity: &Drawn) {
        if self.quality == 0 || !self.interaction {
            return;
        }
        self.step_serial = self.step_serial.wrapping_add(1);
        self.bodies.push(Contact {
            id: 0x96c4_2000 ^ self.step_serial,
            position: [
                at.x as f32 + step.at[0] - entity.x,
                at.z as f32 - step.at[1] + entity.y,
            ],
            radius: step.length * 1.16,
        });
    }

    /// Something that lies on the ground, on the axes of the scene.
    pub fn lies(&mut self, [lo, hi]: [[f32; 2]; 2]) {
        let size: [f32; 2] = std::array::from_fn(|k| hi[k] - lo[k]);
        // Round prints in a row along it, that press down what is beside it too.
        let long = usize::from(size[1] > size[0]);
        let radius = 0.5 * size[1 - long] + 0.30;
        let count = (size[long] / radius).ceil().max(1.);
        for i in 0..count as usize {
            let mut position: [f32; 2] = std::array::from_fn(|k| 0.5 * (lo[k] + hi[k]));
            position[long] = lo[long] + (i as f32 + 0.5) / count * size[long];
            self.bodies.push(Contact {
                // It does not move, so its place tells it from the others.
                id: position[0].to_bits() ^ position[1].to_bits().rotate_left(16),
                position,
                radius,
            });
        }
    }

    fn dispatch_list(
        &mut self,
        curve: Density,
        eye: Vector3,
        frustum: &Frustum,
        room: &RoomChunk,
        page: usize,
        origin: Vector3,
    ) {
        for tile in &room.grass.tiles {
            let [x, y] = tile.center();
            let center = origin + Vector3::new(f64::from(x), f64::from(tile.height), -f64::from(y));
            let near = (eye.distance(center) as f32 - tile.radius).max(0.);
            if near >= curve.reach
                || !frustum.intersects_sphere(Sphere {
                    center,
                    radius: f64::from(tile.radius + 1.5 * self.length),
                })
            {
                continue;
            }
            let crowd = if tile.lawn { crowd(near) } else { 1. };
            let blades = curve.at(near) * crowd * WIDTH * WIDTH * tile.cover;
            let groups = (blades.ceil() as usize).div_ceil(WORKGROUP);
            // Switch only once every root in this tile can use the next
            // mesh. Sort by the same bound to keep each level contiguous.
            let level = MERGE.partition_point(|&d| near >= d);
            // The first root is a multiple of 64. Use the low bits for
            // the warning flag and the destination ribbon level.
            let warning = self.warnings.iter().any(|w| {
                let dx = center.x as f32 - w.center[0];
                let dz = center.z as f32 - w.center[1];
                let reach = HALF_DIAGONAL + w.radius + self.length;
                dx * dx + dz * dz <= reach * reach
            });
            self.work.push(Visible {
                key: (page as u32) << 24
                    | (tile.index as u32) << 16
                    | (level as u32) << 1
                    | u32::from(warning),
                near,
                groups,
                level,
            });
        }
    }

    fn batches(&mut self, gpu: &mut GpuApp, header: &mut [u8]) -> Result<usize, String> {
        // Submit nearer work first even when a very wide frustum reaches
        // the fixed capacity. Report dropped groups in the diagnostic HUD.
        self.work
            .sort_unstable_by(|a, b| a.near.total_cmp(&b.near).then(a.key.cmp(&b.key)));
        self.bytes.clear();
        self.stats = [0; 8];
        for tile in &self.work {
            let groups = tile.groups.min(GROUPS - self.bytes.len() / 4);
            self.stats[6] += (tile.groups - groups) as u32;
            self.stats[7] += u32::from(groups > 0);
            for j in 0..groups {
                self.bytes
                    .extend((tile.key | (j * WORKGROUP) as u32).to_le_bytes());
            }
            self.stats[tile.level] += (groups * WORKGROUP) as u32;
        }
        let mut offset = 0u32;
        for (level, node) in self.batches.iter().enumerate() {
            let count = self.stats[level];
            let object = gpu.scene_mut().get_mut(*node).map_err(|e| e.to_string())?;
            // Once a row has collapsed, individual blades can use the
            // coarser mesh even if other roots in their tile still need it.
            // Pack the two lists from opposite ends. Each surviving root
            // uses exactly one slot, so no extra storage is required.
            let coarse = level % 2 == 1;
            object.visible = count > 0 || (coarse && self.stats[level - 1] > 0);
            self.stats[4] += count * (2 * BLADE_ROWS[level].len() as u32 - 1);
            self.stats[5] += u32::from(object.visible);
            let i = STARTS_OFFSET + level * 4;
            let start = if coarse {
                (offset + count).saturating_sub(1)
            } else {
                offset
            };
            header[i..i + 4].copy_from_slice(&start.to_le_bytes());
            offset += count;
        }
        // At most two roots per workgroup can bear a spike. The near and
        // middle batches are contiguous at the beginning of the blade array.
        let ears = (self.stats[0] + self.stats[1]) * HEADS as u32 / WORKGROUP as u32;
        let object = gpu
            .scene_mut()
            .get_mut(self.spike)
            .map_err(|e| e.to_string())?;
        object.visible = ears > 0;
        self.stats[4] += ears * self.spike_triangles;
        self.stats[5] += u32::from(ears > 0);
        Ok(self.bytes.len() / 4)
    }

    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        camera: &clip::View,
        rooms: &mut HashMap<(i32, i32), RoomChunk>,
        focus: Vector3,
        dt: f32,
        reduced: bool,
    ) -> Result<(), String> {
        let mut header = [0u8; FRAME_BYTES];
        self.work.clear();
        self.warnings.retain_mut(|w| {
            if !w.active {
                w.strength -= dt / 0.46;
            }
            w.strength > 0.
        });
        if self.quality == 0 {
            if self.stats[5] != 0 {
                self.batches(gpu, &mut header)?;
            }
            return Ok(());
        }
        let eye = camera.eye;
        let frustum = &camera.frustum;
        for (dst, plane) in header[SIDES_OFFSET..ROOMS_OFFSET]
            .as_chunks_mut::<16>()
            .0
            .iter_mut()
            .zip(frustum.planes)
        {
            let equation = plane.normal.extend(plane.constant).as_vec4();
            for (word, value) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(equation.to_array())
            {
                word.copy_from_slice(&value.to_le_bytes());
            }
        }
        if self.interaction
            && self
                .footprint
                .advance([focus.x as f32, focus.z as f32], &self.bodies, dt)
        {
            self.bytes.clear();
            for pixel in self.footprint.pixels() {
                self.bytes.extend(pixel.to_le_bytes());
            }
            self.tracks
                .write(gpu.renderer(), 0, &self.bytes)
                .map_err(|e| e.to_string())?;
        }
        let mut curve = CURVES[usize::from(self.quality - 1)];
        if self.software {
            // Bound vertex and compute work, even on a low-resolution
            // canvas. The same density curve drives both CPU and GPU.
            curve.near *= 0.085;
            curve.half *= 0.52;
            curve.reach *= 0.44;
        }
        let [x, z] = self.footprint.corner();
        let values = [
            eye.as_vec3()
                .extend(if reduced { 0. } else { self.wind })
                .to_array(),
            [
                x,
                z,
                if self.interaction { 1. / STEP } else { -1. },
                self.length,
            ],
            curve.parameters(),
        ];
        for (dst, n) in header[..STARTS_OFFSET]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(values.iter().flatten())
        {
            dst.copy_from_slice(&n.to_le_bytes());
        }
        for (&(rx, ry), room) in rooms {
            if room.grass.tiles.is_empty() {
                continue;
            }
            let page = slot(rx, ry);
            if let Some(data) = room.grass.upload.take() {
                self.meadow
                    .write(gpu.renderer(), (page * PAGE_BYTES) as u64, &data)
                    .map_err(|e| e.to_string())?;
            }
            let origin = gpu
                .scene()
                .get(room.root)
                .map_err(|e| e.to_string())?
                .position;
            let i = ROOMS_OFFSET + page * 48;
            let values = [
                [
                    origin.x as f32,
                    origin.z as f32,
                    rx.rem_euclid(32) as f32 * ROOM_SIZE,
                    ry.rem_euclid(32) as f32 * ROOM_SIZE,
                ],
                room.living.field.0,
            ];
            for (dst, n) in header[i..i + 32]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(values.iter().flatten())
            {
                dst.copy_from_slice(&n.to_le_bytes());
            }
            header[i + 32..i + 36].copy_from_slice(
                &game_sim::grid::mix(room.context.seed, 0x6752, rx, ry).to_le_bytes(),
            );
            header[i + 36..i + 40].copy_from_slice(&u32::from(self.form).to_le_bytes());
            // In parts of the room, from its south-west corner.
            let lawn = room.grass.lawn.unwrap_or_default().into_iter().flatten();
            for (dst, at) in header[i + 40..i + 48]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(lawn)
            {
                let part = ((at / ROOM_SIZE + 0.5) * 65535.) as u16;
                dst.copy_from_slice(&part.to_le_bytes());
            }
            self.dispatch_list(curve, eye, frustum, room, page, origin);
        }
        // Retire spent discs first if every room attacks in one frame.
        if self.warnings.len() > WARNINGS {
            self.warnings.retain(|w| w.active);
        }
        let count = self.warnings.len().min(WARNINGS);
        header[WARNING_OFFSET..WARNING_OFFSET + 4].copy_from_slice(&(count as u32).to_le_bytes());
        for (i, distance) in MERGE.into_iter().enumerate() {
            let offset = WARNING_OFFSET + 4 + i * 4;
            header[offset..offset + 4].copy_from_slice(&distance.to_le_bytes());
        }
        for (dst, warning) in header[WARNING_OFFSET + 16..]
            .as_chunks_mut::<16>()
            .0
            .iter_mut()
            .zip(&self.warnings)
        {
            let [x, z] = warning.center;
            for (dst, value) in
                dst.as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip([x, z, warning.radius, warning.strength])
            {
                dst.copy_from_slice(&value.to_le_bytes());
            }
        }
        let groups = self.batches(gpu, &mut header)?;
        if groups > 0 {
            self.commands
                .write(gpu.renderer(), 0, &self.reset)
                .map_err(|e| e.to_string())?;
            // The warning count excludes stale entries beyond this prefix.
            let used = WARNING_OFFSET + 16 * (1 + count);
            self.frame
                .write(gpu.renderer(), 0, &header[..used])
                .map_err(|e| e.to_string())?;
            // Wind, water and footfalls keep moving even when the selected
            // tile blocks have not changed.
            if self.bytes != self.block_data {
                self.blocks
                    .write(gpu.renderer(), 0, &self.bytes)
                    .map_err(|e| e.to_string())?;
                std::mem::swap(&mut self.block_data, &mut self.bytes);
            }
            self.kernel
                .dispatch(gpu.renderer(), [groups as u32, 1, 1])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
