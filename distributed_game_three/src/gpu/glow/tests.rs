use super::*;

#[test]
fn validate_bloom() {
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    let module = naga::front::wgsl::parse_str(SHADER)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(SHADER)));
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(SHADER)));

    let (_, layout) = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some("Kernel"))
        .unwrap();
    let naga::TypeInner::Struct { members, span } = &layout.inner else {
        panic!("expected bloom kernel");
    };
    assert_eq!(*span as usize, size_of::<Kernel>());
    assert!(members.iter().map(|m| m.offset as usize).eq([
        std::mem::offset_of!(Kernel, scale),
        std::mem::offset_of!(Kernel, offset),
        std::mem::offset_of!(Kernel, lower),
        std::mem::offset_of!(Kernel, upper),
        std::mem::offset_of!(Kernel, centre),
        std::mem::offset_of!(Kernel, taps),
    ]));
}

#[test]
fn compact_preserves_each_bands_gain_on_even_odd_and_tiny_frames() {
    for size in [
        [1, 1],
        [1, 17],
        [21, 1],
        [97, 137],
        [1280, 720],
        [1919, 1079],
    ] {
        let grid = half(size);
        for (full, small) in pyramid(grid, false).zip(pyramid(grid, true)) {
            let gain = |k: Kernel| k.centre + 2. * k.taps.iter().map(|tap| tap[2]).sum::<f32>();
            assert!((gain(full.kernel) - gain(small.kernel)).abs() < 1e-6);
            assert!(small.size[0] > 0 && small.size[1] > 0);
            let k = small.kernel;
            for axis in 0..2 {
                assert!(k.scale[axis].is_finite() && k.offset[axis].is_finite());
                assert!(0. <= k.lower[axis] && k.lower[axis] <= k.upper[axis]);
                assert!(k.upper[axis] <= 1.);
            }
            assert!(k.taps.iter().flatten().all(|v| v.is_finite()));
        }
    }
}

#[test]
fn desktop_frames_save_at_least_two_fifths_of_texels_and_lookups() {
    for size in [[1280, 720], [1919, 1079], [3840, 2160]] {
        let grid = half(size);
        let cost = |compact| {
            let pixels = |[x, y]: Size| x * y;
            let mut stored = pixels(grid);
            // Extraction and composite share one image.
            let mut reads = stored * if compact { 9 } else { 6 };
            for (i, Step { kernel, size }) in pyramid(grid, compact).enumerate() {
                stored += pixels(size);
                reads += pixels(size)
                    * (2 * pairs(i / 2, compact) as u32 + u32::from(kernel.centre > 0.));
            }
            (stored, reads)
        };
        let (stored, reads) = cost(false);
        let (smaller, fewer) = cost(true);
        assert!(5 * smaller <= 3 * stored && 5 * fewer <= 3 * reads);
    }
}

#[test]
fn broad_halos_retain_the_reference_spread() {
    let grid = half([1919, 1079]);
    let mut source = grid;
    for (i, (full, small)) in pyramid(grid, false).zip(pyramid(grid, true)).enumerate() {
        let axis = i % 2;
        if i >= 2 {
            // Compare tap distances in reference texels. On the compact
            // grid these correspond to input texels before each reduction.
            let spread = |k: Kernel, units: u32| {
                k.taps
                    .iter()
                    .map(|tap| 2. * tap[2] * (tap[axis] * units as f32).powi(2))
                    .sum::<f32>()
                    .sqrt()
            };
            let a = spread(full.kernel, full.size[axis]);
            let b = spread(small.kernel, source[axis]);
            assert!((b / a - 1.).abs() < 0.01);
        }
        source = small.size;
    }
}

// Apply one axis of the shader, including the sampler's clamp-to-edge rule.
fn linear(image: &[f32], x: f32) -> f32 {
    let at = x.clamp(0., (image.len() - 1) as f32);
    let a = image[at.floor() as usize];
    let b = image[at.ceil() as usize];
    a + (b - a) * at.fract()
}

fn blur(image: &[f32], step: Step) -> Vec<f32> {
    let k = step.kernel;
    let sample = |u: f32| {
        let at = u.clamp(k.lower[0], k.upper[0]) * image.len() as f32 - 0.5;
        linear(image, at)
    };
    (0..step.size[0])
        .map(|i| {
            let uv = (i as f32 + 0.5) * k.scale[0] / step.size[0] as f32 + k.offset[0];
            let mut energy = k.centre * sample(uv);
            for tap in k.taps {
                energy += tap[2] * (sample(uv - tap[0]) + sample(uv + tap[0]));
            }
            energy
        })
        .collect()
}

fn core(image: &[f32], i: usize) -> f32 {
    let p = (i as f32 + 0.5) * 0.5 + 0.5;
    let side = if i.is_multiple_of(2) { -1. } else { 1. };
    let a = linear(image, p - side * 0.44089);
    let b = linear(image, p + side * 0.81284);
    a + (b - a) * 0.352_955_1
}

#[test]
fn moving_core_stays_centred_and_close_to_the_reference() {
    // Walk a point across every pixel phase and into both borders.
    for width in [1, 2, 3, 64, 65] {
        for impulse in 0..width {
            let mut image = vec![0.; width];
            image[impulse] = 1.;
            let filter =
                |compact| blur(&image, pyramid([width as u32; 2], compact).next().unwrap());
            let reference = filter(false);
            let compact = filter(true);
            let mut moment = 0.;
            for (i, &full) in reference.iter().enumerate() {
                let small = core(&compact, i);
                assert!((full - small).abs() < 0.003);
                moment += (i as f32 - impulse as f32) * (small - full);
            }
            assert!(
                moment.abs() < 0.015,
                "width={width} x={impulse} delta={moment}"
            );
        }
    }
}

#[test]
fn partial_groups_keep_the_two_corners_close() {
    // One complete cycle of the coarsest band. Separability makes the
    // response of a square frame at either corner the square of one axis.
    for width in 64..96 {
        let corner = |i| {
            let mut image = vec![0.; width];
            image[i] = 1.;
            let mut peak = 0.;
            for (level, step) in pyramid([width as u32; 2], true).step_by(2).enumerate() {
                image = blur(&image, step);
                let stride = (2 << level) as f32;
                let value = if level == 0 {
                    core(&image, i)
                } else {
                    linear(&image, (i as f32 + 0.5) / stride - 0.5)
                };
                peak += (0.68 - 0.04 * level as f32) * value * value;
            }
            peak
        };
        assert!((corner(width - 1) / corner(0) - 1.).abs() < 0.07);
    }
}
