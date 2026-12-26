//! Regional material authoring from a scene reference. The bounded survey
//! chooses real square microstructure samples and a role-specific pigment
//! for the existing Caldera equations, without tiling an entire photograph.
use super::{bake, core, BakeError, ConceptPatch, Crop, Maps, Material};

const SAMPLES: u32 = 9;
const MAX_PATCH: u32 = 64;

/// Local RGB pigments and the corresponding crops in source pixel coordinates.
/// The same five samples can drive a complete regional library of materials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionPalette {
    pub stone: [u8; 3],
    pub earth: [u8; 3],
    pub timber: [u8; 3],
    pub canopy: [u8; 3],
    pub accent: [u8; 3],
    pub stone_crop: Crop,
    pub earth_crop: Crop,
    pub timber_crop: Crop,
    pub canopy_crop: Crop,
    pub accent_crop: Crop,
}

#[derive(Clone, Copy)]
enum Role {
    Stone,
    Earth,
    Timber,
    Canopy,
    Accent,
}

impl RegionPalette {
    fn sample(&self, role: Role) -> ([u8; 3], Crop) {
        match role {
            Role::Stone => (self.stone, self.stone_crop),
            Role::Earth => (self.earth, self.earth_crop),
            Role::Timber => (self.timber, self.timber_crop),
            Role::Canopy => (self.canopy, self.canopy_crop),
            Role::Accent => (self.accent, self.accent_crop),
        }
    }
}

type Rgb = [f32; 3];
fn luma([r, g, b]: Rgb) -> f32 {
    0.30 * r + 0.59 * g + 0.11 * b
}

fn distance(a: Rgb, b: Rgb) -> f32 {
    ((a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()) / 3.
}

fn color_bytes(color: Rgb) -> [u8; 3] {
    color.map(|c| (255. * c.clamp(0., 1.)).round() as u8)
}

struct Raster<'a> {
    width: u32,
    height: u32,
    bytes: &'a [u8],
}
impl<'a> Raster<'a> {
    fn new(width: u32, height: u32, bytes: &'a [u8]) -> Result<Self, BakeError> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(3));
        if width == 0 || height == 0 || len != Some(bytes.len()) {
            return Err(BakeError::InvalidImage);
        }
        Ok(Self {
            width,
            height,
            bytes,
        })
    }
    fn pixel(&self, x: u32, y: u32) -> Rgb {
        let i = 3 * (y as usize * self.width as usize + x as usize);
        std::array::from_fn(|c| self.bytes[i + c] as f32 / 255.)
    }
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    crop: Crop,
    pigment: Rgb,
    y: f32,
    grain: f32,
    vertical: f32,
    coherence: f32,
    outliers: f32,
    clipping: f32,
    sky: f32,
}

/// Robust local pigment mode with an overlapping coarse histogram. Adjacent
/// colors are pooled into the winning bin so its boundary cannot turn one
/// stone or leaf into two unrelated pigments. Pixels at extreme exposure
/// still contribute when the photograph is monochrome or uniformly bright.
fn pigment(pixels: &[Rgb]) -> Rgb {
    let mut bins = [(0_u16, [0.; 3]); 512];
    let mut all = [0.; 3];
    for &p in pixels {
        for c in 0..3 {
            all[c] += p[c];
        }
        if luma(p) < 0.025 || luma(p) > 0.975 {
            continue;
        }
        let [r, g, b] = p.map(|c| (c * 7.99) as usize);
        let bin = &mut bins[r * 64 + g * 8 + b];
        bin.0 += 1;
        for c in 0..3 {
            bin.1[c] += p[c];
        }
    }
    let (n, sum) = bins.iter().max_by_key(|bin| bin.0).copied().unwrap();
    if n == 0 {
        return all.map(|c| c / pixels.len() as f32);
    }
    let key = sum.map(|c| c / f32::from(n));
    let mut near = [0.; 3];
    let mut count = 0.0_f32;
    for &p in pixels {
        if distance(p, key) < 0.105 && (0.025..=0.975).contains(&luma(p)) {
            for c in 0..3 {
                near[c] += p[c];
            }
            count += 1.;
        }
    }
    near.map(|c| c / count.max(1.))
}

fn survey(raster: &Raster<'_>, crop: Crop) -> Sample {
    let mut values = [[0.; 3]; (SAMPLES * SAMPLES) as usize];
    let mut dx = 0.;
    let mut dy = 0.;
    let mut clipped = 0.;
    let step = (crop.width / 18).clamp(1, 4);
    for iy in 0..SAMPLES {
        let y = crop.y + ((2 * iy + 1) * crop.height / (2 * SAMPLES)).min(crop.height - 1);
        for ix in 0..SAMPLES {
            let x = crop.x + ((2 * ix + 1) * crop.width / (2 * SAMPLES)).min(crop.width - 1);
            let p = raster.pixel(x, y);
            values[(iy * SAMPLES + ix) as usize] = p;
            dx += distance(
                p,
                raster.pixel(x.saturating_add(step).min(crop.x + crop.width - 1), y),
            );
            dy += distance(
                p,
                raster.pixel(x, y.saturating_add(step).min(crop.y + crop.height - 1)),
            );
            // A saturated petal can clip a single color channel, so only
            // heavily over-/underexposed pixels incur the full penalty.
            let light = luma(p);
            if !(0.025..=0.975).contains(&light) {
                clipped += 1.;
            } else if p.iter().any(|&v| !(0.012..=0.988).contains(&v)) {
                clipped += 0.25;
            }
        }
    }
    let pigment = pigment(&values);
    let n = values.len() as f32;
    let coherence = values
        .iter()
        .filter(|&&p| distance(p, pigment) < 0.13)
        .count() as f32
        / n;
    let outliers = values
        .iter()
        .filter(|&&p| distance(p, pigment) > 0.18)
        .count() as f32
        / n;
    let grain = ((dx + dy) / (2. * n) * 12.).clamp(0., 1.);
    let vertical = ((dx - dy) / n * 12.).clamp(0., 1.);
    let y = (crop.y as f32 + 0.5 * crop.height as f32) / raster.height as f32;
    let [r, g, b] = pigment;
    let blue = (b - 0.45 * r - 0.55 * g).max(0.);
    // A smooth, bright blue or pale patch in the upper image is usually
    // sky. Textured blue stone or a painted door can still be a candidate.
    let pale = ((luma(pigment) - 0.54) / 0.33).clamp(0., 1.);
    let air = (blue * 3.5 + pale * 0.50).clamp(0., 1.);
    let sky = (1. - y).powi(2) * (0.20 + 0.80 * air) * (1. - grain).powi(2);
    Sample {
        crop,
        pigment,
        y,
        grain,
        vertical,
        coherence,
        outliers,
        clipping: clipped / n,
        sky,
    }
}

fn overlap(a: Crop, b: Crop) -> f32 {
    let width = (a.x + a.width)
        .min(b.x + b.width)
        .saturating_sub(a.x.max(b.x));
    let height = (a.y + a.height)
        .min(b.y + b.height)
        .saturating_sub(a.y.max(b.y));
    (width * height) as f32 / (a.width * a.height).min(b.width * b.height) as f32
}

fn merit(sample: Sample, role: Role, chosen: &[Sample]) -> f32 {
    let [r, g, b] = sample.pigment;
    let sat = r.max(g).max(b) - r.min(g).min(b);
    let light = luma(sample.pigment);
    let warmth = (r - b).max(0.);
    let green = (g - 0.65 * r - 0.35 * b).max(0.);
    let blue = (b - 0.60 * r - 0.40 * g).max(0.);
    let middle = 1. - (light - 0.48).abs();
    let upper_middle = 1. - (sample.y - 0.38).abs();
    let quality = 0.47 * sample.grain + 0.63 * sample.coherence
        - 1.15 * sample.outliers
        - 1.35 * sample.clipping
        - 2.15 * sample.sky;
    let role_score = match role {
        Role::Stone => {
            1.30 * (1. - sat) + 0.55 * middle + 0.18 * sample.y - 1.15 * green - 0.42 * blue
        }
        Role::Earth => {
            1.58 * sample.y + 0.82 * warmth.min(0.32) + 0.91 * (g - b).max(0.) + 0.37 * middle
                - 1.2 * green
                - 0.85 * blue
                - 1.4 * (b - g).max(0.)
                - 0.8 * (r - g - 0.18).max(0.)
                + 0.18 * sample.grain
        }
        Role::Timber => {
            1.50 * warmth + 0.82 * sample.vertical + 0.46 * upper_middle + 0.35 * (1. - light)
                - 0.90 * green
                - 0.65 * blue
        }
        Role::Canopy => {
            4.15 * green + 0.45 * upper_middle + 0.25 * sat + 0.40 * sample.grain - 0.8 * blue
        }
        Role::Accent => 2.25 * sat + 0.54 * middle + 0.16 * sample.grain,
    };
    let diversity = chosen
        .iter()
        .map(|old| {
            let similarity = (1. - distance(sample.pigment, old.pigment) / 0.22).clamp(0., 1.);
            0.65 * overlap(sample.crop, old.crop)
                + if matches!(role, Role::Accent) {
                    0.75
                } else {
                    0.30
                } * similarity
        })
        .fold(0., f32::max);
    quality + role_score - diversity
}

/// Survey a bounded set of square patches at two scales. Role scoring uses
/// material-relevant pigment, local grain, directional bark texture and
/// broad terrain placement priors. A spatial/color diversity cost avoids
/// repeatedly picking the same patch when evidence supports other roles.
pub fn analyze_region(width: u32, height: u32, rgb: &[u8]) -> Result<RegionPalette, BakeError> {
    let raster = Raster::new(width, height, rgb)?;
    let short = width.min(height);
    let large = (short / 6).clamp(8, MAX_PATCH).min(short);
    let small = (short / 15).clamp(5, 32).min(short);
    let mut samples = Vec::new();
    for side in [large, small] {
        let nx = (width / side).saturating_mul(2).clamp(1, 22);
        let ny = (height / side).saturating_mul(2).clamp(1, 22);
        for y in 0..ny {
            for x in 0..nx {
                let position = |i: u32, count: u32, extent: u32| {
                    ((extent - side) as u64 * u64::from(i) / u64::from((count - 1).max(1))) as u32
                };
                let crop = Crop {
                    x: position(x, nx, width),
                    y: position(y, ny, height),
                    width: side,
                    height: side,
                };
                samples.push(survey(&raster, crop));
            }
        }
        if large == small {
            break;
        }
    }
    let choose = |role, chosen: &[Sample]| {
        *samples
            .iter()
            .max_by(|&&a, &&b| merit(a, role, chosen).total_cmp(&merit(b, role, chosen)))
            .expect("nonempty regional image survey")
    };
    let stone = choose(Role::Stone, &[]);
    let canopy = choose(Role::Canopy, &[stone]);
    let timber = choose(Role::Timber, &[stone, canopy]);
    let earth = choose(Role::Earth, &[stone, canopy, timber]);
    let accent = choose(Role::Accent, &[stone, canopy, timber, earth]);
    Ok(RegionPalette {
        stone: color_bytes(stone.pigment),
        earth: color_bytes(earth.pigment),
        timber: color_bytes(timber.pigment),
        canopy: color_bytes(canopy.pigment),
        accent: color_bytes(accent.pigment),
        stone_crop: stone.crop,
        earth_crop: earth.crop,
        timber_crop: timber.crop,
        canopy_crop: canopy.crop,
        accent_crop: accent.crop,
    })
}

fn material_role(material: Material) -> (Role, f32) {
    use Material::*;
    match material {
        Marble | Plaster | Basalt | Wetrock | Cast | Slate | Terrazzo => (Role::Stone, 0.72),
        Pebbles => (Role::Earth, 0.78),
        Cedar | Walnut | Basket => (Role::Timber, 0.72),
        Moss | Leaf | Fern => (Role::Canopy, 0.74),
        Tile | Celadon | Linen | Terry => (Role::Accent, 0.62),
        Hammer | Oxide | Brass => (Role::Accent, 0.42),
        Glass | Water | Steel => (Role::Accent, 0.23),
    }
}

/// Reuse the periodic Caldera equations and real patch focus for all six
/// maps. The regional pigment is a bounded linear-light transfer, preserving
/// the material's characteristic contrasts and optical/metallic cues.
pub fn bake_region(
    width: u32,
    height: u32,
    rgb: &[u8],
    palette: &RegionPalette,
    material: Material,
    side: u32,
) -> Result<Maps, BakeError> {
    Raster::new(width, height, rgb)?;
    if !(16..=512).contains(&side) {
        return Err(BakeError::InvalidSize);
    }
    let (role, strength) = material_role(material);
    let (pigment, crop) = palette.sample(role);
    if crop.width != crop.height || crop.width > MAX_PATCH {
        return Err(BakeError::InvalidCrop);
    }
    let patch = ConceptPatch::from_rgb8(width, height, rgb, Some(crop))?;
    let mut maps = bake(material, side, Some(&patch))?;
    let linear = |v: u8| core::srgb_to_linear(v as f32 / 255.);
    let target = pigment.map(linear);
    let mut mean = [0.; 3];
    let n = (side * side) as f32;
    for p in maps.base_color.as_chunks::<3>().0 {
        for c in 0..3 {
            mean[c] += linear(p[c]);
        }
    }
    mean.iter_mut().for_each(|v| *v /= n);
    let center: Rgb = std::array::from_fn(|c| mean[c] * (1. - strength) + target[c] * strength);
    for p in maps.base_color.as_chunks_mut::<3>().0 {
        for c in 0..3 {
            // Keep the procedural grain and real sample variation while
            // avoiding clipped highlights in strongly saturated regions.
            let detail = linear(p[c]) - mean[c];
            let shifted = (center[c] + detail * (0.86 - strength * 0.13)).clamp(0.002, 1.);
            p[c] = (core::linear_to_srgb(shifted) * 255.).round() as u8;
        }
    }
    Ok(maps)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 256;
    const H: u32 = 192;

    /// Photo-inspired scene with sky, rough masonry, warm earth, vertical bark,
    /// foliage and saturated blossom. Fine deterministic illumination/grain,
    /// cracks and leaf speckles exercise the actual RGB sampler.
    fn landscape(autumn: bool) -> Vec<u8> {
        let mut rgb = Vec::with_capacity((W * H * 3) as usize);
        for y in 0..H {
            for x in 0..W {
                let noise = (crate::variation(x.wrapping_mul(0x9e37_79b9) ^ y) % 19) as i32 - 9;
                let (base, detail) = if y >= 145 {
                    (
                        if autumn { [168, 94, 57] } else { [114, 86, 61] },
                        noise * 2 + (y as i32 % 5 - 2) * 2,
                    )
                } else if (175..207).contains(&x) && (114..140).contains(&y) {
                    (
                        if autumn {
                            [54, 132, 192]
                        } else {
                            [198, 57, 87]
                        },
                        noise * 2,
                    )
                } else if (120..160).contains(&x) && y >= 41 {
                    (
                        if autumn { [111, 84, 48] } else { [92, 58, 36] },
                        (x as i32 % 5 - 2) * 12 + noise,
                    )
                } else if x >= 163 && y >= 34 {
                    (
                        if autumn {
                            [152, 130, 54]
                        } else {
                            [65, 120, 52]
                        },
                        noise * 3 + ((x + y) as i32 % 7 - 3) * 2,
                    )
                } else if x < 117 && y >= 43 {
                    (
                        if autumn {
                            [190, 157, 118]
                        } else {
                            [144, 148, 145]
                        },
                        noise * 2 - if y % 11 == 0 { 20 } else { 0 },
                    )
                } else {
                    ([171, 201, 226], (y as i32 % 8 - 4) / 2)
                };
                rgb.extend(base.map(|v| (v + detail).clamp(0, 255) as u8));
            }
        }
        rgb
    }

    #[test]
    fn scene_roles_pick_actual_distinct_surface_evidence() {
        let rgb = landscape(false);
        let p = analyze_region(W, H, &rgb).unwrap();
        eprintln!("regional picks {p:?}");
        assert_eq!(p, analyze_region(W, H, &rgb).unwrap());
        for crop in [
            p.stone_crop,
            p.earth_crop,
            p.timber_crop,
            p.canopy_crop,
            p.accent_crop,
        ] {
            assert_eq!(crop.width, crop.height);
            assert!(crop.width >= 5 && crop.width <= MAX_PATCH);
            assert!(crop.x + crop.width <= W && crop.y + crop.height <= H);
            assert!(crop.y >= 34, "sky patch selected {crop:?}");
        }
        assert!(p.stone[0].abs_diff(p.stone[1]) < 15 && p.stone[1].abs_diff(p.stone[2]) < 15);
        assert!(p.stone_crop.x + p.stone_crop.width <= 117 && p.stone_crop.y >= 43);
        assert!(p.earth_crop.y >= 145 && p.earth[0] > p.earth[2] + 30);
        assert!(
            p.timber_crop.x >= 120
                && p.timber_crop.x + p.timber_crop.width <= 160
                && p.timber[0] > p.timber[2] + 30
        );
        assert!(p.canopy[1] > p.canopy[0] + 25 && p.canopy[1] > p.canopy[2] + 25);
        assert!(
            p.accent[0] > p.accent[1] + 80
                && (175..207).contains(&(p.accent_crop.x + p.accent_crop.width / 2))
        );
        assert!(overlap(p.timber_crop, p.earth_crop) < 0.2);
    }

    #[test]
    fn dimensions_and_monochrome_are_well_defined() {
        assert_eq!(analyze_region(0, 1, &[]), Err(BakeError::InvalidImage));
        assert_eq!(
            analyze_region(u32::MAX, u32::MAX, &[]),
            Err(BakeError::InvalidImage)
        );
        assert_eq!(analyze_region(2, 2, &[0; 11]), Err(BakeError::InvalidImage));
        for image in [vec![190; 3], vec![0; 3], vec![255; 3]] {
            let p = analyze_region(1, 1, &image).unwrap();
            for role in [
                Role::Stone,
                Role::Earth,
                Role::Timber,
                Role::Canopy,
                Role::Accent,
            ] {
                let (pigment, crop) = p.sample(role);
                assert_eq!(pigment, [image[0]; 3]);
                assert_eq!(crop, Crop::from([0, 0, 1, 1]));
            }
        }
        let rgb = vec![112; 32 * 32 * 3];
        let mut palette = analyze_region(32, 32, &rgb).unwrap();
        assert_eq!(
            bake_region(32, 32, &rgb, &palette, Material::Slate, 0),
            Err(BakeError::InvalidSize)
        );
        assert_eq!(
            bake_region(32, 32, &rgb, &palette, Material::Slate, 513),
            Err(BakeError::InvalidSize)
        );
        assert_eq!(
            bake_region(32, 32, &rgb[..3], &palette, Material::Slate, 16),
            Err(BakeError::InvalidImage)
        );
        palette.stone_crop = Crop::from([25, 25, 20, 20]);
        assert_eq!(
            bake_region(32, 32, &rgb, &palette, Material::Slate, 16),
            Err(BakeError::InvalidCrop)
        );
    }

    fn mean_color(m: &Maps) -> Rgb {
        let mut sum = [0.; 3];
        for p in m.base_color.as_chunks::<3>().0 {
            for c in 0..3 {
                sum[c] += p[c] as f32 / 255.;
            }
        }
        sum.map(|c| c / (m.size * m.size) as f32)
    }

    #[test]
    fn contrasting_references_drive_all_recipes_and_preserve_pbr_roles() {
        let (a, b) = (landscape(false), landscape(true));
        let (p, q) = (
            analyze_region(W, H, &a).unwrap(),
            analyze_region(W, H, &b).unwrap(),
        );
        assert_ne!(p, q);
        for material in Material::ALL {
            let x = bake_region(W, H, &a, &p, material, 16).unwrap();
            let y = bake_region(W, H, &b, &q, material, 16).unwrap();
            let (role, _) = material_role(material);
            let patch = ConceptPatch::from_rgb8(W, H, &a, Some(p.sample(role).1)).unwrap();
            let plain = bake(material, 16, Some(&patch)).unwrap();
            assert_eq!(
                (&x.height, &x.normal, &x.roughness, &x.metallic, &x.ao),
                (
                    &plain.height,
                    &plain.normal,
                    &plain.roughness,
                    &plain.metallic,
                    &plain.ao
                ),
                "{material:?}"
            );
            assert!(
                distance(mean_color(&x), mean_color(&y)) > 0.012,
                "{material:?} regional tint indistinct"
            );
            assert_eq!(x.gpu_pack().unwrap().bytes.len(), 16 * 16 * 12);
            assert_eq!(x, bake_region(W, H, &a, &p, material, 16).unwrap());
        }
        // The source crop affects actual relief and normal channels, not
        // only the mean hue. Compare against a uniform crop of its pigment.
        let actual = bake_region(W, H, &a, &p, Material::Cedar, 32).unwrap();
        let flat_rgb = p.timber.repeat((W * H) as usize);
        let uniform = bake_region(W, H, &flat_rgb, &p, Material::Cedar, 32).unwrap();
        assert_ne!(actual.height, uniform.height);
        assert_ne!(actual.normal, uniform.normal);
    }
}
