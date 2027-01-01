//! World-space cloud phases and local atmospheric visibility.
//! Prepare periodic phase offsets in double precision before passing to WGSL.

use distributed_game_world::weather::clouds::CloudscapeSpec;

/// After how many metres the noise of the clouds repeats itself: regions of
/// moist air, heaps, their billows, curls and frays, and the ice far above.
pub(crate) const PERIODS: [f64; 6] = [7400., 1730., 1010., 370., 110., 12_000.];
/// The second noise octave carries the main cloud cells and their shadows.
pub(crate) const CELL_DRIFT: f64 = 1.05;
/// The effective height of the main cloud cells for panorama reprojection.
const CLOUD_REFERENCE_HEIGHT: f64 = 370.;
const SEED_RANGE: f64 = 52_428.8;
// The storm grain wavelengths are 168, 62 and 15 metres. This is their
// least common multiple, allowing one continuous wrapped advection phase.
const STORM_PERIOD: f64 = 26_040.;

/// Art-directed families share the numerical cloudscape's development,
/// spacing and alignment controls. They modify the painted volume only;
/// the world front continues to determine surface weather and discharges.
pub(crate) fn cloudscape(index: u8, seed: u32) -> Option<(CloudscapeSpec, f32)> {
    let (spacing, development, streets, shelf, cirrus, ripples, stratus, cover) = match index {
        1 => (640., 0.96, 0.15, 0.36, 0.20, 0.10, 0.04, 0.65),
        2 => (762., 0.27, 0.70, 0.19, 0.15, 0.91, 0.68, 0.62),
        3 => (360., 0.46, 0.96, 0.00, 0.16, 0.15, 0.00, 0.58),
        4 => (1360., 0.72, 0.42, 0.86, 0.32, 0.29, 0.48, 0.76),
        _ => return None,
    };
    let angle = game_sim::grid::unit(distributed_game_world::variation(seed ^ 0xc10d_51a9));
    let spec = CloudscapeSpec {
        bearing: 159. + f64::from(angle) * 72.,
        spacing,
        development,
        streets,
        shelf,
        cirrus,
        ripples,
        stratus,
        ..CloudscapeSpec::default()
    };
    Some((spec, cover))
}

/// The authoring controls edit an entire formation at a time. Upload the
/// new parameters only at a panorama boundary, including the optical terms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CloudProfile([f32; 5]);

impl CloudProfile {
    pub(crate) fn defaults(spec: &CloudscapeSpec) -> [f32; 5] {
        [
            spec.bearing as f32,
            spec.spacing as f32,
            1.,
            1.,
            spec.cirrus as f32,
        ]
    }

    pub(crate) fn read(family: u8, input: &[f32]) -> Result<Option<Self>, String> {
        if input.is_empty() {
            return Ok(None);
        }
        let Ok(values) = <[f32; 5]>::try_from(input) else {
            return Err("Expected five cloud settings".into());
        };
        let ranges = [0.0..=360., 180.0..=1800., 0.1..=1.6, 0.4..=1.6, 0.0..=1.0];
        if !(1..=4).contains(&family) || !ranges.iter().zip(values).all(|(r, v)| r.contains(&v)) {
            return Err("Invalid cloud family or settings outside the supported range".into());
        }
        Ok(Some(Self(values)))
    }

    pub(crate) fn apply(self, spec: &mut CloudscapeSpec) -> [f32; 4] {
        let [bearing, spacing, density, height, wisps] = self.0;
        spec.bearing = bearing.into();
        spec.spacing = spacing.into();
        spec.cirrus = wisps.into();
        // Extinction and light probe distances use physical metres.
        let depth = 478. * height;
        [density, depth, 1. / depth, 0.]
    }
}

fn seeded_offset(seed: u32, salt: u32) -> f64 {
    let fraction = |s| f64::from(distributed_game_world::variation(s ^ salt) >> 8) / 16_777_216.;
    (fraction(seed) - fraction(game_sim::mobpit::DEFAULT_SEED)) * SEED_RANGE
}

/// Translate the main cloud cells at the live front's speed. A player joining
/// later samples the same column of air. Keep the epoch-sized displacement in
/// f64 until each octave has been wrapped or two shadow origins subtracted.
pub(crate) fn live_flow([x, z]: [f64; 2], seconds: f64) -> [f64; 3] {
    let travel = -distributed_game_world::ecology::SPEED * seconds / CELL_DRIFT;
    [travel * x, travel * 0.008, travel * z]
}

/// The camera-relative displacement of a complete page's capture, in metres.
/// Subtract the epoch-sized positions in f64 before encoding the shader view.
pub(crate) fn cloud_view(now: [f64; 3], captured: [f64; 3], eye_height: f64) -> [f32; 4] {
    [
        (now[0] - captured[0]) as f32,
        (now[1] - captured[1]) as f32,
        (now[2] - captured[2]) as f32,
        (CLOUD_REFERENCE_HEIGHT - eye_height).max(1.) as f32,
    ]
}

/// Authored spiral rotation repeats exactly every 4096 seconds (49 turns).
pub(crate) fn authored_clock(seconds: f64) -> f32 {
    seconds.rem_euclid(4096.) as f32
}

/// Where the observer stands in the noise of each period, in cycles, and what
/// part of a cycle a metre is. The finer ones drift faster, so that the clouds
/// change while they pass. Each is wrapped here, where a world far from its
/// origin still has the digits for it.
pub(crate) fn drift(observer: [f64; 3], flow: [f64; 3], seed: u32) -> [[f32; 4]; PERIODS.len()] {
    let start = [
        seeded_offset(seed, 0xe3a7_44d1),
        0.,
        seeded_offset(seed, 0x17fd_08a9),
    ];
    std::array::from_fn(|i| {
        let faster = 1. + (CELL_DRIFT - 1.) * i as f64;
        let at = |k: usize| {
            let along = observer[k] + flow[k] * faster + start[k];
            (along / PERIODS[i]).rem_euclid(1.) as f32
        };
        [at(0), at(1), at(2), (1. / PERIODS[i]) as f32]
    })
}

/// Vertical displacement in metres and rotating-deck phase in radians.
/// The Unix epoch never crosses the f32 shader boundary as an absolute time.
pub(crate) fn storm(seconds: f64) -> [f32; 2] {
    [
        (-1.4 * seconds).rem_euclid(STORM_PERIOD) as f32,
        (0.18 * seconds).rem_euclid(std::f64::consts::TAU) as f32,
    ]
}

/// Grain offsets in the moving live band's horizontal basis. The front
/// visible to the camera can change lane or period without changing the
/// world-space texture phase. Only bounded offsets cross the GPU boundary.
pub(crate) fn storm_noise_origin(observer: [f64; 2], heading: [f64; 2], seconds: f64) -> [f32; 2] {
    let [across, along] = distributed_game_world::ecology::front_axes([0.; 2], heading, observer);
    [
        along.rem_euclid(STORM_PERIOD) as f32,
        (across - distributed_game_world::ecology::SPEED * seconds).rem_euclid(STORM_PERIOD) as f32,
    ]
}

/// Scene fog start, fade distance and the environmental light multiplier.
/// Keep the grid's established clear, rain and storm endpoints, with a
/// smooth blend driven by the actual local weather and boss proximity.
pub(crate) fn visibility(
    rain: f64,
    snow: f64,
    storm: f64,
    fog: f64,
    boss_distance: u8,
) -> [f64; 3] {
    let wet = (rain / 0.79).max(snow / 0.90).clamp(0., 1.);
    let tempest = storm.clamp(0., 1.);
    let mist = ((fog - 0.16) / 0.73).clamp(0., 1.);
    let mist = mist * mist * (3. - 2. * mist);
    let mix = |a, b, t| a + (b - a) * t;
    let clear = mix(mix(mix(36., 16., wet), 12., tempest), 7., mist);
    let fade = mix(mix(mix(70., 40., wet), 34., tempest), 20., mist);
    let light = mix(mix(mix(1.1, 0.8, wet), 0.7, tempest), 0.76, mist);
    let near_boss = (1. - f64::from(boss_distance) / 6.).clamp(0., 1.);
    let close = 1. - 0.5 * near_boss;
    // The haze begins sooner near a boss, but what is large stays in sight.
    let end = clear + fade;
    [
        clear * close,
        end - clear * close,
        light * (1. - 0.2 * near_boss),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atmospheric_shaders_validate_in_both_sky_paths() {
        // The renderer supplies the vertex hook interface and panorama buffer
        // layout. The shader bodies here are the actual production sources.
        let hooks = r#"
struct Uniforms {camera:vec4<f32>,view:mat4x4<f32>};
struct VertexOut {
    local_position:vec3<f32>, position:vec3<f32>, normal:vec3<f32>,
    view_position:vec3<f32>, clip:vec4<f32>
};
@group(0) @binding(0) var<uniform> u:Uniforms;
var<private> fragment_surface:VertexOut;
@group(1) @binding(1) var<storage,read> sky_pages:array<u32>;
const CLOUD_SIZE=vec2(2048,384);
const AIR_START=2359296u;
const RIDGE_START=2388096u;
const RIDGE_SIZE=vec2(4096,320);
const RIDGE_TOP=.34;
const SUN_SIDES=vec4(-1.92,-.64,.64,1.92);
"#;
        let sky = [
            hooks,
            include_str!("render/climate.wgsl"),
            include_str!("render/country.wgsl"),
            include_str!("render/aurora.wgsl"),
            include_str!("render/cloud_page.wgsl"),
            include_str!("render/panorama.wgsl"),
            include_str!("render/ranges.wgsl"),
        ]
        .join("\n");
        let native = [
            sky.as_str(),
            include_str!("render/sky.wgsl"),
            include_str!("render/air.wgsl"),
            include_str!("render/water/sky.wgsl"),
        ]
        .join("\n");
        let compact = [
            sky.as_str(),
            include_str!("render/compact/sky.wgsl"),
            include_str!("render/compact/air.wgsl"),
        ]
        .join("\n");
        let shadows = [
            r#"
const OVERCAST_SIDE=64u;
const OVERCAST_STEPS=vec2<f32>(5.,40.);
const OVERCAST_START=0u;
const CLOUD_SIZE=vec2(2048,384);
"#,
            include_str!("render/cloud_page.wgsl"),
            include_str!("render/overcast.wgsl"),
        ]
        .join("\n");
        for source in [
            native.as_str(),
            compact.as_str(),
            shadows.as_str(),
            include_str!("render/cumulus.wgsl"),
        ] {
            let module = naga::front::wgsl::parse_str(source)
                .unwrap_or_else(|err| panic!("{}", err.emit_to_string(source)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .unwrap_or_else(|err| panic!("{}", err.emit_to_string(source)));
            if let Some((_, climate)) = module
                .types
                .iter()
                .find(|(_, t)| t.name.as_deref() == Some("Climate"))
            {
                let naga::TypeInner::Struct { members, span } = &climate.inner else {
                    panic!("Climate layout")
                };
                let offset = |name| {
                    members
                        .iter()
                        .find(|m| m.name.as_deref() == Some(name))
                        .unwrap()
                        .offset
                };
                // Environment's final CPU upload is overcast, beholder and
                // two page views. The compute shader appends the shadow maps.
                assert_eq!(offset("shades") - offset("overcast"), 4 * 16);
                assert_eq!(*span - offset("shades"), 8192);
                assert!(*span <= 65_536);
            };
        }
    }

    #[test]
    fn cloud_views_retain_submetre_motion_and_share_a_reference_layer() {
        use glam::DVec3;
        let epoch = 1_798_011_000.;
        let flow = |seconds| DVec3::from_array(live_flow([0.8, -0.6], seconds)) * CELL_DRIFT;
        let camera = DVec3::new(-40_000_000., 12., 40_000_000.);
        let captured = camera + flow(epoch);
        let moved = DVec3::new(0.125, 0.25, -0.5);
        let now = camera + moved + flow(epoch + 0.25);
        let view = cloud_view(now.to_array(), captured.to_array(), camera.y + moved.y);
        let expected =
            moved - DVec3::new(0.8, 0.008, -0.6) * distributed_game_world::ecology::SPEED * 0.25;
        for (actual, expected) in view[..3].iter().zip(expected.to_array()) {
            assert!((f64::from(*actual) - expected).abs() < 1e-5);
        }
        assert_eq!(
            view[3],
            (CLOUD_REFERENCE_HEIGHT - camera.y - moved.y) as f32
        );
        // Moving the coordinate origin changes neither the projected sky page
        // nor the shadow map. A flow shock rebases captured views identically.
        let rebase = DVec3::new(800., 0., -450.);
        assert_eq!(
            view,
            cloud_view(
                (now + rebase).to_array(),
                (captured + rebase).to_array(),
                camera.y + moved.y
            )
        );
        assert_eq!(authored_clock(epoch), authored_clock(epoch + 4096.));
        assert!((authored_clock(epoch + 0.25) - authored_clock(epoch) - 0.25).abs() < 1e-4);
    }

    #[test]
    fn authored_clouds_preserve_seeded_families_and_validate_complete_profiles() {
        assert!(cloudscape(0, 1).is_none());
        assert!(CloudProfile::read(0, &[]).unwrap().is_none());
        for family in 1..=4 {
            let (mut spec, _) = cloudscape(family, 51).unwrap();
            let initial = spec;
            let raw = CloudProfile::defaults(&spec);
            assert_ne!(spec.bearing, cloudscape(family, 52).unwrap().0.bearing);
            let uniform = CloudProfile::read(family, &raw)
                .unwrap()
                .unwrap()
                .apply(&mut spec);
            assert_eq!(uniform, [1., 478., 1. / 478., 0.]);
            assert_eq!(CloudProfile::defaults(&spec), raw);
            let applied = CloudProfile::read(family, &[360., 180., 0.1, 1.6, 1.])
                .unwrap()
                .unwrap()
                .apply(&mut spec);
            assert_eq!(applied[0], 0.1);
            assert_eq!(applied[1], 478. * 1.6);
            assert_eq!(
                spec,
                CloudscapeSpec {
                    bearing: 360.,
                    spacing: 180.,
                    cirrus: 1.,
                    ..initial
                }
            );
            assert!(CloudProfile::read(0, &raw).is_err());
            assert!(CloudProfile::read(family, &raw[..4]).is_err());
            for (i, bad) in [361., 179., f32::NAN, 0., f32::INFINITY]
                .into_iter()
                .enumerate()
            {
                let mut broken = raw;
                broken[i] = bad;
                assert!(CloudProfile::read(family, &broken).is_err());
            }
        }
    }

    fn difference(a: f64, b: f64, period: f64) -> f64 {
        ((a - b + period * 0.5).rem_euclid(period) - period * 0.5).abs()
    }

    #[test]
    fn storm_phase_preserves_subsecond_motion_and_all_noise_periods() {
        for period in [168., 62., 15.] {
            assert_eq!(STORM_PERIOD % period, 0.);
        }
        let epoch = 1_798_011_000.;
        let a = storm(epoch);
        let b = storm(epoch + 0.25);
        assert!((difference(a[0].into(), b[0].into(), STORM_PERIOD) - 0.35).abs() < 0.003);
        assert!((difference(a[1].into(), b[1].into(), std::f64::consts::TAU) - 0.045).abs() < 1e-6);
        let wrapped = storm(epoch + STORM_PERIOD / 1.4);
        assert!(difference(a[0].into(), wrapped[0].into(), STORM_PERIOD) < 0.003);
    }

    #[test]
    fn moving_storm_grain_retains_phase_through_lane_and_origin_changes() {
        let heading = [0.8, -0.6];
        let epoch = 1_798_011_322.125;
        let observer = [39_999_840., -39_999_840.];
        let displacement = [80., -120.];
        let next = [observer[0] + displacement[0], observer[1] + displacement[1]];
        let a = storm_noise_origin(observer, heading, epoch);
        let b = storm_noise_origin(next, heading, epoch);
        let [across, along] =
            distributed_game_world::ecology::front_axes([0.; 2], heading, displacement);
        assert!(difference(f64::from(a[0]) + along, f64::from(b[0]), STORM_PERIOD) < 0.003);
        assert!(difference(f64::from(a[1]) + across, f64::from(b[1]), STORM_PERIOD) < 0.003);
        let past = storm_noise_origin(next, heading, epoch - 0.25);
        assert!(difference(f64::from(b[1]) + 0.9, f64::from(past[1]), STORM_PERIOD) < 0.003);
    }

    #[test]
    fn a_cloud_cell_moves_with_the_live_front_even_across_the_world_clock_wrap() {
        use distributed_game_world::ecology::{PERIOD, SPEED};
        let epoch = 9_500_000. * PERIOD - 0.125;
        let heading = [-0.8, 0.6];
        let observer = [13047., 3., -18765.];
        let dt = 0.25;
        let flow = live_flow(heading, epoch);
        let next = live_flow(heading, epoch + dt);
        let mut moved = observer;
        for (axis, v) in [0, 2].into_iter().zip(heading) {
            moved[axis] += v * SPEED * dt;
            let shadow = (next[axis] - flow[axis]) * CELL_DRIFT;
            assert!((shadow + v * SPEED * dt).abs() < 1e-5);
            let a = drift(observer, flow, 7)[1][axis];
            let b = drift(moved, next, 7)[1][axis];
            assert!((a - b).abs() < 1e-6);
        }
        assert_ne!(drift(observer, flow, 7), drift(observer, next, 7));
    }

    #[test]
    fn clouds_stand_still_when_the_origin_moves_with_the_observer() {
        let seed = 0xdead_beef;
        let flow = [52_380.4, 3.2, -92_111.8];
        let step = [40., 2., -40.];
        for origin in [
            [-40_000_000., 1.5, 40_000_000.],
            [40_000_000., -2.2, -40_000_000.],
        ] {
            let a = drift(origin, flow, seed);
            let b = drift(std::array::from_fn(|i| origin[i] + step[i]), flow, seed);
            for i in 0..PERIODS.len() {
                for k in 0..3 {
                    let moved = f64::from(b[i][k]) - step[k] / PERIODS[i];
                    assert!(difference(a[i][k].into(), moved, 1.) < 1e-6);
                }
            }
            assert_ne!(a, drift(origin, flow, seed ^ 1));
        }
    }

    #[test]
    fn fog_and_light_follow_local_conditions_and_thicken_near_a_boss() {
        use distributed_game_world::weather::forecast::Preset;
        let at = |preset: Preset, distance| {
            let c = preset.conditions();
            visibility(c.rain, c.snow, c.storm, c.fog, distance)
        };
        assert_eq!(at(Preset::Clear, 6), [36., 70., 1.1]);
        for (preset, expected) in [
            (Preset::Rain, [16., 40., 0.8]),
            (Preset::Storm, [12., 34., 0.7]),
            (Preset::Fog, [7., 20., 0.76]),
        ] {
            for (a, b) in at(preset, 6).into_iter().zip(expected) {
                assert!((a - b).abs() < 1e-9);
            }
        }
        let clear = visibility(0., 0., 0., 0.015, 6);
        let approaching = visibility(0.15, 0., 0.2, 0.04, 6);
        let storm = visibility(0.8, 0., 0.9, 0.14, 6);
        assert!(clear.into_iter().zip(approaching).all(|(a, b)| a > b));
        assert!(approaching.into_iter().zip(storm).all(|(a, b)| a > b));
        let boss = at(Preset::Clear, 0);
        assert_eq!(boss[0], 18.);
        // One sees as far as elsewhere, or half a castle would be missing.
        assert_eq!(boss[0] + boss[1], 106.);
        assert!((boss[2] - 0.88).abs() < 1e-9);
    }
}
