//! Permanent curb furniture. The simulation publishes the positions and
//! dimensions of the bases. Narrow ironwork and signs share the street draw.
use super::*;
use game_sim::mobpit::street::{Fitting, FITTINGS};
use std::f32::consts::{FRAC_PI_4, FRAC_PI_8};

const CREAM: Color = [0.98, 0.922, 0.801];
const RED: Color = [0.805, 0.045, 0.024];

pub(super) fn place(m: &mut Architecture, near: bool) {
    for (kind, x, z, r, h) in FITTINGS {
        let o = [x, 0.015, z];
        let metal = Surface::Metal;
        let toward = -x.signum();
        let n = if near { 10 } else { 5 };
        match kind {
            Fitting::Light => {
                if near {
                    m.lathe_as(
                        o,
                        &[
                            (0., r, INK),
                            (0.085, r, INK),
                            (0.12, r * 0.78, INK),
                            (0.49, r * 0.64, COPPER),
                            (0.54, r * 0.75, INK),
                            (0.59, 0.06, GOLD),
                            (3.12, 0.043, INK),
                            (3.17, 0.068, GOLD),
                            (3.23, 0.053, INK),
                            (3.57, 0.04, INK),
                            (3.67, 0.064, COPPER),
                            (3.76, 0.016, INK),
                        ],
                        n,
                        0.,
                        0.,
                        metal,
                    );
                    m.limb_as(
                        [x, 3.17, z],
                        [x + 0.54 * toward, 3.56, z],
                        [0.017; 2],
                        INK,
                        6,
                        metal,
                    );
                    let a = x + 0.31 * toward;
                    slab(m, [a, 2.88, z], [0.76, 0.23, 0.043], COPPER, metal);
                    for y in [2.89, 3.079] {
                        slab(m, [a, y, z], [0.72, 0.018, 0.054], CREAM, metal);
                    }
                    for k in 0..3 {
                        slab(
                            m,
                            [a + toward * (0.02 + 0.064 * k as f32), 2.94, z],
                            [0.034, 0.105, 0.052],
                            CREAM,
                            metal,
                        );
                    }
                    for dir in [-1., 1.] {
                        for sign in [-1., 1.] {
                            m.limb_as(
                                [a + toward * 0.28, 2.99, z + sign * 0.027],
                                [a + toward * 0.21, 2.99 + dir * 0.045, z + sign * 0.027],
                                [0.015; 2],
                                CREAM,
                                4,
                                metal,
                            );
                        }
                    }
                } else {
                    m.limb_as(o, [x, 3.66, z], [0.083, 0.045], INK, 5, metal);
                }
                let a = x + 0.87 * toward;
                m.limb_as([x, 3.56, z], [a, 3.56, z], [0.044, 0.028], INK, 5, metal);
                m.lathe_as(
                    [a, 3.37, z],
                    &[
                        (0., 0.24, INK),
                        (0.07, 0.205, COPPER),
                        (0.13, 0.104, INK),
                        (0.23, 0.051, INK),
                    ],
                    n,
                    0.,
                    0.,
                    metal,
                );
                m.lathe_as(
                    [a, 3.184, z],
                    &[
                        (0., 0.067, LAMP),
                        (0.073, 0.159, LAMP),
                        (0.181, 0.169, LAMP),
                    ],
                    n,
                    0.,
                    0.,
                    Surface::Crystal,
                );
            }
            Fitting::Stop => {
                let steel = [0.43, 0.47, 0.495];
                m.limb_as(o, [x, h, z], [0.039, 0.029], steel, 6, metal);
                let sign = z.signum();
                let panel = |radius: f32, d: f32| {
                    std::array::from_fn::<_, 8, _>(|i| {
                        let (s, c) = (FRAC_PI_8 + i as f32 * FRAC_PI_4).sin_cos();
                        [x + c * radius, 2.17 + s * radius, z + sign * d]
                    })
                };
                let back = panel(0.404, 0.044);
                let face = panel(0.404, 0.065);
                m.face_as(&back, steel, metal);
                m.join_as(&back, &face, steel, metal);
                m.face_as(&face, CREAM, Surface::Fabric);
                m.face_as(&panel(0.365, 0.073), RED, Surface::Fabric);
                if near {
                    // Simple stamped uppercase lettering, facing incoming traffic.
                    for (i, mask) in [
                        0b111100111001111u16,
                        0b111010010010010,
                        0b111101101101111,
                        0b111101111100100,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        for j in 0..15 {
                            if mask & (1 << (14 - j)) != 0 {
                                let u = (i as f32 * 4. + (j % 3) as f32 - 7.) * 0.034;
                                let y = 2.171 + (2. - (j / 3) as f32) * 0.035;
                                let v = z + sign * 0.079;
                                let a = x + sign * u;
                                m.face_as(
                                    &[
                                        [a - 0.0171, y + 0.0176, v],
                                        [a + 0.0171, y + 0.0176, v],
                                        [a + 0.0171, y - 0.0176, v],
                                        [a - 0.0171, y - 0.0176, v],
                                    ],
                                    CREAM,
                                    Surface::Fabric,
                                );
                            }
                        }
                    }
                }
            }
            Fitting::Hydrant => {
                m.lathe_as(
                    o,
                    &[
                        (0., r, INK),
                        (0.067, r, RED),
                        (0.08, 0.112, RED),
                        (0.53, 0.124, RED),
                        (0.55, 0.151, RED),
                        (0.60, 0.15, RED),
                        (0.67, 0.119, RED),
                        (0.71, 0.06, RED),
                        (h, 0.038, GOLD),
                    ],
                    n,
                    0.,
                    0.,
                    metal,
                );
                if near {
                    for side in [-1., 1.] {
                        m.limb_as(
                            [x, 0.4, z],
                            [x, 0.4, z + side * 0.197],
                            [0.078; 2],
                            RED,
                            8,
                            metal,
                        );
                        m.limb_as(
                            [x, 0.4, z + side * 0.194],
                            [x, 0.4, z + side * 0.23],
                            [0.075; 2],
                            GOLD,
                            8,
                            metal,
                        );
                    }
                    m.limb_as(
                        [x, 0.33, z],
                        [x + 0.2, 0.33, z],
                        [0.126, 0.095],
                        RED,
                        10,
                        metal,
                    );
                    m.limb_as(
                        [x + 0.199, 0.33, z],
                        [x + 0.242, 0.33, z],
                        [0.061; 2],
                        GOLD,
                        6,
                        metal,
                    );
                }
            }
            Fitting::Bin => {
                m.lathe_as(
                    o,
                    &[
                        (0., r * 0.81, INK),
                        (0.075, r, INK),
                        (0.62, r, COPPER),
                        (0.655, r, INK),
                        (0.66, r * 0.8, INK),
                        (0.765, r * 0.8, INK),
                        (0.77, r, INK),
                        (h, 0.105, COPPER),
                    ],
                    n + 3,
                    0.,
                    0.,
                    metal,
                );
                if near {
                    for i in 0..14 {
                        let (u, v) = (std::f32::consts::TAU * i as f32 / 14.).sin_cos();
                        let p = |h| [x + u * r, h, z + v * r];
                        m.limb_as(p(0.081), p(0.649), [0.014; 2], INK, 4, metal);
                    }
                }
            }
        }
    }
}
