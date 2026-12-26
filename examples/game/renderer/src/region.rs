//! Local image-to-material workflow. The worker owns decoding, survey,
//! synthesis and mip generation. The render thread only verifies a fixed
//! packet and overwrites the spare layers in two resident texture arrays.
use crate::{concept::ConceptResult, textures};
use distributed_game_three::layers::{Encoding, Layers};
use distributed_game_world::caldera::{analyze_region, bake_region, Material};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

pub(crate) const FIRST: u32 = textures::FINISHES.len() as u32;
pub(crate) const COUNT: u32 = FIRST + 1; // Plus a patch of soil.
pub(crate) type Swatches = [[f32; 4]; 5];
const HEADER: [u8; 4] = *b"MRP\x01";
const PREFIX: usize = HEADER.len() + 5 * 3;
const PIXELS: usize = (4 * (textures::STONE_SIDE as usize).pow(2) - 1) / 3;
const PLANE: usize = 4 * PIXELS * COUNT as usize;

pub(crate) fn layout(encoding: Encoding) -> Layers {
    Layers::new(textures::STONE_SIDE, COUNT, encoding).expect("regional finish dimensions")
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen(js_name = synthesizeRegion))]
pub fn synthesize_region(width: u32, height: u32, rgb: &[u8]) -> Result<ConceptResult, String> {
    if !(16..=512).contains(&width) || !(16..=512).contains(&height) {
        return Err("Expected a reference between 16 and 512 pixels per side".into());
    }
    let palette = analyze_region(width, height, rgb).map_err(|e| e.to_string())?;
    let mut pigment = Vec::with_capacity(PLANE);
    let mut relief = Vec::with_capacity(PLANE);
    for (i, id) in textures::FINISHES
        .into_iter()
        .chain([Material::Pebbles])
        .enumerate()
    {
        let maps = bake_region(width, height, rgb, &palette, id, textures::STONE_SIDE)
            .map_err(|e| e.to_string())?;
        textures::material_layer(i, &maps, true, &mut pigment, &mut relief);
    }
    let colors = [
        palette.stone,
        palette.earth,
        palette.timber,
        palette.canopy,
        palette.accent,
    ];
    let crops = [
        palette.stone_crop,
        palette.earth_crop,
        palette.timber_crop,
        palette.canopy_crop,
        palette.accent_crop,
    ]
    .map(|c| [c.x, c.y, c.width, c.height]);
    let mut packed = Vec::with_capacity(PREFIX + 2 * PLANE);
    packed.extend_from_slice(&HEADER);
    packed.extend_from_slice(colors.as_flattened());
    for (encoding, maps) in [(Encoding::Srgb, pigment), (Encoding::Linear, relief)] {
        let mips = layout(encoding).bake(maps).map_err(|e| e.to_string())?;
        packed.extend_from_slice(&mips);
    }
    Ok(ConceptResult {
        metadata: serde_json::json!({"colors":colors,"crops":crops,"layers":COUNT}).to_string(),
        packed,
    })
}

pub(crate) struct Region<'a> {
    pub pigment: &'a [u8],
    pub relief: &'a [u8],
    pub swatches: Swatches,
}

/// Chroma influences the regional palette, while the base luminance
/// continues to show carved detail, slope, illumination and wetness.
fn swatch(rgb: [u8; 3]) -> [f32; 4] {
    let c = rgb.map(|v| (f32::from(v) / 255.).powi(2));
    let luma = c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
    let scale = 0.8 + 0.46 * luma.sqrt();
    let [r, g, b] = c.map(|v| (scale * (v + 0.042) / (luma + 0.042)).clamp(0.16, 2.5));
    [r, g, b, 0.]
}

impl<'a> Region<'a> {
    pub fn read(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.len() != PREFIX + 2 * PLANE || !bytes.starts_with(&HEADER) {
            return Err("Unknown or incomplete regional material set".into());
        }
        let cues = bytes[HEADER.len()..PREFIX].as_chunks::<3>().0;
        let swatches = std::array::from_fn(|i| swatch(cues[i]));
        let (pigment, relief) = bytes[PREFIX..].split_at(PLANE);
        layout(Encoding::Srgb)
            .validate(pigment)
            .map_err(|e| e.to_string())?;
        layout(Encoding::Linear)
            .validate(relief)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            pigment,
            relief,
            swatches,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bake_and_replace_an_entire_region_as_one_validated_packet() {
        // Make the fixed WGSL offsets explicit, including the soil layer.
        assert_eq!((FIRST, COUNT), (11, 12));
        let mut image = vec![0u8; 96 * 64 * 3];
        for (i, pixel) in image.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let grain = (i.wrapping_mul(379) % 24) as u8;
            let base = if i / 96 < 24 {
                [51, 136, 79]
            } else if i % 96 < 45 {
                [114, 84, 46]
            } else {
                [173, 87, 109]
            };
            pixel.copy_from_slice(&base.map(|a| a + grain));
        }
        let mut baked = synthesize_region(96, 64, &image).unwrap();
        let info: serde_json::Value = serde_json::from_str(&baked.metadata()).unwrap();
        let bytes = baked.take_pack();
        let live = Region::read(&bytes).unwrap();
        assert_eq!(live.pigment.len(), 262128);
        assert_eq!(live.relief.len(), 262128);
        assert_eq!(info["crops"].as_array().unwrap().len(), 5);
        assert_ne!(live.swatches[1], live.swatches[3]);
        for (i, values) in live.swatches.into_iter().enumerate() {
            let rgb = info["colors"][i].as_array().unwrap();
            assert_eq!(
                swatch(std::array::from_fn(|n| rgb[n].as_u64().unwrap() as u8)),
                values
            );
        }
        for plane in [live.pigment, live.relief] {
            for layer in plane
                .as_chunks::<{ 64 * 64 * 4 }>()
                .0
                .iter()
                .take(COUNT as usize)
            {
                assert!(layer.as_chunks::<4>().0.windows(2).any(|p| p[0] != p[1]));
            }
        }
        assert!(Region::read(&bytes[..bytes.len() - 1]).is_err());
        let mut broken = bytes.clone();
        broken[3] += 1;
        assert!(Region::read(&broken).is_err());
        assert!(synthesize_region(512, 512, &[0; 3]).is_err());
        assert!(synthesize_region(u32::MAX, 512, &[]).is_err());
        // An authored packet is never a valid replacement for the
        // precomputed plant or masonry arrays.
        assert!(textures::plants().validate(live.pigment).is_err());
        assert!(textures::finishes(Encoding::Srgb)
            .validate(live.pigment)
            .is_err());
    }
}
