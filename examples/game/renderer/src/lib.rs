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

#[cfg(any(target_arch = "wasm32", test))]
mod firearms;
mod step;

#[cfg(test)]
mod mesh_probe;

#[cfg(any(target_arch = "wasm32", test))]
mod raptor;

#[cfg(any(target_arch = "wasm32", test))]
mod companion_clock;
#[cfg(any(target_arch = "wasm32", test))]
mod greeting;
#[cfg(test)]
mod rig_fixture;
#[cfg(any(target_arch = "wasm32", test))]
mod shirt_fit;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod skin_quality;

#[cfg(any(target_arch = "wasm32", test))]
mod charm;

#[cfg(any(target_arch = "wasm32", test))]
mod quadruped;

#[cfg(any(target_arch = "wasm32", test))]
mod aviation;
#[cfg(any(target_arch = "wasm32", test))]
mod training;

#[cfg(any(target_arch = "wasm32", test))]
mod room_window;

#[cfg(any(target_arch = "wasm32", test))]
mod room_memory;

#[cfg(any(target_arch = "wasm32", test))]
mod burn_sites;

#[cfg(any(target_arch = "wasm32", test))]
mod scorch;

#[cfg(any(target_arch = "wasm32", test))]
mod discharge;

#[cfg(any(target_arch = "wasm32", test))]
mod outlook;

#[cfg(any(target_arch = "wasm32", test))]
mod skyline;

#[cfg(any(target_arch = "wasm32", test))]
mod strike;

#[cfg(any(target_arch = "wasm32", test))]
mod storm_contact;

#[cfg(any(target_arch = "wasm32", test))]
mod ground_steps;
#[cfg(any(target_arch = "wasm32", test))]
mod grounding;

#[cfg(any(target_arch = "wasm32", test))]
mod warning;

#[cfg(any(target_arch = "wasm32", test))]
mod drip_sites;

#[cfg(any(target_arch = "wasm32", test))]
mod exposure;

#[cfg(any(target_arch = "wasm32", test))]
mod solar;

#[cfg(any(target_arch = "wasm32", test))]
mod terrain_mesh;

#[cfg(any(target_arch = "wasm32", test))]
mod wall_layout;

pub use step::{step_components, StepError, STEP_INPUT_LEN, STEP_STATE_LEN};

#[cfg(any(target_arch = "wasm32", test))]
#[path = "../audio/src/action.rs"]
mod action;
#[cfg(target_arch = "wasm32")]
#[path = "../audio/src/layout.rs"]
mod audio_layout;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/avatar/bundle.rs"]
mod avatar_bundle;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/avatar/ears.rs"]
mod avatar_ears;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/avatar/keys.rs"]
mod avatar_keys;
#[cfg(any(target_arch = "wasm32", test))]
mod bough;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/environment/deposits.rs"]
mod deposits;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/fauna/model.rs"]
mod fauna_model;
#[cfg(any(target_arch = "wasm32", test))]
mod hair;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/clip/holes.rs"]
mod holes;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/fitting/lens.rs"]
mod lens;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/portrait.rs"]
mod portrait;
#[cfg(any(target_arch = "wasm32", test))]
mod region;
#[cfg(any(target_arch = "wasm32", test))]
mod relief;
#[cfg(target_arch = "wasm32")]
mod render;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/clip/shadow.rs"]
mod shadow;
#[cfg(any(target_arch = "wasm32", test))]
mod textures;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/environment/verge.rs"]
mod verge;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/water/contact.rs"]
mod water_contact;

#[cfg(all(test, not(target_arch = "wasm32")))]
use glam::{DMat4 as Matrix4, DVec3 as Vector3};
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/lightning/model.rs"]
mod lightning_model;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/wildfire/incident.rs"]
mod wildfire_incident;

#[cfg(any(target_arch = "wasm32", test))]
mod guardian;
#[cfg(any(target_arch = "wasm32", test))]
mod habitat;
#[cfg(any(target_arch = "wasm32", test))]
mod tumble;

#[cfg(any(target_arch = "wasm32", test))]
mod actors;
#[cfg(any(target_arch = "wasm32", test))]
mod anatomy;
#[cfg(any(target_arch = "wasm32", test))]
mod architecture;
#[cfg(any(target_arch = "wasm32", test))]
mod carve;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/cascade/model.rs"]
mod cascade_model;
#[cfg(any(target_arch = "wasm32", test))]
mod cinematic_camera;
#[cfg(any(target_arch = "wasm32", test))]
mod climbers;
#[cfg(any(target_arch = "wasm32", test))]
mod concept;
#[cfg(any(target_arch = "wasm32", test))]
mod country;
#[cfg(any(target_arch = "wasm32", test))]
mod facade_uv;
#[cfg(any(target_arch = "wasm32", test))]
mod face;
#[cfg(any(target_arch = "wasm32", test))]
mod fissure;
#[cfg(any(target_arch = "wasm32", test))]
mod flight_camera;
#[cfg(any(target_arch = "wasm32", test))]
mod forest;
#[cfg(any(target_arch = "wasm32", test))]
mod hydrology;
#[cfg(any(target_arch = "wasm32", test))]
mod landmark;
#[cfg(any(target_arch = "wasm32", test))]
mod locomotion;
#[cfg(any(target_arch = "wasm32", test))]
mod melee;
#[cfg(any(target_arch = "wasm32", test))]
mod motion_bank;

#[cfg(any(target_arch = "wasm32", test))]
mod performance;
#[cfg(any(target_arch = "wasm32", test))]
mod physique;
#[cfg(any(target_arch = "wasm32", test))]
mod pose;
#[cfg(any(target_arch = "wasm32", test))]
mod raider;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render/reef/model.rs"]
mod reef_model;
#[cfg(any(target_arch = "wasm32", test))]
mod secondary;
#[cfg(any(target_arch = "wasm32", test))]
mod sidewalk;
#[cfg(any(target_arch = "wasm32", test))]
mod sky_model;
#[cfg(any(target_arch = "wasm32", test))]
mod sparring;
#[cfg(any(target_arch = "wasm32", test))]
mod speech;
#[cfg(any(target_arch = "wasm32", test))]
mod traffic;
#[cfg(any(target_arch = "wasm32", test))]
mod twist;
#[cfg(any(target_arch = "wasm32", test))]
mod wardrobe;

#[cfg(target_arch = "wasm32")]
mod fallback;
