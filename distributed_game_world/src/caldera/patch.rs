//! The photographed patch is sampled as normalized RGB bytes, as in the
//! original OpenGL texture. Mips and opposed crossfades are periodic.
use super::{core::mix, BakeError};
use glam::{vec2, vec3, Vec2, Vec3};
use std::f32::consts::TAU;
use std::ops::{Add, Mul};

/// Top-left crop in the supplied image's pixel coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl From<[u32; 4]> for Crop {
    fn from([x, y, width, height]: [u32; 4]) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

#[derive(Clone, Debug)]
struct Level<T> {
    width: usize,
    height: usize,
    pixels: Vec<T>,
}

impl<T> Level<T>
where
    T: Copy + Add<Output = T> + Mul<f32, Output = T>,
{
    fn sample(&self, uv: Vec2) -> T {
        let q = uv.fract_gl() * vec2(self.width as f32, self.height as f32) - 0.5;
        let i = q.floor();
        let f = q.fract_gl();
        let (x, y) = (i.x as isize, i.y as isize);
        let pixel = |x: isize, y: isize| {
            self.pixels[y.rem_euclid(self.height as isize) as usize * self.width
                + x.rem_euclid(self.width as isize) as usize]
        };
        mix(
            mix(pixel(x, y), pixel(x + 1, y), f.x),
            mix(pixel(x, y + 1), pixel(x + 1, y + 1), f.x),
            f.y,
        )
    }
}

#[derive(Clone, Debug)]
pub(super) struct Mips<T> {
    levels: Vec<Level<T>>,
}

impl<T> Mips<T>
where
    T: Copy + Add<Output = T> + Mul<f32, Output = T>,
{
    pub fn new(width: usize, height: usize, pixels: Vec<T>, quantize: impl Fn(T) -> T) -> Self {
        let mut levels = vec![Level {
            width,
            height,
            pixels,
        }];
        loop {
            let old = levels.last().unwrap();
            if old.width == 1 && old.height == 1 {
                break;
            }
            let (width, height) = ((old.width / 2).max(1), (old.height / 2).max(1));
            let mut pixels = Vec::with_capacity(width * height);
            for y in 0..height {
                for x in 0..width {
                    let uv = vec2(
                        (x as f32 + 0.5) / width as f32,
                        (y as f32 + 0.5) / height as f32,
                    );
                    pixels.push(quantize(old.sample(uv)));
                }
            }
            levels.push(Level {
                width,
                height,
                pixels,
            });
        }
        Self { levels }
    }

    pub fn sample(&self, uv: Vec2, lod: f32) -> T {
        let lod = lod.clamp(0., (self.levels.len() - 1) as f32);
        let a = lod.floor() as usize;
        let b = (a + 1).min(self.levels.len() - 1);
        let t = lod - a as f32;
        if t == 0. {
            self.levels[a].sample(uv)
        } else {
            mix(self.levels[a].sample(uv), self.levels[b].sample(uv), t)
        }
    }
}

/// Arbitrary RGB photographic crop with a trilinear mip chain, sampled as
/// normalized sRGB bytes exactly as the upstream untyped RGB texture.
#[derive(Clone, Debug)]
pub struct ConceptPatch {
    crop: Crop,
    mips: Mips<Vec3>,
}

impl ConceptPatch {
    /// `rgb` is tightly packed, top-down RGB8. Cropping happens before mip
    /// generation and the internal data is flipped into OpenGL's v-up order.
    pub fn from_rgb8(
        width: u32,
        height: u32,
        rgb: &[u8],
        crop: Option<Crop>,
    ) -> Result<Self, BakeError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(3));
        if width == 0 || height == 0 || expected != Some(rgb.len()) {
            return Err(BakeError::InvalidImage);
        }
        let crop = crop.unwrap_or(Crop {
            x: 0,
            y: 0,
            width,
            height,
        });
        if crop.width == 0
            || crop.height == 0
            || crop.x.checked_add(crop.width).is_none_or(|x| x > width)
            || crop.y.checked_add(crop.height).is_none_or(|y| y > height)
        {
            return Err(BakeError::InvalidCrop);
        }
        let mut pixels = Vec::with_capacity(crop.width as usize * crop.height as usize);
        for y in (crop.y..crop.y + crop.height).rev() {
            for x in crop.x..crop.x + crop.width {
                let i = (y as usize * width as usize + x as usize) * 3;
                pixels.push(
                    vec3(
                        f32::from(rgb[i]),
                        f32::from(rgb[i + 1]),
                        f32::from(rgb[i + 2]),
                    ) / 255.,
                );
            }
        }
        // RGB8 mip levels remain normalized bytes on the GPU. Quantize each
        // downsampled level before feeding it to the next mip.
        let mips = Mips::new(crop.width as usize, crop.height as usize, pixels, |v| {
            (v * 255.).round() / 255.
        });
        Ok(Self { crop, mips })
    }

    pub fn crop(&self) -> Crop {
        self.crop
    }

    fn response(&self, v: Vec2) -> Vec3 {
        let real = self.mips.sample(v, 0.);
        let ground = self.mips.sample(v, 3.55);
        ((real - ground) / (0.09 + ground)).clamp(Vec3::splat(-0.38), Vec3::splat(0.38))
    }

    pub(super) fn focus(&self, p: Vec2) -> Vec3 {
        let v = p.fract_gl();
        let w = 0.5 - 0.5 * vec2((TAU * v.x).cos(), (TAU * v.y).cos());
        mix(
            mix(
                self.response(v + 0.5),
                self.response(v + vec2(0., 0.5)),
                w.x,
            ),
            mix(self.response(v + vec2(0.5, 0.)), self.response(v), w.x),
            w.y,
        )
    }

    /// Expose the opposed-layout patch signal for conditioning previews.
    /// Values are bounded to ±0.38 per channel and wrap on the unit square.
    pub fn response_at(&self, uv: [f32; 2]) -> [f32; 3] {
        self.focus(Vec2::from_array(uv)).to_array()
    }
}
