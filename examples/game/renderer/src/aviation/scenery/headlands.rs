//! The two landing sites share a light pattern but have different silhouettes.
//! All major geometry occupies the same footprints as the room's structures.
use super::*;

pub(super) fn build(m: &mut Surface, lenses: &mut Surface) {
    for site in [RIDGE, LIGHTHOUSE] {
        pad_lights(m, lenses, site);
    }
    relay(m, lenses);
    cape(m, lenses);
}

fn relay(m: &mut Surface, lenses: &mut Surface) {
    let [x, y, z] = RIDGE;
    let hill = v(x.into(), z.into(), -f64::from(y));
    let tower = hill + v(10., 0., -8.);
    mast(m, lenses, tower, 26.);
    m.block(tower + V::Y * 0.099, v(1.37, 0.226, 1.37), DARK);
    // Shallow spun dishes and feed horns on the lattice.
    for (height, angle) in [(11.7, 1.22_f64), (19.1, -1.11), (23.2, 0.49)] {
        let (s, c) = angle.sin_cos();
        let radial = v(c, 0., s);
        let axis = (radial + V::Y * 0.19).normalize();
        let pole = tower + V::Y * height;
        let rim = pole + radial * 0.63;
        m.cylinder(pole, rim, 0.071, 8, DARK);
        m.lathe(
            rim,
            axis,
            &[
                [0., 0.04],
                [0.068, 0.26],
                [0.162, 0.49],
                [0.191, 0.47],
                [0.052, 0.034],
            ],
            18,
            PAINT,
        );
        m.pipe(rim, rim + axis * 0.45, 0.032, ALLOY);
        m.cylinder(rim + axis * 0.381, rim + axis * 0.477, 0.075, 10, DARK);
    }
    let base = hill + v(-8., 0., -10.);
    let block = |m: &mut Surface, at: V, span: V, paint: Paint| m.block(base + at, span, paint);
    block(m, v(0., 0.126, 0.), v(6.22, 0.288, 3.46), DARK);
    block(m, v(0., 1.59, 0.), v(6., 2.737, 3.2), Paint(0xe0dac1, 30.));
    block(m, v(0., 2.96, 0.), v(6.34, 0.125, 3.54), INK);
    block(m, v(0., 3.06, 0.), v(6.46, 0.162, 3.61), STRIPE);
    for sign in [-1., 1.] {
        for side in [-1., 1.] {
            block(
                m,
                v(sign * 2.96, 1.53, side * 1.597),
                v(0.112, 2.82, 0.075),
                INK,
            );
        }
        for row in [0., 1.] {
            // Weather-sealed photovoltaic modules and silver bus bars.
            let p = v(sign * 1.41, 3.159, row * 1.51 - 0.755);
            block(m, p, v(2.71, 0.043, 1.39), ALLOY);
            block(
                m,
                p + V::Y * 0.021,
                v(2.66, 0.014, 1.34),
                Paint(0x173445, 33.),
            );
            for i in -3..=3 {
                block(
                    m,
                    p + v(i as f64 * 0.335, 0.032, 0.),
                    v(0.008, 0.008, 1.34),
                    ALLOY,
                );
            }
        }
        for h in [0.46, 1.32, 2.54] {
            block(m, v(sign * 3.02, h, 0.0), v(0.057, 0.044, 2.87), DARK);
        }
    }
    // Vent stack on the east end, door and station code facing the pad.
    block(m, v(3.033, 1.89, 0.34), v(0.174, 0.95, 1.36), INK);
    for i in -5..=5 {
        block(
            m,
            v(3.11, 1.89 + i as f64 * 0.075, 0.34),
            v(0.084, 0.041, 1.27),
            ALLOY,
        );
    }
    block(m, v(1.59, 1.314, 1.628), v(1.18, 2.24, 0.11), INK);
    block(m, v(1.59, 1.289, 1.68), v(1.034, 2.112, 0.064), STRIPE);
    block(m, v(1.59, 1.897, 1.717), v(0.704, 0.515, 0.031), INK);
    block(
        m,
        v(1.59, 1.897, 1.736),
        v(0.616, 0.429, 0.013),
        Paint(0x5192a3, 33.),
    );
    block(m, v(1.98, 1.226, 1.72), v(0.16, 0.044, 0.085), ALLOY);
    block(m, v(1.59, 0.095, 1.86), v(1.33, 0.19, 0.554), DARK);
    block(m, v(1.59, 2.633, 1.739), v(0.482, 0.127, 0.21), DARK);
    block(m, v(1.59, 2.597, 1.818), v(0.43, 0.056, 0.112), WHITE);
    block(m, v(-1.03, 1.83, 1.638), v(2.733, 0.697, 0.096), INK);
    m.stencil(
        "RELAY 07",
        base + v(-1.03, 1.83, 1.693),
        V::X,
        V::Y,
        0.332,
        PAINT,
    );
    block(m, v(-1.592, 0.784, 1.71), v(1.56, 0.606, 0.245), ALLOY);
    block(m, v(-1.592, 0.784, 1.835), v(1.43, 0.488, 0.042), GRILLE);
}

fn cape(m: &mut Surface, lenses: &mut Surface) {
    let pad = v(
        LIGHTHOUSE[0] as f64,
        LIGHTHOUSE[2] as f64,
        -LIGHTHOUSE[1] as f64,
    );
    let base = pad + v(-12., 0., -9.);
    let y = V::Y;
    for (i, [lo, hi]) in [
        [-0.14, 1.],
        [1., 6.],
        [6., 9.5],
        [9.5, 13.],
        [13., 16.5],
        [16.5, 18.],
    ]
    .into_iter()
    .enumerate()
    {
        let paint = match i {
            0 => DARK,
            2 | 4 => STRIPE,
            _ => Paint(0xdcd8bf, 31.),
        };
        m.lathe(
            base,
            y,
            &[[lo, 3.02 - lo * 0.065], [hi, 3.02 - hi * 0.065]],
            28,
            paint,
        );
        if i > 0 {
            m.block(
                base + v(0., (lo + hi) * 0.5, 3.08 - 0.065 * (lo + hi) * 0.5),
                v(0.48, 1.06, 0.19),
                INK,
            );
        }
    }
    for (height, radius) in [(18., 2.92), (18.41, 2.46), (21.87, 2.37)] {
        m.cylinder(
            base + y * height,
            base + y * (height + 0.34),
            radius,
            24,
            INK,
        );
    }
    m.cylinder(
        base + y * 18.56,
        base + y * 21.89,
        1.88,
        20,
        Paint(0xffedab, 15.),
    );
    let rail = |i: i32| {
        let (s, c) = (TAU * i as f64 / 20.).sin_cos();
        v(s, 0., c)
    };
    for i in 0..20 {
        let r = rail(i);
        m.pipe(
            base + r * 1.93 + y * 18.64,
            base + r * 1.93 + y * 21.94,
            0.066,
            DARK,
        );
        m.pipe(
            base + r * 2.8 + y * 18.26,
            base + r * 2.8 + y * 19.39,
            0.044,
            ALLOY,
        );
        for h in [18.87, 19.39] {
            m.pipe(
                base + r * 2.8 + y * h,
                base + rail(i + 1) * 2.8 + y * h,
                0.032,
                ALLOY,
            );
        }
    }
    m.lathe(
        base,
        y,
        &[[22.18, 2.37], [23.6, 0.18], [24.1, 0.091]],
        24,
        STRIPE,
    );
    lights::halo(lenses, base + y * 24.14, BEACON);
    lights::halo(lenses, base + y * 20.23, Paint(0xffedab, 17.));
    m.oval(base + y * 24.14, V::splat(0.16), 12, BEACON);
    let home = pad + v(8., 0., -12.);
    m.block(home + y * 1.6, v(10., 3.21, 7.2), Paint(0xe8dbc0, 31.));
    for sign in [-1., 1.] {
        m.oriented(
            home + v(0., 3.84, sign * 1.84),
            [V::X * 10.61, y * 0.17, v(0., -1.41, sign * 4.04)],
            STRIPE,
        );
        for x in [-3., 0., 3.] {
            m.block(home + v(x, 1.61, sign * 3.59), v(1.42, 1.23, 0.12), KEEL);
        }
    }
    let door = home + v(0., 1.104, 3.652);
    m.block(door, v(1.272, 2.21, 0.091), INK);
    m.block(door + V::Z * 0.06, v(1.069, 2.08, 0.064), STRIPE);
    m.block(door + v(0.39, 0.1, 0.103), v(0.147, 0.044, 0.061), ALLOY);
    // Railings along the eaves and casements either side of the entrance.
    for side in [-1., 1.] {
        m.block(
            home + v(0., 3.129, side * 3.727),
            v(10.44, 0.164, 0.17),
            INK,
        );
        for x in [-3., 3.] {
            let p = home + v(x, 1.61, side * 3.65);
            m.block(p, v(1.3, 1.131, 0.046), Paint(0x4b8596, 33.));
            m.block(p + V::Z * 0.03 * side, v(0.047, 1.13, 0.047), PAINT);
            m.block(p + V::Z * 0.03 * side, v(1.31, 0.047, 0.047), PAINT);
            m.block(p - V::Y * 0.62, v(1.584, 0.087, 0.28), PAINT);
        }
    }
}
