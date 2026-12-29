//! Orbiting camera for the demo. Column-major, WebGPU clip depth.

use distributed_game_denoiser::{look_at, mul, perspective, Mat4};

/// Near plane.
pub const NEAR: f32 = 0.1;
/// Far plane.
pub const FAR: f32 = 100.0;
const FOVY: f32 = 50.0 * std::f32::consts::PI / 180.0;

/// One frame of camera state.
#[derive(Clone, Copy)]
pub struct Cam {
    /// View matrix.
    pub view: Mat4,
    /// Projection matrix.
    pub proj: Mat4,
    /// Eye position.
    pub eye: [f32; 3],
}

/// Orbit and dolly. Frame 0 is the start of the loop.
#[must_use]
pub fn camera_at(frame: u32, aspect: f32) -> Cam {
    let t = frame as f32;
    let a = 0.35 + t * 0.012;
    let r = 8.6 - 0.6 * (t * 0.02).sin();
    let eye = [a.sin() * r, 3.0 + 0.35 * (t * 0.04).sin(), a.cos() * r];
    let target = [0.0, 0.8, 0.0];
    Cam {
        view: look_at(eye, target, [0.0, 1.0, 0.0]),
        proj: perspective(FOVY, aspect, NEAR, FAR),
        eye,
    }
}

/// Inverse of `proj * view`.
#[must_use]
pub fn inv_view_proj(cam: &Cam) -> Mat4 {
    distributed_game_denoiser::invert(&mul(&cam.proj, &cam.view))
}

/// Moving sphere centre and radius for `frame`.
#[must_use]
pub fn moving_sphere(frame: u32) -> [f32; 4] {
    let t = frame as f32 * 0.035;
    [t.sin() * 2.1, 0.55, t.cos() * 1.7, 0.55]
}
