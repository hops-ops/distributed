//! Shared control record for the separate renderer and sound Wasm modules.
//! The original 45 weather, thunder, fire and footfall values stay fixed.
pub const FIRE_END: usize = 40;
pub const CONTACT_END: usize = FIRE_END + 5;
pub const FALL_END: usize = CONTACT_END + 6;
pub const SURF_END: usize = FALL_END + 2;
pub const SKIFF_END: usize = SURF_END + 2;
pub const WATER_END: usize = SKIFF_END + 2;
pub const FORGE_SLOTS: usize = 2;
pub const FORGE_WIDTH: usize = 9;
pub const FRAME_LEN: usize = WATER_END + FORGE_SLOTS * FORGE_WIDTH;
