//! Resident Synth-6K PBR maps for terrain and breakable masonry.
//!
//! All maps live in one 16-layer array so the soil program stays inside the
//! default 16 sampled-texture fragment limit. Layer order:
//! 0-5 terrain albedo, 6-11 terrain normal, 12 wall albedo, 13 wall normal,
//! 14 floor albedo, 15 floor normal. The atlas is linear; the shader decodes
//! albedo from sRGB.

use super::*;
use crate::synth6k_pack::{
    self, Header, FORMAT_ASTC, FORMAT_BC7, FORMAT_RGBA8, LEVELS, TERRAIN_LAYERS,
};
use distributed_game_three::three_rs_wasm::texture_gpu::GpuTexture;
use distributed_game_three::wgpu;

pub(super) const SIDE: u32 = 512;
pub(super) const ATLAS_LAYERS: u32 = 16;

pub(super) struct Maps {
    pub atlas: GpuTexture,
    pub format: u32,
    pub enabled: bool,
    pub uploaded: bool,
    pub bytes: usize,
}

fn preferred_format(_gpu: &GpuApp) -> u32 {
    // three-rs samples the atlas through a filterabled float view. RGBA8 keeps
    // the placeholder defined on adapters whose compressed formats need a
    // matching baker readback path. The browser still records whether the
    // helper device can emit BC7 or ASTC.
    FORMAT_RGBA8
}

fn wgpu_format(format: u32) -> wgpu::TextureFormat {
    match format {
        FORMAT_BC7 => wgpu::TextureFormat::Bc7RgbaUnorm,
        FORMAT_ASTC => wgpu::TextureFormat::Astc {
            block: wgpu::AstcBlock::B4x4,
            channel: wgpu::AstcChannel::Unorm,
        },
        _ => wgpu::TextureFormat::Rgba8Unorm,
    }
}

fn sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("synth6k"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::FilterMode::Linear,
        // Ground is nearly always seen at a low angle.
        anisotropy_clamp: 8,
        ..Default::default()
    })
}

fn create_atlas(gpu: &GpuApp, format: u32) -> GpuTexture {
    let device = &gpu.renderer().device;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("s6k-atlas"),
        size: wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: ATLAS_LAYERS,
        },
        mip_level_count: LEVELS,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu_format(format),
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    // Until a complete pack is uploaded, both shaders skip the atlas.
    GpuTexture {
        texture,
        view,
        sampler: sampler(device),
    }
}

fn write_maps(gpu: &GpuApp, target: &GpuTexture, format: u32, mut bytes: &[u8]) {
    for level in 0..LEVELS {
        let side = SIDE >> level;
        // A row of 4×4 blocks takes as many bytes as a row of RGBA8.
        let rows = if format == FORMAT_RGBA8 {
            side
        } else {
            side / 4
        };
        let (maps, smaller) = bytes.split_at((side * 4 * rows * ATLAS_LAYERS) as usize);
        gpu.renderer().queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            maps,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side * 4),
                rows_per_image: Some(rows),
            },
            wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: ATLAS_LAYERS,
            },
        );
        bytes = smaller;
    }
}

impl Maps {
    pub fn new(gpu: &GpuApp) -> Self {
        let format = preferred_format(gpu);
        Self {
            atlas: create_atlas(gpu, format),
            format,
            enabled: false,
            uploaded: false,
            bytes: 0,
        }
    }

    pub fn format_name(&self) -> &'static str {
        synth6k_pack::format_name(self.format)
    }

    pub fn apply(&mut self, gpu: &GpuApp, data: &[u8]) -> Result<(), String> {
        let header = synth6k_pack::parse(data).map_err(str::to_string)?;
        if header.side != SIDE {
            return Err("Synth-6K maps must be 512²".into());
        }
        if header.format != self.format {
            return Err(format!(
                "Synth-6K format {} does not match device {}",
                synth6k_pack::format_name(header.format),
                self.format_name()
            ));
        }
        // parse validated the full, tightly packed layer sequence.
        write_maps(
            gpu,
            &self.atlas,
            self.format,
            &data[synth6k_pack::HEADER_BYTES..],
        );
        self.uploaded = true;
        self.enabled = header.flags & 1 != 0;
        self.bytes = data.len();
        Ok(())
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on && self.uploaded;
    }

    pub fn stamp(&self, material: &mut Material) {
        material.properties_mut().vertex_uniforms[0][0] = if self.enabled { 1. } else { 0. };
        material.properties_mut().vertex_uniforms[0][1] = SIDE as f32;
    }
}

pub(super) fn stats_json(maps: &Maps) -> String {
    format!(
        "{{\"format\":\"{}\",\"side\":{},\"enabled\":{},\"uploaded\":{},\"bytes\":{},\"vram\":{}}}",
        maps.format_name(),
        SIDE,
        maps.enabled,
        maps.uploaded,
        maps.bytes,
        resident_vram(maps)
    )
}

fn resident_vram(maps: &Maps) -> usize {
    let header = Header {
        side: SIDE,
        format: maps.format,
        terrain_layers: TERRAIN_LAYERS,
        flags: 0,
    };
    header.payload_bytes().unwrap_or(0)
}
