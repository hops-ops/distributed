//! A fitted falconer's guard. The laminated pad has the same camber for
//! every keeper. Only its cushioned support extends back to the arm.
use super::{ease, height, linear, Plumage, BRASS, LEATHER, PI, TAU};
use crate::wardrobe::Outfit;
use game_sim::vesper;
use glam::{DVec3, Vec3};

#[derive(Clone, Copy)]
pub(crate) struct Perch {
    pub point: DVec3,
    pub yaw: f64,
    pub extension: f64,
    pub lining: f32,
}

impl Perch {
    pub(crate) fn fit(shoulder: DVec3, yaw: f64, outfit: Outfit, arm: f64, hair: f64) -> Self {
        let [width, height, _] = outfit.scale();
        let kit = outfit.kit;
        let (rise, offset, lining) = if kit.get(vesper::SHOULDERS) >= 2 {
            (0.158, 0.011, 1.)
        } else if kit.get(vesper::COAT) > 1 {
            (0.147, 0.029, 0.94)
        } else if kit.get(vesper::COAT) == 1 {
            (0.129, 0., 0.73)
        } else {
            (0.114, -0.005, 0.65)
        };
        // The forearm of the folded wing comes closer to the keeper than
        // either foot. Allow the head to turn toward it during a greeting.
        // Arm and hair are measured before the player's build is applied.
        let clearance = 0.118 - 0.055 * (width - 0.91);
        let reach = (hair.max(0.080) - arm) * width + clearance;
        let extension = (reach - offset * width).max(0.);
        let right = DVec3::new(yaw.sin(), 0., yaw.cos());
        let point = shoulder + DVec3::Y * (rise * height) + right * (offset * width + extension);
        Self {
            point,
            yaw,
            extension,
            lining,
        }
    }
}

fn leather(x: f32, z: f32, layer: f32) -> [f32; 3] {
    let radius = x.abs().max(z.abs());
    let lip = ease(0.80, 1., radius);
    let turn = ease(0.925, 1., radius);
    let hem = ease(0.79, 1., z);
    let a = x * 0.109 * (1. - 0.275 * z.powi(4) - 0.043 * turn);
    let b = z * 0.094 * (1. - 0.218 * x.powi(4) - 0.031 * turn);
    let top = height(a, b) - 0.003 * lip - 0.004 * turn - 0.011 * hem;
    let bead = (PI * layer).sin() * 0.025;
    [a * (1. + bead), top - 0.015 * layer, b * (1. + bead)]
}

pub(crate) fn guard(detail: bool) -> Plumage {
    let mut m = Plumage {
        distant: !detail,
        ..Default::default()
    };
    let edge = Vec3::from(linear(0x361f17));
    let hide = Vec3::from(linear(0x69442e));
    let [rows, cols] = if detail { [28, 24] } else { [12, 10] };
    m.patch(LEATHER, rows, cols, |t, u| {
        let x = 2. * t - 1.;
        let z = 2. * u - 1.;
        let rim = x.abs().max(z.abs());
        let c = hide.lerp(edge, ease(0.74, 0.93, rim)) * (0.7 + 0.28 * rim);
        (leather(x, z, 0.), c.into())
    });
    m.panel((LEATHER, 1), [rows, cols], [rows, cols], |t, u| {
        (leather(2. * t - 1., 2. * u - 1., 1.), (edge * 0.72).into())
    });
    // Roll the edge down to meet the underside. Use exactly the outline
    // of the top, also where the corners turn in under the brass studs.
    for sign in [-1., 1.] {
        for along in [false, true] {
            let count = if along { rows } else { cols };
            m.panel((LEATHER, 2), [count, 4], [count, 2], |t, u| {
                let a = 2. * t - 1.;
                let [x, z] = if along { [a, sign] } else { [sign, a] };
                (
                    leather(x, z, u),
                    (edge.lerp(hide, 0.31) * (1. - 0.43 * u)).into(),
                )
            });
        }
    }
    // Panel three stretches along +Z between the shoulder and the rigid
    // pad. The arched bolster is broad over the deltoid and tapers
    // toward the outer foot. Both ends close to a point.
    m.panel((LEATHER, 3), [16, 20], [8, 10], |t, u| {
        let w = (4. * t * (1. - t)).powf(0.32);
        let (s, c) = (TAU * u).sin_cos();
        let x = (0.091 - 0.029 * t) * w * c.signum() * c.abs().powf(0.69);
        let z = -0.078 + 0.142 * t;
        let depth = 0.056 - 0.034 * t * t;
        let y = -0.010
            - 0.039 * (2. * t - 1.).max(0.).powi(2)
            - 6.7 * x * x
            - depth * (1. - w * s.signum() * s.abs().powf(0.58));
        let light = 0.52 + 0.36 * s + 0.12 * t;
        ([x, y, z], (hide.lerp(edge, 0.24) * light).into())
    });
    if !detail {
        return m;
    }
    for x in [-0.84, 0.84] {
        for z in [-0.79, 0.79] {
            let [a, h, b] = leather(x, z, 0.);
            m.patch(BRASS, 4, 7, |t, u| {
                let (s, c) = (TAU * u).sin_cos();
                let size = 0.006 * t;
                let x = a + size * c;
                let z = b + size * s;
                (
                    [
                        x,
                        h + height(x, z) - height(a, b) + 0.003 * (1. - 1.2 * t * t),
                        z,
                    ],
                    linear(0xd49b4e),
                )
            });
        }
    }
    m
}
