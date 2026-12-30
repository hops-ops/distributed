use super::*;

// Perspective looking down -Z, ninety degree vertical FOV.
const CAMERA: [f32; 16] = [
    0.6, 0., 0., 0., 0., 1., 0., 0., 0., 0., -1., -1., 0., 0., -0.1, 0.,
];

fn at([x, y, z]: [f32; 3]) -> LocalLight {
    LocalLight {
        air_range: 1.,
        ..LocalLight::point([x, y, z], 2., [1.; 3])
    }
}

#[test]
fn depth_pruning_keeps_air_in_front_of_and_behind_translucent_surfaces() {
    let mut frame = Frame::default();
    let mut near = at([0., 0., -6.]);
    near.layers = 1;
    let mut far = at([0., 0., -48.]);
    far.layers = 2;
    let lights = [near, far].into_iter().chain([at([-14., -5., -13.]); 8]);
    frame.prepare(CAMERA, [0.; 3], lights, 0, Mode::Clustered);
    assert!(!frame.direct());
    let ids = |p, mask, air| {
        frame
            .candidates(p, mask, air)
            .map(|l| l.layers)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids([0., 0., -6.], 3, false), [1]);
    assert_eq!(ids([0., 0., -48.], 3, false), [2]);
    assert_eq!(ids([0., 0., -48.], 1, false), []);
    assert_eq!(ids([0., 0., -48.], 3, true), [1, 2]);
    assert_eq!(ids([0., 0., -6.], 1, true), [1]);
}

#[test]
fn projection_keeps_every_contributor_across_planes_jitter_and_camera_roll() {
    let mut state = 1943_u32;
    let mut sample = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 8) as f32 / 8388608. - 1.
    };
    let mut moved = CAMERA;
    moved[8] = 0.02;
    moved[9] = -0.03;
    moved.swap(0, 4);
    moved.swap(1, 5);
    moved[1] = -moved[1];
    for view in [CAMERA, moved] {
        let projection = Projection::new(view);
        let mut tested = 0;
        for k in 0..30000 {
            let (x, y, r) = (sample(), sample(), (sample() + 1.) * 9. + 0.01);
            let z = [0.01, 8., 16., 120., 212., 0.1 + (sample() + 1.) * 35.][k % 6];
            let p = [x * z, y * z, -z];
            let q = projection.center(p);
            if q[0].abs() > q[2] || q[1].abs() > q[2] {
                continue;
            }
            let mut dir = [sample(), sample(), sample()];
            let len = dir
                .into_iter()
                .map(|v| v * v)
                .sum::<f32>()
                .sqrt()
                .max(0.001);
            for v in &mut dir {
                *v *= r / len;
            }
            let lamp = std::array::from_fn(|i| p[i] + dir[i]);
            let bounds = projection.bounds(projection.center(lamp), r).unwrap();
            assert!(
                bounds.contains(projection.cell(p), false),
                "{p:?}, {lamp:?} r={r} box={bounds:?}"
            );
            tested += 1;
        }
        assert!(tested > 20000);
    }
}

#[test]
fn visibility_matches_full_intervals_at_lens_and_eye_boundaries() {
    // A sphere can miss a shifted lens's outer plane yet overlap an
    // interior tile plane. Only testing the outer edges would drop it.
    let mut shifted = CAMERA;
    shifted[0] = 0.0001;
    shifted[8] = -1.;
    shifted[9] = 1.5;
    assert!(Projection::new(shifted).visible([1., 0., 0.25], 1.));

    for view in [CAMERA, shifted, [0.; 16]] {
        let projection = Projection::new(view);
        for w in [-1.001_f32, -1., -0.25, 0., 0.25, 1., 8., 250.] {
            for radius in [0.001, 1., 20.] {
                for step in -32..=32 {
                    let x = (w.abs() + radius) * step as f32 / 16.;
                    for center in [[x, 0., w], [0., x, w], [x, -x, w]] {
                        assert_eq!(
                            projection.visible(center, radius),
                            projection.bounds(center, radius).is_some(),
                            "center={center:?}, radius={radius}, view={view:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn overflow_falls_back_per_cell_in_stable_source_order() {
    let mut frame = Frame::default();
    let lights: Vec<_> = (0..CELL_CAPACITY + 1)
        .map(|i| {
            let mut l = at([0., 0., -10.]);
            l.custom[0] = i as f32;
            l
        })
        .chain([at([-9., 1., -21.])])
        .collect();
    for (mode, n) in [(Mode::Clustered, lights.len()), (Mode::ForceOverflow, 3)] {
        let source = &lights[lights.len() - n..];
        frame.prepare(CAMERA, [0.; 3], source.iter().copied(), 0, mode);
        let stats = frame.stats();
        assert!(stats.surface.overflows > 0 && stats.air.overflows > 0);
        for air in [false, true] {
            let here = frame.candidates([0., 0., -10.], 1, air);
            assert!(here.map(|l| l.custom).eq(source.iter().map(|l| l.custom)));
            assert_eq!(frame.candidates([-9., 1., -21.], 1, air).count(), 1);
        }
    }
}

#[test]
fn bounded_upload_rejects_invalid_and_hidden_sources_and_preserves_selected_order() {
    let mut frame = Frame::default();
    let near = at([0., 0., -1.]);
    frame.prepare(
        CAMERA,
        [0.; 3],
        [
            at([0., 0., 5.]),
            at([10., 0., -1.]),
            at([f32::INFINITY, 0., -1.]),
            LocalLight { range: -1., ..near },
            LocalLight { layers: 0, ..near },
            at([0., 0., -4.]),
            at([0., 0., -7.]),
            near,
            at([0., 0., -6.]),
        ],
        2,
        Mode::Clustered,
    );
    let stats = frame.stats();
    assert_eq!((stats.sources, stats.active, stats.rejected), (9, 2, 2));
    assert_eq!(stats.upload_bytes as usize, HEADER_BYTES + 2 * LIGHT_BYTES);
    assert!(frame
        .candidates(near.position, 1, false)
        .map(|l| l.position[2])
        .eq([-4., -1.]));
    frame.prepare(
        CAMERA,
        [0.; 3],
        [near; MAX_LIGHTS + 11],
        usize::MAX,
        Mode::Exhaustive,
    );
    assert_eq!(frame.len(), MAX_LIGHTS);
    assert_eq!(frame.stats().rejected, 11);
    frame.prepare(CAMERA, [0.; 3], [], 0, Mode::Clustered);
    assert!(frame.is_empty());
    assert_eq!(frame.stats().upload_bytes, HEADER_BYTES as u32);
}

#[test]
fn budget_considers_lateral_distance_and_fades_only_the_cutoff() {
    let mut frame = Frame::with_budget_fade();
    let mut dim = at([0., 0., -6.]);
    let off_axis = at([7., 0., -5.]);
    let brightest = at([0., 0., -2.]);
    let all = [off_axis, dim, brightest];
    frame.prepare(CAMERA, [0.; 3], all, 2, Mode::Clustered);
    assert_eq!(frame.lights[0].light.position, dim.position);
    assert_eq!(frame.lights[1].light.power, [1.; 3]);

    dim.position = [0., 0., -8.3];
    frame.prepare(
        CAMERA,
        [0.; 3],
        [off_axis, dim, brightest],
        2,
        Mode::Exhaustive,
    );
    let relative = frame.lights[0].light.power[0];
    assert!(relative > 0. && relative < 0.1);
    frame.prepare(CAMERA, [0.; 3], [dim; 20], 2, Mode::Clustered);
    assert!(frame.lights.iter().all(|v| v.light.power == dim.power));
}

#[test]
fn repeated_budget_trims_keep_earliest_ties_and_fade_from_the_strongest_reject() {
    let mut frame = Frame::with_budget_fade();
    let scores = [8., 4., 5., 4., 5., 3., 2., 7., 5., 4., 7., 7., 6.];
    let lamps = scores.iter().enumerate().map(|(i, score)| LocalLight {
        custom: [i as f32, 0.],
        power: [25. * score; 3], // 9 + distance² = 25
        ..at([0., 0., -4.])
    });
    for (budget, powers) in [
        (3, &[200., 0., 0.][..]),           // cutoff 7, first two ties survive
        (4, &[200., 87.5, 87.5, 87.5][..]), // cutoff 6, half gain at 7
    ] {
        frame.prepare(CAMERA, [0.; 3], lamps.clone(), budget, Mode::Clustered);
        assert_eq!(frame.rejected as usize, scores.len() - budget);
        assert_eq!(frame.len(), budget);
        for (i, visible) in frame.lights.iter().enumerate() {
            assert_eq!(visible.light.custom[0], [0., 7., 10., 11.][i]);
            assert_eq!(visible.light.power, [powers[i]; 3]);
        }
    }
}

#[test]
fn packed_lights_match_fragment_decoding() {
    let mut frame = Frame::default();
    let mut spot = at([1., 2., -10.]);
    spot.shape = Shape::Spot {
        direction: [0., -1., 0.],
        inner: 0.95,
        outer: 0.7,
    };
    spot.layers = 0xa000_0001;
    spot.custom = [0.25, -4.];
    let panel = LocalLight {
        shape: Shape::Rectangle {
            normal: [1., 0., 0.],
            half: [0.5, 0.3],
        },
        air_range: 0.,
        ..spot
    };
    frame.prepare(CAMERA, [0.; 3], [spot, panel], 0, Mode::ForceOverflow);
    let word = |i: usize| u32::from_le_bytes(frame.data[4 * i..4 * i + 4].try_into().unwrap());
    assert_eq!(
        [word(16), word(17), word(18), word(19)],
        [2, CELL_WORDS as u32, 1, 0]
    );
    let start = HEADER_BYTES / 4;
    let next = start + LIGHT_BYTES / 4;
    assert_eq!(word(start + 7), spot.layers);
    assert_eq!(word(start + 11), 1);
    assert_eq!(word(next + 11), 2);
    assert_eq!(word(start + 12), 0.95_f32.to_bits());
    assert_eq!(word(next + 13), 0.3_f32.to_bits());
    assert_eq!(word(next + 15), (-4_f32).to_bits());
    for (i, offset) in [start, next].into_iter().enumerate() {
        let [x, y, _, _, u, v, _, _] = frame.lights[i].air.words();
        assert_eq!(word(offset + 18).to_le_bytes(), [x, y, u, v]);
        assert_eq!(word(offset + 19), frame.lights[i].light.air_range.to_bits());
    }
    assert!(frame.has_air());
    frame.prepare(CAMERA, [0.; 3], [panel], 0, Mode::Clustered);
    assert!(!frame.has_air());
    assert!(frame.direct());
}
