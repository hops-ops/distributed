//! Real-time shadow and reflection denoisers for wgpu, including browser WebGPU.
//!
//! The WGSL is the `@pmndrs/denoiser-ffx` port of AMD FidelityFX Denoiser
//! SDK v1.1.4. This crate is the Rust host: it owns history textures, writes
//! the constant buffers and records the compute passes. Any wgpu renderer can
//! feed it noisy one-ray shadows or reflections plus depth, normals, motion
//! vectors and roughness.
//!
//! See `README.md` for the input contract and limits. MIT and AMD notices are
//! in `LICENSE-DENOISER` and `NOTICE`.

#![warn(missing_docs)]

mod error;
mod f16;
mod gpu;
mod math;
mod reflections;
mod shadows;
mod types;

pub use error::DenoiserError;
pub use math::{eye_from_view, invert, look_at, mul, perspective, Mat4};
pub use reflections::{ReflectionDenoiser, ReflectionOptions};
pub use shadows::{ShadowDenoiser, ShadowOptions};
pub use types::{FrameCamera, FrameGuides, GpuTimings, ReflectionInputs, ShadowInputs, Size};

/// `@pmndrs/denoiser` commit the WGSL and host conventions were taken from.
pub const DENOISER_FFX_REV: &str = "be1b32941e768510d1c9e3d45c4eaa7b86d91728";

/// wgpu version this crate pins, matching `distributed_game_three`.
pub const WGPU_VERSION: &str = "26.0.1";
