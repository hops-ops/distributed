//! Separable filters on the half-size highlight grid. The reference profile
//! follows three-rs-wasm's five Gaussian levels (src/tsl/bloom.rs at the pin).
//! Only recompute tap positions on a change of resolution or profile.

pub(super) const LEVELS: usize = 5;
const RADII: [usize; LEVELS] = [6, 10, 14, 18, 22];
pub(super) const SHADER: &str = include_str!("../glow.wgsl");

pub(super) type Size = [u32; 2];
// One 16-byte row per bilinear pair, with a fixed capacity for the widest
// reference kernel. Keep this layout in sync with Kernel in glow.wgsl.
#[repr(C)]
#[cfg_attr(target_arch = "wasm32", derive(bytemuck::Pod, bytemuck::Zeroable))]
#[derive(Clone, Copy, Default)]
pub(super) struct Kernel {
    scale: [f32; 2],
    offset: [f32; 2],
    lower: [f32; 2],
    upper: [f32; 2],
    centre: f32,
    padding: [f32; 3],
    taps: [[f32; 4]; 11],
}

pub(super) struct Step {
    pub size: Size,
    pub kernel: Kernel,
}

pub(super) fn half(size: Size) -> Size {
    size.map(|n| (n / 2).max(1))
}

/// The first reduction and its reconstruction together approximate the
/// sigma-2 reference response. A positive least-squares fit to the two
/// possible impulse phases keeps the total energy fixed and avoids ringing.
/// Each entry is (offset in output texels, weight on each side).
const CORE: [(f32, f32); 2] = [(0.443_593_65, 0.424_821_26), (1.326_111_9, 0.072_447_93)];

pub(super) fn pairs(level: usize, compact: bool) -> usize {
    if compact && level == 0 {
        CORE.len()
    } else {
        RADII[level] / 2
    }
}

pub(super) fn pyramid(mut size: Size, compact: bool) -> impl Iterator<Item = Step> {
    let initial = size;
    (0..2 * LEVELS).map(move |pass| {
        let axis = pass % 2;
        let level = pass / 2;
        let radius = RADII[level];
        let mut kernel = Kernel {
            scale: [1.; 2],
            upper: [1.; 2],
            ..Default::default()
        };
        let core = compact && level == 0;
        if compact {
            // Decimate exactly 2:1 on each axis after filtering it. Squeezing
            // an odd width to floor(width / 2) makes a moving highlight pulse.
            let input = size[axis] as f32;
            let scale = 1 << level;
            let extent = initial[axis] as f32 / scale as f32;
            size[axis] = initial[axis].div_ceil(scale * 2) + if core { 2 } else { 0 };
            kernel.scale[axis] = 2. * size[axis] as f32 / input;
            if core {
                // A guard sample at either edge lets the composite interpolate
                // a bright point on the border without clamping to its mean.
                kernel.offset[axis] = -2. / input;
            } else if level == 1 {
                // The guard is for reconstruction only. Clamp wider lobes to
                // the original first and last texel centres.
                kernel.offset[axis] = 1. / input;
                kernel.lower[axis] = 1.25 / input;
                // A final group with only one of four pixels puts its centre
                // half a sample outside the image. A quarter of that excess
                // corrects the boundary fit for a point at the far corner.
                let excess = (2. * size[axis] as f32 - 1. - extent).max(0.);
                kernel.upper[axis] = (0.75 + extent - 0.25 * excess).max(1.25) / input;
            } else {
                kernel.upper[axis] = (extent - 0.5).max(0.5) / input;
            }
        } else if axis == 0 && level > 0 {
            size = half(size);
        }
        let stride = kernel.scale[axis] / size[axis] as f32;
        if core {
            for (row, (distance, gain)) in kernel.taps.iter_mut().zip(CORE) {
                row[axis] = stride * distance;
                row[2] = gain;
            }
        } else {
            // The reference shader writes coefficients to ten decimal places.
            let encode = |v: f64| ((v * 1.0e10).round() / 1.0e10) as f32;
            let sigma = radius as f64 / 3.;
            let gaussian = |x: f64| 0.39894 * (-0.5 * x * x / (sigma * sigma)).exp() / sigma;
            let sum = |first: f64| (0..radius).map(|j| gaussian(j as f64 + first)).sum::<f64>();
            let gain = if compact {
                // Half-integer source samples straddle the output centre.
                // Preserve even the small loss from the truncated reference.
                (sum(0.) - 0.5 * gaussian(0.)) / sum(0.5)
            } else {
                kernel.centre = encode(gaussian(0.));
                1.
            };
            for (i, row) in kernel.taps[..pairs(level, compact)].iter_mut().enumerate() {
                let first = (2 * i) as f64 + if compact { 0.5 } else { 1. };
                let a = gaussian(first);
                let b = if first + 1. < radius as f64 {
                    gaussian(first + 1.)
                } else {
                    0.
                };
                let offset = first + b / (a + b);
                row[axis] = stride * encode(if compact { offset * 0.5 } else { offset });
                row[2] = encode((a + b) * gain);
            }
        }
        Step { size, kernel }
    })
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
