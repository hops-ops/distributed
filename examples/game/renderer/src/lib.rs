//! Browser WebGPU types inside `three-rs-wasm` geometries are not `Send`.
//! The scene API still takes `Arc`, matching that crate's own wasm allowance.
#![cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
//! Mob Pit drawn by [`distributed_game_three`] on WebGPU, with the predicted
//! step and the room layout called in-process.
//!
//! [`step_components`] is [`game_sim::mobpit::pit_step`]: the same function the
//! server runs and that `distributed game-wasm` otherwise exports through the
//! scratch-buffer ABI. The browser shell passes it to `createMobPitClient` as
//! `predict`, so zone watches and doorway handoffs stay in
//! `examples/game/client/src/mobpit/client.ts`.
//!
//! On `wasm32` the `render` module owns the canvas and asks
//! [`distributed_game_three`] for the scene and the frame. Room meshes come
//! from [`game_sim::mobpit::pit_room`] and [`game_sim::mobpit::terrain`], not
//! from the generated pure-function module.

mod step;

#[cfg(any(target_arch = "wasm32", test))]
mod terrain_mesh;

#[cfg(any(target_arch = "wasm32", test))]
mod wall_layout;

pub use step::{step_components, StepError, STEP_INPUT_LEN, STEP_STATE_LEN};

#[cfg(target_arch = "wasm32")]
mod render;

#[cfg(any(target_arch = "wasm32", test))]
mod habitat;

#[cfg(any(target_arch = "wasm32", test))]
mod actors;
#[cfg(any(target_arch = "wasm32", test))]
mod architecture;
#[cfg(any(target_arch = "wasm32", test))]
mod hydrology;
