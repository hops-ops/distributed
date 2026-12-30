//! Shaped gearbox cover with twin, independently ducted turbines. The
//! keel follows the cabin roof, including its fall towards the tail.
use super::*;

pub(super) fn build(m: &mut Surface) {
    fuselage::fairing(
        m,
        &[
            [-2.57, 1.924, 1.952, 0.055],
            [-2.33, 2.004, 2.207, 0.331],
            [-2.08, 2.106, 2.417, 0.484],
            [-1.68, 2.228, 2.607, 0.607],
            [-0.89, 2.348, 2.726, 0.666],
            [-0.12, 2.367, 2.753, 0.621],
            [0.397, 2.348, 2.632, 0.528],
            [0.893, 2.311, 2.405, 0.294],
            [1.06, 2.298, 2.313, 0.092],
        ],
        0.,
        0.16,
        BODY,
    );
    // The inspection hatch, oil cooler ribs and the driveshaft cover
    // are most visible from the pilot's rear quarter camera.
    m.oval(v(-1.42, 2.645, 0.), v(0.406, 0.063, 0.211), 20, INK);
    for i in 0..9 {
        let x = i as f64 * 0.072 - 0.278;
        let w = 0.164 * (1. - (x / 0.354).powi(2)).sqrt();
        let p = v(-1.42 + x, 2.703 - 0.16 * x * x, 0.);
        m.oriented(
            p,
            [v(0.041, 0.022, 0.), v(-0.009, 0.015, 0.), V::Z * w * 2.],
            DARK,
        );
    }
    m.line(
        &[
            v(-1.625, 2.586, 0.),
            v(-1.913, 2.515, 0.),
            v(-2.341, 2.181, 0.),
            v(-2.743, 1.932, 0.),
        ],
        0.063,
        INK,
    );
    for side in [-1., 1.] {
        let z = side * 0.531;
        let pod = &[
            [-2.164, 2.193, 2.519, 0.154],
            [-2.11, 2.135, 2.584, 0.216],
            [-1.88, 2.137, 2.693, 0.271],
            [-1.47, 2.201, 2.774, 0.296],
            [-0.82, 2.294, 2.792, 0.312],
            [-0.49, 2.305, 2.801, 0.32],
            [-0.13, 2.314, 2.788, 0.289],
            [0.151, 2.325, 2.748, 0.252],
            [0.196, 2.35, 2.727, 0.224],
        ];
        fuselage::fairing(m, pod, z, 0.115, INK);
        // Raised service panel around the louvres.
        let sidewall = v(-0.836, 2.54, z + side * 0.299);
        m.oval(sidewall, v(0.397, 0.148, 0.046), 22, DARK);
        m.oval(
            sidewall + V::Z * side * 0.009,
            v(0.371, 0.136, 0.044),
            22,
            SEAL,
        );
        for i in -6..=6 {
            let k = i as f64 / 7.;
            let l = (1. - k * k).sqrt();
            m.oriented(
                sidewall + v(0.345 * k, 0., side * 0.052 * l),
                [
                    v(0.018, 0., -side * 0.019),
                    v(-0.038 * l, 0.247 * l, 0.),
                    v(0.006, 0., side * 0.01),
                ],
                DARK,
            );
        }
        for (a, b) in [(-1.456, -1.406), (-0.392, -0.369)] {
            let ring = [a, b].map(|x| {
                let [_, keel, crown, width] = fuselage::section(pod, x);
                [x, keel - 0.002, crown + 0.003, width + 0.004]
            });
            fuselage::fairing(m, &ring, z, 0.115, DARK);
        }
        inlet(m, v(0.183, 2.5385, z));
        outlet(m, v(-2.115, 2.364, z), side);
    }
}

fn inlet(m: &mut Surface, p: V) {
    // Compress the upper and lower lips without squashing the vanes.
    // The pod ends at the rim. Its open front exposes a deep intake.
    let begin = m.points.len();
    m.lathe(
        p,
        V::X,
        &[
            [-0.02, 0.238],
            [0.01, 0.236],
            [0.025, 0.223],
            [0.026, 0.208],
            [0.016, 0.198],
            [-0.045, 0.188],
        ],
        36,
        DARK,
    );
    m.lathe(p, V::X, &[[0.013, 0.198], [-0.132, 0.161]], 36, SEAL);
    m.disc(p - V::X * 0.131, V::X, 0.168, 36, SEAL);
    for i in -4..=4 {
        let y = i as f64 * 0.04;
        let half = (0.196_f64.powi(2) - y * y).sqrt();
        m.oriented(
            p + v(-0.044, y, 0.),
            [v(0.071, 0.016, 0.), v(-0.002, 0.004, 0.), V::Z * 2. * half],
            GRILLE,
        );
    }
    for i in -2..=2 {
        let z = i as f64 * 0.066;
        let half = (0.198_f64.powi(2) - z * z).sqrt();
        m.pipe(p + v(-0.005, -half, z), p + v(-0.005, half, z), 0.004, DARK);
    }
    for (xyz, n) in m.points[begin..]
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(m.normals[begin..].as_chunks_mut::<3>().0)
    {
        xyz[1] = p.y as f32 + (xyz[1] - p.y as f32) * 0.843;
        let normal = v(n[0] as f64, n[1] as f64 / 0.843, n[2] as f64).normalize();
        n.copy_from_slice(&normal.to_array().map(|v| v as f32));
    }
}

fn outlet(m: &mut Surface, p: V, side: f64) {
    let axis = v(-1., 0.235, 0.161 * side).normalize();
    let up = axis.cross(V::Z).normalize();
    let right = up.cross(axis);
    m.lathe(
        p,
        axis,
        &[
            [-0.117, 0.209],
            [0.026, 0.231],
            [0.078, 0.227],
            [0.1, 0.211],
        ],
        32,
        DARK,
    );
    m.lathe(
        p,
        axis,
        &[
            [0.052, 0.222],
            [0.135, 0.211],
            [0.311, 0.19],
            [0.354, 0.192],
            [0.367, 0.187],
            [0.368, 0.18],
            [0.343, 0.174],
            [0.281, 0.17],
        ],
        36,
        TITANIUM,
    );
    m.lathe(p, axis, &[[0.323, 0.174], [0.055, 0.153]], 36, GRILLE);
    m.disc(p + axis * 0.078, axis, 0.165, 36, SEAL);
    m.lathe(
        p,
        axis,
        &[
            [0.057, 0.078],
            [0.11, 0.067],
            [0.208, 0.031],
            [0.225, 0.005],
        ],
        16,
        DARK,
    );
    for i in 0..12 {
        let (s, c) = (TAU * i as f64 / 12.).sin_cos();
        let radial = up * c + right * s;
        let cross = up * s - right * c;
        m.oriented(
            p + axis * 0.11 + radial * 0.115,
            [radial * 0.11, axis * 0.062 + cross * 0.026, cross * 0.006],
            GRILLE,
        );
        let stud = p + axis * 0.118 + radial * 0.212;
        m.cylinder(stud, stud + radial * 0.012, 0.009, 6, DARK);
    }
    for (x, r) in [(0.112, 0.219), (0.276, 0.199)] {
        m.lathe(
            p,
            axis,
            &[
                [x - 0.009, r - 0.008],
                [x - 0.005, r],
                [x + 0.007, r],
                [x + 0.012, r - 0.01],
            ],
            36,
            ALLOY,
        );
    }
}
