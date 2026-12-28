//! Waterfalls, frozen curtains and fractured floating water ice. Room meshes
//! are prepared from the surveyed collision terrain; only their animated
//! water, mist and seasonal ice state is updated while resident.
use super::*;
use distributed_game_three::three_rs_wasm::{
    material::{Filter, MeshStandardMaterial, Wrapping},
    shader::DEFAULT_SURFACE,
};
use distributed_game_world::{
    ecology::WaterField,
    water::ice::{CascadeHistory, DriftContact, FrozenCascade},
};
mod model;

use model::{FallSite, Geometry, IceState, BASE_WATER};

/// All room fields are refreshed before this pass. Resolve a calved
/// fragment against the actual bed and current on either side of a seam
/// while preserving its launch coordinate system and parent mesh.
pub(super) fn advect_fragments(
    gpu: &mut GpuApp,
    rooms: &mut HashMap<(i32, i32), RoomChunk>,
    seconds: f64,
    reduced: bool,
) -> Result<(), String> {
    if !seconds.is_finite() {
        return Ok(());
    }
    let pending: Vec<_> = rooms
        .iter()
        .filter_map(|(key, room)| {
            let fall = room.waterfall.as_ref()?.fall.as_ref()?;
            let cold = fall.state.solid > 0.23 || fall.state.film > 0.03;
            let interval = if cold && !reduced { 0.08 } else { 1. };
            ((cold || fall.calved.is_some()) && seconds - fall.last_piece >= interval)
                .then_some(*key)
        })
        .collect();
    for key in pending {
        // Only the owner mutates its release cache and mesh handle.
        let Some(mut sheet) = rooms.get_mut(&key).and_then(|room| room.waterfall.take()) else {
            continue;
        };
        let result = sheet.fragments(gpu, seconds, reduced, rooms);
        rooms.get_mut(&key).expect("resident cascade").waterfall = Some(sheet);
        result?;
    }
    Ok(())
}

/// Reuse the solid part of the spring in the GPU-independent room export.
pub(crate) fn static_cliff(
    site: FallSite,
    terrain: &RoomTerrain,
) -> (Vec<f32>, Vec<f32>, Vec<u32>) {
    let rock = model::cliff(site, terrain);
    (rock.positions, rock.colors, rock.indices)
}

pub(super) struct CascadeRenderer {
    pub(super) curtain: Arc<Material>,
    pub(super) pool: Arc<Material>,
    pub(super) spray: Arc<Material>,
    pub(super) ice: Arc<Material>,
    pub(super) rock: Arc<Material>,
}

async fn program(
    gpu: &GpuApp,
    climate: &GpuBuffer,
    source: &str,
    transparent: bool,
) -> Result<Arc<Material>, String> {
    let source = [
        include_str!("climate.wgsl"),
        include_str!("sight.wgsl"),
        source,
    ]
    .join("\n");
    let shader = ShaderProgram::with_surface(
        gpu.renderer(),
        &source,
        DEFAULT_SURFACE,
        AIR,
        &[climate],
        &[],
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut material = MeshBasicMaterial::default();
    material.properties.vertex_program = Some(Arc::new(shader));
    material.properties.vertex_colors = true;
    material.properties.side = Side::Double;
    material.properties.transparent = transparent;
    material.properties.depth_write = !transparent;
    material.properties.force_single_pass = true;
    material.properties.fog = true;
    Ok(Arc::new(Material::Basic(material)))
}

/// Ice, which is lit like the snow on it and mirrors the sky.
async fn frozen(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Arc<Material>, String> {
    let source = [
        include_str!("climate.wgsl"),
        include_str!("stone.wgsl"),
        include_str!("sight.wgsl"),
        include_str!("ruin/rooms.wgsl"),
        include_str!("sunlight.wgsl"),
        include_str!("cascade/ice.wgsl"),
    ]
    .join("\n");
    let surface = concat!(
        include_str!("cavern.wgsl"),
        "fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface{
            var result=input;
            result.normal=face*select(-1.,1.,dot(s.normal,input.normal)>=0.);
            result.roughness=rough;
            let eye=normalize(u.camera.xyz-s.position);
            let ray=reflect(-eye,vec3(0.,1.,0.));
            let part=.02+.98*pow(1.-max(eye.y,0.),5.);
            result.emissive+=gloss*part*linear(behind(ray));
            return without_sky(s,result,.6);
        }"
    );
    let program =
        ShaderProgram::with_surface(gpu.renderer(), &source, surface, AIR, &[climate], &[])
            .await
            .map_err(|e| e.to_string())?;
    let mut material = MeshStandardMaterial::default();
    material.properties.vertex_program = Some(Arc::new(program));
    material.properties.vertex_colors = true;
    material.properties.side = Side::Double;
    Ok(Arc::new(Material::Standard(material)))
}

fn geometry(data: Geometry) -> Result<Arc<BufferGeometry>, String> {
    let mut mesh = mesh_from(data.positions, data.uv, data.indices)?;
    set_colors(&mut mesh, data.colors)?;
    Ok(Arc::new(mesh))
}

fn uniforms(material: &mut Arc<Material>, state: [f32; 4], shape: [f32; 4]) {
    let p = Arc::make_mut(material).properties_mut();
    p.vertex_uniforms[0] = state;
    p.vertex_uniforms[1] = shape;
}

fn attach(
    gpu: &mut GpuApp,
    root: Object3D,
    mesh: Arc<BufferGeometry>,
    material: Arc<Material>,
    name: &str,
    order: i32,
) -> Result<Object3D, String> {
    let id = gpu
        .spawn_with_material(root, mesh, material, Default::default())
        .map_err(|e| e.to_string())?;
    let node = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
    node.name = name.into();
    node.render_order = order;
    node.receive_shadow = true;
    Ok(id)
}

fn change_uniforms(
    gpu: &mut GpuApp,
    node: Object3D,
    state: [f32; 4],
    shape: [f32; 4],
    supply: [f32; 2],
) -> Result<(), String> {
    let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
    if let NodeKind::Mesh(mesh) = &mut item.kind {
        uniforms(&mut mesh.materials[0], state, shape);
        Arc::make_mut(&mut mesh.materials[0])
            .properties_mut()
            .vertex_uniforms[2] = [supply[0], supply[1], 0., 0.];
    }
    Ok(())
}

fn dynamic(
    gpu: &mut GpuApp,
    root: Object3D,
    node: &mut Option<Object3D>,
    data: Geometry,
    material: Arc<Material>,
    name: &str,
    order: i32,
) -> Result<(), String> {
    if data.indices.is_empty() {
        if let Some(id) = *node {
            gpu.scene_mut()
                .get_mut(id)
                .map_err(|e| e.to_string())?
                .visible = false;
        }
        return Ok(());
    }
    let geom = geometry(data)?;
    if let Some(id) = *node {
        let item = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
        item.visible = true;
        if let NodeKind::Mesh(mesh) = &mut item.kind {
            mesh.geometry = geom;
            mesh.materials[0] = material;
        }
    } else {
        *node = Some(attach(gpu, root, geom, material, name, order)?);
    }
    Ok(())
}

impl CascadeRenderer {
    pub async fn new(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let (curtain, spray, ice) = futures_util::try_join!(
            program(gpu, climate, include_str!("cascade/curtain.wgsl"), false),
            program(gpu, climate, include_str!("cascade/spray.wgsl"), true),
            frozen(gpu, climate),
        )?;
        // Water crashing from the spring is an aerated, depth-writing
        // surface. The shallow plunge foam uses the same program but blends
        // into the surrounding water rather than masking it.
        let mut pool = Arc::clone(&curtain);
        let props = Arc::make_mut(&mut pool).properties_mut();
        props.transparent = true;
        props.depth_write = false;
        let mut rock = MeshStandardMaterial::default();
        let cliff = [
            include_str!("climate.wgsl"),
            include_str!("sight.wgsl"),
            include_str!("cascade/cliff.wgsl"),
        ]
        .join("\n");
        let stone = ShaderProgram::with_surface(
            gpu.renderer(),
            &cliff,
            DEFAULT_SURFACE,
            AIR,
            &[climate],
            &[],
        )
        .await
        .map_err(|e| e.to_string())?;
        rock.properties.vertex_program = Some(Arc::new(stone));
        rock.properties.vertex_colors = true;
        rock.properties.side = Side::Double;
        rock.roughness = 0.91;
        let minerals = distributed_game_world::surface::substrate(0x2f81a53);
        let tile = |bytes: Vec<u8>| -> Result<Arc<Texture>, String> {
            let n = distributed_game_world::surface::SIDE as u32;
            let mut t = Texture::from_rgba(n, n, bytes, false).map_err(|e| e.to_string())?;
            t.wrap_s = Wrapping::Repeat;
            t.wrap_t = Wrapping::Repeat;
            t.anisotropy = 4;
            t.min_filter = Some(Filter::Linear);
            t.mipmap_filter = Some(Filter::Linear);
            Ok(Arc::new(t))
        };
        rock.properties.map = Some(tile(minerals.pigment)?);
        rock.normal_map = Some(tile(minerals.normals)?);
        let orm = tile(minerals.orm)?;
        rock.occlusion_map = Some(Arc::clone(&orm));
        rock.metallic_roughness_map = Some(orm);
        Ok(Self {
            curtain,
            pool,
            spray,
            ice,
            rock: Arc::new(Material::Standard(rock)),
        })
    }

    pub fn room(
        &self,
        gpu: &mut GpuApp,
        root: Object3D,
        ctx: &PitRoomContext,
        outlet: Option<FallSite>,
        terrain: &RoomTerrain,
    ) -> Result<RoomCascade, String> {
        let fall = if let Some(site) = outlet {
            let rock = attach(
                gpu,
                root,
                geometry(model::cliff(site, terrain))?,
                Arc::clone(&self.rock),
                "Spring cliff strata",
                0,
            )?;
            gpu.scene_mut()
                .get_mut(rock)
                .map_err(|e| e.to_string())?
                .receive_shadow = true;
            let mut material = Arc::clone(&self.curtain);
            uniforms(
                &mut material,
                [0., 0., 0., 0.],
                [site.forward[0], site.forward[1], site.width, 0.],
            );
            let curtain = attach(
                gpu,
                root,
                geometry(model::curtain(site))?,
                material,
                "Falling water curtain",
                1,
            )?;
            let mut material = Arc::clone(&self.pool);
            uniforms(
                &mut material,
                [0., 0., 0., 0.],
                [site.forward[0], site.forward[1], site.width, 1.],
            );
            let pool = attach(
                gpu,
                root,
                geometry(model::pool(site, terrain))?,
                material,
                "Plunge pool foam",
                1,
            )?;
            let mut material = Arc::clone(&self.spray);
            uniforms(
                &mut material,
                [0., 0., 0., 0.],
                [site.pool[0], site.pool[1], site.width, 0.],
            );
            let spray = attach(
                gpu,
                root,
                Arc::new(environment::cards(model::spray_anchors(site))?),
                material,
                "Waterfall spray and mist",
                3,
            )?;
            gpu.scene_mut()
                .get_mut(spray)
                .map_err(|e| e.to_string())?
                .frustum_culled = false;
            Some(Fall {
                site,
                rock,
                curtain,
                pool,
                spray,
                icicles: None,
                calved: None,
                state: FrozenCascade::default(),
                history: CascadeHistory::default(),
                debris: model::Calving::default(),
                last_solid: -1.,
                last_piece: f64::NEG_INFINITY,
                supply: [0.; 2],
                target_supply: [0.; 2],
                sample_time: f64::NEG_INFINITY,
                impact: 0.,
            })
        } else {
            None
        };
        Ok(RoomCascade {
            ctx: *ctx,
            root,
            ice_material: Arc::clone(&self.ice),
            ice: None,
            next_ice: f64::NEG_INFINITY,
            survey: model::IceSurvey::new(ctx),
            sides: [0; 4],
            last_ice_state: None,
            last_field: None,
            previous: f64::NAN,
            fall,
        })
    }
}

struct Fall {
    site: FallSite,
    rock: Object3D,
    curtain: Object3D,
    pool: Object3D,
    spray: Object3D,
    icicles: Option<Object3D>,
    calved: Option<Object3D>,
    state: FrozenCascade,
    history: CascadeHistory,
    debris: model::Calving,
    last_solid: f32,
    last_piece: f64,
    supply: [f32; 2],
    target_supply: [f32; 2],
    sample_time: f64,
    impact: f32,
}

pub(super) struct RoomCascade {
    ctx: PitRoomContext,
    root: Object3D,
    ice_material: Arc<Material>,
    ice: Option<Object3D>,
    next_ice: f64,
    survey: model::IceSurvey,
    pub sides: [u64; 4],
    last_ice_state: Option<IceState>,
    last_field: Option<WaterField>,
    previous: f64,
    fall: Option<Fall>,
}
impl RoomCascade {
    /// A new shore changes where a floe can lie even when the phase,
    /// water stage and fracture mask are all unchanged.
    pub fn recut(&mut self) {
        self.last_ice_state = None;
    }

    fn fragments(
        &mut self,
        gpu: &mut GpuApp,
        seconds: f64,
        reduced: bool,
        rooms: &HashMap<(i32, i32), RoomChunk>,
    ) -> Result<(), String> {
        use game_sim::mobpit::living;
        let Some(fall) = &mut self.fall else {
            return Ok(());
        };
        let now = (seconds * 4.).floor() * 0.25;
        let (data, strength) = if reduced {
            (Geometry::default(), 0.)
        } else {
            fall.debris.geometry(
                fall.site,
                seconds,
                |t| model::freeze_state(&mut fall.history, &self.ctx, fall.site, t),
                |p| {
                    let (owner, local) = living::water_owner(&self.ctx, p);
                    let room = rooms.get(&(owner.x, owner.y))?;
                    if room.dry.contains(local) {
                        return None;
                    }
                    let bed = room.living.support(&room.terrain, local[0], local[1])?;
                    let field = room.living.field;
                    let contact = living::WaterContact::at(
                        &owner,
                        field,
                        now,
                        local,
                        room.living.broken(local),
                    );
                    Some(DriftContact {
                        bed,
                        level: contact.level,
                        velocity: contact.velocity,
                        solid: contact.solid,
                    })
                },
            )
        };
        fall.impact = strength;
        fall.last_piece = seconds;
        if data.indices.is_empty() && fall.calved.is_none() {
            return Ok(());
        }
        let mut mat = Arc::clone(&self.ice_material);
        uniforms(
            &mut mat,
            [fall.state.solid, 0., seconds.rem_euclid(4096.) as f32, 0.],
            [0., 0., 0., 2.],
        );
        dynamic(
            gpu,
            self.root,
            &mut fall.calved,
            data,
            mat,
            "Calving ice fragments",
            0,
        )
    }

    pub fn site(&self) -> Option<[f32; 2]> {
        self.fall.as_ref().map(|fall| fall.site.pool)
    }

    pub fn conditions(&self) -> Option<[f32; 2]> {
        self.fall
            .as_ref()
            .map(|fall| [fall.supply[0], fall.state.solid])
    }

    /// Update geometry on changes to the authoritative broken mask or
    /// measured phase and basin level. Flow and spray use shader time.
    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        terrain: &RoomTerrain,
        dry: &game_sim::mobpit::earth::DryCuts,
        seconds: f64,
        field: WaterField,
        mask: u64,
    ) -> Result<(), String> {
        let finite = seconds.is_finite();
        if !finite {
            return Ok(());
        }
        let dt = (seconds - self.previous).clamp(0., 0.15) as f32;
        let clock = seconds.rem_euclid(4096.) as f32;
        let reset =
            !self.previous.is_finite() || seconds < self.previous || seconds - self.previous > 4.;
        self.previous = seconds;
        if let Some(fall) = &mut self.fall {
            fall.state = model::freeze_state(&mut fall.history, &self.ctx, fall.site, seconds);
            if reset {
                fall.last_piece = f64::NEG_INFINITY;
                fall.debris = model::Calving::default();
            }
            let level = field.at(fall.site.pool.map(|v| v / ROOM_SIZE + 0.5));
            let sample_time = (seconds * 4.).floor() * 0.25;
            if fall.sample_time != sample_time {
                fall.sample_time = sample_time;
                fall.target_supply = model::supply(fall.site, &self.ctx, sample_time, level);
            }
            if reset {
                fall.impact = 0.;
                fall.supply = fall.target_supply;
            } else {
                fall.impact *= (-dt * 4.3).exp();
                for (value, target) in fall.supply.iter_mut().zip(fall.target_supply) {
                    *value += (target - *value) * (1. - (-dt * 4.).exp());
                }
            }
            let params = [fall.state.solid, level - BASE_WATER, clock, fall.impact];
            let shape = [
                fall.site.forward[0],
                fall.site.forward[1],
                fall.site.width,
                0.,
            ];
            change_uniforms(
                gpu,
                fall.rock,
                params,
                [fall.site.pool[0], fall.site.pool[1], 0., 0.],
                fall.supply,
            )?;
            change_uniforms(gpu, fall.curtain, params, shape, fall.supply)?;
            change_uniforms(
                gpu,
                fall.pool,
                params,
                [shape[0], shape[1], shape[2], 1.],
                fall.supply,
            )?;
            change_uniforms(
                gpu,
                fall.spray,
                params,
                [fall.site.pool[0], fall.site.pool[1], fall.site.width, 0.],
                fall.supply,
            )?;
            if reset || (fall.state.solid - fall.last_solid).abs() > 0.025 {
                let data = model::frozen(fall.site, fall.state, clock);
                let mut mat = Arc::clone(&self.ice_material);
                uniforms(&mut mat, params, [0., 0., 0., 1.]);
                dynamic(
                    gpu,
                    self.root,
                    &mut fall.icicles,
                    data,
                    mat,
                    "Growing frozen curtain and icicles",
                    0,
                )?;
                fall.last_solid = fall.state.solid;
            }
        }
        let changed = self
            .last_ice_state
            .as_ref()
            .is_none_or(|s| s.broken != mask || s.sides != self.sides);
        if reset || changed || seconds >= self.next_ice {
            // Distribute surveys across frames. A newly broken sheet is
            // always reconsidered immediately even on a far-away bank.
            let slot = f64::from(game_sim::grid::unit(game_sim::grid::mix(
                self.ctx.seed,
                0x7ca7,
                self.ctx.x,
                self.ctx.y,
            )));
            self.next_ice = (seconds - slot).floor() + 1. + slot;
            let state = self.survey.sample(&self.ctx, seconds, mask, self.sides);
            let phase_changed = self
                .last_ice_state
                .as_ref()
                .is_none_or(|old| state.phase_changed(old));
            let water_changed = self.last_field.is_none_or(|old| {
                old.0
                    .iter()
                    .zip(&field.0)
                    .any(|(a, b)| (a - b).abs() > 0.013)
            });
            let drift = state.drifting();
            if reset || changed || phase_changed || water_changed || drift {
                let plates = if state.occupied() {
                    self.survey.plates(&self.ctx)
                } else {
                    &[]
                };
                let data = model::ice_mesh_with_partition(
                    &self.ctx, plates, terrain, dry, field, &state, seconds,
                );
                let mut mat = Arc::clone(&self.ice_material);
                uniforms(&mut mat, [1., 0., clock, 0.], [0., 0., 0., 0.]);
                dynamic(
                    gpu,
                    self.root,
                    &mut self.ice,
                    data,
                    mat,
                    "Fractured floating ice sheets",
                    0,
                )?;
                self.last_field = Some(field);
                // Compare later changes against the mesh on screen. Slow
                // thaw can be sub-threshold on every individual sample.
                self.last_ice_state = Some(state);
            }
        }
        Ok(())
    }
}
