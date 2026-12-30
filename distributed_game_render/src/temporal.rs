//! Temporal sampling policy, independent of the GPU and simulation clock.
//!
//! History belongs to a view. Advance it once after presenting, even if a
//! game simulated many ticks or received several snapshots in between.

/// Sampling and display resolution of a view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TemporalMode {
    /// Use the renderer's spatial sample count. No history is allocated.
    #[default]
    Off,
    /// One jittered sample per output pixel, accumulated at display resolution.
    Native,
    /// Three samples along each axis for every four display pixels, accumulated
    /// into a full resolution image. The HUD and foreground stay full size.
    Upscale,
}

impl std::str::FromStr for TemporalMode {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "off" => Ok(Self::Off),
            "native" => Ok(Self::Native),
            "upscale" => Ok(Self::Upscale),
            _ => Err("Use off, native or upscale for temporal sampling"),
        }
    }
}

impl TemporalMode {
    /// Size for 3D rasterization given the budgeted drawing buffer dimensions.
    /// Return at least one pixel on each axis.
    #[must_use]
    pub fn scene_size(self, output: [u32; 2]) -> [u32; 2] {
        output.map(|side| {
            if self == Self::Upscale {
                // Ceil(3n/4) without overflowing at large sizes.
                (side - side / 4).max(1)
            } else {
                side.max(1)
            }
        })
    }
}

/// Counters for the last presented frame. Sizes are in physical pixels.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemporalStats {
    /// Selected at mount. Off means all history counters are zero.
    pub mode: TemporalMode,
    /// Jittered scene and motion texture dimensions.
    pub scene: [u32; 2],
    /// Final compositing dimensions.
    pub output: [u32; 2],
    /// Submitted samples since the last restart, including the last frame.
    pub samples: u32,
    /// Discontinuities, excluding the initial frame.
    pub resets: u32,
    /// Mesh instances added to the camera velocity field.
    pub draws: u32,
    /// Mesh instances matched to a pose from the previous presentation.
    pub matches: u32,
    /// Instances with skinning, morph targets or a registered vertex shader.
    pub deformed: u32,
    /// Regions for which a world edit rejected history on the last frame.
    pub invalidations: u32,
    /// GPU draws for moving geometry after combining adjacent instances.
    pub commands: u32,
    /// Resident GPU vertex, index and morph data mirrored for movement.
    pub geometry_bytes: u64,
    /// Instances using a registered material displacement function.
    pub custom: u32,
}

/// Camera cuts and pose matching, based on presented world coordinates.
pub mod history {
    use super::TemporalStats;
    use crate::Vec3;

    /// Absolute coordinates allow a camera to cross floating-origin boundaries.
    #[derive(Clone, Copy, Debug)]
    pub struct View {
        /// Position in absolute metres.
        pub eye: Vec3,
        /// Unit view direction.
        pub forward: Vec3,
        /// Unit up direction after camera roll.
        pub up: Vec3,
        /// Vertical field of view in degrees.
        pub fov: f64,
    }

    fn dot(a: Vec3, b: Vec3) -> f64 {
        a.x * b.x + a.y * b.y + a.z * b.z
    }

    /// Whether a new pose is too far from its last displayed pose to reproject.
    pub fn teleported(a: Vec3, b: Vec3) -> bool {
        // A large change between consecutive displays is a cut even if
        // the sim advanced continuously while the browser was suspended.
        const MAX_METRES: f64 = 8.;
        a.add(b.scale(-1.)).length() > MAX_METRES
    }

    /// One history per presented view.
    #[derive(Default)]
    pub struct History {
        previous: Option<View>,
        reset: bool,
        /// Counters for the most recently presented frame.
        pub stats: TemporalStats,
    }

    impl History {
        /// Force a restart at the next presentation.
        pub fn invalidate(&mut self) {
            self.reset = true;
        }

        /// Whether the next resolve should discard previous samples.
        pub fn restart(&self, view: View, output: [u32; 2]) -> bool {
            self.reset
                || self.stats.output != output
                || self.previous.is_none_or(|prev| {
                    teleported(prev.eye, view.eye)
                        || dot(prev.forward, view.forward) < 0.8
                        || dot(prev.up, view.up) < 0.8
                        || (prev.fov - view.fov).abs() > 10.
                })
        }

        /// Advance only after the display accepted a frame.
        pub fn presented(&mut self, view: View, mut frame: TemporalStats) {
            let cut = self.restart(view, frame.output);
            frame.resets = self
                .stats
                .resets
                .saturating_add(u32::from(cut && self.previous.is_some()));
            frame.samples = if cut {
                1
            } else {
                self.stats.samples.saturating_add(1)
            };
            self.stats = frame;
            self.previous = Some(view);
            self.reset = false;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn smooth_rebases_and_corrections_keep_history_but_cuts_restart_once() {
            let mut history = History::default();
            let facing = View {
                eye: Vec3::new(39.95, 2., 0.),
                forward: Vec3::new(0., 0., -1.),
                up: Vec3::Y,
                fov: 50.,
            };
            let frame = TemporalStats {
                output: [1280, 720],
                ..Default::default()
            };
            assert!(history.restart(facing, frame.output));
            history.presented(facing, frame);
            // Changing a predicted pose or the camera for an auxiliary
            // pass never commits a sample.
            let across = View {
                eye: Vec3::new(40., 0., 0.).add(Vec3::new(0.12, 2., 0.)),
                ..facing
            };
            assert!(!history.restart(across, frame.output));
            assert_eq!(history.stats.samples, 1);
            history.presented(across, frame);
            assert_eq!((history.stats.samples, history.stats.resets), (2, 0));
            for view in [
                View {
                    eye: Vec3::ZERO,
                    ..facing
                },
                View {
                    forward: facing.forward.scale(-1.),
                    ..facing
                },
                View {
                    up: facing.up.scale(-1.),
                    ..facing
                },
                View { fov: 90., ..facing },
            ] {
                assert!(history.restart(view, frame.output));
            }
            assert!(history.restart(facing, [1281, 720]));
            history.invalidate();
            history.invalidate();
            assert!(history.restart(across, frame.output));
            history.presented(across, frame);
            assert_eq!((history.stats.samples, history.stats.resets), (1, 1));
            assert!(!history.restart(across, frame.output));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upscale_uses_the_output_budget_without_shrinking_the_hud() {
        for (output, scene) in [
            ([1920, 1080], [1440, 810]),
            ([1001, 501], [751, 376]),
            ([1, 1], [1, 1]),
            ([u32::MAX, 4], [3_221_225_472, 3]),
        ] {
            assert_eq!(TemporalMode::Upscale.scene_size(output), scene);
            assert_eq!(TemporalMode::Native.scene_size(output), output);
            assert_eq!(TemporalMode::Off.scene_size(output), output);
        }
    }
}
