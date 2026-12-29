//! Second consumer of [`distributed_game_three`]. Scene layout lives in
//! [`layout`]; the wasm32 module mounts [`distributed_game_three::gpu::GpuApp`]
//! and the shared Fox character with blended clips and sun shadows.

mod layout;

pub use layout::{connected_floors, outside_walls, ramp, TILE, WALL_HEIGHT, WALL_THICK};

#[cfg(target_arch = "wasm32")]
mod gpu;
