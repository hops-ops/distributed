//! Four-bladed turbine utility helicopter. The drivetrain, rotor head,
//! pitch links and blade cuffs turn about a single offset mast.
use super::*;

pub(super) fn build(frame: &mut Airframe, m: &mut Surface, glass: &mut Surface) {
    let kind = Kind::Helicopter;
    let hub = pivot(kind, Part::Rotor);
    let tail = pivot(kind, Part::TailRotor);
    // The tail cone rises to give the tail rotor ground clearance.
    m.lathe(
        v(-2.05, 1.47, 0.),
        v(-1., 0.103, 0.),
        &[
            [0., 0.36],
            [0.55, 0.415],
            [1., 0.324],
            [1.9, 0.265],
            [3.6, 0.17],
            [4.42, 0.135],
            [4.62, 0.043],
        ],
        28,
        BODY,
    );
    for (distance, r, color) in [
        (1.04, 0.332, DARK),
        (2.35, 0.253, PAINT),
        (2.58, 0.24, INK),
        (3.11, 0.214, PAINT),
        (3.27, 0.204, PAINT),
        (4.1, 0.159, DARK),
    ] {
        let a = v(-2.05 - distance, 1.47 + distance * 0.103, 0.);
        let d = v(-1., 0.103, 0.) * if color.0 == PAINT.0 { 0.115 } else { 0.033 };
        m.cylinder(a, a + d, r, 24, color);
    }
    for side in [-1., 1.] {
        m.stencil(
            "K-61",
            v(-3.73, 1.66, side * 0.304),
            V::X * side,
            V::Y,
            0.245,
            PAINT,
        );
        m.pipe(
            v(-2.71, 1.95, 0.08 * side),
            v(-6.21, 2.09, 0.065 * side),
            0.028,
            INK,
        );
    }
    // Swept dorsal fin, ventral strike guard and stabilizer.
    foil(
        m,
        v(-6.38, 1.92, 0.),
        V::X,
        V::Y,
        &[
            [-0.88, -0.05, 0.30, 0., 0.],
            [-0.1, 0.45, 0.69, 0., 0.],
            [0.16, 0.4, 0.72, 0., 0.],
            [1.24, -0.22, 0.42, 0., 0.],
        ],
        0.18,
        BODY,
    );
    foil(
        m,
        v(-6.38, 1.92, 0.),
        V::X,
        V::Y,
        &[[1.24, -0.22, 0.42, 0., 0.], [1.365, -0.29, 0.39, 0., 0.]],
        0.18,
        INK,
    );
    foil(
        m,
        v(-5.52, 1.844, 0.),
        V::X,
        V::Z,
        &[
            [-1.34, 0.09, 0.44, 0.06, 0.],
            [0., 0.38, 0.74, 0., 0.],
            [1.34, 0.09, 0.44, 0.06, 0.],
        ],
        0.13,
        INK,
    );
    let beacon = v(-6.86, 3.316, 0.);
    m.oval(beacon, v(0.105, 0.052, 0.067), 12, BEACON);
    lights::halo(glass, beacon, BEACON);
    m.line(
        &[v(-6.54, 1.4, 0.), v(-6.95, 0.75, 0.), v(-7.24, 0.77, 0.)],
        0.025,
        ALLOY,
    );
    m.cylinder(tail - V::Z * 0.36, tail + V::Z * 0.03, 0.103, 20, DARK);

    // Turbine cowls, intakes with louvers, recessed hot exhausts.
    m.oval(v(-0.73, 2.24, 0.), v(1.62, 0.424, 0.72), 30, BODY);
    for side in [-1., 1.] {
        let pod = v(-0.95, 2.255, side * 0.441);
        m.oval(pod, v(1.217, 0.432, 0.364), 32, INK);
        let mouth = pod + v(0.555, 0.115, 0.251 * side);
        m.oval(mouth, v(0.486, 0.202, 0.084), 24, GRILLE);
        for i in -6..=6 {
            let f = i as f64 / 7.;
            let h = 0.18 * (1. - f * f).sqrt();
            let q = mouth + v(0.462 * f, 0., 0.083 * (1. - f * f).sqrt() * side);
            m.pipe(q - v(-0.025, h, 0.), q + v(-0.025, h, 0.), 0.009, DARK);
        }
        let outlet = pod + v(-1.01, 0.09, side * 0.009);
        let axis = v(-1., 0.18, 0.16 * side).normalize();
        m.lathe(
            outlet,
            axis,
            &[
                [0., 0.209],
                [0.34, 0.208],
                [0.42, 0.186],
                [0.426, 0.152],
                [0.32, 0.14],
            ],
            24,
            DARK,
        );
        m.disc(outlet + axis * 0.341, axis, 0.155, 24, SEAL);
        m.cylinder(
            outlet + axis * 0.277,
            outlet + axis * 0.300,
            0.219,
            24,
            ALLOY,
        );

        // Cross-tubes terminate at the long skid shoes. A separate tread
        // gives the entering pilot a step up to the raised cabin floor.
        let z = side * 1.046;
        m.line(
            &[
                v(-2.3, 0.174, z),
                v(-2.14, 0.096, z),
                v(-1.9, 0.061, z),
                v(1.81, 0.061, z),
                v(2.12, 0.103, z),
                v(2.29, 0.20, z),
                v(2.405, 0.32, z),
            ],
            0.059,
            DARK,
        );
        for x in [-1.18, 1.03] {
            m.line(
                &[
                    v(x, 0.58, 0.44 * side),
                    v(x, 0.49, 0.807 * side),
                    v(x, 0.422, 0.904 * side),
                    v(x, 0.091, z),
                ],
                0.073,
                INK,
            );
            m.cylinder(
                v(x - 0.13, 0.078, z),
                v(x + 0.13, 0.078, z),
                0.087,
                12,
                DARK,
            );
            m.pipe(
                v(x, 0.35, 0.944 * side),
                v(x, 0.33, 1.215 * side),
                0.026,
                ALLOY,
            );
        }
        m.block(v(-0.067, 0.34, side * 1.207), v(2.34, 0.058, 0.156), DARK);
        for i in 0..13 {
            m.block(
                v(0.96 - i as f64 * 0.17, 0.368, side * 1.21),
                v(0.06, 0.008, 0.124),
                GRILLE,
            );
        }
        let light = v(-1.57, 1.1, side * 0.928);
        m.oval(light, v(0.152, 0.081, 0.086), 12, INK);
        let lens = light + v(0.091, 0., 0.031 * side);
        let color = if side > 0. { GREEN } else { RED };
        m.oval(lens, v(0.082, 0.055, 0.074), 12, color);
        lights::halo(glass, lens, color);
        m.line(
            &[
                v(2.17, 1.003, side * 0.555),
                v(2.32, 1.33, side * 0.514),
                v(2.12, 1.664, side * 0.441),
            ],
            0.012,
            SEAL,
        );
    }
    // Compact gimballed landing lamp under the chin.
    m.oval(v(1.914, 0.507, 0.), v(0.254, 0.182, 0.192), 16, INK);
    m.cylinder(v(2.075, 0.47, 0.), v(2.16, 0.45, 0.), 0.113, 20, ALLOY);
    let lamp = v(2.164, 0.449, 0.);
    m.disc(lamp, v(1., -0.23, 0.), 0.09, 20, WHITE);
    lights::halo(glass, lamp, WHITE);
    m.pipe(v(0.95, 2.233, -0.31), v(0.86, 2.67, -0.31), 0.012, SEAL);
    m.lathe(
        hub,
        V::Y,
        &[
            [-0.84, 0.45],
            [-0.53, 0.365],
            [-0.472, 0.245],
            [-0.43, 0.09],
            [-0.01, 0.082],
        ],
        24,
        DARK,
    );
    for (height, r, color) in [
        (-0.465, 0.309, INK),
        (-0.35, 0.207, ALLOY),
        (-0.306, 0.218, DARK),
        (-0.19, 0.102, ALLOY),
    ] {
        m.cylinder(
            hub + V::Y * height,
            hub + V::Y * (height + 0.038),
            r,
            24,
            color,
        );
    }
    let mut blades = Surface::default();
    let mut rotor = Surface::default();
    rotor.cylinder(hub - V::Y * 0.095, hub + V::Y * 0.068, 0.224, 24, ALLOY);
    rotor.oval(hub + V::Y * 0.089, v(0.243, 0.113, 0.243), 18, INK);
    for i in 0..4 {
        let (s, c) = (FRAC_PI_2 * i as f64 + 0.40).sin_cos();
        let radial = v(c, 0., s);
        let tangent = v(-s, 0., c);
        rotor.cylinder(hub + radial * 0.16, hub + radial * 0.72, 0.071, 12, DARK);
        rotor.cylinder(hub + radial * 0.28, hub + radial * 0.46, 0.091, 16, ALLOY);
        let grip = hub + radial * 0.436 + tangent * 0.094;
        rotor.pipe(hub - V::Y * 0.287 + radial * 0.15, grip, 0.016, ALLOY);
        rotor.oval(grip, V::splat(0.048), 8, INK);
        rotor.oriented(
            hub + radial * 0.61,
            [radial * 0.41, V::Y * 0.087, tangent * 0.204],
            DARK,
        );
        for (a, b, color) in [
            (0.74, 4.49, INK),
            (4.49, 4.61, PAINT),
            (4.61, 4.95, INK),
            (4.95, 5.19, CAUTION),
        ] {
            let section = |r: f64| {
                [
                    r,
                    0.141 - 0.44 * (r - 4.88).max(0.),
                    0.278 - 0.091 * (r - 4.88).max(0.),
                    -0.063 * (r / 5.19).powi(2),
                    0.05,
                ]
            };
            foil(
                &mut blades,
                hub,
                tangent,
                radial,
                &[section(a), section(b)],
                0.11,
                color,
            );
        }
    }
    frame.add(Part::RotorHead, rotor);
    frame.add(Part::Rotor, blades);
    let mut fan = Surface::default();
    for i in 0..3 {
        let (s, c) = (TAU * i as f64 / 3.).sin_cos();
        let r = v(c, s, 0.);
        let chord = v(-s, c, 0.);
        for (a, b, color) in [
            (0.08, 0.727, INK),
            (0.727, 0.79, PAINT),
            (0.79, 0.867, STRIPE),
        ] {
            fan.oriented(
                tail + r * ((a + b) * 0.5),
                [r * (b - a), chord * 0.138, V::Z * 0.021],
                color,
            );
        }
    }
    fan.cylinder(tail - V::Z * 0.06, tail + V::Z * 0.074, 0.099, 18, ALLOY);
    frame.add(Part::TailRotor, fan);
    for (part, center, normal, size) in [
        (Part::Disc, hub, V::Y, 5.19),
        (Part::TailDisc, tail, V::Z, 0.867),
    ] {
        let mut disk = Surface::default();
        disk.disc(center, normal, size, 84, DISK);
        frame.add(part, disk);
    }
}
