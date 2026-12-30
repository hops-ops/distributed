//! Where each frame of a still picture looks from: another point of the pixel, of the lens
//! and of the lamps, and another part of the sky.
//!
//! `spread` on a disc, `shift` and `dome` are adapted from `lensPoint`, `shiftLens` and
//! `ambientDirections` in threepipe (https://github.com/repalash/threepipe), Copyright 2023
//! Palash Bansal, Apache License 2.0, see vesper/THIRD_PARTY_LICENSES.md. Changed: Rust in place
//! of TypeScript, and one sequence for all of them.
use super::{Matrix4, Vector3};
use std::f64::consts::TAU;

/// Points spread evenly over the unit square, for any number of them, beginning in its
/// middle: the R2 sequence (Roberts 2018).
pub(super) fn spread(i: u32) -> [f64; 2] {
    const G: f64 = 1.324_717_957_244_746;
    [G, G * G].map(|g| (0.5 + f64::from(i) / g).fract())
}

/// From the unit square to a disc of radius 1, as evenly.
pub(super) fn on_disc([r, a]: [f64; 2]) -> [f64; 2] {
    let (y, x) = (TAU * a).sin_cos();
    [r.sqrt() * x, r.sqrt() * y]
}

/// Look through a point beside the middle of the lens, both in metres: what is at the
/// distance `focus` stays where it is in the picture, and the rest moves.
pub(super) fn shift(projection: &mut Matrix4, [x, y]: [f64; 2], focus: f64) {
    let [wide, high] = [projection.x_axis.x, projection.y_axis.y];
    projection.z_axis.x -= wide * x / focus;
    projection.z_axis.y -= high * y / focus;
    projection.w_axis.x -= wide * x;
    projection.w_axis.y -= high * y;
}

/// Ways to look, spread evenly over all around, above and below.
pub(super) fn dome<const N: usize>([a, b]: [f64; 2]) -> [Vector3; N] {
    std::array::from_fn(|i| {
        let y = 1. - 2. * (i as f64 + a) / N as f64;
        let (z, x) = (TAU * (i as f64 * 0.618_033_988_75 + b)).sin_cos();
        let r = (1. - y * y).max(0.).sqrt();
        Vector3::new(r * x, y, r * z)
    })
}

/// The part of a target that a frame of so many pixels takes.
pub(super) fn corner(size: (u32, u32), pixels: u32) -> [u32; 2] {
    let all = f64::from(size.0) * f64::from(size.1);
    let share = (f64::from(pixels) / all).sqrt().min(1.);
    [size.0, size.1].map(|n| (f64::from(n) * share).ceil() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lens_keeps_what_it_is_focused_on() {
        let straight = Matrix4::perspective_rh(0.28, 1., 0.05, 30.);
        let mut beside = straight;
        shift(&mut beside, [0.021, -0.013], 1.8);
        let moved = |p| (beside.project_point3(p) - straight.project_point3(p)).length();
        for (x, y) in [(0., 0.), (0.2, -0.1), (-0.2, 0.24)] {
            assert!(moved(Vector3::new(x, y, -1.8)) < 1e-12);
            assert!(moved(Vector3::new(x, y, -1.9)) > 1e-3);
        }
        // What is as far in front of it as behind it moves the other way.
        let side = |z| beside.project_point3(Vector3::new(0., 0., z)).x;
        assert!(side(-1.7) * side(-1.9) < 0.);
    }

    #[test]
    fn frames_cover_the_pixel_the_lens_and_the_sky() {
        assert_eq!(spread(0), [0.5; 2]);
        let points: Vec<_> = (0..64).map(spread).collect();
        for axis in 0..2 {
            let mean = points.iter().map(|p| p[axis]).sum::<f64>() / 64.;
            assert!((mean - 0.5).abs() < 0.02);
        }
        for cell in 0..16 {
            let inside = |p: &&[f64; 2]| (p[0] * 4.) as i32 + 4 * (p[1] * 4.) as i32 == cell;
            assert!((2..=6).contains(&points.iter().filter(inside).count()));
        }
        let seen: Vector3 = points.iter().flat_map(|&p| dome::<4>(p)).sum();
        assert!(seen.length() / 256. < 0.03);
        for p in points {
            assert!(on_disc(p)[0].hypot(on_disc(p)[1]) <= 1.);
            assert!(dome::<4>(p).iter().all(|d| (d.length() - 1.).abs() < 1e-9));
        }
    }

    #[test]
    fn a_frame_keeps_to_its_pixels_and_to_the_shape_of_the_picture() {
        assert_eq!(corner((900, 1200), u32::MAX), [900, 1200]);
        assert_eq!(corner((900, 1200), 900 * 1200), [900, 1200]);
        assert_eq!(corner((900, 1200), 900 * 300), [450, 600]);
        assert_eq!(corner((1, 1), 1), [1, 1]);
        assert_eq!(corner((4000, 1), 1), [64, 1]);
    }
}
