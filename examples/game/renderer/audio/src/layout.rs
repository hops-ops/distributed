//! Shared control record for the separate renderer and sound Wasm modules.
//! The first 40 scalars retain the original weather, thunder and fire layout.
pub const FIRE_END: usize = 40;
pub const FRAME_LEN: usize = FIRE_END + 5;
