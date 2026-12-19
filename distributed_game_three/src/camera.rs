//! Orbit (third person) and look (first person) camera, independent of GPU.

use crate::config::RendererConfig;
use crate::coords::game_to_three;
use crate::math::Vec3;

/// Which camera [`CameraRig`] is driving.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    /// Chase camera orbiting [`CameraRig::follow`].
    #[default]
    Third,
    /// Eye at the follow point plus [`RendererConfig::eye_height`].
    First,
}

/// Orbit / look camera. Angles are radians.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraRig {
    config: RendererConfig,
    follow: Vec3,
    orbit_yaw: f64,
    orbit_pitch: f64,
    distance: f64,
    look_yaw: f64,
    look_pitch: f64,
    view: ViewMode,
}

impl CameraRig {
    /// Rig at the origin with `config`'s orbit defaults.
    #[must_use]
    pub fn from_config(config: &RendererConfig) -> Self {
        Self {
            follow: game_to_three(0.0, config.follow_height, 0.0),
            orbit_yaw: config.orbit_yaw,
            orbit_pitch: config.orbit_pitch,
            distance: config.orbit_distance,
            look_yaw: std::f64::consts::FRAC_PI_2,
            look_pitch: 0.0,
            view: ViewMode::Third,
            config: config.clone(),
        }
    }

    /// Current view.
    #[must_use]
    pub fn view(&self) -> ViewMode {
        self.view
    }

    /// Point the camera tracks, three-rs Y-up.
    #[must_use]
    pub fn follow(&self) -> Vec3 {
        self.follow
    }

    /// Set the look-at / eye anchor. `x` / `y` are game floor metres; `up` is height.
    pub fn set_follow_game(&mut self, x: f64, up: f64, y: f64) {
        self.follow = game_to_three(x, up, y);
    }

    /// Set the look-at / eye anchor in three-rs Y-up.
    pub fn set_follow(&mut self, follow: Vec3) {
        self.follow = follow;
    }

    /// Switch first / third person. Entering first person copies the current
    /// third-person forward into look yaw, matching the Mob Pit page.
    pub fn set_view(&mut self, view: ViewMode) {
        if view == ViewMode::First && self.view != ViewMode::First {
            let (x, y) = self.forward_game();
            self.look_yaw = y.atan2(x);
            self.look_pitch = 0.0;
        }
        self.view = view;
    }

    /// Pixel deltas. First person orbits the look; third person orbits the camera.
    pub fn look(&mut self, dx: f64, dy: f64) {
        if self.view == ViewMode::First {
            self.look_yaw += dx * self.config.look_first;
            self.look_pitch = (self.look_pitch - dy * self.config.look_first).clamp(-1.3, 1.3);
        } else {
            self.orbit_yaw -= dx * self.config.look_orbit;
            self.orbit_pitch = (self.orbit_pitch + dy * self.config.look_orbit).clamp(0.2, 1.35);
        }
    }

    /// Wheel zoom. Positive `delta_y` zooms out.
    pub fn zoom(&mut self, delta_y: f64) {
        let step = if delta_y > 0.0 {
            self.config.zoom_step
        } else {
            1.0 / self.config.zoom_step
        };
        self.distance =
            (self.distance * step).clamp(self.config.distance_min, self.config.distance_max);
    }

    /// Eye position and look-at target, three-rs Y-up.
    #[must_use]
    pub fn eye_and_target(&self) -> (Vec3, Vec3) {
        if self.view == ViewMode::First {
            let eye = self.follow.add(Vec3::new(
                0.0,
                self.config.eye_height - self.config.follow_height,
                0.0,
            ));
            let flat = self.look_pitch.cos();
            let dir = Vec3::new(
                self.look_yaw.cos() * flat,
                self.look_pitch.sin(),
                self.look_yaw.sin() * flat,
            );
            (eye, eye.add(dir))
        } else {
            let horizontal = self.distance * self.orbit_pitch.cos();
            let offset = Vec3::new(
                horizontal * self.orbit_yaw.sin(),
                self.distance * self.orbit_pitch.sin(),
                horizontal * self.orbit_yaw.cos(),
            );
            (self.follow.add(offset), self.follow)
        }
    }

    /// Unit forward on the game floor `(x, y)`.
    #[must_use]
    pub fn forward_game(&self) -> (f64, f64) {
        if self.view == ViewMode::First {
            let x = self.look_yaw.cos();
            let y = self.look_yaw.sin();
            let length = x.hypot(y).max(1e-6);
            (x / length, y / length)
        } else {
            let horizontal = self.orbit_pitch.cos();
            let x = -horizontal * self.orbit_yaw.sin();
            let y = -horizontal * self.orbit_yaw.cos();
            let length = x.hypot(y).max(1e-6);
            (x / length, y / length)
        }
    }

    /// Aim yaw / pitch for shots. Third person aims along [`Self::forward_game`]
    /// with pitch 0.
    #[must_use]
    pub fn aim(&self) -> (f64, f64) {
        if self.view == ViewMode::First {
            (self.look_yaw, self.look_pitch)
        } else {
            let (x, y) = self.forward_game();
            (y.atan2(x), 0.0)
        }
    }

    /// Orbit distance after zoom clamps.
    #[must_use]
    pub fn distance(&self) -> f64 {
        self.distance
    }

    /// Orbit yaw in the rig's Y-up convention.
    #[must_use]
    pub fn orbit_yaw(&self) -> f64 {
        self.orbit_yaw
    }

    /// Orbit pitch in the rig's Y-up convention.
    #[must_use]
    pub fn orbit_pitch(&self) -> f64 {
        self.orbit_pitch
    }

    /// Babylon `ArcRotateCamera` alpha, beta and radius for the same view.
    #[must_use]
    pub fn babylon_orbit(&self) -> (f64, f64, f64) {
        (
            self.orbit_yaw - std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2 - self.orbit_pitch,
            self.distance,
        )
    }

    /// Place the orbit from Babylon alpha, beta and radius.
    pub fn set_babylon_orbit(&mut self, alpha: f64, beta: f64, radius: f64) {
        self.orbit_yaw = alpha + std::f64::consts::FRAC_PI_2;
        self.orbit_pitch = (std::f64::consts::FRAC_PI_2 - beta).clamp(0.2, 1.35);
        self.distance = radius.clamp(self.config.distance_min, self.config.distance_max);
    }
}

impl Default for CameraRig {
    fn default() -> Self {
        Self::from_config(&RendererConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_third_person_looks_toward_plus_game_y() {
        let camera = CameraRig::default();
        let (fx, fy) = camera.forward_game();
        assert!(fx.abs() < 1e-12, "forward x {fx}");
        assert!((fy - 1.0).abs() < 1e-12, "forward y {fy}");
        let (eye, target) = camera.eye_and_target();
        assert!(eye.z < target.z, "camera sits south of the follow point");
        assert!(eye.y > target.y);
    }

    #[test]
    fn look_clamps_first_person_pitch() {
        let mut camera = CameraRig::default();
        camera.set_view(ViewMode::First);
        camera.look(0.0, -10_000.0);
        let (_, pitch) = camera.aim();
        assert!((pitch - 1.3).abs() < 1e-12);
        camera.look(0.0, 10_000.0);
        let (_, pitch) = camera.aim();
        assert!((pitch + 1.3).abs() < 1e-12);
    }

    #[test]
    fn zoom_clamps_orbit_distance() {
        let mut camera = CameraRig::default();
        for _ in 0..80 {
            camera.zoom(1.0);
        }
        assert_eq!(camera.distance(), 60.0);
        for _ in 0..80 {
            camera.zoom(-1.0);
        }
        assert_eq!(camera.distance(), 6.0);
    }

    #[test]
    fn babylon_orbit_round_trips_the_default_view() {
        let mut camera = CameraRig::default();
        let (alpha, beta, radius) = camera.babylon_orbit();
        camera.set_babylon_orbit(alpha, beta, radius);
        let again = camera.babylon_orbit();
        assert!((again.0 - alpha).abs() < 1e-12);
        assert!((again.1 - beta).abs() < 1e-12);
        assert!((again.2 - radius).abs() < 1e-12);
    }

    #[test]
    fn entering_first_person_copies_third_person_forward() {
        let mut camera = CameraRig::default();
        camera.set_view(ViewMode::First);
        let (yaw, pitch) = camera.aim();
        assert!((yaw - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        assert_eq!(pitch, 0.0);
        let (fx, fy) = camera.forward_game();
        assert!(fx.abs() < 1e-12);
        assert!((fy - 1.0).abs() < 1e-12);
    }
}
