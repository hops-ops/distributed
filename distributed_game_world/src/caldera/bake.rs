//! The second pass ports `relief.frag`: two derivative radii and eight
//! ambient-occlusion horizons, with trilinear wrapped height samples.
use super::{core::mix, patch::Mips, sample, BakeError, ConceptPatch, Material, Surface};
use glam::{vec2, vec3, Vec2};
use std::{f32::consts::TAU, thread};

/// The six upstream PBR maps, packed top-down in PNG row order. RGB arrays
/// have three interleaved components; scalar arrays have one per pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Maps {
    pub size: u32,
    /// sRGB RGB8.
    pub base_color: Vec<u8>,
    /// RGB16, OpenGL tangent convention (+Y green), encoded in 0..65535.
    pub normal: Vec<u16>,
    /// Linear normalized 16-bit relief derived from the unquantized field.
    pub height: Vec<u16>,
    pub roughness: Vec<u8>,
    pub metallic: Vec<u8>,
    pub ao: Vec<u8>,
}

/// Binary layout revision for renderer-ready material packs.
pub const GPU_PACK_REVISION: u32 = 1;

/// Three contiguous top-down RGBA8 planes, without headers or row padding.
/// Plane 0 is sRGB pigment with linear height in alpha, plane 1 is the
/// linear OpenGL +Y tangent normal with opaque alpha, and plane 2 carries
/// ambient occlusion, roughness and metalness in RGB with opaque alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuPack {
    pub size: u32,
    pub bytes: Vec<u8>,
}

impl GpuPack {
    pub fn plane(&self, index: usize) -> Option<&[u8]> {
        if index >= 3 {
            return None;
        }
        let bytes = (self.size as usize)
            .checked_mul(self.size as usize)?
            .checked_mul(4)?;
        let start = bytes.checked_mul(index)?;
        self.bytes.get(start..start.checked_add(bytes)?)
    }
}

impl Maps {
    /// Pack the six authoring maps for compact renderer texture uploads.
    /// The two 16-bit maps are explicitly quantized to 8-bit here. The
    /// original full-precision PNG export remains available via write_pngs.
    pub fn gpu_pack(&self) -> Result<GpuPack, BakeError> {
        let n = (self.size as usize)
            .checked_mul(self.size as usize)
            .filter(|n| *n > 0)
            .ok_or(BakeError::InvalidSize)?;
        let total = n.checked_mul(12).ok_or(BakeError::InvalidSize)?;
        if self.base_color.len() != n * 3
            || self.normal.len() != n * 3
            || self.height.len() != n
            || self.ao.len() != n
            || self.roughness.len() != n
            || self.metallic.len() != n
        {
            return Err(BakeError::InvalidSize);
        }
        let quantize = |v: u16| ((u32::from(v) + 128) / 257) as u8;
        let mut bytes = Vec::with_capacity(total);
        for (&[r, g, b], &h) in self.base_color.as_chunks::<3>().0.iter().zip(&self.height) {
            bytes.extend([r, g, b, quantize(h)]);
        }
        for &normal in self.normal.as_chunks::<3>().0 {
            let [r, g, b] = normal.map(quantize);
            bytes.extend([r, g, b, 255]);
        }
        for ((&ao, &roughness), &metallic) in
            self.ao.iter().zip(&self.roughness).zip(&self.metallic)
        {
            bytes.extend([ao, roughness, metallic, 255]);
        }
        Ok(GpuPack {
            size: self.size,
            bytes,
        })
    }
}

fn u8_signal(v: f32) -> u8 {
    (v.clamp(0., 1.) * 255.).round_ties_even() as u8
}
fn u16_signal(v: f32) -> u16 {
    (v.clamp(0., 1.) * 65535.).round_ties_even() as u16
}

// A single pass writes independent rows, so thread count cannot affect values.
// Small previews avoid thread creation entirely.
fn fill<T: Send>(data: &mut [T], width: usize, worker: impl Fn(usize, &mut T) + Sync) {
    let n = data.len();
    // Browser concept generation runs inside an ordinary dedicated worker.
    // The wasm target has no native thread spawning without shared memory.
    let workers = if cfg!(target_arch = "wasm32") {
        1
    } else {
        thread::available_parallelism()
            .map_or(1, usize::from)
            .min(n.div_ceil(width))
    };
    if n < 4096 || workers == 1 {
        for (i, pixel) in data.iter_mut().enumerate() {
            worker(i, pixel);
        }
        return;
    }
    let chunk = n.div_ceil(workers * width) * width;
    thread::scope(|scope| {
        for (base, part) in data.chunks_mut(chunk).enumerate() {
            let worker = &worker;
            scope.spawn(move || {
                for (i, pixel) in part.iter_mut().enumerate() {
                    worker(base * chunk + i, pixel);
                }
            });
        }
    });
}

/// Bake with the original material's relief depth, at any positive square
/// resolution. The upstream full-size material resolution is 2048.
pub fn bake(
    material: Material,
    size: u32,
    patch: Option<&ConceptPatch>,
) -> Result<Maps, BakeError> {
    bake_with_depth(material, size, patch, material.info().depth)
}

/// As `bake`, with an explicit tangent-space relief amplitude.
pub fn bake_with_depth(
    material: Material,
    size: u32,
    patch: Option<&ConceptPatch>,
    depth: f32,
) -> Result<Maps, BakeError> {
    let width = size as usize;
    let n = width
        .checked_mul(width)
        .filter(|n| n.checked_mul(3).is_some() && *n != 0)
        .ok_or(BakeError::InvalidSize)?;
    if !depth.is_finite() || depth < 0. {
        return Err(BakeError::InvalidDepth);
    }
    let pixels = size as f32;
    // First pass uses the original bottom-up OpenGL texture coordinates. It
    // retains full-precision heights for the relief pass and its mipmaps.
    let mut raw = vec![Surface::default(); n];
    fill(&mut raw, width, |i, value| {
        let uv = [
            ((i % width) as f32 + 0.5) / pixels,
            ((i / width) as f32 + 0.5) / pixels,
        ];
        *value = sample(material, uv, patch);
    });
    let mut maps = Maps {
        size,
        base_color: Vec::with_capacity(n * 3),
        normal: Vec::with_capacity(n * 3),
        height: Vec::with_capacity(n),
        roughness: Vec::with_capacity(n),
        metallic: Vec::with_capacity(n),
        ao: Vec::with_capacity(n),
    };
    for surface in raw.chunks_exact(width).rev().flatten() {
        maps.base_color.extend(surface.base_color.map(u8_signal));
        maps.height.push(u16_signal(surface.height));
        maps.roughness.push(u8_signal(surface.roughness));
        maps.metallic.push(u8_signal(surface.metallic));
    }
    let field = Mips::new(width, width, raw.iter().map(|s| s.height).collect(), |v| v);
    drop(raw);
    let directions: [Vec2; 8] = std::array::from_fn(|k| {
        let a = TAU * k as f32 / 8.;
        vec2(a.cos(), a.sin())
    });
    #[derive(Clone, Copy, Default)]
    struct Relief {
        normal: [u16; 3],
        ao: u8,
    }
    let mut relief = vec![Relief::default(); n];
    // This pass writes top-down directly, matching the row reversal of the
    // original PNG writer without changing the normal's OpenGL Y convention.
    fill(&mut relief, width, |i, value| {
        let x = (i % width) as f32 + 0.5;
        let y = (width - 1 - i / width) as f32 + 0.5;
        let st = vec2(x, y) / pixels;
        let dx = Vec2::X / pixels;
        let dy = Vec2::Y / pixels;
        let h = |p| field.sample(p, 0.);
        let center = h(st);
        let d1 = 0.5 * vec2(h(st + dx) - h(st - dx), h(st + dy) - h(st - dy));
        let d2 = 0.25
            * vec2(
                h(st + dx * 2.) - h(st - dx * 2.),
                h(st + dy * 2.) - h(st - dy * 2.),
            );
        let d = -mix(d1, d2, 0.13) * pixels * depth;
        let normal = vec3(d.x, d.y, 1.).normalize() * 0.5 + 0.5;
        let mut occ = 0.;
        for dir in directions {
            let mut horizon = 0f32;
            for j in 0..6 {
                let f = (1u32 << j) as f32 * 2.;
                let lod = (j as f32 - 0.8).max(0.);
                let y = field.sample(st + dir * f / pixels, lod);
                horizon = horizon.max((y - center) * pixels * depth / f);
            }
            occ += horizon / (1. + horizon * horizon).sqrt();
        }
        *value = Relief {
            normal: normal.to_array().map(u16_signal),
            ao: u8_signal(1. - occ / 8.),
        };
    });
    for value in relief {
        maps.normal.extend(value.normal);
        maps.ao.push(value.ao);
    }
    Ok(maps)
}

#[cfg(feature = "bake")]
impl Maps {
    /// Write all six maps with their original names and bit depths.
    pub fn write_pngs(
        &self,
        folder: impl AsRef<std::path::Path>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use image::{ImageBuffer, Luma, Rgb};
        let folder = folder.as_ref();
        std::fs::create_dir_all(folder)?;
        let invalid = || {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid packed map dimensions",
            )
        };
        ImageBuffer::<Rgb<u8>, _>::from_raw(self.size, self.size, self.base_color.as_slice())
            .ok_or_else(invalid)?
            .save(folder.join("BaseColor.png"))?;
        ImageBuffer::<Rgb<u16>, _>::from_raw(self.size, self.size, self.normal.as_slice())
            .ok_or_else(invalid)?
            .save(folder.join("Normal.png"))?;
        ImageBuffer::<Luma<u16>, _>::from_raw(self.size, self.size, self.height.as_slice())
            .ok_or_else(invalid)?
            .save(folder.join("Height.png"))?;
        for (name, values) in [
            ("Roughness", &self.roughness),
            ("Metallic", &self.metallic),
            ("AO", &self.ao),
        ] {
            ImageBuffer::<Luma<u8>, _>::from_raw(self.size, self.size, values.as_slice())
                .ok_or_else(invalid)?
                .save(folder.join(format!("{name}.png")))?;
        }
        Ok(())
    }
}
