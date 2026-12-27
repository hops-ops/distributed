//! Shared control record for the separate renderer and sound Wasm modules.
//! The original 45 weather, thunder, fire and footfall values stay fixed.
// In airfield mode the control stream is 3 listener values followed by
// four source blocks in tail-number order. The worklet ABI stays fixed.
pub const ENGINE_START: usize = 3;
pub const ENGINE_WIDTH: usize = 10;
pub const FIRE_END: usize = 40;
pub const CONTACT_END: usize = FIRE_END + 5;
// Contact IDs remain exact positive u16 values. The top two bits describe
// the gait and the low 14 bits cycle through 1..=16383. Zero means idle.
pub const STROKE: u16 = 1 << 14;
pub const LANDING: u16 = 1 << 15;
pub const CONTACT_KIND: u16 = STROKE | LANDING;
pub const FALL_END: usize = CONTACT_END + 6;
pub const SURF_END: usize = FALL_END + 2;
pub const SKIFF_END: usize = SURF_END + 2;
pub const WATER_END: usize = SKIFF_END + 2;
pub const FORGE_SLOTS: usize = 2;
pub const FORGE_WIDTH: usize = 9;
pub const FRAME_LEN: usize = WATER_END + FORGE_SLOTS * FORGE_WIDTH;
