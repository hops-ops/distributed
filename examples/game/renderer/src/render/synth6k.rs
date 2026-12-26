//! Resident Synth-6K PBR maps for terrain and breakable masonry.
//!
//! All maps live in one 16-layer array so the soil program stays inside the
//! default 16 sampled-texture fragment limit. Layer order:
//! 0-5 terrain albedo, 6-11 terrain normal, 12 wall albedo, 13 wall normal,
//! 14 floor albedo, 15 floor normal. The atlas is linear; the shader decodes
//! albedo from sRGB.

use super::*;
use crate::synth6k_pack::{self, Header, FORMAT_ASTC, FORMAT_BC7, FORMAT_RGBA8, TERRAIN_LAYERS};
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
        mipmap_filter: wgpu::FilterMode::Nearest,
        anisotropy_clamp: 1,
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
        mip_level_count: 1,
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
    let gpu_tex = GpuTexture {
        texture,
        view,
        sampler: sampler(device),
    };
    if format == FORMAT_RGBA8 {
        let blank = vec![128u8; (SIDE * SIDE * 4) as usize];
        for layer in 0..ATLAS_LAYERS {
            write_map(gpu, &gpu_tex, format, layer, &blank);
        }
    }
    gpu_tex
}

fn write_map(gpu: &GpuApp, target: &GpuTexture, format: u32, layer: u32, bytes: &[u8]) {
    let (bpr, rows) = if format == FORMAT_RGBA8 {
        (SIDE * 4, SIDE)
    } else {
        ((SIDE / 4) * 16, SIDE / 4)
    };
    gpu.renderer().queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &target.texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(bpr),
            rows_per_image: Some(rows),
        },
        wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        },
    );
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
        let map = header.map_bytes().map_err(str::to_string)?;
        let mut offset = synth6k_pack::HEADER_BYTES;
        for layer in 0..ATLAS_LAYERS {
            let start = offset;
            offset += map;
            write_map(gpu, &self.atlas, self.format, layer, &data[start..offset]);
        }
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
