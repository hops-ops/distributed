//! One set of environmental GPU resources per device. Rooms own their meshes.
use super::*;
use crate::{
    actors, architecture,
    country::{self, Country},
    skyline::Rims,
};
use distributed_game_three::three_rs_wasm::material::{Filter, MeshStandardMaterial, Wrapping};
use distributed_game_three::three_rs_wasm::math::Vector2;
use distributed_game_three::three_rs_wasm::shadow::ShadowProgram;
use distributed_game_three::wgpu;
use distributed_game_world::architecture::Surface;
use distributed_game_world::{combustion::Hearth, surface, weather::Atmosphere};
use game_sim::{grid, mobpit::meadow::Clearings};

// Keep Climate's two changing spans on either side of the indoor light map.
// Both the table and the GPU buffer start zeroed.
const HOUSE_OFFSET: usize = size_of::<atmosphere::Snapshot>()
    + size_of::<crate::region::Swatches>()
    + (tracks::PRINTS + burns::BURNS) * 16
    + size_of::<[[f32; 4]; 2]>()
    + size_of::<Caves>();
const AFTER_HOUSE: usize = HOUSE_OFFSET + size_of::<House>();
const FIELD_BYTES: usize = AFTER_HOUSE
    + size_of::<traffic::Contacts>()
    + size_of::<quadruped::Contacts>()
    + size_of::<[f32; 4]>() // town and solar time
    + size_of::<Rims>()
    + size_of::<country::Page>()
    + size_of::<Present>()
    + size_of::<[f32; 4]>()
    + deposits::SIZE
    + SHELTER_BYTES
    + OVERCAST_BYTES;
// What a browser has to allow for one block of uniforms, and most allow no more.
const _: () = assert!(FIELD_BYTES + overcast::BYTES <= 65_536);
const SHELTER_BYTES: usize = 16 + rain::Shelter::SIDE * rain::Shelter::SIDE;
const OVERCAST_BYTES: usize = size_of::<[[f32; 4]; 4]>();

mod verge;
use verge::{verge_page, VergeAddress, ROAD_BYTES, ROAD_HEADER, ROAD_PAGE, ROAD_SLOTS};

/// How much of itself each of the rooms around the hero shows, as climate.wgsl reads it.
pub(super) type Present = [[f32; 4]; 7];

/// Up to four caves around the hero, as climate.wgsl reads them.
pub(super) type Caves = [[f32; 4]; 8];
/// The house closest to the hero and the light in it, as climate.wgsl reads them.
pub(super) type House = [[f32; 4]; HOUSE];
const HOUSE: usize = crate::grounding::HOUSE_HEADER + crate::grounding::LIGHT_ROWS;

mod deposits;
mod storm;
#[path = "underwater.rs"]
mod underwater;
pub(crate) use storm::StormFrame;
pub(crate) use underwater::UnderwaterFrame;

pub(super) struct Environment {
    /// By tier, and by how close one is.
    guardians: Vec<Vec<guardians::Statue>>,
    pub view_sword: Arc<BufferGeometry>,
    pub cover: Vegetation,
    pub grass: grass::Grass,
    pub ground: Arc<Material>,
    pub armor: Arc<Material>,
    /// What the guardians are of, and that of one that may stand in the way.
    pub idols: [Arc<Material>; 2],
    pub traffic: Arc<Material>,
    pub(super) road_due: bool,
    pub(super) probes: warmup::Probes,
    pub trails: traffic::trails::Trails,
    pub warning: Arc<Material>,
    pub stroke: Arc<Material>,
    pub water: water::WaterRenderer,
    pub cascades: cascade::CascadeRenderer,
    pub reef: reef::ReefRenderer,
    pub style: Option<distributed_game_world::architecture::BuildingStyle>,
    pub cold: f32,
    /// Strength of the aurora and of glowing plankton at the viewer.
    pub wonder: [f32; 4],
    pub caves: Caves,
    pub present: Present,
    /// Where haze begins, where it is complete and how far plants are drawn (m).
    pub haze: [f64; 3],
    pub horizon: Vector3,
    house: House,
    /// The map of its roofs, and which way its room lies.
    pub shelter: Option<((i32, i32), [f32; 2])>,
    pub contacts: traffic::Contacts,
    pub local: local_lights::Lights,
    pub companions: quadruped::Contacts,
    pub footfalls: audio::Footfalls,
    pub fire: fire::Flames,
    pub wildfire: wildfire::Wildfire,
    pub magma: magma::Magma,
    pub foundry_fx: foundry::FoundryFx,
    pub star: star::StarFx,
    pub looks: look::Looks,
    pub wood: wood::Wood,
    pub lantern: lantern::Lantern,
    pub temple: temple::Temple,
    pub grotto: grotto::Grotto,
    pub shards: Arc<Material>,
    pub snow: Arc<Material>,
    pub stones: ruin::Looks,
    /// Those of them that the view does not open.
    pub solid: Arc<Material>,
    pub solid_front: Arc<Material>,
    pub fronts: ruin::Looks,
    pub dust: ruin::Dust,
    /// Whether the hero is down in the temple, out of the weather.
    pub below: bool,
    pub vista: vista::Vista,
    country: Country,
    pub grove: grove::Grove,
    pub landmarks: landmark::Landmarks,
    pub tracks: tracks::Tracks,
    pub burns: burns::Burns,
    pub impact: [[f32; 4]; 2],
    pub finishes: finishes::Finishes,
    pub field: GpuBuffer,
    verge: GpuBuffer,
    verge_rooms: [Option<VergeAddress>; ROAD_SLOTS * ROAD_SLOTS],
    verge_focus: Option<VergeAddress>,
    verge_seed: u32,
    verge_generation: u32,
    deposits: deposits::Deposits,
    pub shade: Option<shade::Shade>,
    sky: Object3D,
    mountains: mountains::Mountains,
    pub rain: rain::Rain,
    pub surf: super::surf::Surf,
    lightning: lightning::Lightning,
    clouds: clouds::Clouds,
    tornado: storm::Tornado,
    storm: Option<StormFrame>,
    underwater: underwater::Underwater,
    submerged: Option<UnderwaterFrame>,
    hearth: Hearth,
    pub weather: u8,
    pub air: Atmosphere,
    pub cycle: atmosphere::SkyCycle,
    wave_phase: f32,
    pub time: f32,
}

fn tile(data: Vec<u8>) -> Result<Arc<Texture>, String> {
    let n = surface::SIDE as u32;
    let mut texture = Texture::from_rgba(n, n, data, false).map_err(|e| e.to_string())?;
    texture.wrap_s = Wrapping::Repeat;
    texture.wrap_t = Wrapping::Repeat;
    texture.anisotropy = 4;
    texture.min_filter = Some(Filter::Linear);
    texture.mipmap_filter = Some(Filter::Linear);
    Ok(Arc::new(texture))
}

async fn dome(
    gpu: &GpuApp,
    field: &GpuBuffer,
    pages: &GpuBuffer,
    software: bool,
) -> Result<Arc<Material>, String> {
    let mut mat = MeshBasicMaterial::default();
    let p = &mut mat.properties;
    let source = format!(
        "{}\n{}\n{}\n{}\n{}",
        include_str!("climate.wgsl"),
        include_str!("country.wgsl"),
        include_str!("aurora.wgsl"),
        panorama::shader(1),
        if software {
            include_str!("compact/sky.wgsl")
        } else {
            include_str!("sky.wgsl")
        }
    );
    p.vertex_program = Some(Arc::new(
        ShaderProgram::new(gpu.renderer(), &source, &[field, pages])
            .await
            .map_err(|e| e.to_string())?,
    ));
    p.force_single_pass = true;
    p.depth_write = false;
    p.side = Side::Double;
    p.fog = false;
    Ok(Arc::new(Material::Basic(mat)))
}

/// A reusable transparent pass with GPU-driven vertex positions. The
/// original card geometry has no meaningful world-space culling bounds.
pub(super) fn transparent_mesh(
    gpu: &mut GpuApp,
    shader: ShaderProgram,
    mesh: BufferGeometry,
    order: i32,
) -> Result<Object3D, String> {
    let mut mat = MeshBasicMaterial::default();
    let p = &mut mat.properties;
    p.transparent = true;
    p.depth_write = false;
    p.force_single_pass = true;
    p.side = Side::Double;
    p.fog = false;
    p.vertex_program = Some(Arc::new(shader));
    let root = gpu.insert_group();
    let node = gpu
        .spawn_with_material(
            root,
            Arc::new(mesh),
            Arc::new(Material::Basic(mat)),
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
    let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
    item.frustum_culled = false;
    item.visible = false;
    item.render_order = order;
    Ok(node)
}

// Vertices in a particle share an anchor. Their UVs are billboard corners.
// The shader positions the corners relative to the current view.
pub(super) fn cards(anchors: impl IntoIterator<Item = [f32; 3]>) -> Result<BufferGeometry, String> {
    let mut pos = Vec::new();
    let mut uv = Vec::new();
    let mut colors = Vec::new();
    let mut indices = Vec::new();
    for (i, center) in anchors.into_iter().enumerate() {
        let rand = |salt| game_sim::grid::unit(distributed_game_world::variation(i as u32 ^ salt));
        let start = (pos.len() / 3) as u32;
        for [s, t] in [[-1., 0.], [1., 0.], [1., 1.], [-1., 1.]] {
            pos.extend(center);
            uv.extend([s, t]);
            colors.extend([rand(17), rand(81), rand(845)]);
        }
        indices.extend([start, start + 1, start + 2, start, start + 2, start + 3]);
    }
    let mut geometry = BufferGeometry::default();
    for (name, data, size) in [("position", pos, 3), ("uv", uv, 2), ("color", colors, 3)] {
        geometry.set_attribute(
            name,
            Attribute::F32(BufferAttribute::new(data, size, false).map_err(|e| e.to_string())?),
        );
    }
    geometry.set_index(Some(indices));
    Ok(geometry)
}

fn actor_geometry(actor: actors::Actor) -> Result<Arc<BufferGeometry>, String> {
    let mut geometry = mesh_from(actor.positions, actor.uv, actor.indices)?;
    set_colors(&mut geometry, actor.colors)?;
    Ok(Arc::new(geometry))
}

impl Environment {
    pub async fn new(
        gpu: &mut GpuApp,
        statues: Option<js_sys::Promise>,
        software: bool,
    ) -> Result<Self, String> {
        let field = overcast::field(gpu, FIELD_BYTES);
        let maps = surface::substrate(0x5eeda111);
        let mut ground = MeshStandardMaterial::default();
        ground.properties.vertex_colors = true;
        ground.properties.fog = false;
        // Six tiles to a room, laid out by the ground's second coordinates.
        // The first ones name its rock.
        let paint = |data| -> Result<Arc<Texture>, String> {
            let mut texture = Arc::unwrap_or_clone(tile(data)?);
            texture.tex_coord = 1;
            texture.repeat = Vector2::new(6., 6.);
            Ok(Arc::new(texture))
        };
        ground.properties.map = Some(paint(maps.pigment)?);
        ground.normal_map = Some(paint(maps.normals)?);
        let orm = paint(maps.orm)?;
        ground.metallic_roughness_map = Some(Arc::clone(&orm));
        ground.occlusion_map = Some(orm);
        let pages = panorama::buffer(gpu)?;
        let grain = gpu
            .renderer()
            .upload_texture(&Arc::new(clouds::atlas()?))
            .map_err(|e| e.to_string())?;
        let (local, clouds, mountains, magma) = futures_util::try_join!(
            local_lights::Lights::new(gpu),
            clouds::Clouds::new(gpu, &pages, &field, &grain),
            mountains::Mountains::new(gpu, &pages),
            magma::Magma::new(gpu, &field),
        )?;
        let water = water::WaterRenderer::new(gpu, &field, &pages, software).await?;
        let lit = [&field, local.buffer()];
        // Each compiler starts its own validation before yielding. Submit
        // independent programs together so one device round trip can resolve
        // several scopes. Keep scene mutations in their original order.
        let (
            cascades,
            cover,
            finishes,
            foundry_fx,
            temple,
            grotto,
            shards,
            snow,
            [stones, fronts],
            dust,
            vista,
            star,
            reef,
            dome,
            traffic,
        ) = futures_util::try_join!(
            cascade::CascadeRenderer::new(gpu, lit, software),
            Vegetation::new(gpu, lit, &water.shore_buffer, software),
            finishes::Finishes::new(gpu, lit, &magma.params, software),
            foundry::FoundryFx::new(gpu),
            temple::Temple::new(gpu, &field),
            grotto::Grotto::new(gpu, &field),
            shards::material(gpu, lit),
            drifts::material(gpu, lit),
            ruin::looks(gpu, lit, &pages),
            ruin::Dust::new(gpu, &field),
            vista::Vista::new(gpu, &field),
            star::StarFx::new(gpu, &field, &pages),
            reef::ReefRenderer::new(gpu, &field),
            dome(gpu, &field, &pages, software),
            traffic::material(gpu, lit),
        )?;
        let wildfire = wildfire::Wildfire::new(gpu, &field).await?;
        let verge = GpuBuffer::zeroed(gpu.renderer(), ROAD_BYTES as u64, BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        let grass = grass::Grass::new(gpu, &field, &wildfire.scorch, &verge, software).await?;
        let bank = [
            include_str!("climate.wgsl"),
            if software {
                ""
            } else {
                distributed_game_world::grass::CANOPY
            },
            water::SHORE_SHADER,
            include_str!("fire_ground.wgsl"),
            include_str!("grass/verge.wgsl"),
            include_str!("soil_detail.wgsl"),
            include_str!("tread_shape.wgsl"),
            include_str!("cut_light.wgsl"),
            if software {
                include_str!("compact/soil.wgsl")
            } else {
                concat!(
                    include_str!("stone.wgsl"),
                    "\n",
                    include_str!("tread.wgsl"),
                    "\n",
                    include_str!("snow.wgsl"),
                    "\n",
                    include_str!("soil.wgsl"),
                    "\n",
                    include_str!("sunlight.wgsl"),
                    "\n",
                    include_str!("country.wgsl"),
                    "\n",
                    include_str!("vista.wgsl")
                )
            },
        ]
        .join("\n");
        let gravel = if software {
            None
        } else {
            Some(
                gpu.renderer()
                    .upload_texture(&tile(surface::alluvium(0x4272616e))?)
                    .map_err(|e| e.to_string())?,
            )
        };
        let ground_depth = "fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
            fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{return base;}";
        // Visible and depth passes consume the same pose attributes and
        // 16 per-draw constants. No vertex buffer is recreated for a step.
        let mut armor = MeshStandardMaterial::default();
        armor.properties.vertex_colors = true;
        armor.properties.fog = false;
        armor.properties.flat_shading = true;
        armor.properties.side = Side::Double;
        let gait = include_str!("gait.wgsl");
        let shader = format!(
            "{}\n{}\n{gait}\n{}\n{}",
            include_str!("climate.wgsl"),
            include_str!("sunlight.wgsl"),
            include_str!("cutaway.wgsl"),
            include_str!("armor.wgsl")
        );
        let depth =
            format!("{gait}\nfn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{{return base;}}");
        let bindings = [&field];
        let stroke = concat!(include_str!("climate.wgsl"), include_str!("stroke.wgsl"));
        let (terrain, ground_shadow, program, armor_shadow, warning_program, stroke_program) =
            futures_util::try_join!(
                async {
                    let buffers = [&field, &water.shore_buffer, &wildfire.scorch, &verge];
                    let Some(gravel) = &gravel else {
                        return ShaderProgram::with_surface(
                            gpu.renderer(),
                            &bank,
                            &graphics::guide_surface("fn transform_surface(s:VertexOut,m:LitSurface)->LitSurface{var lit=m; let damp=deposition(s.position).y; lit.roughness=mix(m.roughness,min(m.roughness,.38),damp); return cut_light(s,lit,-s.uv2.x);}"),
                            &graphics::guide_output(room_air(software)),
                            &buffers,
                            &[],
                        )
                        .await;
                    };
                    ShaderProgram::with_surface_texture_types(
                        gpu.renderer(),
                        &bank,
                        &graphics::guide_surface(&local_lights::surface(4, include_str!("sediment.wgsl"))),
                        &graphics::guide_output(concat!(include_str!("air.wgsl"), include_str!("vista_near.wgsl"))),
                        &[
                            &field,
                            &water.shore_buffer,
                            &wildfire.scorch,
                            &verge,
                            local.buffer(),
                        ],
                        &[
                            (&gravel.view, &gravel.sampler),
                            (&finishes.pigment.view, &finishes.pigment.sampler),
                            (&finishes.relief.view, &finishes.relief.sampler),
                        ],
                        &[
                            wgpu::TextureViewDimension::D2,
                            wgpu::TextureViewDimension::D2Array,
                            wgpu::TextureViewDimension::D2Array,
                        ],
                        &[wgpu::TextureSampleType::Float { filterable: true }; 3],
                    )
                    .await
                },
                ShadowProgram::new(gpu.renderer(), ground_depth),
                async {
                    ShaderProgram::with_surface(
                        gpu.renderer(),
                        &shader,
                        &graphics::guide_surface(&local_lights::surface(1, include_str!("armor-surface.wgsl"))),
                        &graphics::guide_output(AIR),
                        &lit,
                        &[],
                    )
                    .await
                },
                ShadowProgram::new(gpu.renderer(), &depth),
                palette_shader(gpu, include_str!("warning.wgsl"), &[]),
                ShaderProgram::new(gpu.renderer(), stroke, &bindings),
            )
            .map_err(|e| e.to_string())?;
        ground.properties.vertex_program = Some(Arc::new(terrain));
        ground.properties.shadow_program = Some(Arc::new(ground_shadow));
        armor.properties.vertex_program = Some(Arc::new(program));
        armor.properties.shadow_program = Some(Arc::new(armor_shadow));
        let idols = guardians::looks(gpu, lit, gait, software).await?;
        let mut warning = MeshBasicMaterial::default();
        warning.properties.vertex_colors = true;
        warning.properties.transparent = true;
        warning.properties.force_single_pass = true;
        warning.properties.side = Side::Double;
        warning.properties.depth_write = false;
        let mut stroke = warning.clone();
        stroke.properties.vertex_colors = false;
        warning.properties.vertex_program = Some(Arc::new(warning_program));
        stroke.properties.vertex_program = Some(Arc::new(stroke_program));
        let (fire, rain, lightning, tornado, underwater, looks, wood, lantern, grove, landmarks) =
            futures_util::try_join!(
                fire::Flames::prepare(gpu, &field),
                rain::Rain::prepare(gpu, &field),
                lightning::Lightning::prepare(gpu, &field, &pages),
                storm::Tornado::prepare(gpu, &field, &grain),
                underwater::Underwater::prepare(gpu, &field),
                look::Looks::prepare(gpu, &field),
                wood::Wood::prepare(gpu, lit, software),
                lantern::Lantern::prepare(gpu, lit),
                grove::Grove::prepare(gpu, &field),
                landmark::Landmarks::prepare(gpu, &field),
            )?;
        let fire = fire(gpu)?;
        let rain = rain(gpu)?;
        let lightning = lightning(gpu)?;
        let tornado = tornado(gpu)?;
        let underwater = underwater(gpu)?;
        let surf =
            super::surf::Surf::new(gpu, &field, &water.wave_buffer, &water.shore_buffer).await?;
        let root = gpu.insert_group();
        let sky = gpu
            .spawn_with_material(root, sphere_geometry(32)?, dome, Default::default())
            .map_err(|e| e.to_string())?;
        let n = gpu.scene_mut().get_mut(sky).map_err(|e| e.to_string())?;
        n.frustum_culled = false;
        n.render_order = 6;
        let sun = gpu.sun_node();
        let light = gpu.scene_mut().get_mut(sun).map_err(|e| e.to_string())?;
        light.cast_shadow = true;
        // The compact materials use the engine's main shadow. One map
        // covers both banks, avoiding a second pass over every canopy.
        light.shadow.map_size = Some(if software { 1024 } else { 2048 });
        light.shadow.extent = 49.;
        // The PCF taps reuse the receiver's centre depth. Give sloping
        // masonry and paving enough clearance across the full filter radius.
        light.shadow.bias = -0.0008;
        light.shadow.normal_bias = 0.035;
        light.shadow.radius = if software { 0.8 } else { 1.6 };
        light.shadow.far = 160.;
        light.position = Vector3::new(-53., 58., -36.);
        let shade = if software {
            None
        } else {
            Some(shade::Shade::new(gpu)?)
        };
        Ok(Self {
            guardians: guardians::load(statues, software).await?,
            foundry_fx,
            tracks: tracks::Tracks::default(),
            burns: burns::Burns::default(),
            impact: [[0.; 4]; 2],
            looks: looks(gpu)?,
            wood: wood(gpu)?,
            grove: grove(gpu)?,
            landmarks: landmarks(gpu)?,
            lantern: lantern(gpu)?,
            temple,
            grotto,
            shards,
            snow,
            solid: Arc::new(ruin::solid(&stones[0])),
            stones,
            solid_front: if software {
                Arc::clone(&fronts[ruin::SOLID])
            } else {
                Arc::new(ruin::solid(&fronts[ruin::SOLID]))
            },
            fronts,
            dust,
            trails: traffic::trails::Trails::new(gpu, &field).await?,
            below: false,
            vista,
            country: Country::default(),
            star,
            cascades,
            reef,
            style: None,
            cold: 0.,
            wonder: [0.; 4],
            caves: Default::default(),
            present: Default::default(),
            haze: [36., 106., room_window::HABITAT_REACH],
            horizon: Vector3::ZERO,
            house: [[0.; 4]; HOUSE],
            shelter: None,
            contacts: traffic::EMPTY,
            local,
            companions: Default::default(),
            footfalls: audio::Footfalls::default(),
            view_sword: actor_geometry(actors::view_sword())?,
            cover,
            grass,
            deposits: deposits::Deposits::default(),
            field,
            verge,
            verge_rooms: [None; ROAD_SLOTS * ROAD_SLOTS],
            verge_focus: None,
            verge_seed: 0,
            verge_generation: 1,
            sky,
            mountains,
            rain,
            surf,
            lightning,
            clouds,
            tornado,
            storm: None,
            underwater,
            submerged: None,
            ground: Arc::new(Material::Standard(ground)),
            armor: Arc::new(Material::Standard(armor)),
            idols,
            traffic,
            road_due: false,
            probes: warmup::Probes::default(),
            warning: Arc::new(Material::Basic(warning)),
            stroke: Arc::new(Material::Basic(stroke)),
            water,
            fire,
            wildfire,
            magma,
            finishes,
            shade,
            hearth: Hearth::default(),
            weather: 3,
            air: Atmosphere::default(),
            cycle: atmosphere::SkyCycle::default(),
            wave_phase: 0.,
            time: 0.,
        })
    }

    pub fn set_seed(&mut self, gpu: &GpuApp, seed: u32) -> Result<(), String> {
        self.verge_seed = seed;
        self.verge_generation = self.verge_generation.wrapping_add(1).max(1);
        self.verge_rooms.fill(None);
        self.verge_focus = None;
        self.clouds.set_seed(seed);
        self.magma.set_seed(gpu, seed)?;
        self.mountains.survey(gpu, seed)
    }

    pub fn set_clouds(&mut self, index: u8) {
        self.clouds.set_art(index);
    }

    pub fn cloud_profile(&self, family: u8) -> Vec<f32> {
        self.clouds.default_profile(family)
    }

    pub fn set_cloud_profile(&mut self, settings: &[f32]) -> Result<(), String> {
        self.clouds.set_profile(settings)
    }

    /// Where the walls and the roof of the closest house are, and those of a room before it.
    pub fn house(&self) -> [[f32; 4]; 3] {
        [self.house[0], self.house[1], self.house[3]]
    }

    /// Wall damage, a change of rooms or leaving a building can change the
    /// table. Camera motion and the time of day alone do not.
    pub fn set_house(&mut self, gpu: &GpuApp, next: &House) -> Result<(), String> {
        let bytes: &[u8] = bytemuck::cast_slice(next);
        if bytes != bytemuck::cast_slice::<_, u8>(&self.house) {
            self.field
                .write(gpu.renderer(), HOUSE_OFFSET as u64, bytes)
                .map_err(|e| e.to_string())?;
            self.house.copy_from_slice(next);
        }
        Ok(())
    }

    /// Use the same floor and ceiling as storey() in climate.wgsl. On a
    /// cutaway view the camera may be above or outside the occupied room.
    pub(super) fn storey(&self, eye: Vector3, subject: Vector3) -> [f32; 2] {
        let at = if self.indoors(eye) { eye } else { subject };
        crate::grounding::storey(self.house[1], self.house[2], at.y as f32)
    }

    /// Whether a place lies in that house, as `indoors` in climate.wgsl has it.
    fn indoors(&self, at: Vector3) -> bool {
        let [main, [eaves, dry, floor, pitch], ahead] = self.house();
        let [x, y, z] = at.as_vec3().to_array();
        let long = usize::from(main[2] - main[0] > main[3] - main[1]);
        dry > 0.5
            && [(main, long), (ahead, 1 - long)]
                .into_iter()
                .any(|([x0, z0, x1, z1], k)| {
                    let sides = [(x - x0).min(x1 - x), (z - z0).min(z1 - z)];
                    let top = eaves + pitch.max(0.) * sides[k];
                    sides[0].min(sides[1]) > 0. && (floor - 0.5..top).contains(&y)
                })
    }

    pub fn set_storm(
        &mut self,
        frame: Option<StormFrame>,
        ctx: Option<game_sim::mobpit::PitRoomContext>,
    ) {
        self.deposits
            .update(ctx.zip(frame.filter(|f| f.live_temperature).map(|f| f.elapsed)));
        if self.storm.is_some() && frame.is_none() {
            self.cycle.mode = u8::MAX;
        }
        self.storm = frame;
        self.rain.set_storm(frame);
    }

    /// Sample the same retained snow and moisture as the terrain shader.
    /// The vehicle or walker may be on the other side of a weather front
    /// from the camera. Deposits use north-positive coordinates.
    pub(super) fn surface_air(&self, at: Vector3) -> Atmosphere {
        let mut air = self.air;
        if let Some([snow, wet]) = self.deposits.at([at.x, -at.z]) {
            air.frost = snow;
            air.wetness = wet;
        }
        air
    }

    /// How much snow lies in the open, 0 to 1.
    pub fn snow_at(&self, ctx: &game_sim::mobpit::PitRoomContext, at: [f32; 2]) -> f32 {
        let live = self.storm.filter(|storm| storm.live_temperature);
        live.map_or(self.air.frost, |storm| {
            game_sim::mobpit::living::fuel_weather(ctx, at, storm.elapsed).snow
        })
    }

    pub fn set_underwater(&mut self, frame: Option<UnderwaterFrame>) {
        self.submerged = frame;
    }

    /// Resolve one sun for the disk, shadow maps and daylight probes before
    /// any of them sample this frame. Cloud advection follows the front.
    pub fn update_sky(&mut self, dt_ms: f64, observer: Vector3, year: Option<f32>) {
        let position = [observer.x, observer.z];
        let dt = dt_ms.clamp(0., 100.) as f32 * 0.001;
        if let Some(year) = year {
            self.cycle.season = year;
            self.cycle.weather.clock.season = (year * 4.) as u8 % 4;
            self.cycle.weather.clock.day = crate::solar::date(year) as u32;
        }
        // Clouds follow the front. Wind near the ground can turn around
        // the core, so both local drift and instantaneous gusts use its bearing.
        self.cycle.weather.direction = self.storm.as_ref().map_or_else(
            || crate::solar::prevailing(position, self.cycle.season),
            |storm| storm.wind_direction,
        );
        let conditions = self.storm.as_ref().map(|storm| {
            let rain = f64::from(storm.rain_at(position));
            let proximity = storm.proximity(position);
            let strength = f64::from(storm.strength) * proximity;
            distributed_game_world::weather::forecast::Conditions {
                clouds: 0.42 + 0.52 * strength,
                rain: rain * (1. - f64::from(self.cold)),
                snow: rain * f64::from(self.cold),
                // Front::at already includes the prevailing wind, local
                // gusts and distance to the band. Only the tour supplies
                // an amplitude for the whole storm instead of a sample.
                speed: if storm.live_temperature {
                    f64::from(storm.wind)
                } else {
                    3.5 + f64::from(storm.wind) * proximity
                },
                fog: 0.015 + 0.10 * rain + 0.035 * strength,
                storm: strength,
            }
        });
        self.cycle.step_weather(self.weather, dt, conditions);
        if let Some(storm) = &self.storm {
            let weather = &mut self.cycle.weather;
            weather.stroke = if weather.flashes {
                storm
                    .strike
                    .map_or(Default::default(), |strike| strike.at(storm.elapsed))
            } else {
                Default::default()
            };
        }
        let weather = &self.cycle.weather;
        let day = year.map_or(f64::from(weather.clock.day), crate::solar::date);
        let sun = weather.clock.light_on(weather.conditions, day);
        self.cycle.sun = crate::solar::transmitted(sun, observer.y);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "frame context and shared scene sky"
    )]
    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        dt_ms: f64,
        sky: &mut Sky,
        boss_distance: u8,
        distance: f32,
        portrait_span: f32,
        origin: Vector3,
        listener: Vector3,
    ) -> Result<(), String> {
        let span = f64::from(ROOM_SIZE);
        let focus = VergeAddress {
            x: (origin.x / span).round() as i32,
            y: (-origin.z / span).round() as i32,
            seed: self.verge_seed,
            authored: false,
        };
        if self.verge_focus != Some(focus) {
            self.verge
                .write(gpu.renderer(), 0, &focus.header(self.verge_generation))
                .map_err(|e| e.to_string())?;
            self.verge_focus = Some(focus);
        }
        let dt = dt_ms.clamp(0., 100.) as f32 * 0.001;
        self.time += dt;
        self.cycle.scene_sky(sky, boss_distance, dt);
        let c = self.cycle.weather.conditions;
        let instant = c.rain as f32;
        self.air.advance(dt, instant, c.snow as f32);
        self.air.rain = instant;
        self.air.snow = c.snow as f32;
        // In a climate snow lies long after it fell, and may fall where none stays.
        self.air = self.surface_air(listener);
        self.cycle.frost = self.air.frost;
        let wind = (c.speed as f32 / 13.5).clamp(0.1, 1.);
        let wave_speed = 0.24 + 0.60 * wind;
        self.wave_phase += dt * wave_speed;
        self.water.shore.set_weather(self.storm.map(|storm| {
            crate::hydrology::shore::ShoreWeather {
                front: [storm.front[0], -storm.front[1]],
                heading: [storm.heading[0], -storm.heading[1]],
                width: storm.width,
                peak: storm.rain,
                live_temperature: storm.live_temperature,
            }
        }));
        self.water
            .advance(gpu, dt, wind, self.air.rain, self.air.frost)?;
        if let Some(column) = &mut self.submerged {
            column.update_surface(&self.water.visual_surface());
        }
        self.hearth
            .advance(dt, wind, self.air.rain + self.air.snow * 0.55);
        let [a, b, c, d, e] = self.hearth.heat();
        let mut values = atmosphere::Snapshot::default();
        let s = self.cycle.sun;
        values[0] = [
            self.time,
            wind,
            self.air.rain,
            (sky.light * (0.25 + 0.75 * s.daylight)) as f32,
        ];
        values[1] = [self.air.snow, a, b, c];
        values[2] = [d, e, distance, 0.];
        let wetness = f64::from(self.air.wetness);
        let air = self.cycle.air();
        self.horizon = air.haze;
        values[3] = self.horizon.extend(wetness).as_vec4().to_array();
        values[4] = [
            self.air.frost,
            self.wave_phase,
            wave_speed,
            game_sim::mobpit::drainage::BASIN.level(),
        ];
        self.cycle.write(&mut values, &air);
        values[14] = self.wonder;
        let eye = gpu
            .scene()
            .get(gpu.camera_node())
            .map_err(|e| e.to_string())?
            .position;
        values[17][3] = eye.y as f32;
        if self.below {
            values[17][..3].copy_from_slice(&temple::HAZE);
        }
        values[18][..3].copy_from_slice(&self.haze.map(|v| v as f32));
        values[18][3] = portrait_span;
        // The underwater compositor and wave underside share the camera's
        // actual position against the surveyed free surface.
        values[2][3] = self
            .submerged
            .map_or(-1., |water| (water.level - eye.y as f32).clamp(-1., 4.));
        let direction =
            self.lightning
                .advance(gpu, &self.cycle, origin, listener, eye, self.storm.as_ref())?;
        values[10][..3].copy_from_slice(&direction.as_vec3().to_array());
        // Keep the illuminated cloud translucent around the white-hot channel.
        values[11][0] *= 0.38;
        values[12] =
            self.clouds
                .advance(gpu, &self.cycle, dt, self.storm.as_ref(), origin + eye)?;
        self.tornado
            .advance(gpu, self.storm.as_ref(), origin, &self.cycle)?;
        self.underwater
            .advance(gpu, self.submerged, origin, eye, dt)?;
        let mut header = [[0.; 4]; HOUSE_OFFSET / 16];
        let region = self.finishes.region.unwrap_or_default();
        // What falls fills them in sooner than the wind.
        self.tracks
            .advance(dt * (1. + 8. * (self.air.snow + self.air.rain)));
        self.burns.advance(dt);
        let prints = self
            .tracks
            .uniforms(origin)
            .chain(std::iter::repeat([0.; 4]));
        let uniforms = values
            .into_iter()
            .chain(region)
            .chain(prints.take(tracks::PRINTS))
            .chain(self.burns.uniforms(origin))
            .chain(self.impact)
            .chain(self.caves);
        for (dst, row) in header.iter_mut().zip(uniforms) {
            *dst = row;
        }
        self.field
            .write(gpu.renderer(), 0, bytemuck::cast_slice(&header))
            .map_err(|e| e.to_string())?;

        let mut tail = [0; FIELD_BYTES - AFTER_HOUSE];
        // The compute pass fills the cloud maps just beyond this CPU span.
        let (weather, clouded) = tail.split_at_mut(FIELD_BYTES - AFTER_HOUSE - OVERCAST_BYTES);
        let views = self.clouds.views();
        let overcast = overcast::corners(eye)
            .into_iter()
            .chain([eye.x, eye.z, f64::from(gpu.cinematic()), 0.])
            .chain(views.into_iter().flatten().map(f64::from));
        for (v, dst) in overcast.zip(clouded.as_chunks_mut::<4>().0) {
            *dst = (v as f32).to_le_bytes();
        }
        let end = weather.len() - deposits::SIZE - SHELTER_BYTES;
        let (rows, rest) = weather.split_at_mut(end);
        let rims = self.vista.rims(eye);
        // The listener's ears are followed 1.2 m above their feet.
        self.wood.near[2] = listener.y as f32 - 1.2;
        let lamps = [[
            f32::from(self.local.town),
            self.cycle.weather.clock.hour as f32,
            0.,
            0.,
        ]];
        let land = self.country.around(self.verge_seed, (focus.x, focus.y));
        let mut offset = 0;
        for part in [
            std::slice::from_ref(&self.wood.near),
            &self.contacts,
            bytemuck::cast_slice(&self.companions),
            &lamps,
            &rims,
            bytemuck::cast_slice(land),
            &self.present,
        ] {
            let bytes = bytemuck::cast_slice(part);
            rows[offset..offset + bytes.len()].copy_from_slice(bytes);
            offset += bytes.len();
        }
        debug_assert_eq!(offset, rows.len());
        let (deposits, shelter) = rest.split_at_mut(deposits::SIZE);
        deposits.copy_from_slice(self.deposits.bytes());
        let over = self
            .shelter
            .and_then(|(room, away)| Some((self.rain.shelter(room)?, away)));
        if let Some((map, away)) = over {
            let head = [map.from[0] + away[0], map.from[1] - away[1], 1.];
            for (v, dst) in head.iter().zip(shelter.as_chunks_mut::<4>().0) {
                *dst = v.to_le_bytes();
            }
            shelter[16..].copy_from_slice(&map.heights);
        }
        self.field
            .write(gpu.renderer(), AFTER_HOUSE as u64, &tail)
            .map_err(|e| e.to_string())?;
        self.clouds.cast(gpu, &self.cycle, eye, values[12], views)?;
        // As `evening` in climate.wgsl.
        let sun = values[5][3] * (1. - 0.65 * values[8][2]);
        let dim = ((0.6 - sun) / 0.4).clamp(0., 1.);
        self.local.evening = dim * dim * (3. - 2. * dim);
        self.cover
            .advance(gpu, dt_ms, wind, &self.air, self.cycle.season)?;
        let sky = gpu
            .scene_mut()
            .get_mut(self.sky)
            .map_err(|e| e.to_string())?;
        sky.position = eye;
        sky.visible = !self.below;
        Ok(())
    }

    pub fn guardian(&self, tier: u8, lod: usize) -> &guardians::Statue {
        &self.guardians[usize::from(tier.clamp(1, 4)) - 1][lod]
    }

    /// Fixed visual controls are uniform. Live weather and the travelling
    /// preview sample every source at its own signed coordinates.
    pub fn exposure(&self) -> crate::exposure::Source {
        use crate::exposure::{Sample, Source};
        if let Some(storm) = &self.storm {
            if storm.live_temperature {
                return Source::Live(storm.elapsed);
            }
            return Source::Preview {
                center: storm.front,
                heading: storm.heading,
                width: storm.width,
                speed: 3.5 + storm.wind,
            };
        }
        Source::Fixed(Sample {
            rain: self.air.rain,
            snow: self.air.snow,
            advection: (self.cycle.weather.wind() * 0.082).as_vec2().to_array(),
        })
    }

    /// See mobpit_audio's wire layout. Keep the listener with the player
    /// across a rebase. Pan relative to the actual orbit/eye orientation.
    pub fn sound_frame(&self, listener: Vector3, right: Vector3) -> Vec<f32> {
        use distributed_game_world::sound::FireProfile;
        let mut frame = vec![0.; crate::audio_layout::FRAME_LEN];
        let weather = &self.cycle.weather;
        let c = weather.conditions;
        let wind = weather.wind();
        let wind_pan = right.dot(Vector3::new(wind.x, 0., wind.y).normalize_or_zero());
        let gust = (weather.elapsed * 0.97).sin() * 0.21 + (weather.elapsed * 1.61).cos() * 0.16;
        let strength = (c.speed / 14.).min(1.) as f32;
        frame[..10].copy_from_slice(&[
            self.air.rain,
            strength,
            c.storm as f32,
            self.air.snow,
            self.rain.shelter,
            self.rain.drips,
            self.rain.gutter,
            f32::from(weather.clock.season),
            strength * (0.58 + gust as f32),
            wind_pan as f32,
        ]);
        let strike = weather.stroke.source;
        if strike.id > 0 {
            let ground = self.lightning.ground_from_listener;
            let distance = ground.length();
            let elapsed = self
                .storm
                .as_ref()
                .map_or(weather.elapsed, |storm| storm.elapsed);
            let delay = strike.time + distance / 343. - elapsed;
            let pan = right.dot(ground.normalize_or_zero());
            frame[10..15].copy_from_slice(&[
                strike.id as f32,
                delay.max(0.) as f32,
                distance as f32,
                pan as f32,
                strike.strength as f32,
            ]);
        }
        let source = &self.fire.source;
        let profile =
            FireProfile::named(source.preset.info().sound).unwrap_or(FireProfile::Brazier);
        frame[15] = profile as u8 as f32;
        for (channel, fire) in frame[16..crate::audio_layout::FIRE_END]
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip(&self.fire.emitters)
        {
            let pan = right.dot((fire.at - listener).normalize_or_zero()) as f32;
            channel.copy_from_slice(&[
                (fire.id & 65535) as f32,
                (fire.id >> 16) as f32,
                (fire.intensity as f32 * 0.52).min(1.),
                fire.wind,
                fire.drive.unwrap_or(source.state.power as f32),
                fire.distance as f32,
                pan,
                0.8,
            ]);
        }
        frame[crate::audio_layout::FIRE_END..crate::audio_layout::CONTACT_END]
            .copy_from_slice(&self.water.footfall(right));
        frame
    }

    pub fn camera_water_depth(&self, eye: Vector3) -> f32 {
        self.submerged
            .map_or(0., |frame| (frame.level - eye.y as f32).max(0.))
    }

    pub fn room(
        &mut self,
        gpu: &mut GpuApp,
        root: Object3D,
        room: &RoomChunk,
        plan: &architecture::SettlementPlan,
    ) -> Result<(excavation::Masonry, Option<super::tree_cover::TreeCover>), String> {
        let ctx = &room.context;
        let address = VergeAddress {
            x: ctx.x,
            y: ctx.y,
            seed: ctx.seed,
            authored: plan.authored,
        };
        let slot = address.slot();
        if self.verge_rooms[slot] != Some(address) {
            let trodden = crate::habitat::trodden(ctx);
            let clear =
                Clearings::new(&room.layout, &plan.village, &plan.roads, &room.living.sites);
            let page = verge_page(address, self.verge_generation, |point| {
                plan.roads.covers(point) || trodden(point) || clear.taken(point)
            });
            let bytes = if page[ROAD_HEADER - 4..ROAD_HEADER] == [0; 4] {
                &page[..ROAD_HEADER]
            } else {
                &page[..]
            };
            self.verge
                .write(
                    gpu.renderer(),
                    (ROAD_HEADER + slot * ROAD_PAGE) as u64,
                    bytes,
                )
                .map_err(|e| e.to_string())?;
            self.verge_rooms[slot] = Some(address);
        }
        let layout = &room.layout;
        // Build on the permanent bed, then remove whole unsupported stones.
        // A late observer gets the same joints as someone here at impact.
        let terrain = room.original.as_ref().unwrap_or(&room.terrain);
        let scars = &room.living.scars;
        let (mut structures, mut tags, mut trees, dressing, works) =
            architecture::build_stonework(ctx, layout, terrain, plan, self.style.as_ref());
        if let Some(site) = room.living.sites.garden {
            crate::habitat::append_garden_structure(&mut structures, &site, terrain, Detail::Near);
            let start = tags.len();
            tags.extend_from_slice(
                &architecture::finish_codes(&structures, layout.biome, &[])[start..],
            );
        }
        if let Some(site) = room.living.sites.tree {
            let root = crate::habitat::bearing_tree(ctx, terrain, site);
            super::tree_cover::orchard(&mut trees, &root);
        }
        self.rain.register(ctx, layout, &structures, &works.solid);
        let stems: Vec<_> = (trees.placements.iter())
            .flat_map(|tree| architecture::bank::of_stem(tree.center, tree.radius))
            .collect();
        let trees = super::tree_cover::TreeCover::new(
            gpu,
            root,
            ctx,
            trees,
            (scars, self.cycle.plant_season()),
            &self.wood,
            &mut self.rain,
        )?;
        let mut reach = vec![0.; structures.positions.len() / 3 * 2];
        let mut centers = reach.clone();
        for placement in &structures.placements {
            for i in placement.vertices.clone() {
                centers[i * 2..i * 2 + 2].copy_from_slice(&placement.center);
                reach[i * 2 + 1] = placement.radius;
            }
        }
        // The roofs of a city are only painted white.
        let ground = |x, y| sample_height(terrain, x, y);
        let drifts = if layout.city.is_empty() {
            let mut feet = architecture::bank::of_mesh(&structures, ground);
            feet.extend(stems);
            drifts::Drifts::on(architecture::blanket::of_mesh(&structures, ground), feet)
        } else {
            drifts::Drifts::on(Vec::new(), Vec::new())
        };
        let mut uv = architecture::facade_uv(&structures);
        architecture::city::charts(&structures, &tags, &mut uv);
        let upland = game_sim::mobpit::upland::upland(ctx.seed, (ctx.x, ctx.y));
        let points = structures.positions.as_chunks::<3>().0;
        let uvs = uv.as_chunks_mut::<2>().0.iter_mut();
        for ((uv, &at), surface) in uvs.zip(points).zip(&structures.materials) {
            if *surface == Surface::Rock {
                *uv = strata::code(strata::rock(&upland, layout.biome, at[0], at[2]));
                let wet = |site| architecture::spring::splashed(site, at);
                uv[0] += 0.45 * plan.fall.map_or(0., wet);
            }
        }
        if upland.level() {
            // Water has rolled these smooth. The layers of each lean their own way.
            let uvs = uv.as_chunks_mut::<2>().0;
            for (run, [x, y]) in dressing.footings.stones() {
                let key = grid::hash32(x.to_bits() ^ y.to_bits().rotate_left(13));
                let rock = strata::rock(&upland, layout.biome, x, y);
                let [a, b] = strata::code(strata::carried(rock, grid::unit(key)));
                for &i in &structures.indices[run] {
                    let i = i as usize;
                    uvs[i] = [a + uvs[i][0] % 0.5, b + 0.45];
                    centers[2 * i..2 * i + 2]
                        .copy_from_slice(&[1, 2].map(|k| grid::unit(grid::hash32(key ^ k))));
                }
            }
        }
        architecture::windows::project_windows(&structures, &mut uv, &mut reach);
        let footings = dressing.project(&mut centers);
        let mut stone = mesh_from(structures.positions, uv, structures.indices)?;
        stone.set_attribute(
            "uv1",
            Attribute::F32(BufferAttribute::new(reach, 2, false).map_err(|e| e.to_string())?),
        );
        stone.set_attribute(
            "uv2",
            Attribute::F32(BufferAttribute::new(centers, 2, false).map_err(|e| e.to_string())?),
        );
        set_stone_colors(&mut stone, &structures.colors, tags)?;
        let handle = gpu
            .spawn_with_material(
                root,
                Arc::new(stone),
                Arc::clone(&self.finishes.current),
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        let node = gpu.scene_mut().get_mut(handle).map_err(|e| e.to_string())?;
        node.cast_shadow = true;
        node.receive_shadow = true;
        shards::put(gpu, root, &self.shards, &structures.shards)?;
        let lamps = works.lamps.into_iter().map(local_lights::fixture).collect();
        let (rooms, paving) = (works.rooms, works.paving);
        let [works, panes] = [(ruin::SOLID, works.solid), (ruin::PANES, works.panes)]
            .map(|(look, skin)| ruin::put_front(gpu, root, &self.fronts, look, skin));
        let works = works?
            .map(|node| clip::Surface::mounted(gpu, node))
            .transpose()?;
        let panes = panes?;
        Ok((
            excavation::Masonry {
                damage: room.city.damage.clone(),
                surface: clip::Surface::mounted(gpu, handle)?,
                paving,
                works,
                panes,
                lamps,
                rooms,
                light: None,
                footings,
                fragments: None,
                drifts,
            },
            trees,
        ))
    }
}
