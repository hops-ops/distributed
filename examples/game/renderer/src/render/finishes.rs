//! A single batched surface program per device. The optional full-resolution
//! material overrides the regional stone, preserving the other crafts.
use super::*;
use crate::region;
use crate::textures;
use distributed_game_three::three_rs_wasm::texture_gpu::GpuTexture;
use distributed_game_three::three_rs_wasm::{
    material::{Filter, MeshStandardMaterial, Wrapping},
    math::Vector2,
    shadow::ShadowProgram,
};
use distributed_game_three::{layers::Encoding, wgpu};
use distributed_game_world::caldera::Material as Finish;

// One address for the baked relief even across Wasm codegen units.
static MINERAL: [u8; 256 * 256 * 4] = *include_bytes!(concat!(env!("OUT_DIR"), "/mineral.rgba"));

pub(super) struct Finishes {
    pub current: Arc<Material>,
    default: Arc<Material>,
    pub pigment: GpuTexture,
    pub relief: GpuTexture,
    pub region: Option<region::Swatches>,
    pub growth: growth::Growth,
}

fn plane(side: u32, data: &[u8], srgb: bool) -> Result<Arc<Texture>, String> {
    let mut texture =
        Texture::from_rgba(side, side, data.to_vec(), srgb).map_err(|e| e.to_string())?;
    texture.wrap_s = Wrapping::Repeat;
    texture.wrap_t = Wrapping::Repeat;
    texture.anisotropy = 4;
    texture.min_filter = Some(Filter::Linear);
    texture.mipmap_filter = Some(Filter::Linear);
    Ok(Arc::new(texture))
}

fn maps(mat: &mut MeshStandardMaterial, side: u32, data: &[u8]) -> Result<(), String> {
    if !(16..=2048).contains(&side) || data.len() != 12 * side as usize * side as usize {
        return Err("Invalid material dimensions".into());
    }
    let (color, rest) = data.split_at(data.len() / 3);
    let (normal, orm) = rest.split_at(rest.len() / 2);
    mat.properties.map = Some(plane(side, color, true)?);
    mat.normal_map = Some(plane(side, normal, false)?);
    let packed = plane(side, orm, false)?;
    // The surface program applies occlusion only to the chosen stone.
    mat.metallic_roughness_map = Some(packed);
    Ok(())
}

impl Finishes {
    pub fn rock(&self) -> Arc<Material> {
        Arc::clone(&self.default)
    }

    pub async fn new(
        gpu: &GpuApp,
        lit: local_lights::Bindings<'_>,
        molten: &GpuBuffer,
        software: bool,
    ) -> Result<Self, String> {
        let layer = |encoding, bytes| {
            textures::finishes(encoding)
                .upload_reserved(gpu, bytes, wgpu::AddressMode::Repeat, region::COUNT)
                .map_err(|e| e.to_string())
        };
        let pigment = layer(Encoding::Srgb, &textures::ALBEDO)?;
        let relief = layer(Encoding::Linear, &textures::RELIEF)?;
        let mineral = gpu
            .renderer()
            .upload_texture(&plane(256, &MINERAL, false)?)
            .map_err(|e| e.to_string())?;
        let growth = growth::Growth::new(gpu).await?;
        let detail = if software {
            include_str!("compact/masonry.wgsl")
        } else {
            concat!(
                include_str!("stone.wgsl"),
                "\n",
                include_str!("sunlight.wgsl"),
                "\n",
                include_str!("snow.wgsl"),
                "\n",
                include_str!("ruin/cut.wgsl"),
                "\n",
                include_str!("hewn.wgsl"),
                "\n",
                include_str!("forged.wgsl"),
                "\n",
                include_str!("masonry.wgsl")
            )
        };
        let shader = [
            include_str!("climate.wgsl"),
            include_str!("magma-state.wgsl"),
            include_str!("sight.wgsl"),
            &format!("const LAVA_LEVEL:f32={};", crate::fissure::LAVA_LEVEL),
            distributed_game_three::gpu::SHADOW_PAYLOAD_WGSL,
            include_str!("city.wgsl"),
            include_str!("tread_shape.wgsl"),
            include_str!("finish_codes.wgsl"),
            include_str!("cut_light.wgsl"),
            detail,
        ]
        .join("\n");
        let surface = local_lights::surface(
            3,
            concat!(
                include_str!("windows.wgsl"),
                "\n",
                include_str!("glaze.wgsl")
            ),
        );
        let (shader, surface) = if software {
            (graphics::guide_surface(&shader), String::new())
        } else {
            (shader, graphics::guide_surface(&surface))
        };
        let program = ShaderProgram::with_surface_texture_types(
            gpu.renderer(),
            &shader,
            &surface,
            &graphics::guide_output(room_air(software)),
            &[lit[0], molten, &growth.cells, lit[1]],
            &[
                (&pigment.view, &pigment.sampler),
                (&relief.view, &relief.sampler),
                (&mineral.view, &mineral.sampler),
            ],
            &[
                wgpu::TextureViewDimension::D2Array,
                wgpu::TextureViewDimension::D2Array,
                wgpu::TextureViewDimension::D2,
            ],
            &[wgpu::TextureSampleType::Float { filterable: true }; 3],
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut mat = MeshStandardMaterial::default();
        let p = &mut mat.properties;
        p.fog = false;
        p.side = Side::Double;
        p.vertex_program = Some(Arc::new(program));
        p.shadow_program = Some(Arc::new(
            ShadowProgram::new(
                gpu.renderer(),
                "fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
                fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{return base;}",
            )
            .await
            .map_err(|e| e.to_string())?,
        ));
        mat.energy_conservation = true;
        mat.metalness = 1.;
        mat.normal_scale = Vector2::splat(0.85);
        let default = Arc::new(Material::Standard(mat));
        Ok(Self {
            current: Arc::clone(&default),
            default,
            pigment,
            relief,
            region: None,
            growth,
        })
    }

    pub fn install_region(
        &mut self,
        gpu: &GpuApp,
        bytes: &[u8],
        strength: f32,
    ) -> Result<(), String> {
        if bytes.is_empty() {
            self.region = None;
            return Ok(());
        }
        if !(0.0..=1.).contains(&strength) {
            return Err("Invalid regional material strength".into());
        }
        let patch = region::Region::read(bytes)?;
        // The two immutable destination layouts are allocated together.
        // Validate the entire worker message before the first queue write.
        for (encoding, target, plane) in [
            (Encoding::Srgb, &self.pigment, patch.pigment),
            (Encoding::Linear, &self.relief, patch.relief),
        ] {
            region::layout(encoding)
                .replace(gpu, &target.texture, region::FIRST, plane)
                .map_err(|e| e.to_string())?;
        }
        self.region = Some(patch.swatches);
        self.set_region_strength(strength);
        Ok(())
    }

    pub fn set_region_strength(&mut self, strength: f32) {
        if let Some(colors) = &mut self.region {
            colors[0][3] = if strength.is_finite() {
                strength.clamp(0., 1.)
            } else {
                0.
            };
        }
    }

    pub fn apply(
        &mut self,
        gpu: &mut GpuApp,
        rooms: &HashMap<(i32, i32), RoomChunk>,
        tag: &str,
        side: u32,
        data: &[u8],
    ) -> Result<(), String> {
        self.apply_mode(gpu, rooms, tag, side, data, false)
    }

    /// The concept material is used only on authored civil building faces.
    /// Ordinary catalog selections still apply to every regional stone.
    pub fn apply_concept(
        &mut self,
        gpu: &mut GpuApp,
        rooms: &HashMap<(i32, i32), RoomChunk>,
        tag: &str,
        side: u32,
        data: &[u8],
    ) -> Result<(), String> {
        self.apply_mode(gpu, rooms, tag, side, data, true)
    }

    fn apply_mode(
        &mut self,
        gpu: &mut GpuApp,
        rooms: &HashMap<(i32, i32), RoomChunk>,
        tag: &str,
        side: u32,
        data: &[u8],
        concept: bool,
    ) -> Result<(), String> {
        let next = if tag == "auto" {
            if Arc::ptr_eq(&self.current, &self.default) {
                return Ok(());
            }
            Arc::clone(&self.default)
        } else {
            let finish = Finish::from_key(tag)
                .filter(|m| m.info().tag == tag)
                .ok_or("Unknown material")?;
            let Material::Standard(template) = &*self.default else {
                unreachable!()
            };
            let mut mat = template.clone();
            maps(&mut mat, side, data)?;
            mat.properties.vertex_uniforms[0][0] = 1.;
            mat.properties.vertex_uniforms[0][1] = f32::from(finish.info().kind == "Metal");
            mat.properties.vertex_uniforms[0][2] = f32::from(concept);
            Arc::new(Material::Standard(mat))
        };
        // The workshop's fixed foundation uses the same tagged surface
        // program as the settlement. Update both batches together; its
        // separately animated steel tools keep their own thermal materials.
        for handle in rooms.values().flat_map(|room| {
            room.structure
                .iter()
                .map(|m| m.surface.node)
                .chain(room.foundry.as_ref().map(|foundry| foundry.foundation))
        }) {
            let node = gpu.scene_mut().get_mut(handle).map_err(|e| e.to_string())?;
            if let NodeKind::Mesh(mesh) = &mut node.kind {
                mesh.materials[0] = Arc::clone(&next);
            }
        }
        self.current = next;
        gpu.renderer().collect_resources();
        Ok(())
    }
}
