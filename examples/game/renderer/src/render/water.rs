//! One spectral ocean and a bounded cache of room-local shoreline histories.
//! The collision simulation still owns every floor and actor position.
use super::*;
mod contact;
use contact::GroundWater;
mod fft;
mod grid;
mod pools;
pub(super) use grid::Grid;
mod splash;
use crate::hydrology::{self, Sheet};
use distributed_game_world::water::{
    boats::{vessel_pose, HullDisplacement},
    interaction::{
        self, HullPose, Impact, Impacts, Priority, Splashes, Walker, WalkerSample, MAX_IMPACTS,
    },
    shore::FoamControls,
    spectral::{geometry_grid_height, Cell, GeometryFrame, Ocean, SeaState, Spectrum, AREA, CELLS},
};
pub(super) use fft::GpuOcean;
use splash::Spray;

use crate::hydrology::shore::{ShoreAtlas, PHASE_PERIOD};
pub(super) const SHORE_SHADER: &str = include_str!("water/shore.wgsl");
// One header, two vectors per live impact, then three per resolved vessel.
const CONTACT_BYTES: usize = (1 + MAX_IMPACTS * 2 + 3 * surf::VESSELS) * 16;

// The inverse FFT is unscaled. Every coefficient and its conjugate can
// contribute their magnitude. Weather multipliers and direction cosines
// are bounded by one. Only the first three bands deform the mesh.
fn wave_bound(spectrum: &Spectrum) -> f64 {
    spectrum
        .coefficients()
        .take(3 * AREA)
        .enumerate()
        .map(|(i, [a, b, c, d, ..])| {
            let gain = if i < 2 * AREA { 1. } else { 0.4 };
            f64::from(a.hypot(b) + c.hypot(d)) * 2. * gain
        })
        .sum()
}

fn encode(bytes: &mut [u8], index: usize, values: [f32; 4]) {
    for (v, b) in values
        .iter()
        .zip(bytes[index * 16..index * 16 + 16].as_chunks_mut::<4>().0)
    {
        *b = v.to_le_bytes();
    }
}

#[derive(Default)]
struct ActorContact {
    next_axle: f32,
    walker: Walker,
    seen: f32,
    swing: u8,
}

// One small event survives the gap between 30 Hz audio control samples.
// Repeated frames carry the same id and the guest consumes it exactly once.
#[derive(Default)]
struct Footfall {
    id: u16,
    born: f32,
    strength: f32,
    depth: f32,
    speed: f32,
    offset: [f32; 2],
}

/// Geometry sampled from the last successful wave upload. The GPU path
/// lazily mirrors only displacement when a contact needs it; the CPU fallback
/// reuses its existing exact bilinear FFT cells. Neither requires readback.
struct UploadedWaves {
    time: f32,
    state: SeaState,
    gpu: bool,
    prepared: std::cell::OnceCell<GeometryFrame>,
}

pub(super) struct VisualSurface<'a> {
    state: SeaState,
    wave_bound: f64,
    frame: Option<&'a UploadedWaves>,
    spectrum: &'a Spectrum,
    cells: Option<&'a [Cell]>,
    shore: &'a ShoreAtlas,
    contacts: &'a Impacts,
    real_time: f32,
    wind: f32,
}

impl VisualSurface<'_> {
    pub fn state(&self) -> SeaState {
        self.state
    }

    /// A surface decal follows the same three spectral bands as the sheet.
    /// Include the entire possible excursion, even when the FFT lives on
    /// the GPU. The remaining margin covers tide, foam and rounding.
    pub fn visible(&self, frustum: &Frustum, center: [f32; 2], half: [f32; 2], rise: f32) -> bool {
        let center = Vector3::new(
            center[0].into(),
            game_sim::mobpit::drainage::BASIN.level().into(),
            center[1].into(),
        );
        let [x, z] = half.map(|r| f64::from(r) + self.wave_bound * 0.58 + 0.05);
        let extent = Vector3::new(x, self.wave_bound + 0.5, z);
        frustum.intersects_box(distributed_game_three::three_rs_wasm::math::Box3 {
            min: center - extent,
            max: center + extent + Vector3::Y * f64::from(rise),
        })
    }

    fn spectrum(&self, point: [f32; 2], depth: f32, ice: f32) -> f32 {
        if let Some(cells) = self.cells {
            geometry_grid_height(cells, point, depth, ice)
        } else {
            self.frame.map_or(0., |frame| {
                frame
                    .prepared
                    .get_or_init(|| self.spectrum.geometry_frame(frame.time, frame.state))
                    .height(point, depth, ice)
            })
        }
    }

    /// Drawn water height at a physical (periodic) metre coordinate. Use
    /// uploaded shoreline stage/ice/history, the same smooth shoal, runup
    /// and contact envelopes as the shader. Hull pressure is excluded to
    /// avoid feeding the boat's own displacement back into its buoyancy.
    pub fn height(&self, point: [f32; 2], datum: f32, bed: f32) -> f32 {
        let shore = self.shore.visual_sample(point);
        let level = shore.level.unwrap_or(datum);
        let depth = level - bed;
        let spectral = self.spectrum(point, depth, shore.ice);
        let contact = self
            .contacts
            .events()
            .iter()
            .map(|&event| interaction::ripple(event, point, self.real_time, PHASE_PERIOD))
            .sum::<f32>();
        let swash = if depth < 0.23 {
            let q = point.map(|v| v * std::f32::consts::TAU / PHASE_PERIOD);
            let t = self.real_time;
            let group = 0.58 + 0.42 * (q[0] * 35. + q[1] * 21. - t * 0.68).cos();
            let runup = 0.016 * (t * 0.19 + q[0] * 4. + q[1] * 3.).sin()
                + shore.rain * 0.021
                + (q[0] * 134. + q[1] * 80. - t * 2.12).sin()
                    * group
                    * (0.038 + 0.044 * self.wind)
                    * (1. - shore.flow * 0.41);
            let u = ((depth - 0.04) / 0.19).clamp(0., 1.);
            runup * (1. - u * u * (3. - 2. * u)) * (1. - shore.ice)
        } else {
            0.
        };
        let wave = spectral + (contact * (1. - shore.ice) + swash) * (1. - 0.8 * shore.ice);
        let raised = if shore.held > 0.001 {
            (depth + wave).max(shore.held)
        } else {
            depth + wave
        };
        bed + raised
    }
}

pub(super) struct WaterRenderer {
    pub(super) material: Arc<Material>,
    sheet: Option<clip::Surface>,
    origin: (i32, i32),
    drawn: Vec<(i32, i32)>,
    visible: Vec<(i32, i32)>,
    pub shore_buffer: GpuBuffer,
    pub(super) wave_buffer: GpuBuffer,
    impact_buffer: GpuBuffer,
    wave_bound: f64,
    ocean: Ocean,
    gpu_ocean: Option<GpuOcean>,
    reseed_gpu: bool,
    pub(super) shore: ShoreAtlas,
    pools: pools::PoolAtlas,
    impacts: Impacts,
    controls: FoamControls,
    seed: u32,
    time: f32,
    real_time: f32,
    step: f32,
    state: SeaState,
    uploaded: Option<UploadedWaves>,
    profile: Option<SeaState>,
    contacts: contact::ContactClock,
    actors: HashMap<String, ActorContact>,
    footfall: Footfall,
    contact_origin: Option<(i32, i32)>,
    splashes: Splashes,
    spray: Spray,
    reduced_motion: bool,
}

impl WaterRenderer {
    pub(super) fn drops(&self) -> Object3D {
        self.spray.drops.node
    }

    pub(super) fn crowns(&self) -> Object3D {
        self.spray.crowns.node
    }

    pub async fn new(
        gpu: &mut GpuApp,
        field: &GpuBuffer,
        sky: &GpuBuffer,
        software: bool,
    ) -> Result<Self, String> {
        let shore = ShoreAtlas::new();
        let pools = pools::PoolAtlas::new(gpu)?;
        let shore_buffer = GpuBuffer::new(gpu.renderer(), &shore.bytes, BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        let wave_buffer =
            GpuBuffer::zeroed(gpu.renderer(), (CELLS * 32) as u64, BufferAccess::ReadWrite)
                .map_err(|e| e.to_string())?;
        let impact_buffer =
            GpuBuffer::zeroed(gpu.renderer(), CONTACT_BYTES as u64, BufferAccess::Read)
                .map_err(|e| e.to_string())?;
        let lighting = if software {
            include_str!("compact/water.wgsl").to_owned()
        } else {
            [
                include_str!("country.wgsl"),
                include_str!("air.wgsl"),
                include_str!("aurora.wgsl"),
                &panorama::shader(4),
                include_str!("water/sky.wgsl"),
                include_str!("water/optics.wgsl"),
                include_str!("water/net.wgsl"),
                include_str!("water/fresh.wgsl"),
                include_str!("water/surface.wgsl"),
            ]
            .join("\n")
        };
        let shader = [
            include_str!("climate.wgsl"),
            SHORE_SHADER,
            pools::SHADER,
            include_str!("water/spectrum.wgsl"),
            include_str!("water/hull.wgsl"),
            include_str!("water/displace.wgsl"),
            &lighting,
        ]
        .join("\n");
        let seed = game_sim::mobpit::DEFAULT_SEED;
        let ocean = Ocean::new(seed);
        // FFT support is optional. A validation failure retains CPU waves.
        let (program, gpu_ocean, spray) = futures_util::try_join!(
            async {
                ShaderProgram::with_projection(
                    gpu.renderer(),
                    &shader,
                    &[
                        field,
                        &shore_buffer,
                        &wave_buffer,
                        &impact_buffer,
                        sky,
                        &pools.buffer,
                    ],
                    &[],
                    include_str!("water/project.wgsl"),
                )
                .await
                .map_err(|e| e.to_string())
            },
            async { Ok(GpuOcean::new(gpu, &wave_buffer, &ocean.spectrum).await.ok()) },
            Spray::prepare(gpu, field),
        )?;
        let mut mat = MeshBasicMaterial::default();
        mat.properties.vertex_program = Some(Arc::new(program));
        mat.properties.transparent = true;
        mat.properties.force_single_pass = true;
        mat.properties.depth_write = false;
        mat.properties.side = Side::Double;
        mat.properties.fog = false; // surface.wgsl mixes it in
        let material = Arc::new(Material::Basic(mat));
        let mut result = Self {
            material,
            sheet: None,
            origin: (0, 0),
            drawn: Vec::new(),
            visible: Vec::new(),
            shore_buffer,
            wave_buffer,
            impact_buffer,
            wave_bound: wave_bound(&ocean.spectrum),
            ocean,
            gpu_ocean,
            reseed_gpu: false,
            shore,
            pools,
            impacts: Impacts::default(),
            controls: FoamControls::default(),
            seed,
            time: 0.,
            real_time: 0.,
            step: 1.,
            state: SeaState::HARBOR,
            uploaded: None,
            profile: None,
            contacts: contact::ContactClock::default(),
            actors: HashMap::new(),
            footfall: Footfall::default(),
            contact_origin: None,
            splashes: Splashes::default(),
            spray: spray(gpu)?,
            reduced_motion: false,
        };
        result.advance(gpu, 0., 0.25, 0., 0.)?;
        Ok(result)
    }

    /// The assembled sheet spans all visible rooms. Rebuild it only if
    /// recutting the ground actually changed a tile in that sheet.
    pub fn invalidate_surface(&mut self) {
        self.drawn.clear();
    }

    pub fn register(&mut self, ctx: &PitRoomContext, terrain: &RoomTerrain) {
        if self.seed != ctx.seed {
            self.seed = ctx.seed;
            self.drawn.clear();
            self.ocean = Ocean::new(ctx.seed);
            self.wave_bound = wave_bound(&self.ocean.spectrum);
            self.uploaded = None;
            self.reseed_gpu = true;
            self.shore = ShoreAtlas::new();
            self.impacts = Impacts::default();
            self.step = 1.;
            self.actors.clear();
            self.footfall.strength = 0.;
            self.contact_origin = None;
            self.splashes.clear();
        }
        self.shore.register(ctx, terrain);
    }
    pub fn advance(
        &mut self,
        gpu: &GpuApp,
        dt: f32,
        wind: f32,
        rain: f32,
        frost: f32,
    ) -> Result<(), String> {
        let dt = dt.clamp(0., 0.1);
        self.state = self
            .profile
            .unwrap_or_else(|| SeaState::weather(wind, rain, frost));
        // Weather remains live in all three preview spectra.
        self.state.rain = rain;
        self.state.frost = frost;
        self.time += dt * self.state.rate;
        self.real_time += dt;
        self.splashes.advance(self.real_time);
        self.step += dt;
        if self.step >= 1. / 30. {
            let elapsed = self.step.min(0.1);
            self.step = 0.;
            let gpu_result = self.gpu_ocean.as_mut().map(|ocean| {
                if self.reseed_gpu {
                    ocean.reseed(gpu, &self.ocean.spectrum)?;
                }
                ocean.advance(gpu, self.time, elapsed, self.state)
            });
            self.reseed_gpu = false;
            let uploaded_gpu = matches!(gpu_result, Some(Ok(())));
            if !uploaded_gpu {
                self.gpu_ocean = None;
                let cells = self.ocean.update(self.time, elapsed, self.state);
                let mut bytes = vec![0; CELLS * 32];
                for (i, cell) in cells.iter().enumerate() {
                    encode(&mut bytes, i * 2, cell.displacement);
                    encode(&mut bytes, i * 2 + 1, cell.shading);
                }
                self.wave_buffer
                    .write(gpu.renderer(), 0, &bytes)
                    .map_err(|e| e.to_string())?;
            }
            self.uploaded = Some(UploadedWaves {
                time: self.time,
                state: self.state,
                gpu: uploaded_gpu,
                prepared: std::cell::OnceCell::new(),
            });
        }
        let uploads =
            self.shore
                .advance(dt, self.real_time, self.state, self.controls, &self.impacts);
        for range in uploads.ranges() {
            self.shore_buffer
                .write(gpu.renderer(), range.start as u64, &self.shore.bytes[range])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// The hulls, stern impacts and rider all refer to the pose from this
    /// frame. Upload them after buoyancy has sampled the updated spectrum.
    pub fn sync_contacts(
        &self,
        gpu: &mut GpuApp,
        hulls: &[HullDisplacement],
        frustum: &Frustum,
    ) -> Result<(), String> {
        let mut bytes = [0; CONTACT_BYTES];
        let mut impacts = 0;
        let mut strength = 0.;
        for (age, e) in contact::live_impacts(&self.impacts, self.real_time) {
            strength += e.strength.abs();
            encode(
                &mut bytes,
                1 + impacts * 2,
                [e.position[0], e.position[1], age, e.strength],
            );
            encode(
                &mut bytes,
                2 + impacts * 2,
                [e.velocity[0], e.velocity[1], e.radius, e.silt],
            );
            impacts += 1;
        }
        let count = hulls.len().min(surf::VESSELS);
        encode(
            &mut bytes,
            0,
            [
                self.real_time,
                impacts as f32,
                self.state.wind,
                count as f32,
            ],
        );
        let hull_start = 1 + impacts * 2;
        for (i, hull) in hulls.iter().take(count).enumerate() {
            for (j, entry) in hull.packed().into_iter().enumerate() {
                encode(&mut bytes, hull_start + i * 3 + j, entry);
            }
        }
        let used = (hull_start + count * 3) * 16;
        self.impact_buffer
            .write(gpu.renderer(), 0, &bytes[..used])
            .map_err(|e| e.to_string())?;
        if let Some(sheet) = &self.sheet {
            let origin = gpu
                .scene()
                .get(sheet.node)
                .map_err(|e| e.to_string())?
                .position;
            // Each contact adds at most .031 m per unit strength, even
            // when every packet reaches the same vertex at its crest.
            sheet.trim_moving(
                gpu,
                frustum,
                origin,
                Vector3::Y * f64::from(strength * 0.031),
            )?;
        }
        Ok(())
    }
    /// three-rs snapshots the framebuffer immediately before each
    /// viewport-reading draw. Assemble one sheet for the entire resident
    /// shoreline so a neighboring tile never sees a previously shaded tile.
    pub fn sync_surface(
        &mut self,
        gpu: &mut GpuApp,
        rooms: &HashMap<(i32, i32), RoomChunk>,
        (_, x, y): (u32, i32, i32),
        submerged: bool,
    ) -> Result<(), String> {
        self.pools.sync(gpu, rooms, self.real_time)?;
        // A distant warp may alias the thirty-two-room phase lattice.
        // Adjacent cuts (including -1 to 0) retain both wake and droplets.
        if self
            .contact_origin
            .replace((x, y))
            .is_some_and(|(old_x, old_y)| old_x.abs_diff(x) > 1 || old_y.abs_diff(y) > 1)
        {
            self.actors.clear();
            self.footfall.strength = 0.;
            self.impacts = Impacts::default();
            self.splashes.clear();
        }
        self.spray.draw(
            gpu,
            &self.splashes,
            &self.impacts,
            self.real_time,
            (x, y),
            rooms,
        )?;
        self.visible.clear();
        self.visible.extend(rooms.iter().filter_map(|(pos, room)| {
            room.surface
                .as_ref()
                .filter(|tile| !tile.indices.is_empty())
                .map(|_| *pos)
        }));
        self.visible.sort_unstable();
        if self.visible.is_empty() {
            if let Some(sheet) = self.sheet.take() {
                gpu.dispose(sheet.node).map_err(|e| e.to_string())?;
            }
            self.drawn.clear();
            return Ok(());
        }
        if self.drawn != self.visible {
            let mut batch = Sheet::batch(
                self.visible
                    .iter()
                    .filter_map(|pos| rooms[pos].surface.as_ref()),
            );
            for &(rx, ry) in &self.visible {
                if let Some(tile) = &rooms[&(rx, ry)].surface {
                    batch.append(tile, rx - x, ry - y);
                }
            }
            let geometry = Arc::new(clipped_mesh(batch.positions, batch.climate, batch.indices)?);
            let phase = hydrology::phase(
                &PitRoomContext {
                    seed: self.seed,
                    x,
                    y,
                },
                0.,
                0.,
            );
            Arc::make_mut(&mut self.material)
                .properties_mut()
                .vertex_uniforms[0] = [phase[0], phase[1], ROOM_SIZE, 0.];
            let id = if let Some(sheet) = &self.sheet {
                let node = gpu
                    .scene_mut()
                    .get_mut(sheet.node)
                    .map_err(|e| e.to_string())?;
                if let NodeKind::Mesh(mesh) = &mut node.kind {
                    mesh.geometry = Arc::clone(&geometry);
                    mesh.materials[0] = Arc::clone(&self.material);
                }
                sheet.node
            } else {
                let sheet = gpu.scene_mut().insert(NodeKind::Mesh(Mesh::new(
                    Arc::clone(&geometry),
                    Arc::clone(&self.material),
                )));
                let node = gpu.scene_mut().get_mut(sheet).map_err(|e| e.to_string())?;
                node.scale.z = -1.;
                // Surface::water bounds the displaced waves. A sphere
                // around the encoded bed depth cannot do that.
                node.frustum_culled = false;
                node.name = "Connected water".into();
                sheet
            };
            self.sheet = Some(clip::Surface::water(id, &geometry, self.wave_bound));
            self.origin = (x, y);
            self.drawn.clone_from(&self.visible);
        }
        if let Some(sheet) = &self.sheet {
            let node = gpu
                .scene_mut()
                .get_mut(sheet.node)
                .map_err(|e| e.to_string())?;
            // From below, capture the shore's translucent effects before the
            // surface refracts the view. Otherwise flames and weather paint
            // straight through total internal reflection at grazing angles.
            // Order 16 still composites the water column and 17 the bubbles.
            node.render_order = if submerged { 15 } else { -2 };
            node.position = Vector3::new(
                f64::from(self.origin.0 - x) * f64::from(ROOM_SIZE),
                0.,
                f64::from(y - self.origin.1) * f64::from(ROOM_SIZE),
            );
        }
        Ok(())
    }

    /// Once free of the coat a drop follows its own arc. Preserve the
    /// sub-frame release time and the same phase origin as a footfall.
    pub fn shed(
        &mut self,
        room: &RoomChunk,
        pet: &Drawn,
        local: bool,
        mut drop: interaction::Droplet,
    ) {
        if self.reduced_motion {
            return;
        }
        drop.position = hydrology::phase(
            &room.context,
            pet.x + drop.position[0],
            pet.y + drop.position[1],
        )
        .map(|x| x * ROOM_SIZE);
        drop.height += pet.z;
        drop.born += self.real_time;
        let priority = if local {
            Priority::Local
        } else {
            Priority::Remote
        };
        let level = pet.z.max(room.stage_at_feet([pet.x, pet.y], pet.z));
        self.splashes.release(drop, level, priority);
    }

    pub fn begin_contacts(&mut self, elapsed_ms: f64) {
        self.contacts.advance(elapsed_ms);
        let now = self.contacts.now();
        self.actors.retain(|_, a| now - a.seen < 1.2);
    }

    /// A nearby observer contributes only when the host observes contact,
    /// actual movement, or a completed wet landing. No physics is fed
    /// back into the world or the server's authoritative actor.
    pub fn actor(&mut self, room: &RoomChunk, entity: &Drawn, feet: f32, distance: f64) {
        use game_sim::mobpit::living::{DIVE, ICE, MODE, SWIM};
        let mode = entity.travel & MODE;
        if entity.dead || matches!(mode, ICE | DIVE) || (!entity.mine && distance > 18.) {
            self.actors.remove(&entity.k);
            return;
        }
        let water_at = |x, y| GroundWater {
            level: room.stage_at_feet([x, y], feet),
            bed: room.living.support(&room.terrain, x, y),
        };
        let center = water_at(entity.x, entity.y);
        let depth = center.depth();
        let lift = center.lift(feet);
        let position = hydrology::phase(&room.context, entity.x, entity.y).map(|p| p * ROOM_SIZE);
        let priority = if entity.mine {
            Priority::Local
        } else {
            Priority::Remote
        };
        let radius = if entity.kind == ActorKind::Companion {
            match entity.pet {
                game_sim::mobpit::companion::CAT => 0.16,
                game_sim::mobpit::companion::DOG => 0.26,
                _ => 0.28,
            }
        } else if entity.kind == ActorKind::Mob {
            mob_radius(entity.tier) as f32
        } else {
            0.34
        };
        if !self.actors.contains_key(&entity.k) {
            self.actors
                .insert(entity.k.clone(), ActorContact::default());
        }
        let contact = self.actors.get_mut(&entity.k).expect("tracked actor");
        if let Some(kind) = game_sim::mobpit::street::Drive(entity.drive).kind() {
            contact.seen = self.contacts.now();
            let speed = entity.vx.hypot(entity.vy);
            let wet = game_sim::mobpit::living::WaterContact::decode(entity.ambient);
            if contact.next_axle <= contact.seen
                && !entity.airborne
                && depth > 0.02
                && speed > 0.65
                && !wet.solid
            {
                contact.next_axle = contact.seen + (0.91 / speed).clamp(0.116, 0.23);
                let [dx, dy] = game_sim::mobpit::street::Drive(entity.drive).axis();
                let lead = kind.chassis().axles * 0.48 * (dx * entity.vx + dy * entity.vy).signum();
                let at = [entity.x + lead * dx, entity.y + lead * dy];
                let here = water_at(at[0], at[1]);
                self.contact(
                    Impact {
                        position: hydrology::phase(&room.context, at[0], at[1])
                            .map(|p| p * ROOM_SIZE),
                        born: self.real_time,
                        strength: (speed * 0.19).min(2.1),
                        radius: kind.chassis().width.clamp(0.16, 0.67),
                        silt: 0.67,
                        ..Impact::default()
                    },
                    priority,
                    here.depth(),
                    here.level,
                );
            }
            return;
        }
        let sample = WalkerSample {
            position,
            depth,
            lift,
            radius,
            time: self.real_time,
            priority,
        };
        let observed =
            self.contacts
                .observe(&mut contact.walker, sample, PHASE_PERIOD, mode == SWIM);
        let swing = entity.mine && entity.swing > contact.swing && depth > 0.25 && lift < 0.18;
        contact.swing = entity.swing;
        contact.seen = self.contacts.now();
        if let Some(mut event) = observed {
            // An alternating foot can be on the bank while the other is
            // submerged. Centre the disturbance on its wet support.
            let mut offset = interaction::delta(event.position, position, PHASE_PERIOD);
            let [x, y] = [entity.x + offset[0], entity.y + offset[1]];
            let mut impact = water_at(x, y);
            if impact.depth() < 0.018 {
                event.position = position;
                offset = [0.; 2];
                impact = center;
            }
            let impact_depth = impact.depth();
            if entity.mine {
                use crate::audio_layout::{CONTACT_KIND, LANDING, STROKE};
                let kind = if contact.walker.was_landing() {
                    LANDING
                } else if mode == SWIM {
                    STROKE
                } else {
                    0
                };
                let sequence = (self.footfall.id.wrapping_add(1) & !CONTACT_KIND).max(1);
                self.footfall = Footfall {
                    id: kind | sequence,
                    born: self.contacts.now(),
                    strength: event.strength,
                    depth: if mode == SWIM {
                        impact_depth.min(0.3)
                    } else {
                        impact_depth
                    },
                    speed: event.velocity[0].hypot(event.velocity[1]),
                    offset,
                };
            }
            self.contact(event, priority, impact_depth, impact.level);
        }
        if swing {
            let direction = [entity.face.cos(), entity.face.sin()];
            let [x, y] = [entity.x + direction[0] * 0.9, entity.y + direction[1] * 0.9];
            let support = water_at(x, y);
            let depth = support.depth();
            if x.abs() < HALF && y.abs() < HALF && depth > 0.04 {
                self.contact(
                    Impact {
                        position: hydrology::phase(&room.context, x, y).map(|p| p * ROOM_SIZE),
                        born: self.real_time,
                        strength: 0.72 + 0.8 * depth,
                        velocity: direction.map(|v| v * 2.2),
                        radius: 0.46,
                        silt: 0.18,
                    },
                    Priority::Strike,
                    depth,
                    support.level,
                );
            }
        }
    }

    pub fn footfall(&self, right: Vector3) -> [f32; 5] {
        let step = &self.footfall;
        if step.strength <= 0. || self.contacts.now() - step.born > 0.1 {
            return [0.; 5];
        }
        // The camera's right axis is in render space (game y is -z).
        let pan = (step.offset[0] * right.x as f32 - step.offset[1] * right.z as f32) * 2.5;
        [
            step.id as f32,
            step.strength,
            step.depth,
            step.speed,
            pan.clamp(-0.4, 0.4),
        ]
    }

    fn contact(&mut self, mut event: Impact, priority: Priority, depth: f32, level: f32) {
        if depth <= 0.015 {
            return;
        }
        if self.reduced_motion {
            event.strength *= 0.48;
        }
        if !self.impacts.push_prioritized(event, priority) || self.reduced_motion {
            return;
        }
        // Sample the largest visible crests only when a contact begins.
        // All drops in that local crown share the free-water elevation.
        let visual = self.visual_surface();
        let ice = self.shore.visual_sample(event.position).ice;
        let wave = visual
            .spectrum(event.position, depth, ice)
            .clamp(-0.085, 0.085);
        let level = level + wave;
        self.splashes.emit(event, level, priority);
    }
    pub fn impact(
        &mut self,
        ctx: &PitRoomContext,
        x: f32,
        y: f32,
        ground: f32,
        level: f32,
        strength: f32,
    ) {
        let depth = if ground < -100. { -3. } else { level - ground };
        self.contact(
            Impact {
                position: hydrology::phase(ctx, x, y).map(|p| p * ROOM_SIZE),
                born: self.real_time,
                strength: strength.clamp(0., 4.),
                radius: 0.32,
                silt: 0.75,
                ..Impact::default()
            },
            Priority::Strike,
            depth,
            level,
        );
    }
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            self.splashes.clear();
        }
    }
    pub fn buoyancy(&self, ctx: &PitRoomContext, x: f32, y: f32, heading: f32) -> HullPose {
        let phase = hydrology::phase(ctx, x, y).map(|p| p * ROOM_SIZE);
        let visual = self.visual_surface();
        let pose = vessel_pose(phase, heading, 1., 0.5, 0.1, |p| {
            (visual.spectrum(p, 1., 0.), -0.1)
        });
        HullPose {
            heave: pose.height,
            pitch: pose.pitch,
            roll: pose.roll,
            wet_fraction: pose.submerged,
        }
    }

    pub fn visual_surface(&self) -> VisualSurface<'_> {
        VisualSurface {
            wave_bound: self.wave_bound,
            frame: self.uploaded.as_ref().filter(|frame| frame.gpu),
            spectrum: &self.ocean.spectrum,
            cells: self
                .uploaded
                .as_ref()
                .filter(|frame| !frame.gpu)
                .map(|_| self.ocean.cells()),
            state: self
                .uploaded
                .as_ref()
                .map_or(self.state, |frame| frame.state),
            shore: &self.shore,
            contacts: &self.impacts,
            real_time: self.real_time,
            wind: self.state.wind,
        }
    }
    pub fn gpu_fft_enabled(&self) -> bool {
        self.gpu_ocean.is_some()
    }
    pub fn set_controls(&mut self, controls: FoamControls) {
        self.controls = controls;
    }
    pub fn set_profile(&mut self, index: Option<u8>) {
        self.profile = index.map(|i| match i {
            0 => SeaState::HARBOR,
            1 => SeaState::WINDSEA,
            _ => SeaState::SQUALL,
        });
    }
}

/// Secondary UV set identifies the bank's persistent tile; the primary UV
/// remains available to tile the ground material's pigment and normal maps.
pub(super) fn set_ground_phase(
    geometry: &mut BufferGeometry,
    ctx: &PitRoomContext,
) -> Result<(), String> {
    let Some(Attribute::F32(position)) = geometry.get_attribute("position") else {
        return Ok(());
    };
    let uv = position
        .array()
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| hydrology::phase(ctx, p[0], p[2]))
        .collect();
    geometry.set_attribute(
        "uv1",
        Attribute::F32(BufferAttribute::new(uv, 2, false).map_err(|e| e.to_string())?),
    );
    Ok(())
}
