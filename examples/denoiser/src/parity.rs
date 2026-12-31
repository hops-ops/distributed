//! Run the Rust denoisers on caller-supplied CPU buffers for the TypeScript parity check.

use distributed_game_denoiser::{
    FrameCamera, FrameGuides, ReflectionDenoiser, ReflectionInputs, ReflectionOptions,
    ShadowDenoiser, ShadowInputs, ShadowOptions, Size,
};

/// Denoise one shadow frame sequence and return the last `Rgba16Float` texels as f32 RGBA.
pub async fn shadow_frames(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    frames: &[ShadowFrame],
    camera: FrameCamera,
) -> Result<Vec<f32>, String> {
    let mut den = ShadowDenoiser::new(
        device.clone(),
        queue.clone(),
        ShadowOptions {
            timestamps: false,
            ..ShadowOptions::default()
        },
    );
    den.configure(Size { width, height })
        .map_err(|e| e.to_string())?;
    let mut last = Vec::new();
    for frame in frames {
        let visibility = upload_r32(device, queue, width, height, &frame.visibility);
        let depth = upload_r32(device, queue, width, height, &frame.depth);
        let normal = upload_rgba16(device, queue, width, height, &frame.normal);
        let motion = upload_rg16(device, queue, width, height, &frame.motion);
        den.dispatch(
            ShadowInputs {
                visibility: &visibility,
            },
            FrameGuides {
                depth: &depth,
                normal: &normal,
                motion: &motion,
                roughness: None,
            },
            camera,
        )
        .map_err(|e| e.to_string())?;
        last = read_rgba16(device, queue, den.output().unwrap(), width, height).await?;
    }
    Ok(last)
}

/// One shadow parity frame.
#[derive(Clone)]
pub struct ShadowFrame {
    /// Visibility.
    pub visibility: Vec<f32>,
    /// Depth.
    pub depth: Vec<f32>,
    /// Normals xyz.
    pub normal: Vec<f32>,
    /// Motion xy.
    pub motion: Vec<f32>,
}

/// Denoise reflection frames and return the last radiance as f32 RGBA.
pub async fn reflection_frames(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    frames: &[ReflectionFrame],
    camera: FrameCamera,
) -> Result<Vec<f32>, String> {
    let mut den = ReflectionDenoiser::new(
        device.clone(),
        queue.clone(),
        ReflectionOptions {
            timestamps: false,
            ..ReflectionOptions::default()
        },
    );
    den.configure(Size { width, height })
        .map_err(|e| e.to_string())?;
    let mut last = Vec::new();
    for frame in frames {
        let radiance = upload_rgba16(device, queue, width, height, &frame.radiance);
        let hit = upload_r32(device, queue, width, height, &frame.hit);
        let depth = upload_r32(device, queue, width, height, &frame.depth);
        let normal = upload_rgba16(device, queue, width, height, &frame.normal);
        let motion = upload_rg16(device, queue, width, height, &frame.motion);
        let rough = upload_r32(device, queue, width, height, &frame.rough);
        den.dispatch(
            ReflectionInputs {
                radiance: &radiance,
                hit_distance: &hit,
            },
            FrameGuides {
                depth: &depth,
                normal: &normal,
                motion: &motion,
                roughness: Some(&rough),
            },
            camera,
        )
        .map_err(|e| e.to_string())?;
        last = read_rgba16(device, queue, den.output().unwrap(), width, height).await?;
    }
    Ok(last)
}

/// One reflection parity frame.
#[derive(Clone)]
pub struct ReflectionFrame {
    /// Radiance rgba.
    pub radiance: Vec<f32>,
    /// Hit distance.
    pub hit: Vec<f32>,
    /// Depth.
    pub depth: Vec<f32>,
    /// Normals xyz.
    pub normal: Vec<f32>,
    /// Motion xy.
    pub motion: Vec<f32>,
    /// Roughness.
    pub rough: Vec<f32>,
}

fn upload_r32(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    data: &[f32],
) -> wgpu::Texture {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("parity r32"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        copy_dst(&tex),
        bytemuck::cast_slice(data),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    tex
}

fn upload_rg16(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    data: &[f32],
) -> wgpu::Texture {
    let mut half = Vec::with_capacity(data.len());
    for v in data {
        half.push(half::f16::from_f32(*v).to_bits());
    }
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("parity rg16"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rg16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        copy_dst(&tex),
        bytemuck::cast_slice(&half),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    tex
}

fn upload_rgba16(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    data: &[f32],
) -> wgpu::Texture {
    let mut half = Vec::with_capacity(data.len());
    for v in data {
        half.push(half::f16::from_f32(*v).to_bits());
    }
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("parity rgba16"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        copy_dst(&tex),
        bytemuck::cast_slice(&half),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 8),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    tex
}

async fn read_rgba16(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Result<Vec<f32>, String> {
    let bytes_per_row = (width * 8).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("parity read"),
        size: u64::from(bytes_per_row * height),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("parity read"),
    });
    encoder.copy_texture_to_buffer(
        copy_dst(texture),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = device.poll(wgpu::PollType::Wait);
        rx.recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_arch = "wasm32")]
    {
        loop {
            let _ = device.poll(wgpu::PollType::Poll);
            match rx.try_recv() {
                Ok(result) => {
                    result.map_err(|e| e.to_string())?;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    crate::gpu::yield_to_browser().await;
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }
    let mapped = slice.get_mapped_range();
    let mut out = vec![0.0f32; (width * height * 4) as usize];
    for y in 0..height {
        let row = &mapped[(y * bytes_per_row) as usize..];
        for x in 0..width {
            for c in 0..4 {
                let i = ((x * 4 + c) * 2) as usize;
                let bits = u16::from_le_bytes([row[i], row[i + 1]]);
                out[((y * width + x) * 4 + c) as usize] = half::f16::from_bits(bits).to_f32();
            }
        }
    }
    drop(mapped);
    buffer.unmap();
    Ok(out)
}

fn copy_dst(texture: &wgpu::Texture) -> wgpu::TexelCopyTextureInfo<'_> {
    wgpu::TexelCopyTextureInfo {
        texture,
        mip_level: 0,
        origin: wgpu::Origin3d::ZERO,
        aspect: wgpu::TextureAspect::All,
    }
}
