//! The ground crew's equipment. All the small parts share the airfield
//! draw and shadow pass. Only the substantial obstructions block travel.
use super::*;
use game_sim::mobpit::airfield::islands::{Building, FUELER, LOCKER, TUG};

const WINDOW: Paint = Paint(0x527181, 33.);
const VINYL: Paint = Paint(0xe2e6db, 1.);
const HAZARD: Paint = Paint(0xff7415, 34.);
const SAFETY: Paint = Paint(0xffae12, 2.);

fn place(b: Building) -> V {
    v(f64::from(b.center[0]), 0., -f64::from(b.center[1]))
}

pub(super) fn furnish(m: &mut Surface) {
    truck(m, place(FUELER));
    tow(m, place(TUG));
    freight(m, place(LOCKER));
    for (x, z) in [
        (-10., -13.35),
        (-1.28, -13.35),
        (-1.28, -15.48),
        (10.52, -13.12),
        (17.87, -13.12),
        (-16.54, -5.76),
        (-16.54, 5.5),
        (-31., 18.5),
        (23.56, 19.74),
        (23.56, 16.88),
    ] {
        cone(m, v(x, 0., z));
    }
    // The ramp and the hill station use the same steel gas bottle racks.
    for at in [v(-30.3, 0., -15.), v(2328., 24., -27.), v(625., 18., -490.)] {
        freight(m, at);
    }
}

fn cone(m: &mut Surface, at: V) {
    m.block(at + V::Y * 0.034, v(0.444, 0.068, 0.444), RUBBER);
    for (a, b, finish) in [
        (0.058, 0.295, HAZARD),
        (0.295, 0.397, PAINT),
        (0.397, 0.506, HAZARD),
        (0.506, 0.573, PAINT),
        (0.573, 0.708, HAZARD),
    ] {
        m.lathe(
            at,
            V::Y,
            &[[a, 0.167 - 0.181 * a], [b, 0.167 - 0.181 * b]],
            12,
            finish,
        );
    }
    m.disc(at + V::Y * 0.705, V::Y, 0.028, 10, SEAL);
}

fn axle(m: &mut Surface, center: V, r: f64, width: f64) {
    let at = center + V::Y * r;
    m.cylinder(at - V::Z * width, at + V::Z * width, r * 0.25, 8, SEAL);
    for sign in [-1., 1.] {
        let axis = V::Z * sign;
        let tire = at + axis * width;
        m.lathe(
            tire,
            axis,
            &[
                [-0.315, 0.44],
                [-0.38, 0.82],
                [-0.29, 0.98],
                [-0.2, 1.],
                [0.2, 1.],
                [0.29, 0.98],
                [0.38, 0.82],
                [0.308, 0.55],
            ]
            .map(|[z, y]| [z * r, y * r]),
            20,
            RUBBER,
        );
        m.cylinder(
            tire - axis * r * 0.34,
            tire + axis * r * 0.33,
            r * 0.575,
            18,
            ALLOY,
        );
        m.disc(tire + axis * r * 0.336, axis, r * 0.427, 16, DARK);
        m.cylinder(
            tire + axis * r * 0.324,
            tire + axis * r * 0.366,
            r * 0.224,
            12,
            ALLOY,
        );
        for j in 0..6 {
            let (s, c) = (j as f64 * TAU / 6.).sin_cos();
            let lug = tire + (axis * 0.343 + v(s, c, 0.) * 0.328) * r;
            m.disc(lug, axis, r * 0.068, 6, ALLOY);
        }
    }
}

fn truck(m: &mut Surface, base: V) {
    let p = |x, y, z| base + v(x, y, z);
    m.block(p(0., 0.629, 0.), v(6.48, 0.32, 1.24), INK);
    for x in [-2.28, -1.265, 2.387] {
        axle(m, p(x, 0., 0.), 0.43, 0.84);
    }
    m.block(p(0., 0.905, 0.), v(6.46, 0.216, 2.02), DARK);
    // The curved tank head, barrel and reinforcing rings share an axis.
    let tank = p(-0.89, 1.797, 0.);
    m.lathe(
        tank,
        V::X,
        &[
            [-2.36, 0.012],
            [-2.33, 0.39],
            [-2.244, 0.678],
            [-2.084, 0.797],
            [1.88, 0.797],
            [2.04, 0.678],
            [2.124, 0.39],
            [2.158, 0.012],
        ],
        32,
        VINYL,
    );
    for x in [-1.975, -0.87, 0.87, 1.81] {
        m.lathe(
            tank + V::X * x,
            V::X,
            &[
                [-0.051, 0.795],
                [-0.038, 0.818],
                [0.038, 0.818],
                [0.051, 0.795],
            ],
            32,
            ALLOY,
        );
    }
    for x in [-2.11, -0.46] {
        m.cylinder(p(x, 2.553, 0.), p(x, 2.642, 0.), 0.235, 14, DARK);
        m.cylinder(p(x, 2.648, 0.), p(x, 2.682, 0.), 0.242, 14, ALLOY);
    }
    // Forward cab, wraparound glass, valance, lamps and roof marker.
    m.block(p(2.32, 1.267, 0.), v(1.812, 0.68, 1.946), STRIPE);
    m.block(p(2.238, 1.973, 0.), v(1.59, 0.796, 1.873), WINDOW);
    m.block(p(2.225, 2.4, 0.), v(1.71, 0.106, 1.95), VINYL);
    m.block(p(2.18, 2.472, 0.), v(1.245, 0.046, 0.667), DARK);
    m.cylinder(p(2.23, 2.505, 0.), p(2.23, 2.649, 0.), 0.093, 12, HAZARD);
    m.block(p(3.246, 1.21, 0.), v(0.084, 0.42, 1.31), GRILLE);
    m.block(p(3.299, 0.63, 0.), v(0.234, 0.36, 1.921), INK);
    m.block(p(3.294, 0.852, 0.), v(0.19, 0.104, 1.951), VINYL);
    m.block(p(3.429, 0.646, 0.), v(0.018, 0.126, 0.444), CAUTION);
    m.block(p(-3.29, 0.4, 0.), v(0.166, 0.194, 1.95), DARK);
    for s in [-1., 1.] {
        let z = V::Z * s;
        let side = p(0., 0., s * 0.968);
        m.block(p(3.29, 1.061, s * 0.816), v(0.11, 0.184, 0.255), PAINT);
        m.block(p(1.504, 1.96, s * 0.91), v(0.156, 0.809, 0.11), STRIPE);
        m.block(p(2.981, 1.96, s * 0.91), v(0.103, 0.809, 0.11), VINYL);
        m.block(p(2.631, 1.96, s * 0.94), v(0.042, 0.809, 0.037), INK);
        m.block(p(2.3, 1.245, s * 0.979), v(1.804, 0.093, 0.024), PAINT);
        m.block(p(1.688, 1.478, s * 0.979), v(0.217, 0.039, 0.024), DARK);
        m.block(p(2.314, 0.887, s * 1.018), v(1.68, 0.104, 0.083), STRIPE);
        m.pipe(
            side + v(2.931, 2.114, 0.),
            p(2.861, 2.114, s * 1.136),
            0.025,
            DARK,
        );
        m.block(p(2.861, 2.024, s * 1.136), v(0.079, 0.24, 0.131), INK);
        m.block(p(1.67, 0.616, s * 0.922), v(0.412, 0.082, 0.257), ALLOY);
        m.block(p(-1.81, 0.901, s * 1.022), v(2.388, 0.084, 0.074), VINYL);
        m.block(
            p(-3.232, 0.786, s * 0.789),
            v(0.14, 0.143, 0.337),
            Paint(0xa7270e, 2.),
        );
        m.pipe(
            p(-3.257, 0.41, s * 0.48),
            p(-3.257, 0.86, s * 0.48),
            0.049,
            DARK,
        );
        m.block(p(-0.94, 1.677, s * 0.805), v(3.92, 0.158, 0.023), STRIPE);
        m.block(p(-0.94, 1.559, s * 0.781), v(3.92, 0.047, 0.023), KEEL);
        m.stencil(
            "FUEL",
            p(-0.88, 1.982, s * 0.818),
            V::X * s,
            V::Y,
            0.224,
            INK,
        );
        m.block(p(-0.084, 0.621, s * 0.894), v(1.344, 0.471, 0.193), VINYL);
        m.block(p(-0.114, 0.639, s * 0.996), v(1.257, 0.381, 0.022), GRILLE);
        let drum = p(0.901, 1.303, s * 0.851);
        m.cylinder(drum - z * 0.13, drum + z * 0.145, 0.269, 20, SEAL);
        m.cylinder(drum + z * 0.144, drum + z * 0.17, 0.218, 20, STRIPE);
        m.cylinder(drum + z * 0.173, drum + z * 0.206, 0.09, 10, ALLOY);
        m.line(
            &[
                drum + v(-0.23, 0., 0.),
                side + v(0.451, 0.905, 0.),
                side + v(0.462, 0.676, 0.),
                side + v(0.246, 0.598, 0.),
            ],
            0.03,
            RUBBER,
        );
        m.pipe(
            side + v(-2.96, 0.58, 0.),
            side + v(-2.96, 0.889, 0.),
            0.054,
            DARK,
        );
    }
    for z in [-0.29, 0.29] {
        m.pipe(p(-3.34, 0.57, z), p(-3.34, 2.64, z), 0.033, ALLOY);
        m.pipe(p(-3.34, 2.64, z), p(-2.69, 2.64, z), 0.033, ALLOY);
    }
    for i in 0..8 {
        let h = 0.69 + i as f64 * 0.251;
        m.pipe(p(-3.34, h, -0.29), p(-3.34, h, 0.29), 0.026, ALLOY);
    }
}

fn tow(m: &mut Surface, base: V) {
    let p = |x, y, z| base + v(x, y, z);
    m.block(p(-1.85, 0.636, 0.), v(2.45, 0.486, 1.483), SAFETY);
    m.block(p(-1.54, 1.334, 0.), v(1.344, 1.05, 1.328), WINDOW);
    m.block(p(-1.54, 1.925, 0.), v(1.538, 0.161, 1.48), VINYL);
    m.block(p(-2.843, 0.89, 0.), v(0.457, 0.23, 1.48), SAFETY);
    m.block(p(-3.054, 0.524, 0.), v(0.197, 0.174, 1.52), RUBBER);
    m.cylinder(p(-1.55, 2., 0.), p(-1.55, 2.148, 0.), 0.098, 10, HAZARD);
    for x in [-2.546, -1.18] {
        axle(m, p(x, 0., 0.), 0.307, 0.683);
    }
    for s in [-1., 1.] {
        for x in [-2.19, -0.921] {
            m.block(p(x, 1.328, s * 0.679), v(0.077, 1.052, 0.094), SAFETY);
        }
        m.block(p(-1.56, 0.89, s * 0.716), v(1.404, 0.144, 0.047), INK);
        m.block(p(-1.796, 0.518, s * 0.712), v(0.65, 0.136, 0.176), DARK);
        m.block(p(-3.101, 0.748, s * 0.58), v(0.115, 0.112, 0.179), PAINT);
        m.pipe(p(-0.68, 0.415, 0.), p(0.764, 0.399, s * 0.636), 0.048, DARK);
    }
    m.block(p(1.81, 0.484, 0.), v(2.519, 0.156, 1.601), DARK);
    for x in [1., 2.737] {
        axle(m, p(x, 0., 0.), 0.229, 0.69);
    }
    for i in 0..3 {
        let x = 1. + i as f64 * 0.815;
        m.block(p(x, 0.982, 0.), v(0.79, 0.84, 1.53), Paint(0x7c8973, 10.));
        m.block(p(x, 0.982, 0.), v(0.065, 0.887, 1.56), RUBBER);
    }
}

fn freight(m: &mut Surface, at: V) {
    for i in -1..=1 {
        m.block(
            at + v(1.344 * i as f64, 0.065, 0.),
            v(0.136, 0.131, 1.78),
            DARK,
        );
    }
    for i in -2..=2 {
        m.block(
            at + v(0., 0.154, i as f64 * 0.369),
            v(3.32, 0.055, 0.281),
            Paint(0xa98457, 31.),
        );
    }
    m.block(
        at + v(-0.618, 0.785, 0.),
        v(1.86, 1.209, 1.687),
        Paint(0x425958, 9.),
    );
    for x in [-1.446, 0.219] {
        m.block(at + v(x, 0.784, 0.), v(0.057, 1.239, 1.749), ALLOY);
    }
    for z in [-0.437, 0.437] {
        let barrel = at + v(0.914, 0.185, z);
        m.cylinder(barrel, barrel + V::Y * 1.12, 0.386, 16, KEEL);
        for h in [0.02, 0.29, 0.794, 1.09] {
            m.cylinder(
                barrel + V::Y * h,
                barrel + V::Y * (h + 0.036),
                0.397,
                16,
                ALLOY,
            );
        }
        m.cylinder(
            barrel + V::Y * 0.432,
            barrel + V::Y * 0.667,
            0.39,
            16,
            VINYL,
        );
        m.cylinder(
            barrel + v(0.213, 1.12, 0.),
            barrel + v(0.213, 1.143, 0.),
            0.061,
            10,
            STRIPE,
        );
    }
}
