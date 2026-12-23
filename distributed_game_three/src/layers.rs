//! Independently filtered layers for batched materials. A complete mip level
//! for every image precedes the next level in the packed byte stream.
use std::fmt;

/// Storage transfer function. Alpha always contains a linear signal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Encoding {
    /// Four independent linear channels, e.g. packed masks and normals.
    Linear,
    /// sRGB pigment in RGB and linear coverage or height in A.
    Srgb,
}

/// An invalid layer count, square size or byte count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidLayers;

impl fmt::Display for InvalidLayers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("inconsistent RGBA texture array dimensions or byte count")
    }
}
impl std::error::Error for InvalidLayers {}

/// Square power-of-two RGBA8 images. Mipmaps stop at one texel per image.
/// The same description validates offline output and drives GPU uploads.
#[derive(Clone, Copy, Debug)]
pub struct Layers {
    side: u32,
    count: u32,
    encoding: Encoding,
}

impl Layers {
    /// Reject dimensions outside the guaranteed WebGPU 2D array limits.
    pub const fn new(side: u32, count: u32, encoding: Encoding) -> Result<Self, InvalidLayers> {
        if !side.is_power_of_two() || side > 8192 || count == 0 || count > 256 {
            return Err(InvalidLayers);
        }
        Ok(Self {
            side,
            count,
            encoding,
        })
    }

    fn sizes(self) -> impl Iterator<Item = u32> {
        (0..=self.side.ilog2()).map(move |level| self.side >> level)
    }

    fn bytes(self, size: u32) -> Result<usize, InvalidLayers> {
        usize::try_from(u64::from(size) * u64::from(size) * u64::from(self.count) * 4)
            .map_err(|_| InvalidLayers)
    }

    /// Validate a complete mip chain, including its final one-pixel layers.
    pub fn validate(self, data: &[u8]) -> Result<(), InvalidLayers> {
        let bytes = self.sizes().try_fold(0usize, |n, side| {
            n.checked_add(self.bytes(side)?).ok_or(InvalidLayers)
        })?;
        if bytes != data.len() {
            return Err(InvalidLayers);
        }
        Ok(())
    }

    /// Bake mipmaps for contiguous base layers on the build host. RGB is
    /// averaged in linear light. No tap is ever taken from a neighbouring image.
    pub fn bake(self, mut pixels: Vec<u8>) -> Result<Vec<u8>, InvalidLayers> {
        if pixels.len() != self.bytes(self.side)? {
            return Err(InvalidLayers);
        }
        let linear = |encoded: u8| {
            let x = f32::from(encoded) / 255.;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        let srgb = |x: f32| {
            let v = if x <= 0.0031308 {
                x * 12.92
            } else {
                1.055 * x.powf(1. / 2.4) - 0.055
            };
            (255. * v).round() as u8
        };
        let mut start = 0;
        for size in self.sizes().skip(1) {
            let end = pixels.len();
            let n = size as usize;
            let row = 2 * n * 4;
            pixels
                .try_reserve_exact(self.bytes(size)?)
                .map_err(|_| InvalidLayers)?;
            for y in 0..n * self.count as usize {
                for x in 0..n {
                    let i = start + 2 * y * row + x * 8;
                    for channel in 0..4 {
                        let taps = [0, 4, row, row + 4].map(|o| pixels[i + o + channel]);
                        pixels.push(if self.encoding == Encoding::Srgb && channel < 3 {
                            srgb(taps.map(linear).iter().sum::<f32>() * 0.25)
                        } else {
                            ((taps.map(u16::from).iter().sum::<u16>() + 2) / 4) as u8
                        });
                    }
                }
            }
            start = end;
        }
        Ok(pixels)
    }
}

#[cfg(target_arch = "wasm32")]
impl Layers {
    /// Upload a validated, complete mip chain to the mounted renderer. One
    /// texture handles every layer. The array dimension keeps filtering
    /// independent even at the lowest mip level.
    pub fn upload(
        self,
        gpu: &crate::gpu::GpuApp,
        pixels: &[u8],
        address: wgpu::AddressMode,
    ) -> Result<three_rs_wasm::texture_gpu::GpuTexture, InvalidLayers> {
        self.validate(pixels)?;
        let renderer = gpu.renderer();
        let device = &renderer.device;
        let limits = device.limits();
        if self.side > limits.max_texture_dimension_2d
            || self.count > limits.max_texture_array_layers
            || !matches!(
                address,
                wgpu::AddressMode::Repeat
                    | wgpu::AddressMode::MirrorRepeat
                    | wgpu::AddressMode::ClampToEdge
            )
        {
            return Err(InvalidLayers);
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Material layers"),
            size: wgpu::Extent3d {
                width: self.side,
                height: self.side,
                depth_or_array_layers: self.count,
            },
            mip_level_count: self.side.ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: match self.encoding {
                Encoding::Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
                Encoding::Linear => wgpu::TextureFormat::Rgba8Unorm,
            },
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let mut start = 0;
        for (mip, size) in self.sizes().enumerate() {
            let end = start + self.bytes(size)?;
            renderer.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: mip as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &pixels[start..end],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size * 4),
                    rows_per_image: Some(size),
                },
                wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: self.count,
                },
            );
            start = end;
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: address,
            address_mode_v: address,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            anisotropy_clamp: 4,
            ..Default::default()
        });
        Ok(three_rs_wasm::texture_gpu::GpuTexture {
            texture,
            view,
            sampler,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mipmaps_respect_color_space_image_boundaries_and_linear_alpha() {
        let mut pixels = [[255; 4], [0; 4], [255; 4], [0; 4]].concat();
        pixels.extend([45; 16]);
        for (encoding, gray) in [(Encoding::Srgb, 188), (Encoding::Linear, 128)] {
            let layers = Layers::new(2, 2, encoding).unwrap();
            let chain = layers.bake(pixels.clone()).unwrap();
            layers.validate(&chain).unwrap();
            assert_eq!(&chain[32..], &[gray, gray, gray, 128, 45, 45, 45, 45]);
            assert!(layers.validate(&chain[1..]).is_err());
            assert!(layers.bake(chain).is_err());
        }
    }

    #[test]
    fn packed_levels_and_rejection_of_incomplete_arrays() {
        let layout = Layers::new(4, 2, Encoding::Linear).unwrap();
        let chain = layout.bake([[23; 64], [99; 64]].concat()).unwrap();
        assert_eq!(&chain[128..144], &[23; 16]);
        assert_eq!(&chain[144..160], &[99; 16]);
        assert_eq!(&chain[160..], &[23, 23, 23, 23, 99, 99, 99, 99]);
        for (n, count) in [(3, 1), (0, 1), (16384, 1), (4, 0), (4, 257)] {
            assert!(Layers::new(n, count, Encoding::Linear).is_err());
        }
        let single = Layers::new(1, 1, Encoding::Linear).unwrap();
        assert_eq!(single.bake(vec![7; 4]), Ok(vec![7; 4]));
    }
}
