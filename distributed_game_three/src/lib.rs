//! Reusable `three-rs-wasm` client renderer for `distributed_game` titles.
//!
//! Host builds expose the pure layer: [`math`], [`coords`], [`camera`],
//! [`scene`], [`mesh`], [`material`], [`lighting`], [`input`] and
//! [`config`]. Games and this crate's unit tests use that layer without a
//! GPU. See [`render`] for frame planning, visibility and lighting policy,
//! and [`film`] for the photographic graph.
//!
//! On `wasm32` the `gpu` module mounts a canvas, owns the
//! `three-rs-wasm` scene and runs the WebGPU frame. Downstream wasm crates
//! (`examples/game/renderer`, Meridian, …) depend on this library instead
//! of copying that wiring.
//!
//! Game coordinates are x, y on the floor with height z. three-rs is Y-up:
//! three x = game x, three y = height, three z = game y. See [`coords`].

#![warn(missing_docs)]
#![cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]

/// Device-independent frame planning and quality budgets.
pub use distributed_game_render as render;

pub mod camera;
pub mod cluster;
pub mod config;
pub mod coords;
pub mod film;
pub mod input;
pub mod layers;
pub mod lighting;
pub mod material;
pub use render::math;
pub mod mesh;
pub mod scene;
pub mod temporal;
pub use render::visibility;

#[cfg(target_arch = "wasm32")]
pub mod gpu;

/// The pinned `three-rs-wasm` crate, re-exported so a game wasm module can
/// name scene types without a second git dependency.
#[cfg(target_arch = "wasm32")]
pub use three_rs_wasm;

/// The exact WebGPU types used by the renderer's custom shader bindings.
#[cfg(target_arch = "wasm32")]
pub use wgpu;

pub use camera::{CameraRig, ViewMode};
pub use config::{ConfigError, RendererConfig};
pub use coords::{game_to_three, three_to_game, yaw_to_quaternion};
pub use input::OrbitInput;
pub use lighting::LightingConfig;
pub use material::MaterialDesc;
pub use math::{Quat, Vec3};
pub use mesh::{Heightfield, MeshData, Wedge};
pub use scene::{NodeId, SceneError, SceneGraph, Transform};
pub use temporal::{TemporalMode, TemporalStats};

/// `takahirox/three-rs-wasm` commit the wasm32 backend links.
pub const THREE_RS_REV: &str = "e66d38c3fa8d4dfd39464ef38f2b98a950c52f1e";
