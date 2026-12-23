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
