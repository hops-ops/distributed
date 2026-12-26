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

#[cfg(any(target_arch = "wasm32", test))]
#[derive(Clone, Copy)]
struct ArrayTarget {
    size: [u32; 2],
    count: u32,
    encoding: Option<Encoding>,
    mip_levels: u32,
    samples: u32,
    is_2d: bool,
    copy_dst: bool,
}

#[cfg(any(target_arch = "wasm32", test))]
impl Layers {
    fn capacity(self, reserved: u32, device_limit: u32) -> Result<u32, InvalidLayers> {
        let count = self.count.checked_add(reserved).ok_or(InvalidLayers)?;
        if count > device_limit.min(256) {
            return Err(InvalidLayers);
        }
        Ok(count)
    }

    /// Perform all fallible checks before issuing any writes.
    fn validate_target(
        self,
        target: ArrayTarget,
        first: u32,
        pixels: &[u8],
    ) -> Result<(), InvalidLayers> {
        self.validate(pixels)?;
        if target.size != [self.side; 2]
            || target.encoding != Some(self.encoding)
            || target.mip_levels != self.side.ilog2() + 1
            || target.samples != 1
            || !target.is_2d
            || !target.copy_dst
            || first
                .checked_add(self.count)
                .is_none_or(|end| end > target.count)
        {
            return Err(InvalidLayers);
        }
        Ok(())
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
        self.upload_reserved(gpu, pixels, address, 0)
    }

    /// As with [`Self::upload`], initialize a complete chain of the supplied
    /// layers, leaving extra capacity at the tail for later replacements.
    pub fn upload_reserved(
        self,
        gpu: &crate::gpu::GpuApp,
        pixels: &[u8],
        address: wgpu::AddressMode,
        reserved: u32,
    ) -> Result<three_rs_wasm::texture_gpu::GpuTexture, InvalidLayers> {
        self.validate(pixels)?;
        let renderer = gpu.renderer();
        let device = &renderer.device;
        let limits = device.limits();
        let count = self.capacity(reserved, limits.max_texture_array_layers)?;
        if self.side > limits.max_texture_dimension_2d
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
                depth_or_array_layers: count,
            },
            mip_level_count: self.side.ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format(),
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        self.write_mips(&renderer.queue, &texture, 0, pixels);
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

    /// Replace precisely this layout's layers, starting at `first`, in
    /// every mip level of an existing compatible texture on this renderer.
    pub fn replace(
        self,
        gpu: &crate::gpu::GpuApp,
        texture: &wgpu::Texture,
        first: u32,
        pixels: &[u8],
    ) -> Result<(), InvalidLayers> {
        let target = ArrayTarget {
            size: [texture.width(), texture.height()],
            count: texture.depth_or_array_layers(),
            encoding: match texture.format() {
                wgpu::TextureFormat::Rgba8Unorm => Some(Encoding::Linear),
                wgpu::TextureFormat::Rgba8UnormSrgb => Some(Encoding::Srgb),
                _ => None,
            },
            mip_levels: texture.mip_level_count(),
            samples: texture.sample_count(),
            is_2d: texture.dimension() == wgpu::TextureDimension::D2,
            copy_dst: texture.usage().contains(wgpu::TextureUsages::COPY_DST),
        };
        self.validate_target(target, first, pixels)?;
        self.write_mips(&gpu.renderer().queue, texture, first, pixels);
        Ok(())
    }

    fn format(self) -> wgpu::TextureFormat {
        match self.encoding {
            Encoding::Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
            Encoding::Linear => wgpu::TextureFormat::Rgba8Unorm,
        }
    }

    /// Called only with a complete, validated mip chain and layer range.
    /// Validation has checked each size and the total, so no fallible
    /// arithmetic or slice bounds remain after the first queue write.
    fn write_mips(self, queue: &wgpu::Queue, texture: &wgpu::Texture, first: u32, pixels: &[u8]) {
        let mut start = 0;
        for (mip, size) in self.sizes().enumerate() {
            let end = start + self.bytes(size).expect("validated mip byte count");
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: mip as u32,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: first,
                    },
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

    #[test]
    fn reserved_capacity_is_checked_before_texture_allocation() {
        let layers = Layers::new(4, 2, Encoding::Linear).unwrap();
        assert_eq!(layers.capacity(0, 256), Ok(2));
        assert_eq!(layers.capacity(5, 16), Ok(7));
        assert_eq!(layers.capacity(254, 512), Ok(256));
        assert_eq!(layers.capacity(255, 512), Err(InvalidLayers));
        assert_eq!(layers.capacity(15, 16), Err(InvalidLayers));
        assert_eq!(layers.capacity(0, 1), Err(InvalidLayers));
        assert_eq!(layers.capacity(u32::MAX, u32::MAX), Err(InvalidLayers));
    }

    #[test]
    fn replacement_preflights_every_dimension_and_the_complete_layer_range() {
        let layers = Layers::new(4, 2, Encoding::Srgb).unwrap();
        let pixels = layers.bake(vec![128; 128]).unwrap();
        let target = ArrayTarget {
            size: [4, 4],
            count: 5,
            encoding: Some(Encoding::Srgb),
            mip_levels: 3,
            samples: 1,
            is_2d: true,
            copy_dst: true,
        };

        for first in 0..=3 {
            assert_eq!(layers.validate_target(target, first, &pixels), Ok(()));
        }
        assert_eq!(
            layers.validate_target(target, 4, &pixels),
            Err(InvalidLayers)
        );
        assert_eq!(
            layers.validate_target(
                ArrayTarget {
                    count: u32::MAX,
                    ..target
                },
                u32::MAX,
                &pixels
            ),
            Err(InvalidLayers)
        );
        for invalid in [
            ArrayTarget {
                size: [4, 8],
                ..target
            },
            ArrayTarget {
                size: [2, 4],
                ..target
            },
            ArrayTarget { count: 1, ..target },
            ArrayTarget {
                encoding: Some(Encoding::Linear),
                ..target
            },
            ArrayTarget {
                encoding: None,
                ..target
            },
            ArrayTarget {
                mip_levels: 2,
                ..target
            },
            ArrayTarget {
                mip_levels: 4,
                ..target
            },
            ArrayTarget {
                samples: 4,
                ..target
            },
            ArrayTarget {
                is_2d: false,
                ..target
            },
            ArrayTarget {
                copy_dst: false,
                ..target
            },
        ] {
            assert_eq!(
                layers.validate_target(invalid, 0, &pixels),
                Err(InvalidLayers)
            );
        }
        assert_eq!(
            layers.validate_target(target, 0, &pixels[..pixels.len() - 1]),
            Err(InvalidLayers)
        );
        let mut trailing = pixels;
        trailing.push(128);
        assert_eq!(
            layers.validate_target(target, 0, &trailing),
            Err(InvalidLayers)
        );
    }
}
