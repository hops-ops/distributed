//! Seat rails, instrument binnacles, avionics, pedals, cyclic or yoke.
//! Instrument faces carry their own coordinates so the GPU can drive them
//! directly from the pilot packet, without a canvas or per-frame textures.
use super::*;

mod glareshield;

/// Starboard pilot's pedals. The passenger set is mirrored about the keel.
pub(super) fn pedal(kind: Kind, side: f64) -> V {
    let floor = if kind == Kind::Helicopter {
        0.62
    } else {
        0.702
    };
    v(
        panel(kind).x + 0.11,
        floor + 0.16,
        seat(kind).z - side * 0.10,
    )
}

fn panel(kind: Kind) -> V {
    match kind {
        Kind::Helicopter => v(1.195, 1.218, 0.),
        Kind::Plane => v(0.775, 1.242, 0.),
    }
}

/// Centre of the rotary switch. The pilot grips the raised selector.
pub(super) fn starter(kind: Kind) -> V {
    let offset = match kind {
        Kind::Helicopter => v(-0.142, -0.198, 0.079),
        Kind::Plane => v(-0.164, -0.21, -0.041),
    };
    panel(kind) + offset
}

fn switch(kind: Kind, frame: &mut Airframe, dash: &mut Surface) {
    let grip = starter(kind);
    let face = grip + V::X * 0.071;
    dash.lathe(
        face,
        -V::X,
        &[
            [-0.097, 0.068],
            [-0.042, 0.067],
            [-0.023, 0.055],
            [-0.006, 0.054],
            [0., 0.051],
        ],
        32,
        TRIM,
    );
    dash.cylinder(face + V::X * 0.006, face, 0.051, 32, SEAL);
    dash.cylinder(face, face - V::X * 0.004, 0.037, 32, ALLOY);
    for (angle, paint) in [(0_f64, PAINT), (0.79, GREEN), (1.28, CAUTION)] {
        let (s, c) = angle.sin_cos();
        let index = face + v(-0.003, 0.044 * c, 0.044 * s);
        dash.disc(index, -V::X, 0.004, 8, paint);
    }
    let mut key = Surface::default();
    key.lathe(
        face,
        -V::X,
        &[
            [0.004, 0.022],
            [0.009, 0.024],
            [0.017, 0.024],
            [0.022, 0.018],
            [0.048, 0.018],
            [0.052, 0.029],
            [0.06, 0.031],
            [0.064, 0.028],
        ],
        28,
        RUBBER,
    );
    key.disc(grip + V::X * 0.007, -V::X, 0.028, 28, RUBBER);
    key.block(grip - V::X * 0.003, v(0.026, 0.059, 0.015), STRIPE);
    key.block(grip + v(-0.017, 0.019, 0.), v(0.003, 0.014, 0.004), PAINT);
    frame.add(Part::Starter, key);
}

pub(super) fn fit(kind: Kind, frame: &mut Airframe) {
    let heli = kind == Kind::Helicopter;
    let seat = seat(kind);
    let (floor, width) = if heli { (0.62, 0.765) } else { (0.702, 0.535) };
    let mut m = Surface::default();
    let mut stick = Surface::default();
    let mut start = seat;
    let rows = if heli { 2 } else { 1 };
    m.block(
        v(0.17, floor, 0.),
        v(if heli { 2.86 } else { 1.96 }, 0.10, width * 1.93),
        RUBBER,
    );
    for _ in 0..rows {
        for side in [-1., 1.] {
            let s = v(start.x, start.y, start.z * side);
            m.block(s + v(-0.068, -0.252, 0.), v(0.39, 0.20, 0.37), DARK);
            for z in [-0.17, 0.17] {
                m.pipe(
                    s + v(-0.29, -0.185, z),
                    s + v(0.27, -0.185, z),
                    0.025,
                    ALLOY,
                );
            }
            m.oval(
                s + v(0.032, -0.096, 0.),
                v(0.295, 0.102, 0.245),
                16,
                LEATHER,
            );
            m.oriented(
                s + v(-0.182, 0.16, 0.),
                [v(0.118, 0.018, 0.), v(-0.09, 0.53, 0.), v(0., 0., 0.46)],
                LEATHER,
            );
            for z in [-0.18, 0.18] {
                m.oval(s + v(-0.125, 0.19, z), v(0.092, 0.252, 0.065), 12, LEATHER);
                m.line(
                    &[
                        s + v(-0.16, 0.427, z),
                        s + v(-0.072, 0.31, z),
                        s + v(-0.09, -0.03, z * 1.21),
                    ],
                    0.022,
                    RUBBER,
                );
                m.block(s + v(-0.09, -0.014, z * 1.26), v(0.055, 0.055, 0.05), RED);
                m.pipe(
                    s + v(-0.21, 0.36, z * 0.5),
                    s + v(-0.21, 0.51, z * 0.5),
                    0.013,
                    ALLOY,
                );
            }
            m.oval(s + v(-0.221, 0.55, 0.), v(0.105, 0.146, 0.185), 14, LEATHER);
        }
        start.x -= 1.1;
    }
    let dash = panel(kind);
    let w = if heli { 0.74 } else { 0.576 };
    m.block(dash + v(0.116, -0.055, 0.), v(0.24, 0.505, 2. * w), TRIM);
    m.block(
        dash + v(0.104, 0.209, 0.),
        v(0.29, 0.037, 2. * w + 0.02),
        SEAL,
    );
    m.oval(dash + v(0.079, 0.213, 0.), v(0.123, 0.041, w), 24, RUBBER);
    // A soft rolled edge around the coaming, two rows of fasteners,
    // a demister outlet, and a pair of circular air vents.
    let edge = dash + v(-0.044, 0.21, 0.);
    m.cylinder(edge - V::Z * w, edge + V::Z * w, 0.017, 14, LEATHER);
    m.pipe(
        edge - v(0.013, -0.011, w),
        edge + v(-0.013, 0.011, w),
        0.0019,
        DARK,
    );
    for i in 0..12 {
        let z = ((i as f64 / 11.) * 2. - 1.) * (w - 0.015);
        for y in [-0.28, 0.18] {
            let stud = dash + v(-0.005, y, z);
            m.cylinder(stud, stud - V::X * 0.003, 0.0058, 10, ALLOY);
            m.block(stud - V::X * 0.004, v(0.002, 0.001, 0.006), SEAL);
        }
    }
    for side in [-1., 1.] {
        let duct = dash + v(0.085, 0.254, 0.164 * side);
        m.block(duct, v(0.051, 0.004, 0.241), SEAL);
        for i in -6..7 {
            m.block(
                duct + v(0., 0.003, i as f64 * 0.0184),
                v(0.045, 0.004, 0.003),
                DARK,
            );
        }
    }
    let socket = dash + v(-0.023, 0.111, -0.48);
    for y in [0., -0.166] {
        let p = socket + V::Y * y;
        m.cylinder(p, p + V::X * 0.019, 0.053, 24, DARK);
        m.disc(p - V::X * 0.002, -V::X, 0.046, 24, SEAL);
        for j in -3..4 {
            let h = j as f64 * 0.011;
            let width = (0.046_f64.powi(2) - h * h).sqrt();
            m.block(p + v(-0.003, h, 0.), v(0.008, 0.0028, width * 2.), DARK);
        }
    }
    for i in 0..6 {
        let offset = v(
            -0.015,
            0.078 - (i / 3) as f64 * 0.159,
            seat.z + ((i % 3) as f64 - 1.) * 0.161,
        );
        let center = dash + offset;
        m.cylinder(
            center + V::X * 0.018,
            center - V::X * 0.012,
            0.078,
            32,
            DARK,
        );
        m.lathe(
            center,
            -V::X,
            &[
                [0.012, 0.077],
                [0.014, 0.076],
                [0.016, 0.071],
                [0.016, 0.068],
                [0.012, 0.066],
            ],
            36,
            ALLOY,
        );
        m.disc(
            center - V::X * 0.013,
            -V::X,
            0.067,
            32,
            Paint(0x15191a, DIAL + i as f32),
        );
        for j in 0..4 {
            let (s, c) = (FRAC_PI_2 * j as f64 + PI * 0.25).sin_cos();
            let q = center + v(-0.015, 0.074 * c, 0.074 * s);
            m.disc(q, -V::X, 0.0037, 6, ALLOY);
        }
    }
    // Central moving map with a dark rubber glare hood and pushbuttons.
    let nav = dash + v(-0.037, 0.016, -0.186);
    m.block(nav, v(0.077, 0.32, 0.421), SEAL);
    let p = nav - v(0.041, 0., 0.);
    let u = V::Z * 0.182;
    let a = V::Y * 0.126;
    m.panel([p - u - a, p + u - a, p + u + a, p - u + a], LCD);
    for i in 0..8 {
        let z = i as f64 * 0.041 - 0.143;
        m.block(p + v(-0.002, -0.144, z), v(0.01, 0.013, 0.027), DARK);
        m.block(p + v(-0.008, -0.144, z), v(0.002, 0.002, 0.010), PAINT);
    }
    glareshield::fit(&mut m, dash, seat, heli);
    switch(kind, frame, &mut m);
    for i in 0..11 {
        let z = (i as f64 - 5.) * 0.06 + 0.088;
        if (z - starter(kind).z).abs() < 0.075 {
            continue;
        }
        let base = dash + v(-0.008, -0.22, z);
        m.cylinder(base, base - V::X * 0.016, 0.015, 8, ALLOY);
        m.pipe(
            base,
            base + v(-0.04, if i % 3 == 0 { -0.015 } else { 0.018 }, 0.),
            0.005,
            ALLOY,
        );
        m.block(
            base + V::Y * 0.026,
            v(0.013, 0.007, 0.016),
            if i < 2 { CAUTION } else { GREEN },
        );
    }
    for side in [-1., 1.] {
        // The second handhold is inboard of the door cut, on the
        // fixed part of the roof. Short mounts meet the curved liner.
        let rail = v(
            seat.x,
            if heli { 2.248 } else { 2.076 },
            side * if heli { 0.362 } else { 0.251 },
        );
        let mount = V::Y * 0.086 - V::Z * side * 0.041;
        m.line(
            &[
                rail - V::X * 0.17 + mount,
                rail - V::X * 0.152,
                rail + V::X * 0.152,
                rail + V::X * 0.17 + mount,
            ],
            0.013,
            DARK,
        );
        m.cylinder(rail - V::X * 0.115, rail + V::X * 0.115, 0.016, 12, RUBBER);
        for foot in [-1., 1.] {
            let mut p = pedal(kind, foot);
            p.z *= side;
            m.oriented(
                p,
                [v(0.027, 0., 0.), v(0.064, 0.143, 0.), v(0., 0., 0.123)],
                DARK,
            );
            m.pipe(p, p - v(0.10, 0.12, 0.), 0.018, ALLOY);
        }
    }
    m.block(
        v(dash.x - 0.34, floor + 0.13, 0.),
        v(0.70, 0.31, 0.16),
        DARK,
    );
    for i in 0..4 {
        let p = v(dash.x - 0.38, floor + 0.29, i as f64 * 0.028 - 0.046);
        m.pipe(p, p + v(-0.02, 0.12, 0.), 0.008, ALLOY);
        m.block(
            p + v(-0.02, 0.12, 0.),
            v(0.054, 0.035, 0.026),
            [RED, RUBBER, CAUTION, SEAL][i],
        );
    }
    let base = pivot(kind, Part::Stick);
    let grip = seat + v(0.4, 0.204, 0.);
    if heli {
        stick.line(
            &[base, base + v(0.046, 0.28, 0.), grip - v(0., 0.07, 0.)],
            0.021,
            DARK,
        );
        stick.cylinder(
            grip - v(0., 0.085, 0.),
            grip + v(0.016, 0.065, 0.),
            0.017,
            16,
            RUBBER,
        );
        stick.oval(grip + v(0.008, 0.061, 0.), v(0.043, 0.031, 0.042), 18, TRIM);
        let face = grip + v(-0.034, 0.065, 0.);
        stick.cylinder(face, face - V::X * 0.003, 0.025, 18, SEAL);
        for z in [-0.012, 0.012] {
            let p = face + V::Z * z;
            stick.cylinder(
                p,
                p - V::X * 0.009,
                0.009,
                12,
                if z > 0. { RED } else { DARK },
            );
        }
        stick.oval(
            grip + v(0.017, 0.092, 0.),
            v(0.013, 0.008, 0.015),
            12,
            RUBBER,
        );
        let pin = pivot(kind, Part::Collective);
        let lever = collective();
        m.block(pin - v(0., 0.066, 0.), v(0.134, 0.167, 0.072), DARK);
        m.cylinder(pin - V::Z * 0.052, pin + V::Z * 0.052, 0.049, 12, ALLOY);
        let mut handle = Surface::default();
        handle.pipe(pin, lever - V::X * 0.08, 0.023, DARK);
        handle.cylinder(lever - V::X * 0.111, lever + V::X * 0.087, 0.017, 16, SEAL);
        for i in 0..8 {
            let band = lever + V::X * (-0.096 + 0.024 * i as f64);
            handle.cylinder(band, band + V::X * 0.004, 0.018, 16, RUBBER);
        }
        handle.block(lever + V::X * 0.113, v(0.083, 0.095, 0.063), DARK);
        handle.cylinder(
            lever + v(0.104, 0.047, 0.),
            lever + v(0.104, 0.056, 0.),
            0.014,
            8,
            CAUTION,
        );
        frame.add(Part::Collective, handle);
    } else {
        // A low U yoke keeps the shaft below the directional gyro.
        let hub = grip - V::Y * 0.166;
        stick.pipe(hub, hub + V::X * 0.32, 0.018, ALLOY);
        for ring in 0..6 {
            let p = hub + V::X * (0.187 + ring as f64 * 0.012);
            stick.cylinder(p, p + V::X * 0.009, 0.031, 18, RUBBER);
        }
        for side in [-1., 1.] {
            stick.line(
                &[
                    hub,
                    hub + v(0., 0.014, side * 0.128),
                    grip + v(-0.014, -0.104, side * 0.154),
                    grip + v(-0.03, -0.055, side * 0.17),
                    grip + v(-0.046, 0.078, side * 0.17),
                ],
                0.017,
                RUBBER,
            );
            let thumb = grip + v(-0.045, 0.073, side * 0.165);
            stick.oval(thumb, v(0.024, 0.017, 0.029), 16, TRIM);
            stick.block(
                thumb + v(-0.019, 0.008, -side * 0.005),
                v(0.011, 0.011, 0.018),
                if side < 0. { RED } else { DARK },
            );
            stick.cylinder(thumb - V::Y * 0.013, thumb - V::Y * 0.015, 0.019, 14, ALLOY);
            let spoke = hub + v(-0.004, 0.006, side * 0.068);
            stick.oriented(
                spoke,
                [V::X * 0.024, V::Y * 0.038, v(0., 0.013, 0.134 * side)],
                TRIM,
            );
        }
        stick.oval(hub, v(0.047, 0.041, 0.062), 20, TRIM);
        let cap = hub - V::X * 0.049;
        stick.cylinder(cap, hub, 0.033, 28, SEAL);
        stick.lathe(
            cap,
            -V::X,
            &[[0., 0.033], [0.002, 0.031], [0.002, 0.03], [0., 0.03]],
            28,
            ALLOY,
        );
        stick.disc(cap - V::X * 0.001, -V::X, 0.029, 28, CREST);
    }
    frame.add(Part::Interior, m);
    frame.add(Part::Stick, stick);
}
