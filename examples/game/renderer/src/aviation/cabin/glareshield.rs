//! Rubber hood over the warning lights and a direct-reading standby
//! compass. The compass card is mechanical, even with the battery off.
use super::*;

pub(super) fn fit(m: &mut Surface, dash: V, seat: V, heli: bool) {
    let strip = dash + v(0.012, 0.243, seat.z - 0.061);
    m.block(strip, v(0.099, 0.056, 0.415), RUBBER);
    m.block(
        strip + v(-0.018, 0.027, 0.),
        v(0.097, 0.009, 0.419),
        LEATHER,
    );
    for s in [-1., 1.] {
        let p = strip + V::Z * s * 0.205;
        m.cylinder(p - V::X * 0.049, p + V::X * 0.049, 0.027, 18, RUBBER);
        let stud = p - V::X * 0.05;
        m.cylinder(stud, stud - V::X * 0.003, 0.006, 10, DARK);
        m.block(stud - V::X * 0.003, v(0.002, 0.001, 0.009), SEAL);
    }
    let row = strip - V::X * 0.05;
    let a = V::Y * 0.017;
    let b = V::Z * 0.191;
    m.panel([row - a - b, row - a + b, row + a + b, row + a - b], STATUS);

    let card = dash + v(0.044, 0.301, -0.174);
    m.block(card - V::Y * 0.049, v(0.088, 0.032, 0.13), DARK);
    m.lathe(
        card,
        -V::X,
        &[
            [-0.074, 0.006],
            [-0.062, 0.049],
            [-0.034, 0.066],
            [0.03, 0.07],
            [0.052, 0.064],
            [0.057, 0.058],
            [0.055, 0.052],
        ],
        36,
        RUBBER,
    );
    m.disc(card - V::X * 0.056, -V::X, 0.056, 36, COMPASS);
    for i in 0..4 {
        let (s, c) = (i as f64 * FRAC_PI_2 + 0.784).sin_cos();
        let bolt = card + v(-0.054, 0.061 * s, 0.061 * c);
        m.cylinder(bolt, bolt - V::X * 0.004, 0.0038, 8, ALLOY);
    }
    // Knurled power, range and brightness encoders. The map hood,
    // faceplate and fasteners stay in the same draw as the cabin.
    let nav = dash + v(-0.079, 0.016, -0.186);
    for side in [-1., 1.] {
        let q = nav + V::Z * side * 0.195;
        for y in [-0.138, 0.139] {
            let bolt = q + V::Y * y;
            m.cylinder(bolt, bolt - V::X * 0.005, 0.005, 8, DARK);
            m.block(bolt - V::X * 0.005, v(0.002, 0.001, 0.007), SEAL);
        }
        for y in [-0.084, 0.083] {
            let knob = q + V::Y * y;
            m.cylinder(knob, knob - V::X * 0.015, 0.012, 20, DARK);
            m.cylinder(knob - V::X * 0.015, knob - V::X * 0.022, 0.009, 16, RUBBER);
            m.block(knob + v(-0.022, 0.005, 0.), v(0.001, 0.006, 0.0018), PAINT);
        }
    }
    let cap = nav + v(-0.009, 0.154, 0.);
    m.oriented(
        cap,
        [v(0.05, -0.007, 0.), V::Y * 0.011, V::Z * 0.424],
        RUBBER,
    );
    let id = dash + v(-0.011, 0.183, -0.182);
    m.block(id, v(0.013, 0.032, 0.117), INK);
    m.stencil(
        if heli { "K-61" } else { "NX 42" },
        id - V::X * 0.007,
        V::Z,
        V::Y,
        0.019,
        ENAMEL,
    );

    let fuses = dash + v(-0.018, -0.216, -0.384);
    m.block(fuses, v(0.037, 0.089, 0.196), SEAL);
    for i in 0..10 {
        let p = fuses
            + v(
                -0.019,
                (i / 5) as f64 * 0.038 - 0.019,
                (i % 5) as f64 * 0.037 - 0.074,
            );
        m.cylinder(p, p - V::X * 0.005, 0.014, 12, DARK);
        m.cylinder(p - V::X * 0.005, p - V::X * 0.016, 0.011, 16, RUBBER);
        m.disc(
            p - V::X * 0.017,
            -V::X,
            0.005,
            10,
            if i == 0 { STRIPE } else { PAINT },
        );
    }
}
