//! Pillows. What is stuffed is full in the middle and drawn in where it is sewn.
use super::{Form, Relief};
use std::{f32::consts::SQRT_2, sync::LazyLock};

/// Thrown on a sofa: with thin corners that stand out.
static LOOSE: LazyLock<Relief> = LazyLock::new(|| standing([2., 0.7], 0.08));
/// The firm ones at its back.
static FIRM: LazyLock<Relief> = LazyLock::new(|| standing([6., 0.5], 0.5));
/// On a bed, flat below from its own weight.
static LYING: LazyLock<Relief> = LazyLock::new(|| {
    Relief::of(|turn, up| {
        let (s, c) = turn.sin_cos();
        let square = (s.powi(6) + c.powi(6)).powf(-1. / 6.);
        let z = 2. * up - 1.;
        square
            * if z < 0. {
                1. - 0.25 * z * z
            } else {
                (1. - z.powf(1.5)).sqrt()
            }
    })
});

/// A sack of straw to sleep on, and the blanket over it: worn round at every edge.
static SACK: LazyLock<Relief> = LazyLock::new(|| {
    Relief::of(|turn, up| {
        let (s, c) = turn.sin_cos();
        let square = (s.powi(12) + c.powi(12)).powf(-1. / 12.);
        square * (1. - 0.05 * (2. * up - 1.).abs().powi(5))
    })
});

pub(super) fn loose() -> Form {
    Form::Carved(&LOOSE)
}

pub(super) fn firm() -> Form {
    Form::Carved(&FIRM)
}

pub(super) fn lying() -> Form {
    Form::Carved(&LYING)
}

pub(super) fn sack() -> Form {
    Form::Carved(&SACK)
}

/// One on its edge, wide along x and thick along y. From its middle to its seams it gets
/// thinner, the later the larger `full` is, and along the seam `least` of that is left.
fn standing([full, round]: [f32; 2], least: f32) -> Relief {
    let rim = |v: f32| (1. - v.abs().powf(full)).max(0.).powf(round);
    Relief::of(|turn, up| {
        let (s, c) = turn.sin_cos();
        let z = 2. * up - 1.;
        let thick = least + (1. - least) * rim(z);
        // The seams at its sides are pulled in between the corners.
        let wide = 0.95 + 0.05 * z * z;
        // As far as a line from its axis stays in it.
        let (mut within, mut out) = (0., SQRT_2);
        for _ in 0..16 {
            let r = 0.5 * (within + out);
            if r * s.abs() < thick * rim(r * c / wide) {
                within = r;
            } else {
                out = r;
            }
        }
        within
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_full_in_the_middle_and_stay_in_their_boxes() {
        // How far its side is from the middle, in halves of its box.
        let side = |form: Form, [u, v]: [f32; 2], z: f32| {
            let p = form.bend([0.5 + 0.5 * u, 0.5 + 0.5 * v, z]);
            [2. * p[0] - 1., 2. * p[1] - 1.]
        };
        for form in [loose(), firm(), lying(), sack()] {
            assert!((0.3..0.99).contains(&form.fills()), "{}", form.fills());
            for i in 0..=20 {
                for j in 0..=20 {
                    let [t, z] = [i, j].map(|v| v as f32 / 20.);
                    for on in [[1., 2. * t - 1.], [2. * t - 1., 1.]] {
                        let p = side(form, on, z);
                        assert!(p.iter().all(|v| v.abs() < 1.001), "{on:?} {z} {p:?}");
                    }
                }
            }
        }
        let thick = |form: Form, z: f32| side(form, [0., 1.], z)[1];
        assert!(thick(loose(), 0.5) > 0.98 && thick(loose(), 0.) < 0.1);
        assert!(thick(firm(), 0.05) > 0.8 && thick(lying(), 0.98) < 0.3);
        // The corners of a loose one stand out.
        let wide = |z: f32| side(loose(), [1., 0.], z)[0];
        assert!(
            wide(1.) > 0.98 && wide(0.5) < 0.96,
            "{} {}",
            wide(1.),
            wide(0.5)
        );
    }
}
