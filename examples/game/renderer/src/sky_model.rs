//! World-space cloud phases and local atmospheric visibility.
//! Prepare periodic phase offsets in double precision before passing to WGSL.

use distributed_game_world::weather::clouds::CloudscapeSpec;

pub(crate) const GRAIN_PHASES: usize = 6;
const COVER_PERIOD: f64 = 52_428.8;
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
#[derive(Clone, Copy, Debug)]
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
    (fraction(seed) - fraction(game_sim::mobpit::DEFAULT_SEED)) * COVER_PERIOD
}

/// Coverage UV offset and the six grain coordinates. Each is already in
/// texture cycles, wrapped independently to retain the exact wavelengths.
/// The extra drift in the fine erosion layers matches the shader's original
/// shear rates. Local ray positions are added after the floating-origin split.
pub(crate) fn background(
    observer: [f64; 3],
    flow: [f64; 3],
    seed: u32,
) -> ([f32; 4], [[f32; 4]; GRAIN_PHASES]) {
    let seed_shift = [
        seeded_offset(seed, 0xe3a7_44d1),
        0.,
        seeded_offset(seed, 0x17fd_08a9),
    ];
    let origin = std::array::from_fn::<_, 3, _>(|i| observer[i] + flow[i] + seed_shift[i]);
    let wrap = |v: f64| v.rem_euclid(1.) as f32;
    let cover = [
        wrap((origin[0] + 0.48 * origin[1]) / COVER_PERIOD),
        wrap((origin[2] - 0.41 * origin[1]) / COVER_PERIOD),
        0.,
        0.,
    ];
    let phase = |v: [f64; 3], scale: [f64; 3]| {
        [
            wrap(v[0] * scale[0]),
            wrap(v[1] * scale[1]),
            wrap(v[2] * scale[2]),
            0.,
        ]
    };
    let extra = |factor: f64| std::array::from_fn::<_, 3, _>(|i| origin[i] + flow[i] * factor);
    let [a, b, c] = extra(0.09);
    let [d, e, f] = extra(0.19);
    let grain = [
        phase(origin, [1. / 4480.; 3]),
        phase(
            [origin[2], origin[0], origin[1]],
            [0.000147, 0.000096, 0.000168],
        ),
        phase(origin, [1. / 1320.; 3]),
        phase([b, c, a], [1. / 345.; 3]),
        phase([f, d, e], [1. / 94.; 3]),
        phase(extra(0.092), [1. / 34.; 3]),
    ];
    (cover, grain)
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
    [clear * close, fade * close, light * (1. - 0.2 * near_boss)]
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn background_phases_follow_the_same_world_point_across_signed_room_cuts() {
        let seed = 0xdead_beef;
        let flow = [52_380.4, 3.2, -92_111.8];
        let displacement = [40., 2., -40.];
        for origin in [
            [-40_000_000., 1.5, 40_000_000.],
            [40_000_000., -2.2, -40_000_000.],
        ] {
            let translated = std::array::from_fn(|i| origin[i] + displacement[i]);
            let (cover_a, grain_a) = background(origin, flow, seed);
            let (cover_b, grain_b) = background(translated, flow, seed);
            let [x, y, z] = displacement;
            let mask_delta = [(x + 0.48 * y) / COVER_PERIOD, (z - 0.41 * y) / COVER_PERIOD];
            for i in 0..2 {
                assert!(
                    difference(cover_a[i].into(), f64::from(cover_b[i]) - mask_delta[i], 1.) < 1e-6
                );
            }
            let detail_delta = [
                displacement.map(|v| v / 4480.),
                [z * 0.000147, x * 0.000096, y * 0.000168],
                displacement.map(|v| v / 1320.),
                [y / 345., z / 345., x / 345.],
                [z / 94., x / 94., y / 94.],
                displacement.map(|v| v / 34.),
            ];
            for i in 0..GRAIN_PHASES {
                for j in 0..3 {
                    assert!(
                        difference(
                            grain_a[i][j].into(),
                            f64::from(grain_b[i][j]) - detail_delta[i][j],
                            1.
                        ) < 1e-6
                    );
                }
            }
            assert_ne!(
                background(origin, flow, seed),
                background(origin, flow, seed ^ 1)
            );
        }
    }

    #[test]
    fn fog_and_light_follow_local_conditions_and_preserve_boss_scaling() {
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
        assert_eq!(boss[1], 35.);
        assert!((boss[2] - 0.88).abs() < 1e-9);
    }
}
