//! The photographic frame. A shot owns the scene and temporal history.
//! Scratch images can share memory once their last reader has finished.

use crate::render::{
    graph::{
        Graph, Plan,
        Storage::{Owned, Temporary},
    },
    quality::Tier,
};

/// Local sky model for indirect light, reflections and single scattering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Atmosphere {
    /// Linear RGB light near the zenith.
    pub sky: [f32; 3],
    /// Linear RGB light at the horizon.
    pub horizon: [f32; 3],
    /// Additional scattering per metre. Zero disables atmospheric transport.
    pub density: f32,
    /// Wetness on gently sloping surfaces in the interval [0, 1].
    pub wetness: f32,
    /// Distance in metres where screen-space rays have fully faded out.
    pub reach: f32,
}

impl Default for Atmosphere {
    fn default() -> Self {
        Self {
            sky: [0.18, 0.31, 0.54],
            horizon: [0.48, 0.61, 0.67],
            density: 0.001,
            wetness: 0.,
            reach: 55.,
        }
    }
}

/// A room where the sun can scatter in the air and reflect off the floor.
/// Corners are in the same origin-relative, Y-up metres as scene geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SunlitRoom {
    /// Lower bound on each world axis.
    pub min: [f32; 3],
    /// Upper bound on each world axis.
    pub max: [f32; 3],
    /// Optional second footprint for scattering, [min X, min Z, max X, max Z].
    /// It shares the storey's floor and ceiling. Floor bounce stays in the main room.
    pub extension_xz: Option<[f32; 4]>,
    /// Extra scattering per metre, zero to disable.
    pub density: f32,
    /// Linear diffuse reflectance. Use black for a precomputed floor bounce.
    pub floor_albedo: [f32; 3],
}

impl SunlitRoom {
    /// Air and indirect light use linear depth from the surface pass. Reuse
    /// the lens depth coefficients and reconstruction flags in their copies.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn write(self, params: &mut [[f32; 4]; 16], pass: Pass) {
        params[0][2..].fill(0.);
        params[2][3] = 0.;
        params[10] = [0.; 4];
        if !self.density.is_finite()
            || !self.floor_albedo.into_iter().all(f32::is_finite)
            || !(0..3).all(|i| {
                self.min[i].is_finite() && self.max[i].is_finite() && self.min[i] < self.max[i]
            })
        {
            return;
        }
        if pass == Pass::Air {
            params[2][3] = self.density.clamp(0., 0.12);
            // The air pass uses only the horizon colour. Its copy of the
            // zenith RGB and the spare camera lane hold the front room.
            let [west, north, east, south] = self
                .extension_xz
                .filter(|b| b.iter().all(|v| v.is_finite()) && b[0] < b[2] && b[1] < b[3])
                .unwrap_or_default();
            params[5][3] = west;
            params[6][..3].copy_from_slice(&[north, east, south]);
        } else {
            let [r, g, b] = self.floor_albedo.map(|c| c.clamp(0., 1.));
            params[2][3] = r;
            params[5][3] = g;
            params[6][3] = b;
        }
        params[0][2..].copy_from_slice(&[self.min[1], self.max[1]]);
        params[10] = [self.min[0], self.min[2], self.max[0], self.max[2]];
    }
}

/// Exposure adaptation in photographic stops. The eye takes longer to
/// become sensitive to darkness than to adjust to direct sunlight.
#[derive(Default, Debug)]
pub struct EyeExposure {
    stops: Option<f32>,
}

impl EyeExposure {
    /// Forget the previous view on an explicit camera cut.
    pub fn reset(&mut self) {
        self.stops = None;
    }

    /// Advance from wall-clock seconds, not simulation time. Sky access is
    /// zero under solid shelter and one in the open. The limited gain keeps
    /// night and its contrast intact. Reduced motion is a fixed exposure.
    pub fn advance(&mut self, sky_access: f32, daylight: f32, dt: f32, reduced: bool) -> f32 {
        let target = (1. - sky_access.clamp(0., 1.)) * (0.32 + 0.78 * daylight.clamp(0., 1.));
        let current = self.stops.unwrap_or(target);
        let duration = if target > current { 1.6 } else { 0.75 };
        let blend = 1. - (-dt.clamp(0., 0.25) / duration).exp();
        let next = if reduced {
            0.
        } else {
            current + (target - current) * blend
        };
        self.stops = Some(next);
        next.exp2()
    }
}

#[cfg(test)]
mod exposure_tests {
    use super::EyeExposure;

    #[test]
    fn eye_adjusts_by_elapsed_time_without_cut_or_pause_pumping() {
        let mut eye = EyeExposure::default();
        assert_eq!(eye.advance(1., 1., 0., false), 1.);
        let entering = eye.advance(0., 1., 0.1, false);
        assert!(entering > 1. && entering < 1.1);
        assert_eq!(eye.advance(0., 1., 0., false), entering);
        for _ in 0..100 {
            eye.advance(0., 1., 0.1, false);
        }
        let familiar = eye.advance(0., 1., 0., false);
        assert!(familiar > 2. && familiar < 2.2);
        let leaving = eye.advance(1., 1., 0.1, false);
        assert!(leaving < familiar && leaving > 1.);
        eye.reset();
        assert_eq!(eye.advance(1., 1., 0., false), 1.);
        assert_eq!(eye.advance(0., 1., 0.1, true), 1.);
        eye.reset();
        assert!(eye.advance(0., 0., 0., false) < 1.3);
    }

    #[test]
    fn adaptation_matches_at_different_frame_rates() {
        let after_one_second = |frames: u32| {
            let mut eye = EyeExposure::default();
            eye.advance(1., 1., 0., false);
            for _ in 0..frames {
                eye.advance(0., 1., 1. / frames as f32, false);
            }
            eye.advance(0., 1., 0., false)
        };
        assert!((after_one_second(10) - after_one_second(60)).abs() < 0.0001);
    }
}

/// Visualize a pass at its actual resolution. Changing the view invalidates history.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Inspection {
    /// Developed photograph.
    #[default]
    Final,
    /// Camera-space distance on a logarithmic scale.
    Depth,
    /// Reconstructed surface normals.
    Normals,
    /// Diffuse light reflected by nearby surfaces.
    Indirect,
    /// Reflections including the offscreen environment.
    Reflection,
    /// In-scattering along the camera ray.
    Air,
    /// Indirect light available independently of the screen.
    Probes,
    /// Contact darkening.
    Obscurance,
    /// Highlights spilling into neighbouring pixels.
    Bloom,
    /// Local exposure used to lift shadows.
    Exposure,
    /// Scene colour from the material shaders before the photographic passes.
    Radiance,
}

/// Lighting evaluations before temporal reconstruction. Supply scene-linear HDR
/// colours for physically meaningful light transport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Film {
    /// Screen-space budget. `None` retains the original photographic pipeline.
    pub tier: Option<Tier>,
    /// Select the output of a single pass.
    pub inspect: Inspection,
    /// Permit screen-space reflections, e.g. on wet surfaces.
    pub reflections: bool,
    /// Permit volumetric lighting, e.g. on land above water.
    pub shafts: bool,
    /// Permit diffuse light transport.
    pub indirect: bool,
}

impl Default for Film {
    fn default() -> Self {
        Self {
            tier: None,
            inspect: Inspection::Final,
            reflections: true,
            shafts: true,
            indirect: true,
        }
    }
}

impl Film {
    /// Every lighting pass shades one sample per block of surface pixels.
    pub fn reduction(self) -> u32 {
        match self.tier {
            Some(Tier::Ultra) => 2,
            Some(Tier::High) => 3,
            _ => 4,
        }
    }

    /// Compile just the passes that reach this shot. The three-rs renderer
    /// records shadows, opaque and transparent materials together in World.
    pub fn compile(self, temporal: bool) -> Shot {
        self.compile_for_adapter(temporal, false)
    }

    // Compact development gathers both exposure and glow from the resolved
    // image. Neither the final view nor inspection needs a separate pyramid.
    pub(crate) fn compile_for_adapter(self, temporal: bool, compact: bool) -> Shot {
        use Image::*;
        let final_view = self.inspect == Inspection::Final;
        let high = self.tier >= Some(Tier::High);
        let medium = self.tier >= Some(Tier::Medium);
        let mut graph = Graph::new(&[Environment, History]);
        graph.add(
            Pass::World,
            &[],
            &[(Raw, Owned), (Depth, Owned), (Shadows, Owned)],
        );
        let field = Temporary(Scratch::Field);
        graph.add(
            Pass::Surface,
            &[Depth],
            &[(Surface, Temporary(Scratch::Geometry))],
        );
        graph.add(
            Pass::Tiles,
            &[Surface],
            &[(Tiles, Temporary(Scratch::Tiles))],
        );
        graph.add(Pass::Spans, &[Tiles], &[(Spans, Temporary(Scratch::Spans))]);
        graph.add(
            Pass::Indirect,
            &[Raw, Surface, Environment],
            &[(Bounce, field)],
        );
        graph.add(
            Pass::Reflection,
            &[Raw, Surface, Tiles, Spans, Environment],
            &[(Gloss, field)],
        );
        graph.add(Pass::Air, &[Surface, Shadows, Environment], &[(Air, field)]);
        let mut transport = vec![Raw, Depth, Surface];
        if (final_view && medium && self.indirect)
            || matches!(self.inspect, Inspection::Indirect | Inspection::Probes)
        {
            transport.push(Bounce);
        }
        if (final_view && high && self.reflections) || self.inspect == Inspection::Reflection {
            transport.push(Gloss);
        }
        if (final_view && medium && self.shafts) || self.inspect == Inspection::Air {
            transport.push(Air);
        }
        let illuminate =
            transport.len() > 3 || matches!(self.inspect, Inspection::Depth | Inspection::Normals);
        // Contact shadows belong to the surface, before light scattered by
        // air. For a temporal frame they also belong to the current jittered
        // sample. A plain photograph can apply them in the last pass.
        let full = self.tier != Some(Tier::Low);
        let early_contacts = (temporal || illuminate) && final_view && full;
        if early_contacts {
            if !illuminate {
                // No light transport. Skip normals, rays and reconstruction.
                transport.truncate(1);
            }
            transport.insert(1, Open);
        }
        // Reconstruction reads Surface while writing the full-size HDR
        // result. Let the pool retire both when transport is disabled.
        graph.add(
            Pass::Combine,
            &transport,
            &[(Illuminated, Temporary(Scratch::Geometry))],
        );
        let mut source = if illuminate || early_contacts {
            Illuminated
        } else {
            Raw
        };
        if temporal && final_view {
            graph.add(
                Pass::Temporal,
                &[source, Depth, History],
                &[(Resolved, Owned), (Coverage, Owned)],
            );
            source = Resolved;
        }
        graph.add(Pass::Bloom, &[source], &[(Glow, Owned)]);
        graph.add(
            Pass::Obscurance,
            &[Depth],
            &[(Open, Temporary(Scratch::Contacts))],
        );
        let cell = Temporary(Scratch::Cells);
        graph.add(Pass::Meter, &[source], &[(Brightness, cell)]);
        graph.add(Pass::Guide, &[Brightness], &[(Guide, cell)]);
        graph.add(Pass::Region, &[Guide], &[(Region, cell)]);
        let mut develop = vec![source];
        if source == Resolved {
            develop.push(Coverage);
        }
        if !compact && ((final_view && full) || self.inspect == Inspection::Bloom) {
            develop.push(Glow);
        }
        if (final_view && full && !early_contacts) || self.inspect == Inspection::Obscurance {
            develop.push(Open);
        }
        if !compact && (final_view || self.inspect == Inspection::Exposure) {
            develop.push(Region);
        }
        graph.add(Pass::Develop, &develop, &[(Display, Owned)]);
        Shot {
            film: self,
            plan: graph
                .compile(&[Display])
                .expect("the built-in film graph is complete"),
        }
    }
}

/// The ordered stages of a shot.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    World,
    Surface,
    Tiles,
    Spans,
    Indirect,
    Reflection,
    Air,
    Combine,
    Temporal,
    Bloom,
    Obscurance,
    Meter,
    Guide,
    Region,
    Develop,
}

/// Logical images. The world inputs and temporal history survive graph execution.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Image {
    Environment,
    History,
    Shadows,
    Raw,
    Depth,
    Surface,
    Tiles,
    Spans,
    Bounce,
    Gloss,
    Air,
    Illuminated,
    Resolved,
    Coverage,
    Glow,
    Open,
    Brightness,
    Guide,
    Region,
    Display,
}

/// A size and format class. Images in distinct classes never share a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scratch {
    /// Scene-resolution RGBA16F normals and depth or contact-shaded light.
    Geometry,
    /// RG16F near and far depths over 4 × 4 pixels.
    Tiles,
    /// RG16F near and far depths over 16 × 16 pixels.
    Spans,
    /// Reduced-resolution RGBA16F lighting.
    Field,
    /// Scene-resolution RG16F obscurance and depth.
    Contacts,
    /// RG16F local exposure, at most 256 by 64.
    Cells,
}

impl Scratch {
    /// Dimensions for the current scene and display. No zero-sized textures.
    pub fn size(self, film: Film, scene: [u32; 2], display: [u32; 2]) -> [u32; 2] {
        match self {
            Self::Field => scene.map(|v| v.div_ceil(film.reduction()).max(1)),
            Self::Tiles => scene.map(|v| v.div_ceil(4).max(1)),
            Self::Spans => scene.map(|v| v.div_ceil(16).max(1)),
            Self::Geometry | Self::Contacts => scene.map(|v| v.max(1)),
            Self::Cells => [
                display[0]
                    .saturating_mul(64)
                    .div_ceil(display[1].max(1))
                    .clamp(1, 256),
                64,
            ],
        }
    }

    /// Bytes per allocated pixel.
    pub const fn stride(self) -> u64 {
        match self {
            Self::Geometry | Self::Field => 8,
            Self::Tiles | Self::Spans | Self::Contacts | Self::Cells => 4,
        }
    }
}

/// A compiled frame and its target requirements.
#[derive(Debug, Clone)]
pub struct Shot {
    /// Settings at compilation.
    pub film: Film,
    /// Reachable passes, required images and transient storage.
    pub plan: Plan<Pass, Image, Scratch>,
}

impl Shot {
    /// Test if this stage is reachable.
    pub fn has(&self, pass: Pass) -> bool {
        self.plan.steps().iter().any(|s| s.pass == pass)
    }

    /// Any transport pass that samples the world-space light field.
    pub fn needs_probes(&self) -> bool {
        self.has(Pass::Indirect) || self.has(Pass::Reflection) || self.has(Pass::Air)
    }

    /// Include ambient obscurance in the HDR image accumulated by the view.
    pub fn early_contacts(&self) -> bool {
        self.plan
            .steps()
            .iter()
            .any(|s| s.pass == Pass::Combine && s.reads.contains(&Image::Open))
    }

    /// Bytes in the transient pool, excluding history and three-rs owned images.
    pub fn scratch_bytes(&self, scene: [u32; 2], display: [u32; 2]) -> u64 {
        self.plan
            .slots()
            .iter()
            .map(|s| {
                let [w, h] = s.size(self.film, scene, display);
                u64::from(w) * u64::from(h) * s.stride()
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_scattering_keeps_the_camera_and_shadow_transform_intact() {
        let volume = SunlitRoom {
            min: [-2., 4., 10.],
            max: [3., 7., 18.],
            extension_xz: Some([-1., 7., 1., 10.]),
            density: 0.03,
            floor_albedo: [0.36, 0.18, 0.08],
        };
        let mut params = [[1.; 4]; 16];
        volume.write(&mut params, Pass::Air);
        assert_eq!(params[2], [1., 1., 1., 0.03]);
        assert_eq!(params[0], [1., 1., 4., 7.]);
        assert_eq!(params[5], [1., 1., 1., -1.]);
        assert_eq!(params[6], [7., 1., 10., 1.]);
        // Each pass receives a fresh copy of the frame parameters.
        params = [[1.; 4]; 16];
        volume.write(&mut params, Pass::Indirect);
        assert_eq!(params[6][..3], [1.; 3]);
        assert_eq!(
            [params[2][3], params[5][3], params[6][3]],
            volume.floor_albedo
        );
        assert_eq!(params[4][3], 1., "preserve inspection mode");
        assert_eq!(params[10], [-2., 10., 3., 18.]);
        assert_eq!(params[12..], [[1.; 4]; 4]);
        for extension_xz in [None, Some([1., 1., 1., 2.]), Some([0., 0., 1., f32::NAN])] {
            SunlitRoom {
                extension_xz,
                ..volume
            }
            .write(&mut params, Pass::Air);
            assert_eq!(params[5][3], 0.);
            assert_eq!(params[6][..3], [0.; 3]);
            assert_eq!(params[10], [-2., 10., 3., 18.]);
        }
        for invalid in [
            SunlitRoom::default(),
            SunlitRoom {
                max: volume.min,
                ..volume
            },
            SunlitRoom {
                density: f32::NAN,
                ..volume
            },
        ] {
            params[2][3] = 1.;
            invalid.write(&mut params, Pass::Air);
            assert_eq!(params[2][3], 0.);
            assert_eq!(params[0][2..], [0., 0.]);
        }
    }

    #[test]
    fn compact_development_keeps_contacts_and_resolve_without_a_pyramid() {
        for temporal in [false, true] {
            for inspect in [Inspection::Final, Inspection::Exposure, Inspection::Bloom] {
                let shot = Film {
                    inspect,
                    ..Film::default()
                }
                .compile_for_adapter(temporal, true);
                for pass in [Pass::Bloom, Pass::Meter, Pass::Guide, Pass::Region] {
                    assert!(!shot.has(pass));
                }
                assert!(shot.has(Pass::Develop));
                let final_view = inspect == Inspection::Final;
                assert_eq!(shot.has(Pass::Obscurance), final_view);
                assert_eq!(shot.has(Pass::Temporal), temporal && final_view);
                assert_eq!(shot.early_contacts(), temporal && final_view);
            }
        }
    }

    #[test]
    fn stages_feed_history_before_develop_and_reuse_meter() {
        for tier in [
            None,
            Some(Tier::Low),
            Some(Tier::Medium),
            Some(Tier::High),
            Some(Tier::Ultra),
        ] {
            let shot = Film {
                tier,
                ..Film::default()
            }
            .compile(true);
            assert_eq!(shot.has(Pass::Reflection), tier >= Some(Tier::High));
            assert_eq!(shot.has(Pass::Surface), tier >= Some(Tier::Medium));
            assert_eq!(shot.has(Pass::Obscurance), tier != Some(Tier::Low));
            assert!(shot.has(Pass::Temporal));
            let develop = shot.plan.steps().last().unwrap();
            assert!(develop.reads.contains(&Image::Coverage));
            assert_eq!(
                shot.plan.slot(Image::Brightness),
                shot.plan.slot(Image::Region)
            );
            assert_ne!(shot.plan.slot(Image::Guide), shot.plan.slot(Image::Region));
            assert_eq!(shot.plan.steps().first().unwrap().pass, Pass::World);
            assert_eq!(shot.plan.steps().last().unwrap().pass, Pass::Develop);
        }
    }

    #[test]
    fn exactly_one_pass_shades_contacts_at_the_matching_resolution() {
        use Image::{Illuminated, Open, Raw, Resolved};
        let high = Film {
            tier: Some(Tier::High),
            ..Film::default()
        };
        for (film, temporal, consumer) in [
            (Film::default(), true, Some(Pass::Combine)),
            (high, true, Some(Pass::Combine)),
            (
                Film {
                    shafts: false,
                    reflections: false,
                    indirect: false,
                    ..high
                },
                true,
                Some(Pass::Combine),
            ),
            (high, false, Some(Pass::Combine)),
            (Film::default(), false, Some(Pass::Develop)),
            (
                Film {
                    inspect: Inspection::Obscurance,
                    ..high
                },
                true,
                Some(Pass::Develop),
            ),
            (
                Film {
                    tier: Some(Tier::Low),
                    ..high
                },
                true,
                None,
            ),
        ] {
            let shot = film.compile(temporal);
            let steps = shot.plan.steps();
            let consumers: Vec<_> = steps
                .iter()
                .filter(|s| s.reads.contains(&Open))
                .map(|s| s.pass)
                .collect();
            assert_eq!(consumers, consumer.as_slice());
            if shot.early_contacts() {
                if temporal {
                    let resolve = steps.iter().find(|s| s.pass == Pass::Temporal).unwrap();
                    assert_eq!(resolve.reads[0], Illuminated);
                    assert_eq!(steps.last().unwrap().reads[0], Resolved);
                } else {
                    assert_eq!(steps.last().unwrap().reads[0], Illuminated);
                }
                if shot.has(Pass::Surface) {
                    assert!(shot.plan.slot(Illuminated).is_some());
                    assert_ne!(shot.plan.slot(Illuminated), shot.plan.slot(Image::Surface));
                } else {
                    let combine = steps.iter().find(|s| s.pass == Pass::Combine).unwrap();
                    assert_eq!(combine.reads, [Raw, Open]);
                    assert!(shot.plan.slot(Illuminated).is_some());
                }
            }
        }
    }

    #[test]
    fn single_effect_inspection_prunes_the_other_passes() {
        let shot = Film {
            inspect: Inspection::Reflection,
            ..Film::default()
        }
        .compile(true);
        assert_eq!(
            shot.plan.steps().iter().map(|s| s.pass).collect::<Vec<_>>(),
            [
                Pass::World,
                Pass::Surface,
                Pass::Tiles,
                Pass::Spans,
                Pass::Reflection,
                Pass::Combine,
                Pass::Develop
            ]
        );
        assert_eq!(
            shot.scratch_bytes([641, 481], [1920, 1080]),
            641 * 481 * 16 + 161 * 121 * 12 + 41 * 31 * 4
        );
        assert!(shot.needs_probes());
        for inspect in [Inspection::Normals, Inspection::Depth] {
            let shot = Film {
                inspect,
                ..Film::default()
            }
            .compile(true);
            assert!(shot.has(Pass::Surface));
            assert!(!shot.needs_probes());
        }
        let raw = Film {
            inspect: Inspection::Radiance,
            ..Film::default()
        }
        .compile(false);
        assert_eq!(raw.plan.steps().len(), 2);
        assert_eq!(raw.scratch_bytes([10; 2], [10; 2]), 0);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "gpu/glow/filter.rs"]
mod glow_filter;

#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) mod shaders {
    pub const SURFACE: &str = concat!(
        include_str!("gpu/optics/view.wgsl"),
        include_str!("gpu/optics/surface.wgsl")
    );
    pub const RANGE: &str = include_str!("gpu/optics/range.wgsl");
    pub const INDIRECT: &str = concat!(
        include_str!("gpu/optics/material.wgsl"),
        include_str!("gpu/optics/view.wgsl"),
        include_str!("gpu/optics/field.wgsl"),
        include_str!("gpu/optics/sun.wgsl"),
        include_str!("gpu/optics/indirect.wgsl")
    );
    pub const REFLECTION: &str = concat!(
        include_str!("gpu/optics/material.wgsl"),
        include_str!("gpu/optics/view.wgsl"),
        include_str!("gpu/optics/field.wgsl"),
        include_str!("gpu/optics/reflection.wgsl")
    );
    pub const AIR: &str = concat!(
        include_str!("gpu/optics/view.wgsl"),
        include_str!("gpu/optics/field.wgsl"),
        include_str!("gpu/optics/sun.wgsl"),
        include_str!("gpu/optics/air.wgsl")
    );
    pub const COMBINE: &str = concat!(
        include_str!("gpu/optics/material.wgsl"),
        include_str!("gpu/contacts.wgsl"),
        include_str!("gpu/optics/view.wgsl"),
        include_str!("gpu/optics/combine.wgsl")
    );

    pub const SHADE: &str = concat!(
        include_str!("gpu/optics/material.wgsl"),
        include_str!("gpu/contacts.wgsl"),
        include_str!("gpu/shade.wgsl")
    );
    pub const LOCAL: &str = concat!(
        include_str!("gpu/optics/material.wgsl"),
        include_str!("gpu/contacts.wgsl"),
        include_str!("gpu/local.wgsl"),
        include_str!("gpu/develop.wgsl")
    );
    pub const DEVELOP: &str = concat!(
        include_str!("gpu/optics/material.wgsl"),
        include_str!("gpu/contacts.wgsl"),
        include_str!("gpu/exposure.wgsl"),
        include_str!("gpu/develop.wgsl")
    );

    #[test]
    fn validate_fullscreen_programs() {
        use naga::valid::{Capabilities, ValidationFlags, Validator};
        let surface = SURFACE.replace("depth_multisampled_2d", "depth_2d");
        for program in [
            SURFACE,
            &surface,
            RANGE,
            INDIRECT,
            REFLECTION,
            AIR,
            COMBINE,
            SHADE,
            DEVELOP,
            LOCAL,
            include_str!("gpu/meter.wgsl"),
            include_str!("gpu/region.wgsl"),
            include_str!("gpu/occlusion.wgsl"),
            &include_str!("gpu/occlusion.wgsl").replace("depth_multisampled_2d", "depth_2d"),
        ] {
            let source = format!("
                @group(0) @binding(0) var input_texture:texture_2d<f32>;
                @group(0) @binding(1) var input_sampler:sampler;
                @group(0) @binding(2) var<uniform> params:array<vec4<f32>,16>;
                @group(0) @binding(3) var history_texture:texture_2d<f32>;
                {program}
                @fragment fn main(@location(0) uv:vec2<f32>)->@location(0) vec4<f32> {{return effect(uv);}}
            ");
            let module = naga::front::wgsl::parse_str(&source)
                .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
            Validator::new(ValidationFlags::all(), Capabilities::empty())
                .validate(&module)
                .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
        }
    }
}
