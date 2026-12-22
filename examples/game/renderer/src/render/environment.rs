//! One set of environmental GPU resources per device. Rooms own their meshes.
use super::*;
use crate::{actors, architecture, hydrology};
use distributed_game_three::three_rs_wasm::material::{Filter, MeshStandardMaterial, Wrapping};
use distributed_game_three::three_rs_wasm::{shader::DEFAULT_HOOKS, shadow::ShadowProgram};
use distributed_game_world::{combustion::Hearth, surface, weather::Atmosphere};

pub(super) struct Environment {
    actors: HashMap<(bool, u8, u32), Arc<BufferGeometry>>,
    pub sword: Arc<BufferGeometry>,
    pub cover: Vegetation,
    pub ground: Arc<Material>,
    pub stone: Arc<Material>,
    water: Arc<Material>,
    flame: Arc<Material>,
    field: GpuBuffer,
    sky: Object3D,
    precipitation: Object3D,
    hearth: Hearth,
    pub weather: u8,
    pub air: Atmosphere,
    fall: f32,
    wave_phase: f32,
    time: f32,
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

async fn shader(gpu: &GpuApp, field: &GpuBuffer, src: &str) -> Result<Arc<ShaderProgram>, String> {
    let source = format!("{}\n{src}", include_str!("climate.wgsl"));
    ShaderProgram::new(gpu.renderer(), &source, &[field])
        .await
        .map(Arc::new)
        .map_err(|e| e.to_string())
}

async fn unlit(
    gpu: &GpuApp,
    field: &GpuBuffer,
    src: &str,
    sky: bool,
) -> Result<Arc<Material>, String> {
    let mut mat = MeshBasicMaterial::default();
    let p = &mut mat.properties;
    p.vertex_program = Some(shader(gpu, field, src).await?);
    p.transparent = !sky;
    p.force_single_pass = true;
    p.depth_write = false;
    p.side = Side::Double;
    p.fog = !sky;
    p.vertex_colors = !sky;
    Ok(Arc::new(Material::Basic(mat)))
}

// Vertices in a particle share an anchor. Their UVs are billboard corners.
// The shader positions the corners relative to the current view.
fn cards(anchors: impl IntoIterator<Item = [f32; 3]>) -> Result<BufferGeometry, String> {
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
    let uv = vec![0.; actor.positions.len() / 3 * 2];
    let mut geometry = mesh_from(actor.positions, uv, actor.indices)?;
    set_colors(&mut geometry, actor.colors)?;
    Ok(Arc::new(geometry))
}

impl Environment {
    pub async fn new(gpu: &mut GpuApp) -> Result<Self, String> {
        let field = GpuBuffer::zeroed(gpu.renderer(), 80, BufferAccess::Uniform)
            .map_err(|e| e.to_string())?;
        let cover = Vegetation::new(gpu).await?;
        let maps = surface::substrate(0x5eeda111);
        let mut ground = MeshStandardMaterial::default();
        ground.properties.vertex_colors = true;
        ground.properties.map = Some(tile(maps.pigment)?);
        ground.normal_map = Some(tile(maps.normals)?);
        let orm = tile(maps.orm)?;
        ground.metallic_roughness_map = Some(Arc::clone(&orm));
        ground.occlusion_map = Some(orm);
        ground.properties.vertex_program =
            Some(shader(gpu, &field, include_str!("soil.wgsl")).await?);
        let mut masonry = MeshPhongMaterial::default();
        masonry.properties.vertex_colors = true;
        masonry.properties.side = Side::Double;
        masonry.specular = Color::linear(0.015, 0.012, 0.009);
        masonry.properties.vertex_program =
            Some(shader(gpu, &field, include_str!("stone.wgsl")).await?);
        // The stone shader changes color only, so its depth pass is rigid.
        masonry.properties.shadow_program = Some(Arc::new(
            ShadowProgram::new(gpu.renderer(), DEFAULT_HOOKS)
                .await
                .map_err(|e| e.to_string())?,
        ));
        let water = unlit(gpu, &field, include_str!("../water.wgsl"), false).await?;
        let flame = unlit(gpu, &field, include_str!("flame.wgsl"), false).await?;
        let dome = unlit(gpu, &field, include_str!("sky.wgsl"), true).await?;
        let rain = unlit(gpu, &field, include_str!("rain.wgsl"), false).await?;
        let root = gpu.insert_group();
        let sky = gpu
            .spawn_with_material(root, sphere_geometry(32)?, dome, Default::default())
            .map_err(|e| e.to_string())?;
        let precipitation = gpu
            .spawn_with_material(
                root,
                Arc::new(cards((0_u32..2400).map(|i| {
                    let rand = |salt| {
                        game_sim::grid::unit(distributed_game_world::variation(i ^ salt)) - 0.5
                    };
                    [rand(111) * 40., rand(227) * 22., rand(991) * 40.]
                }))?),
                rain,
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        for node in [sky, precipitation] {
            let n = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            n.frustum_culled = false;
            n.render_order = if node == sky { -10 } else { 8 };
        }
        let sun = gpu.sun_node();
        let light = gpu.scene_mut().get_mut(sun).map_err(|e| e.to_string())?;
        light.cast_shadow = true;
        light.shadow.map_size = Some(2048);
        light.shadow.extent = 49.;
        light.shadow.bias = -0.00038;
        light.shadow.normal_bias = 0.035;
        light.shadow.radius = 1.6;
        light.shadow.far = 160.;
        light.position = Vector3::new(-53., 58., -36.);
        Ok(Self {
            actors: HashMap::new(),
            sword: actor_geometry(actors::sword())?,
            cover,
            field,
            sky,
            precipitation,
            ground: Arc::new(Material::Standard(ground)),
            stone: Arc::new(Material::Phong(masonry)),
            water,
            flame,
            hearth: Hearth::default(),
            weather: 3,
            air: Atmosphere::default(),
            fall: 0.,
            wave_phase: 0.,
            time: 0.,
        })
    }

    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        dt_ms: f64,
        sky: Sky,
        distance: f32,
    ) -> Result<(), String> {
        let dt = dt_ms.clamp(0., 100.) as f32 * 0.001;
        self.time += dt;
        let rain = match self.weather {
            0 => 1.,
            1 => 0.63,
            2 => 0.07,
            _ => 0.,
        };
        self.air.advance(dt, rain, f32::from(self.weather == 4));
        // Integrate velocity so changing from rain to snow never repositions
        // the whole particle volume based on elapsed session time.
        self.fall = (self.fall + dt * (16. - 14.4 * self.air.snow)) % 22.;
        let wind = self.air.wind();
        let wave_speed = 0.24 + 0.60 * wind;
        self.wave_phase += dt * wave_speed;
        self.hearth
            .advance(dt, wind, self.air.rain + self.air.snow * 0.55);
        let [a, b, c, d, e] = self.hearth.heat();
        let values = [
            self.time,
            wind,
            self.air.rain,
            sky.light as f32,
            self.air.snow,
            a,
            b,
            c,
            d,
            e,
            distance,
            self.fall,
            sky.color.0.x as f32,
            sky.color.0.y as f32,
            sky.color.0.z as f32,
            self.air.wetness,
            self.air.frost,
            self.wave_phase,
            wave_speed,
            0.,
        ];
        let mut bytes = [0; 80];
        for (v, out) in values.iter().zip(bytes.as_chunks_mut::<4>().0) {
            out.copy_from_slice(&v.to_le_bytes());
        }
        self.field
            .write(gpu.renderer(), 0, &bytes)
            .map_err(|e| e.to_string())?;
        self.cover.advance(gpu, dt_ms, wind, self.air.frost)?;
        let eye = gpu
            .scene()
            .get(gpu.camera_node())
            .map_err(|e| e.to_string())?
            .position;
        gpu.scene_mut()
            .get_mut(self.sky)
            .map_err(|e| e.to_string())?
            .position = eye;
        let drops = gpu
            .scene_mut()
            .get_mut(self.precipitation)
            .map_err(|e| e.to_string())?;
        drops.visible = self.air.rain + self.air.snow > 0.01;
        drops.position = eye;
        Ok(())
    }

    pub fn actor(
        &mut self,
        mob: bool,
        tier: u8,
        color: u32,
    ) -> Result<Arc<BufferGeometry>, String> {
        let key = (mob, tier, color);
        if let Some(g) = self.actors.get(&key) {
            return Ok(Arc::clone(g));
        }
        let g = actor_geometry(actors::build(mob, tier, color))?;
        self.actors.insert(key, Arc::clone(&g));
        Ok(g)
    }

    pub fn room(
        &self,
        gpu: &mut GpuApp,
        root: Object3D,
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
    ) -> Result<(), String> {
        let structures = architecture::build(ctx, layout, terrain);
        let radiance = structures
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| {
                let heat = structures
                    .hearths
                    .iter()
                    .map(|q| {
                        let d =
                            (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2);
                        (1. - d * 0.45).max(0.).powi(3)
                    })
                    .fold(0_f32, f32::max);
                [heat, 1.]
            })
            .collect();
        let mut stone = mesh_from(structures.positions, radiance, structures.indices)?;
        set_colors(&mut stone, structures.colors)?;
        let handle = gpu
            .spawn_with_material(
                root,
                Arc::new(stone),
                Arc::clone(&self.stone),
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        let node = gpu.scene_mut().get_mut(handle).map_err(|e| e.to_string())?;
        node.cast_shadow = true;
        node.receive_shadow = true;
        let water = hydrology::build(ctx, layout, terrain);
        if !water.indices.is_empty() {
            let mut geometry = mesh_from(water.positions, water.uvs, water.indices)?;
            set_colors(&mut geometry, water.colors)?;
            let surface = gpu
                .spawn_with_material(
                    root,
                    Arc::new(geometry),
                    Arc::clone(&self.water),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            gpu.scene_mut()
                .get_mut(surface)
                .map_err(|e| e.to_string())?
                .render_order = -2;
        }
        if !structures.hearths.is_empty() {
            let geom = cards(structures.hearths)?;
            let fire = gpu
                .spawn_with_material(
                    root,
                    Arc::new(geom),
                    Arc::clone(&self.flame),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(fire).map_err(|e| e.to_string())?;
            node.render_order = 3;
            node.frustum_culled = false;
        }
        Ok(())
    }
}
