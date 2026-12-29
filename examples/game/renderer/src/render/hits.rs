//! Batched camera-facing cards for server-confirmed combat hits.
//! Sheets are TsubuNova v5.1.0 flipbooks, resized and premultiplied.
use super::*;
use crate::hit_flip::{self, Burst, CAP, RECORD};
use distributed_game_three::three_rs_wasm::material::{Filter, Wrapping};
use js_sys::{Array, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, ColorSpaceConversion, ImageBitmap, ImageBitmapOptions, PremultiplyAlpha};

const ATLAS: &[u8] = include_bytes!("../../hits/atlas.webp");

pub(super) struct Hits {
    batch: Object3D,
    buffer: GpuBuffer,
    bytes: Vec<u8>,
    bursts: Vec<Burst>,
    material: Arc<Material>,
}

impl Hits {
    pub async fn new(gpu: &mut GpuApp) -> Result<Self, String> {
        let atlas = decode_atlas().await?;
        let texture = gpu
            .renderer()
            .upload_texture(&atlas)
            .map_err(|e| e.to_string())?;
        let buffer = GpuBuffer::zeroed(gpu.renderer(), (CAP * RECORD) as u64, BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        let shader = ShaderProgram::with_textures(
            gpu.renderer(),
            include_str!("hits.wgsl"),
            &[&buffer],
            &[(&texture.view, &texture.sampler)],
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut mesh = environment::cards([[0.; 3]])?;
        mesh.instance_count = Some(0);
        let batch = environment::transparent_mesh(gpu, shader, mesh, 11)?;
        {
            let node = gpu.scene_mut().get_mut(batch).map_err(|e| e.to_string())?;
            if let NodeKind::Mesh(mesh) = &mut node.kind {
                if let Material::Basic(basic) = Arc::make_mut(&mut mesh.materials[0]) {
                    basic.properties.blending = Some(ruin::over());
                    basic.properties.depth_test = true;
                    basic.properties.depth_write = false;
                }
            }
        }
        let material = {
            let node = gpu.scene().get(batch).map_err(|e| e.to_string())?;
            match &node.kind {
                NodeKind::Mesh(mesh) => Arc::clone(&mesh.materials[0]),
                _ => return Err("hit batch is not a mesh".into()),
            }
        };
        Ok(Self {
            batch,
            buffer,
            bytes: vec![0; CAP * RECORD],
            bursts: Vec::with_capacity(CAP),
            material,
        })
    }

    pub fn material(&self) -> Arc<Material> {
        Arc::clone(&self.material)
    }

    pub fn sync(
        &mut self,
        gpu: &mut GpuApp,
        rows: &[EffectRow],
        eye: Vector3,
        world: impl Fn(f64, f64, f64) -> Vector3,
        solids: &[hit_flip::Solid],
    ) -> Result<(), String> {
        self.bursts.clear();
        for row in rows {
            let Some(look) = row.look.as_ref() else {
                continue;
            };
            if look.kind != particles::Kind::Hit {
                continue;
            }
            let Some(first) = row.points.first() else {
                continue;
            };
            let placed = world(first[0], first[2], first[1]);
            let origin = [placed.x as f32, placed.y as f32, placed.z as f32];
            let cleared = hit_flip::stop_before_solids(
                origin,
                hit_flip::clear_of_body(
                    origin,
                    [eye.x as f32, eye.y as f32, eye.z as f32],
                    hit_flip::BODY_CLEARANCE,
                ),
                solids,
            );
            let origin = Vector3::new(cleared[0] as f64, cleared[1] as f64, cleared[2] as f64);
            let sheet = u32::from(look.sheet).min(hit_flip::SHEETS - 1);
            let size = if row.radius > 0.05 {
                row.radius as f32
            } else {
                hit_flip::LOOKS[sheet as usize].size
            };
            self.bursts.push(Burst {
                id_hash: hit_flip::hash_id(&row.id),
                origin: [origin.x as f32, origin.y as f32, origin.z as f32],
                sheet,
                age: look.age,
                size,
                distance: eye.distance(origin) as f32,
            });
        }
        self.write(gpu)
    }

    pub fn clear(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
        self.bursts.clear();
        self.write(gpu)
    }

    pub fn warm(&mut self, gpu: &mut GpuApp, eye: Vector3) -> Result<(), String> {
        // One tiny card forces the pipeline before the first real hit.
        self.bursts.clear();
        self.bursts.push(Burst {
            id_hash: 0,
            origin: [eye.x as f32, eye.y as f32 - 40., eye.z as f32],
            sheet: 0,
            age: 0.,
            size: 0.001,
            distance: 40.,
        });
        self.write(gpu)
    }

    pub fn idle(&self) -> bool {
        self.bursts.is_empty()
    }

    pub fn only_warm(&self) -> bool {
        self.bursts.len() == 1 && self.bursts[0].id_hash == 0 && self.bursts[0].size < 0.01
    }

    fn write(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
        hit_flip::retain(&mut self.bursts);
        let count = self.bursts.len();
        for (slot, burst) in self
            .bytes
            .as_chunks_mut::<RECORD>()
            .0
            .iter_mut()
            .zip(&self.bursts)
        {
            for (out, value) in slot
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(hit_flip::pack(*burst))
            {
                out.copy_from_slice(&value.to_le_bytes());
            }
        }
        if count > 0 {
            self.buffer
                .write(gpu.renderer(), 0, &self.bytes[..count * RECORD])
                .map_err(|e| e.to_string())?;
        }
        let node = gpu
            .scene_mut()
            .get_mut(self.batch)
            .map_err(|e| e.to_string())?;
        node.visible = count > 0;
        if let NodeKind::Mesh(mesh) = &mut node.kind {
            Arc::make_mut(&mut mesh.geometry).instance_count = Some(count as u32);
        }
        Ok(())
    }
}

async fn decode_atlas() -> Result<Arc<Texture>, String> {
    let window = web_sys::window().ok_or("missing browser window")?;
    let options = ImageBitmapOptions::new();
    options.set_color_space_conversion(ColorSpaceConversion::None);
    options.set_premultiply_alpha(PremultiplyAlpha::None);
    let blob = Blob::new_with_u8_array_sequence(&Array::of1(&Uint8Array::from(ATLAS)))
        .map_err(|e| format!("{e:?}"))?;
    let promise = window
        .create_image_bitmap_with_blob_and_image_bitmap_options(&blob, &options)
        .map_err(|e| format!("{e:?}"))?;
    let bitmap = JsFuture::from(promise)
        .await
        .map_err(|e| format!("{e:?}"))?
        .dyn_into::<ImageBitmap>()
        .map_err(|e| format!("{e:?}"))?;
    let side = hit_flip::TILE * hit_flip::GRID;
    if bitmap.width() != side
        || bitmap.height() != side * hit_flip::SHEETS
        || hit_flip::FRAMES != hit_flip::GRID * hit_flip::GRID
    {
        return Err("hit atlas has the wrong size".into());
    }
    let mut texture = Texture::from_bitmap(bitmap).map_err(|e| e.to_string())?;
    texture.flip_y = false;
    texture.wrap_s = Wrapping::Clamp;
    texture.wrap_t = Wrapping::Clamp;
    texture.min_filter = Some(Filter::Linear);
    texture.mipmap_filter = Some(Filter::Linear);
    Ok(Arc::new(texture))
}
