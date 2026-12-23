//! Offline and runtime table order for material texture arrays.
use distributed_game_three::layers::{Encoding, Layers};
use distributed_game_world::{botany::PlantTexture, caldera::Material};

/// The first four materials are the stone used in each region. Subsequent
/// layers belong to individual surface types. Crystal uses a celadon glaze.
pub const FINISHES: [Material; 11] = [
    Material::Slate,
    Material::Plaster,
    Material::Moss,
    Material::Cast,
    Material::Basalt,
    Material::Cedar,
    Material::Tile,
    Material::Brass,
    Material::Leaf,
    Material::Linen,
    Material::Celadon,
];

pub const ORGANS: [(PlantTexture, &str); 8] = [
    (PlantTexture::Leaf, "gardenLeaf"),
    (PlantTexture::Tissue, "tissue"),
    (PlantTexture::Pad, "pad"),
    (PlantTexture::Reef, "reefSkin"),
    (PlantTexture::Surface, "surface"),
    (PlantTexture::Stem, "vine"),
    (PlantTexture::Fruit, "produce"),
    (PlantTexture::Fern, "strap"),
];
pub const STONE_SIDE: u32 = 64;
pub const ORGAN_SIDE: u32 = 32;

// Store each baked chain once. Inlining include_bytes! in async shader
// creation duplicates the data across the grid and habitat startup paths.
#[cfg(target_arch = "wasm32")]
const fn bytes(side: u32, count: usize) -> usize {
    ((4 * side * side - 1) / 3) as usize * count * 4
}
#[cfg(target_arch = "wasm32")]
pub static ALBEDO: [u8; bytes(STONE_SIDE, FINISHES.len())] =
    *include_bytes!(concat!(env!("OUT_DIR"), "/albedo.rgba"));
#[cfg(target_arch = "wasm32")]
pub static RELIEF: [u8; bytes(STONE_SIDE, FINISHES.len())] =
    *include_bytes!(concat!(env!("OUT_DIR"), "/relief.rgba"));
#[cfg(target_arch = "wasm32")]
pub static BOTANICAL: [u8; bytes(ORGAN_SIDE, ORGANS.len())] =
    *include_bytes!(concat!(env!("OUT_DIR"), "/organs.rgba"));

pub fn finishes(encoding: Encoding) -> Layers {
    Layers::new(STONE_SIDE, FINISHES.len() as u32, encoding).expect("valid surface layers")
}
pub fn plants() -> Layers {
    Layers::new(ORGAN_SIDE, ORGANS.len() as u32, Encoding::Linear).expect("valid organ layers")
}

fn linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb(value: f32) -> u8 {
    let c = if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1. / 2.4) - 0.055
    };
    (c * 255.).round() as u8
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Match the display luminance of the baked library while retaining the
/// source chroma. Height shares albedo alpha, tangent XY shares roughness/AO.
pub fn material_layer(
    index: usize,
    maps: &distributed_game_world::caldera::Maps,
    sourced: bool,
    colors: &mut Vec<u8>,
    relief: &mut Vec<u8>,
) {
    let pigment = maps.base_color.as_chunks::<3>().0;
    // Preserve the regional palette under different albedos. Caldera's
    // basalt and cedar are far darker than limestone. Match the mean
    // luminance, leaving the local detail and chromatic variation intact.
    let mean = pigment
        .iter()
        .map(|p| luminance(p.map(linear)))
        .sum::<f32>()
        / pigment.len() as f32;
    let tint = if sourced {
        0.72
    } else if index < 4 {
        0.47
    } else {
        0.29
    };
    let quantize = |v: u16| ((u32::from(v) + 128) / 257) as u8;
    for (i, color) in pigment.iter().enumerate() {
        let rgb = color.map(linear);
        let value = luminance(rgb);
        colors.extend(rgb.map(|c| srgb((value + (c - value) * tint) * 0.35 / mean.max(0.003))));
        colors.push(quantize(maps.height[i]));
        // The normal's upper hemisphere reconstructs Z in the shader.
        // Metalness comes from the explicit surface tag in this palette.
        relief.extend([
            quantize(maps.normal[i * 3]),
            quantize(maps.normal[i * 3 + 1]),
            maps.roughness[i],
            maps.ao[i],
        ]);
    }
}
