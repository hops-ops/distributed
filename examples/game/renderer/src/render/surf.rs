//! Streamed surveyed shore breakers, short run-up sheets and small craft.
use super::*;
use crate::pose::Rowing;
use distributed_game_three::three_rs_wasm::material::MeshStandardMaterial;
use distributed_game_world::water::{
    boats::{vessel_pose, DriftingWake, HullDisplacement, VesselPose, Wake},
    breaker::{Breaker, BreakerState, SwellFront},
    hydraulics::SwashGrid,
    spectral::{SeaState, SWELL_HEADING},
};
use game_sim::mobpit::{drainage, living};
mod boat;

type RoomKey = (i32, i32);

const CRESTS: usize = 12;
const TRAIL: usize = 112;
const WAKE_SECTORS: usize = 16;
const WAKE_BYTES: usize = (12 + WAKE_SECTORS * 2) * 4;
const SPRAY: usize = 84;
// Five header vectors followed by thirteen cross-shore bed transects. The GPU
// projects the folded mesh back onto this footprint, including at a seam.
const TRANSECTS: usize = 13;
const CREST_BYTES: usize = (5 + TRANSECTS) * 16;
const PATCHES: usize = 4;
const PATCH_X: usize = 10;
const PATCH_Y: usize = 14;
const CELL: f32 = 0.42;
pub(super) const VESSELS: usize = 10;
const DECK: f64 = 0.21;

#[derive(Clone, Copy, Debug)]
pub(crate) struct VesselFrame {
    // A rider's scene handle survives local authority handoffs and
    // distinguishes a recycled node from its previous occupant.
    pub rider: Object3D,
    pub mesh: Object3D,
    pub blade: Option<Object3D>,
    pub rowing: Rowing,
    pub controlled: bool,
    pub position: Vector3,
    pub heading: f32,
    /// Horizontal velocity relative to the water in render X/Z axes.
    pub velocity: [f32; 2],
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct SurfImpact {
    pub room: RoomKey,
    pub x: f32,
    pub y: f32,
    pub bed: f32,
    pub strength: f32,
}

#[derive(Clone, Copy)]
struct Sample {
    room: RoomKey,
    x: f32,
    y: f32,
    level: f32,
    bed: f32,
}
struct Survey<'a> {
    rooms: &'a HashMap<RoomKey, RoomChunk>,
    seconds: f64,
}
fn owner(p: f64) -> i32 {
    (p / f64::from(ROOM_SIZE) + 0.5).floor() as i32
}
fn world_origin((_, x, y): (u32, i32, i32)) -> Vector3 {
    Vector3::new(
        f64::from(x) * f64::from(ROOM_SIZE),
        0.,
        -f64::from(y) * f64::from(ROOM_SIZE),
    )
}
impl Survey<'_> {
    fn at(&mut self, p: [f64; 2]) -> Option<Sample> {
        let room = (owner(p[0]), owner(-p[1]));
        let chunk = self.rooms.get(&room)?;
        let x = (p[0] - f64::from(room.0) * f64::from(ROOM_SIZE)) as f32;
        let y = (-p[1] - f64::from(room.1) * f64::from(ROOM_SIZE)) as f32;
        let bed = chunk.living.support(&chunk.terrain, x, y)?;
        let level = chunk.stage([x, y]);
        Some(Sample {
            room,
            x,
            y,
            level,
            bed,
        })
    }
}

#[derive(Clone, Copy)]
struct Site {
    key: (i32, i32, u8, u8),
    point: [f64; 2],
    direction: [f32; 2],
    depth: f32,
    grade: f32,
    exposure: f32,
    length: f32,
    lag: f32,
    peel: f32,
    seed: f32,
}
struct Strand {
    site: Site,
    bed: [[f32; 4]; TRANSECTS],
}

impl Strand {
    fn survey(site: Site, survey: &mut Survey<'_>) -> Self {
        // Keep all four bed distances independent of the current period
        // so a change in wind cannot move dry land underneath the breaker.
        let bed = std::array::from_fn(|k| {
            let along = (k as f32 / (TRANSECTS - 1) as f32 * 2. - 1.) * site.length;
            [-5.0, -2.0, 0., 2.2].map(|across| {
                let [x, z] = site.direction;
                let point = [
                    site.point[0] + f64::from(across * x - along * z),
                    site.point[1] + f64::from(across * z + along * x),
                ];
                // No surrounding survey (a cliff or an unloaded room) is dry.
                survey.at(point).map_or(2., |sample| sample.bed)
            })
        });
        Self { site, bed }
    }
}
// The folded lip has an overhang, but the slower hull responds to its
// broad supporting ridge. Share each active crest's moving center,
// curved face, span and height with the nine-point buoyancy fit.
#[derive(Clone, Copy)]
struct CrestSupport {
    center: [f32; 2],
    direction: [f32; 2],
    width: f32,
    length: f32,
    height: f32,
    lean: f32,
    seed: f32,
}
impl CrestSupport {
    fn half_extents(self) -> [f32; 2] {
        // crest-common.wgsl: Catmull-Rom's absolute weights sum to at
        // most 1.25. Bend and lip turbulence add at most .186 + .043.
        let across = 1.5 * self.width + self.lean.abs();
        let [x, z] = self.direction.map(f32::abs);
        [x * across + z * self.length, z * across + x * self.length]
    }

    fn height_at(self, at: [f32; 2]) -> f32 {
        let d = [at[0] - self.center[0], at[1] - self.center[1]];
        let along = (-d[0] * self.direction[1] + d[1] * self.direction[0]) / self.length;
        if along.abs() >= 1. {
            return 0.;
        }
        let smooth = |x: f32| {
            let x = x.clamp(0., 1.);
            x * x * (3. - 2. * x)
        };
        let end = 1. - smooth((along.abs() - 0.68) / 0.32);
        let bend = (along * 3.7 + self.seed * std::f32::consts::TAU).sin() * 0.14
            + along * self.lean / self.width;
        let cross = (d[0] * self.direction[0] + d[1] * self.direction[1]) / self.width - bend;
        let face = smooth((cross + 1.) / 1.) * (1. - smooth(cross / 0.85));
        self.height * end * face * 0.78
    }
}

struct Patch {
    site: Site,
    bed: Vec<f32>,
    initial: Vec<f32>,
    grid: SwashGrid,
    last: f64,
}
impl Patch {
    fn point(site: &Site, x: usize, y: usize) -> [f64; 2] {
        let a = (x as f64 - (PATCH_X - 1) as f64 * 0.5) * f64::from(CELL);
        let b = (y as f64 - 4.) * f64::from(CELL);
        [
            site.point[0] + a * f64::from(-site.direction[1]) + b * f64::from(site.direction[0]),
            site.point[1] + a * f64::from(site.direction[0]) + b * f64::from(site.direction[1]),
        ]
    }
    fn new(site: Site, survey: &mut Survey<'_>, level: f32, clock: f64) -> Self {
        let (bed, initial): (Vec<_>, Vec<_>) = (0..PATCH_Y)
            .flat_map(|y| (0..PATCH_X).map(move |x| (x, y)))
            .map(|(x, y)| {
                survey.at(Self::point(&site, x, y)).map_or_else(
                    || {
                        let bed = level - site.depth + (y as f32 - 4.) * CELL * site.grade;
                        (bed, (level - bed).max(0.))
                    },
                    |s| (s.bed, (s.level - s.bed).max(0.)),
                )
            })
            .unzip();
        let mut grid = SwashGrid::new(PATCH_X, PATCH_Y, CELL, bed.clone(), level);
        for (cell, &depth) in grid.state.iter_mut().zip(&initial) {
            cell.depth = depth;
        }
        grid.foam_lifetime = 3.8;
        grid.infiltration = 0.006;
        Self {
            site,
            bed,
            initial,
            grid,
            last: clock,
        }
    }
    fn follow_stage(&mut self, survey: &mut Survey<'_>) {
        let site = &self.site;
        let bed = &self.bed;
        self.grid.follow_stage(&mut self.initial, |i| {
            survey
                .at(Self::point(site, i % PATCH_X, i / PATCH_X))
                .map_or(0., |sample| (sample.level - bed[i]).max(0.))
        });
    }
    fn collapse(&mut self, height: f32, clock: f64) {
        for x in 1..PATCH_X - 1 {
            let taper = (1. - (2. * x as f32 / (PATCH_X - 1) as f32 - 1.).abs()).sqrt();
            let i = 3 * PATCH_X + x;
            self.grid.add_water(
                i,
                height * CELL * CELL * 0.72 * taper,
                [0., 0.85 + height.sqrt() * 1.1],
            );
            self.grid.state[i].foam += height * 0.54 * taper;
        }
        self.last = clock;
    }
}
struct Boat {
    node: Object3D,
    oars: [Object3D; 2],
    wet: [bool; 2],
    catches: u32,
    pose: VesselPose,
    last_emit: f64,
    boarded: f64,
}
pub(super) struct Surf {
    seed: u32,
    front: SwellFront,
    sites: Vec<Strand>,
    states: HashMap<(i32, i32, u8, u8), BreakerState>,
    patches: Vec<Patch>,
    wakes: Vec<DriftingWake>,
    boats: HashMap<Object3D, Boat>,
    pub(super) hulls: Vec<HullDisplacement>,
    boat_geometry: Arc<BufferGeometry>,
    oar_geometry: Arc<BufferGeometry>,
    boat_material: Arc<Material>,
    boat_root: Object3D,
    crest: Batch,
    spray: Batch,
    swash: Batch,
    trail: Batch,
    last_origin: Option<(u32, i32, i32)>,
    clock: f64,
    refresh: f64,
    swash_clock: f32,
    impacts: Vec<SurfImpact>,
}
struct Batch {
    node: Object3D,
    buffer: GpuBuffer,
    bytes: Vec<u8>,
}
fn grid(x: usize, y: usize) -> Result<BufferGeometry, String> {
    let mut positions = Vec::with_capacity(x * y * 3);
    let mut uv = Vec::with_capacity(x * y * 2);
    let mut indices = Vec::with_capacity((x - 1) * (y - 1) * 6);
    for j in 0..y {
        for i in 0..x {
            positions.extend([0., 0., 0.]);
            uv.extend([i as f32 / (x - 1) as f32, j as f32 / (y - 1) as f32]);
            if i + 1 < x && j + 1 < y {
                let a = (j * x + i) as u32;
                let b = a + x as u32;
                indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }
    attribute_mesh(positions, uv, indices)
}
impl Batch {
    async fn prepare(
        gpu: &GpuApp,
        bindings: &[&GpuBuffer],
        mut geometry: BufferGeometry,
        shader: &str,
        capacity: usize,
        bytes: usize,
        order: i32,
    ) -> Result<Attach<Self>, String> {
        let buffer = GpuBuffer::zeroed(gpu.renderer(), bytes as u64, BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        let source = [
            include_str!("climate.wgsl"),
            include_str!("air.wgsl"),
            shader,
        ]
        .join("\n");
        let mut resources = bindings.to_vec();
        resources.push(&buffer);
        let shader = ShaderProgram::new(gpu.renderer(), &source, &resources)
            .await
            .map_err(|e| e.to_string())?;
        let mut mat = MeshBasicMaterial::default();
        let p = &mut mat.properties;
        p.transparent = true;
        p.depth_write = false;
        p.side = Side::Double;
        p.force_single_pass = true;
        p.fog = false; // each shader mixes it in
        p.vertex_program = Some(Arc::new(shader));
        geometry.instance_count = Some(capacity as u32);
        Ok(Box::new(move |gpu| {
            let root = gpu.insert_group();
            let node = gpu
                .spawn_with_material(
                    root,
                    Arc::new(geometry),
                    Arc::new(Material::Basic(mat)),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            item.frustum_culled = false;
            item.visible = false;
            item.render_order = order;
            Ok(Self {
                node,
                buffer,
                bytes: Vec::with_capacity(bytes),
            })
        }))
    }
    fn push(&mut self, data: &[f32]) {
        for v in data {
            self.bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    fn draw(&mut self, gpu: &mut GpuApp, count: usize) -> Result<(), String> {
        if count > 0 {
            self.buffer
                .write(gpu.renderer(), 0, &self.bytes)
                .map_err(|e| e.to_string())?;
        }
        let item = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        item.visible = count > 0;
        item.instance_count = Some(count as u32);
        self.bytes.clear();
        Ok(())
    }
}
impl Surf {
    pub(super) fn batches(&self) -> [Object3D; 4] {
        [
            self.crest.node,
            self.spray.node,
            self.swash.node,
            self.trail.node,
        ]
    }

    pub async fn new(
        gpu: &mut GpuApp,
        climate: &GpuBuffer,
        spectrum: &GpuBuffer,
        shore: &GpuBuffer,
    ) -> Result<Self, String> {
        let wave_sheet = |shader: &str| {
            format!(
                "{}\n{}\n{}\n{}",
                super::water::SHORE_SHADER,
                include_str!("water/spectrum.wgsl"),
                include_str!("surf/crest-common.wgsl"),
                shader,
            )
        };
        let crest = wave_sheet(include_str!("surf/crest.wgsl"));
        let spray = wave_sheet(include_str!("surf/spray.wgsl"));
        let wake = [
            super::water::SHORE_SHADER,
            include_str!("water/spectrum.wgsl"),
            include_str!("surf/wake.wgsl"),
        ]
        .join("\n");
        let waves = [climate, shore, spectrum];
        let conditions = [climate];
        let (crest, spray, swash, trail) = futures_util::try_join!(
            Batch::prepare(
                gpu,
                &waves,
                grid(41, 41)?,
                &crest,
                CRESTS,
                CRESTS * CREST_BYTES,
                1,
            ),
            Batch::prepare(
                gpu,
                &waves,
                environment::cards([[0., 0., 0.]])?,
                &spray,
                // Each droplet is its own instance but all drops from a
                // breaker share a single surveyed strand in storage.
                CRESTS * SPRAY,
                CRESTS * CREST_BYTES,
                5,
            ),
            Batch::prepare(
                gpu,
                &conditions,
                grid(PATCH_X, PATCH_Y)?,
                include_str!("surf/swash.wgsl"),
                PATCHES,
                PATCHES * PATCH_X * PATCH_Y * 32,
                1,
            ),
            Batch::prepare(
                gpu,
                &waves,
                grid(45, 5)?,
                &wake,
                TRAIL,
                TRAIL * WAKE_BYTES,
                1,
            ),
        )?;
        let (crest, spray, swash, trail) = (crest(gpu)?, spray(gpu)?, swash(gpu)?, trail(gpu)?);
        let mut material = MeshStandardMaterial::default();
        material.properties.vertex_colors = true;
        material.properties.side = Side::Double;
        material.roughness = 0.78;
        Ok(Self {
            seed: 0,
            front: SwellFront::new(0),
            sites: Vec::new(),
            states: HashMap::new(),
            patches: Vec::new(),
            wakes: Vec::with_capacity(TRAIL),
            boats: HashMap::new(),
            hulls: Vec::with_capacity(VESSELS),
            boat_geometry: boat::geometry()?,
            oar_geometry: boat::oar_geometry()?,
            boat_material: Arc::new(Material::Standard(material)),
            boat_root: gpu.insert_group(),
            crest,
            spray,
            swash,
            trail,
            last_origin: None,
            clock: 0.,
            refresh: 0.,
            swash_clock: 0.,
            impacts: Vec::with_capacity(16),
        })
    }
    pub fn skiff_stats(&self, gpu: &GpuApp, v: &VesselFrame) -> Option<Vec<f64>> {
        let boat = self.boats.get(&v.rider)?;
        let scene = gpu.scene();
        let hull = scene.get(boat.node).ok()?;
        let rider = scene.get(v.rider).ok()?;
        let mesh = scene.get(v.mesh).ok()?;
        let seat = hull.position + hull.quaternion * Vector3::Y * DECK;
        let mut grip_error = 0.0_f64;
        let mut reach = 0.0_f64;
        let mut tip_y = 0.;
        for (side, id) in [-1., 1.].into_iter().zip(boat.oars) {
            let oar = scene.get(id).ok()?;
            let shaft = oar.quaternion * Vector3::X;
            let grip = oar.position - shaft * 0.39;
            let target = Vector3::from(v.rowing.grip(side).map(f64::from));
            grip_error = grip_error.max(grip.distance(target));
            let tip = oar.position + shaft * f64::from(Rowing::TIP);
            reach = reach.max(tip.length());
            tip_y += tip.y * 0.5;
        }
        // Controlled boats sort first, even when the fleet is full.
        let contact = self.hulls.first()?;
        let center = [hull.position.x as f32, hull.position.z as f32];
        let (s, c) = v.heading.sin_cos();
        let nose = [
            center[0] + c * boat::HALF_LENGTH * 1.13,
            center[1] + s * boat::HALF_LENGTH * 1.13,
        ];
        Some(vec![
            hull.position.y,
            f64::from(boat.pose.pitch),
            f64::from(boat.pose.roll),
            self.clock - boat.boarded,
            self.wakes.len() as f64,
            seat.distance(rider.position),
            1. - hull.quaternion.dot(mesh.quaternion).abs().min(1.),
            grip_error,
            reach,
            tip_y,
            f64::from(boat.catches),
            f64::from(v.rowing.effort),
            f64::from(contact.sample(nose).height),
            f64::from(contact.sample(center).exclusion),
            f64::from(
                v.blade
                    .and_then(|id| scene.get(id).ok())
                    .is_some_and(|blade| blade.visible),
            ),
        ])
    }
    pub fn impacts(&self) -> &[SurfImpact] {
        &self.impacts
    }
    /// Water audio uses the same visible crest height, curl and foam
    /// as the GPU sheet. Survey only the bounded resident crest list
    /// when the opt-in audio frame is requested.
    pub fn sound_wash(
        &self,
        rooms: &HashMap<RoomKey, RoomChunk>,
        origin: (u32, i32, i32),
        listener: Vector3,
        right: Vector3,
        seconds: f64,
    ) -> [f32; 2] {
        let shift = world_origin(origin);
        let listener = listener + shift;
        let mut survey = Survey { rooms, seconds };
        let mut wash = 0.;
        let mut stereo = 0.;
        for strand in &self.sites {
            let site = &strand.site;
            let Some(state) = self.states.get(&site.key) else {
                continue;
            };
            let Some(sample) = survey.at(site.point) else {
                continue;
            };
            if sample.level - sample.bed <= 0.1 {
                continue;
            }
            if rooms.get(&sample.room).is_some_and(|room| {
                let local = [sample.x, sample.y];
                !room.living.broken(local)
                    && living::ice_thickness(&room.context, local, seconds) > 0.
            }) {
                continue;
            }
            let delta = Vector3::new(
                site.point[0] + f64::from(site.direction[0] * state.offset) - listener.x,
                0.,
                site.point[1] + f64::from(site.direction[1] * state.offset) - listener.z,
            );
            let distance = delta.length() as f32;
            if distance > 45. {
                continue;
            }
            let energy = (0.72 * state.height + 0.33 * state.foam)
                * (0.25 + 0.75 * state.curl.max(state.foam))
                * site.exposure
                / (1. + (distance / 13.).powi(2));
            // Independent breakers sum as acoustic power. A smooth
            // bounded response preserves the variation between quiet
            // harbor swells and storm surf even with twelve strands.
            let power = energy * energy;
            wash += power;
            stereo += power * right.dot(delta.normalize_or_zero()).clamp(-1., 1.) as f32;
        }
        let amplitude = wash.sqrt();
        [
            amplitude / (0.8 + amplitude),
            if wash > 0. { stereo / wash } else { 0. },
        ]
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "shared per-frame sea clock, world survey and vessel inputs"
    )]
    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        rooms: &HashMap<RoomKey, RoomChunk>,
        origin: (u32, i32, i32),
        camera: &clip::View,
        listener: Vector3,
        seconds: f64,
        visual: &water::VisualSurface<'_>,
        dt: f32,
        reduced_motion: bool,
        vessels: &[VesselFrame],
    ) -> Result<(), String> {
        let dt = dt.clamp(0., 0.1);
        let eye = camera.eye;
        let sea = visual.state();
        self.clock += f64::from(dt);
        self.impacts.clear();
        self.hulls.clear();
        let shift = world_origin(origin);
        if self.seed != origin.0 {
            self.seed = origin.0;
            self.front = SwellFront::new(origin.0);
            self.sites.clear();
            self.states.clear();
            self.patches.clear();
            self.wakes.clear();
            self.last_origin = None;
        }
        self.front.advance(sea, dt);
        if self.last_origin != Some(origin) || self.clock >= self.refresh {
            let mut survey = Survey { rooms, seconds };
            self.sites = sites(&mut survey, origin, eye + shift, listener + shift, sea);
            self.states
                .retain(|k, _| self.sites.iter().any(|strand| strand.site.key == *k));
            self.last_origin = Some(origin);
            self.refresh = self.clock + 1.4;
        }
        let mut survey = Survey { rooms, seconds };
        self.patches.retain(|p| {
            self.clock - p.last < 5.5
                && (p.site.point[0] - shift.x - eye.x).hypot(p.site.point[1] - shift.z - eye.z)
                    < 55.
        });
        let mut crest_count = 0;
        let mut spray_count = 0;
        let mut support = [None; CRESTS];
        for (slot, Strand { site, bed }) in support.iter_mut().zip(&self.sites) {
            let Some(sample) = survey.at(site.point) else {
                continue;
            };
            let Some(model) = Breaker::new(
                (sample.level - sample.bed).max(0.),
                site.grade,
                site.exposure,
                sea,
                0.,
            ) else {
                continue;
            };
            // Every shoal samples the same incoming group, including one
            // just streamed back in. Retain history only to detect impact.
            let state = self.front.sample(model, site.lag);
            let before = self.states.insert(site.key, state);
            if before.is_some_and(|old| state.has_collapsed(old)) && !reduced_motion {
                let patch =
                    if let Some(i) = self.patches.iter().position(|p| p.site.key == site.key) {
                        Some(i)
                    } else if self.patches.len() < PATCHES {
                        self.patches
                            .push(Patch::new(*site, &mut survey, sample.level, self.clock));
                        Some(self.patches.len() - 1)
                    } else {
                        None
                    };
                if let Some(i) = patch {
                    self.patches[i].collapse(model.height, self.clock);
                }
                if self.impacts.len() < 6 {
                    self.impacts.push(SurfImpact {
                        room: sample.room,
                        x: sample.x,
                        y: sample.y,
                        bed: sample.bed,
                        strength: (model.height * 1.6).clamp(0.12, 1.2),
                    });
                }
            }
            let alpha = (state.height / model.height.max(0.001)).min(1.);
            let moving = [
                site.point[0] + f64::from(site.direction[0] * state.offset),
                site.point[1] + f64::from(site.direction[1] * state.offset),
            ];
            let crest = CrestSupport {
                center: [(moving[0] - shift.x) as f32, (moving[1] - shift.z) as f32],
                direction: site.direction,
                width: model.half_width,
                length: site.length,
                height: state.height,
                lean: site.peel * model.travel,
                seed: site.seed,
            };
            // Preserve the moving support and collapse history even for a
            // boat behind the camera. Both shaders fade out under water.
            *slot = Some(crest);
            if alpha == 0. || eye.y < f64::from(sample.level) - 0.07 {
                continue;
            }
            // Profile height <= 1.25 and surface detail <= 1.167.
            let sheet = visual.visible(
                &camera.frustum,
                crest.center,
                crest.half_extents(),
                state.height * 1.5,
            );
            // Spray is airborne and may outlive the visible lip. Bound
            // parcel age from peel(), launch [.48,.78] and span <= .56 s.
            let spread = site.peel.abs() + 0.023;
            let spray = !reduced_motion
                && state.phase + spread >= 0.48
                && (state.phase - spread - 0.78) * model.period <= 0.56;
            if !sheet && !spray {
                continue;
            }
            // Use a local phase coordinate. Addressing spectrum and shore
            // storage from the floating render origin loses the roll at a
            // doorway; a global f32 would also lose metres in distant rooms.
            let ctx = PitRoomContext {
                seed: origin.0,
                x: sample.room.0,
                y: sample.room.1,
            };
            let phase = crate::hydrology::phase(&ctx, sample.x, sample.y).map(|q| q * ROOM_SIZE);
            let values = [
                (site.point[0] - shift.x) as f32,
                sample.level,
                (site.point[1] - shift.z) as f32,
                model.half_width,
                site.direction[0],
                site.direction[1],
                site.length,
                state.height,
                state.offset,
                state.curl,
                state.foam,
                state.phase,
                alpha,
                site.seed,
                model.period,
                model.height,
                phase[0],
                phase[1],
                site.peel,
                model.travel,
            ];
            let push = |batch: &mut Batch| {
                batch.push(&values);
                for row in bed {
                    batch.push(row);
                }
            };
            if sheet {
                push(&mut self.crest);
                crest_count += 1;
            }
            if spray {
                push(&mut self.spray);
                spray_count += SPRAY;
            }
        }
        self.crest.draw(gpu, crest_count)?;
        self.spray.draw(gpu, spray_count)?;
        self.swash_clock += dt;
        if self.swash_clock >= 1. / 14. {
            let elapsed = self.swash_clock.min(0.15);
            self.swash_clock = 0.;
            for patch in &mut self.patches {
                patch.follow_stage(&mut survey);
                patch.grid.advance(elapsed);
            }
        }
        for patch in &self.patches {
            for (i, cell) in patch.grid.state.iter().enumerate() {
                let point = Patch::point(&patch.site, i % PATCH_X, i / PATCH_X);
                let excess = (cell.depth - patch.initial[i]).max(0.);
                let opacity = (excess * 4. + cell.foam * 1.8).clamp(0., 0.88);
                self.swash.push(&[
                    (point[0] - shift.x) as f32,
                    patch.bed[i] + cell.depth + 0.012,
                    (point[1] - shift.z) as f32,
                    opacity,
                    cell.foam,
                    cell.depth,
                    cell.wetness,
                    0.,
                ]);
            }
        }
        self.swash.draw(gpu, self.patches.len())?;
        let mut nearest: Vec<_> = vessels
            .iter()
            .filter(|v| (v.position - eye).length() < 68.)
            .collect();
        nearest.sort_by(|a, b| {
            b.controlled.cmp(&a.controlled).then_with(|| {
                (a.position - eye)
                    .length_squared()
                    .total_cmp(&(b.position - eye).length_squared())
            })
        });
        nearest.truncate(VESSELS);
        let removed: Vec<_> = self
            .boats
            .keys()
            .copied()
            .filter(|id| !nearest.iter().any(|v| v.rider == *id))
            .collect();
        for id in removed {
            if let Some(boat) = self.boats.remove(&id) {
                gpu.dispose(boat.node).map_err(|e| e.to_string())?;
            }
        }
        // Resolve the keel and each oar against the same moving surface,
        // including crests that straddle a room boundary.
        let surface = |s: Sample, p: [f32; 2]| {
            let ctx = PitRoomContext {
                seed: origin.0,
                x: s.room.0,
                y: s.room.1,
            };
            let phase = crate::hydrology::phase(&ctx, s.x, s.y).map(|q| q * ROOM_SIZE);
            let level = visual.height(phase, s.level, s.bed);
            let breaker = support
                .iter()
                .flatten()
                .fold(0_f32, |h, crest| h.max(crest.height_at(p)));
            level + breaker
        };
        for vessel in nearest {
            let at = [vessel.position.x as f32, vessel.position.z as f32];
            let pose = vessel_pose(
                at,
                vessel.heading,
                boat::HALF_LENGTH * 0.82,
                boat::HALF_WIDTH * 0.78,
                boat::DRAFT,
                |p| {
                    let world = [shift.x + f64::from(p[0]), shift.z + f64::from(p[1])];
                    survey.at(world).map_or(
                        (
                            vessel.position.y as f32 - 0.1,
                            vessel.position.y as f32 - 0.8,
                        ),
                        |s| (surface(s, p), s.bed),
                    )
                },
            );
            if !self.boats.contains_key(&vessel.rider) {
                let node = gpu
                    .spawn_with_material(
                        self.boat_root,
                        Arc::clone(&self.boat_geometry),
                        Arc::clone(&self.boat_material),
                        Default::default(),
                    )
                    .map_err(|e| e.to_string())?;
                let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
                item.cast_shadow = true;
                item.receive_shadow = true;
                let mut spawn_oar = |side| -> Result<Object3D, String> {
                    let child = gpu
                        .spawn_with_material(
                            node,
                            Arc::clone(&self.oar_geometry),
                            Arc::clone(&self.boat_material),
                            Default::default(),
                        )
                        .map_err(|e| e.to_string())?;
                    let oar = gpu.scene_mut().get_mut(child).map_err(|e| e.to_string())?;
                    oar.position = Vector3::from(Rowing::lock(side).map(f64::from));
                    oar.cast_shadow = true;
                    oar.receive_shadow = true;
                    Ok(child)
                };
                let oars = [spawn_oar(-1.)?, spawn_oar(1.)?];
                self.boats.insert(
                    vessel.rider,
                    Boat {
                        node,
                        oars,
                        wet: [false; 2],
                        catches: 0,
                        pose,
                        last_emit: -10.,
                        boarded: self.clock,
                    },
                );
            }
            let Some(boat) = self.boats.get_mut(&vessel.rider) else {
                continue;
            };
            let k = 1. - (-dt * 8.).exp();
            boat.pose.height += (pose.height - boat.pose.height) * k;
            boat.pose.pitch += (pose.pitch - boat.pose.pitch) * k;
            boat.pose.roll += (pose.roll - boat.pose.roll) * k;
            boat.pose.submerged = pose.submerged;
            self.hulls.push(HullDisplacement::new(
                at,
                vessel.heading,
                boat::HALF_LENGTH,
                boat::HALF_WIDTH,
                boat::DRAFT,
                pose.submerged,
                if reduced_motion {
                    [0.; 2]
                } else {
                    vessel.velocity
                },
            ));
            let node = gpu
                .scene_mut()
                .get_mut(boat.node)
                .map_err(|e| e.to_string())?;
            node.position = Vector3::new(
                vessel.position.x,
                f64::from(boat.pose.height),
                vessel.position.z,
            );
            node.quaternion = Quaternion::from_rotation_y(-f64::from(vessel.heading))
                * Quaternion::from_rotation_z(f64::from(boat.pose.pitch))
                * Quaternion::from_rotation_x(-f64::from(boat.pose.roll));
            // The nine probes have just resolved this frame's hull. Apply
            // the same transform to the rider, including the deck offset,
            // before shadow and colour passes. Using the previous pose
            // separated the rider from the boat in steep surf and on entry.
            let attitude = node.quaternion;
            let keel = node.position;
            let seat = keel + attitude * Vector3::Y * DECK;
            let scene = gpu.scene_mut();
            scene
                .get_mut(vessel.rider)
                .map_err(|e| e.to_string())?
                .position = seat;
            scene
                .get_mut(vessel.mesh)
                .map_err(|e| e.to_string())?
                .quaternion = attitude;
            if let Some(blade) = vessel.blade {
                scene.get_mut(blade).map_err(|e| e.to_string())?.quaternion = attitude;
            }
            for (i, (side, id)) in [-1., 1.].into_iter().zip(boat.oars).enumerate() {
                let oar = scene.get_mut(id).map_err(|e| e.to_string())?;
                oar.quaternion = boat::rotation(vessel.rowing, side);
                if reduced_motion || vessel.rowing.effort < 0.3 {
                    boat.wet[i] = false;
                    continue;
                }
                let local = oar.position + oar.quaternion * Vector3::X * f64::from(Rowing::TIP);
                let tip = keel + attitude * local;
                let world = [tip.x + shift.x, tip.z + shift.z];
                let Some(sample) = survey.at(world).filter(|s| s.level - s.bed > 0.035) else {
                    boat.wet[i] = false;
                    continue;
                };
                let depth = surface(sample, [tip.x as f32, tip.z as f32]) - tip.y as f32;
                // Hysteresis prevents chop at the tip from firing a string
                // of duplicate catches at the start of a stroke.
                let wet = depth > if boat.wet[i] { -0.035 } else { 0.012 };
                if wet && !boat.wet[i] && self.impacts.len() < 12 {
                    self.impacts.push(SurfImpact {
                        room: sample.room,
                        x: sample.x,
                        y: sample.y,
                        bed: sample.bed,
                        strength: 0.12 + 0.32 * vessel.rowing.effort,
                    });
                    boat.catches = boat.catches.saturating_add(1);
                }
                boat.wet[i] = wet;
            }
            let speed = vessel.velocity[0].hypot(vessel.velocity[1]);
            if speed > 0.45
                && boat.pose.submerged > 0.2
                && self.clock - boat.last_emit > 0.22
                && !reduced_motion
            {
                let (s, c) = vessel.heading.sin_cos();
                let point = [
                    shift.x + vessel.position.x - f64::from(c) * 0.93,
                    shift.z + vessel.position.z - f64::from(s) * 0.93,
                ];
                if let Some(sample) = survey.at(point).filter(|s| s.level - s.bed > 0.035) {
                    boat.last_emit = self.clock;
                    if self.wakes.len() >= TRAIL {
                        self.wakes.remove(0);
                    }
                    self.wakes.push(DriftingWake::new(Wake {
                        position: point,
                        heading: vessel.heading,
                        born: self.clock,
                        speed,
                        level: sample.level,
                    }));
                    if self.impacts.len() < 8 {
                        self.impacts.push(SurfImpact {
                            room: sample.room,
                            x: sample.x,
                            y: sample.y,
                            bed: sample.bed,
                            strength: (speed * 0.18).clamp(0.12, 0.85),
                        });
                    }
                }
            }
        }
        if reduced_motion {
            self.wakes.clear();
        }
        let mut wake_count = 0;
        self.wakes.retain_mut(|drift| {
            let Some(wake) = drift.advance(self.clock, |point| {
                let s = survey.at(point).filter(|s| s.level - s.bed > 0.035)?;
                let chunk = rooms.get(&s.room)?;
                let local = [s.x, s.y];
                let contact = living::WaterContact::at(
                    &chunk.context,
                    chunk.living.field,
                    seconds,
                    local,
                    chunk.living.broken(local),
                );
                let [vx, vy] = contact.velocity;
                (!contact.solid).then_some((contact.level, [vx, -vy]))
            }) else {
                return false;
            };
            let Some(r) = wake.sample(self.clock) else {
                return false;
            };
            // Advect every live ring. Only survey its 32 edge depths if
            // the displaced strip could contribute to this view.
            let center = [
                (wake.position[0] - shift.x) as f32,
                (wake.position[1] - shift.z) as f32,
            ];
            let outer = (r.radius + r.wavelength * 0.5).max(0.07);
            if !visual.visible(&camera.frustum, center, [outer; 2], r.amplitude) {
                return true;
            }
            wake_count += 1;
            let phase = [
                (wake.position[0] + 20.).rem_euclid(1280.) as f32,
                (-wake.position[1] + 20.).rem_euclid(1280.) as f32,
            ];
            let header = [
                center[0],
                wake.level,
                center[1],
                r.radius,
                wake.heading,
                r.wavelength,
                r.amplitude,
                r.foam,
                phase[0],
                phase[1],
                0.,
                0.,
            ];
            self.trail.push(&header);
            // Resolve the wet footprint on both edges of the strip. The
            // GPU interpolates these depths and samples the live surface
            // for every vertex, including vertices spanning a room cut.
            for sector in 0..WAKE_SECTORS {
                let angle =
                    sector as f32 * std::f32::consts::TAU / WAKE_SECTORS as f32 + wake.heading;
                let (sin, cos) = angle.sin_cos();
                let depth = [-0.5, 0.5].map(|side| {
                    let radius = (r.radius + side * r.wavelength).max(0.07);
                    let point = [
                        wake.position[0] + f64::from(cos * radius),
                        wake.position[1] + f64::from(sin * radius),
                    ];
                    survey.at(point).map_or(-3., |s| s.level - s.bed)
                });
                self.trail.push(&depth);
            }
            true
        });
        self.trail.draw(gpu, wake_count)?;
        Ok(())
    }
}

fn sites(
    survey: &mut Survey<'_>,
    origin: (u32, i32, i32),
    eye: Vector3,
    listener: Vector3,
    sea: SeaState,
) -> Vec<Strand> {
    let mut choices = Vec::new();
    for (&key, room) in survey.rooms {
        let center = [
            f64::from(key.0) * f64::from(ROOM_SIZE),
            -f64::from(key.1) * f64::from(ROOM_SIZE),
        ];
        if (center[0] - listener.x).hypot(center[1] - listener.z) > 75. {
            continue;
        }
        const N: usize = 12;
        for j in 0..N {
            for i in 0..N {
                let local = [
                    -HALF + (i as f32 + 0.5) * ROOM_SIZE / N as f32,
                    -HALF + (j as f32 + 0.5) * ROOM_SIZE / N as f32,
                ];
                let point = [
                    center[0] + f64::from(local[0]),
                    center[1] - f64::from(local[1]),
                ];
                let distance = (point[0] - eye.x)
                    .hypot(point[1] - eye.z)
                    .min((point[0] - listener.x).hypot(point[1] - listener.z));
                if distance > 45. {
                    continue;
                }
                let Some(sample) = survey.at(point) else {
                    continue;
                };
                let depth = sample.level - sample.bed;
                if !(0.24..=2.1).contains(&depth) {
                    continue;
                }
                let d = 0.7;
                let h = |x, y| room.terrain.surface(x, y).map_or(sample.bed, |(h, _)| h);
                let gx = (h(local[0] + d, local[1]) - h(local[0] - d, local[1])) / (2. * d);
                let gz = -(h(local[0], local[1] + d) - h(local[0], local[1] - d)) / (2. * d);
                let grade = gx.hypot(gz);
                if grade < 0.035 {
                    continue;
                }
                // Follow the downslope ray. A footprint with no open
                // approach cannot support an incoming wave. On the far
                // side of a room cut this samples the neighbouring bed.
                let [dx, dy] = SwellFront::refract([gx / grade, -gz / grade], depth);
                let direction = [dx, -dy];
                let [near, mid, far] = [1.75, 4., 7.].map(|metres| {
                    let p = [
                        point[0] - f64::from(direction[0] * metres),
                        point[1] - f64::from(direction[1] * metres),
                    ];
                    survey.at(p).map_or(0., |s| (s.level - s.bed).max(0.))
                });
                if near < 0.24 || mid < 0.16 || depth > near + 0.12 {
                    continue;
                }
                let fetch = ((near.min(mid) - 0.14) * 1.6).clamp(0., 1.)
                    * (0.42 + 0.58 * (far / 0.85).clamp(0., 1.));
                // No swell reaches a pond or a brook.
                let water = drainage::survey(origin.0, key, local[0], local[1]);
                let exposure = water.sea * fetch;
                if exposure < 0.05 {
                    continue;
                }
                if !room.living.broken(local)
                    && living::ice_thickness(&room.context, local, survey.seconds) > 0.03
                {
                    continue;
                }
                let seed = game_sim::grid::unit(distributed_game_world::variation(
                    (key.0 as u32).wrapping_mul(0x9e3779b9)
                        ^ (key.1 as u32).rotate_left(17)
                        ^ (i as u32).wrapping_mul(7919)
                        ^ j as u32,
                ));
                let length = 1.8 + exposure * 4.15 + seed * 0.45;
                // Along the mesh tangent (-dz, dx), the rising crest
                // reaches the end facing the incident swell first.
                let peel = (length * (dx * SWELL_HEADING[1] - dy * SWELL_HEADING[0]) / 24.)
                    .clamp(-0.115, 0.115);
                let site = Site {
                    key: (key.0, key.1, i as u8, j as u8),
                    point,
                    direction,
                    depth,
                    grade,
                    exposure,
                    length,
                    lag: SwellFront::lag([point[0], -point[1]]),
                    peel,
                    seed,
                };
                if Breaker::new(site.depth, site.grade, site.exposure, sea, 0.).is_none() {
                    continue;
                }
                // Prefer a true shoaling face to isolated bumps in the lake bottom.
                let priority = 0.48 + exposure + 0.6 * grade.min(0.5);
                choices.push((distance / f64::from(priority), site));
            }
        }
    }
    choices.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.key.cmp(&b.1.key)));
    let mut selected: Vec<Site> = Vec::with_capacity(CRESTS);
    for (_, site) in choices {
        if selected.iter().all(|other| {
            let length = site.length + other.length;
            let delta = [
                site.point[0] - other.point[0],
                site.point[1] - other.point[1],
            ];
            let normal = site.direction.map(f64::from);
            let along = (delta[1] * normal[0] - delta[0] * normal[1]).abs();
            let across = (delta[0] * normal[0] + delta[1] * normal[1]).abs();
            // Parallel fronts can follow each other. Avoid crossing ribbons
            // where adjacent survey normals face different shores.
            let aligned =
                site.direction[0] * other.direction[0] + site.direction[1] * other.direction[1];
            let gap = if aligned > 0.7 { 4.3 } else { 6.3 };
            across.hypot(along * gap / f64::from(length * if aligned > 0.9 { 0.78 } else { 0.93 }))
                > gap
        }) {
            selected.push(site);
        }
        if selected.len() == CRESTS {
            break;
        }
    }
    selected
        .into_iter()
        .map(|site| Strand::survey(site, survey))
        .collect()
}
