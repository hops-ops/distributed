//! High-wing, short-field utility aircraft with tapered wings, strut
//! bracing, split flaps and a tricycle undercarriage.
use super::*;

pub(super) mod cowling;

pub(super) fn build(frame: &mut Airframe, m: &mut Surface, glass: &mut Surface) {
    let kind = Kind::Plane;
    let root = v(0., 2.24, 0.);
    let aero = |reach: f64| {
        let r = reach.abs();
        let taper = (r - 2.12).max(0.) * 0.122;
        [
            reach,
            1.022 - taper * 0.61,
            1.962 - taper,
            0.024 * r,
            0.032 - r * 0.006,
        ]
    };
    foil(
        m,
        root,
        V::X,
        V::Z,
        &[aero(-0.81), aero(0.), aero(0.81)],
        0.126,
        PAINT,
    );
    let mut flaps = Surface::default();
    let mut main_gear = Surface::default();
    let mut legs = Surface::default();
    let mut fork = Surface::default();
    for side in [-1., 1.] {
        let strip = |mesh: &mut Surface, a: f64, b: f64, paint: Paint| {
            let section = |r| {
                let mut s = aero(side * r);
                s[2] = s[1] + 0.539;
                s
            };
            let mut pair = [section(a), section(b)];
            if side < 0. {
                pair.reverse();
            }
            foil(mesh, root, V::X, V::Z, &pair, 0.124, paint);
        };
        strip(m, 0.81, 2.12, PAINT);
        strip(m, 2.12, 4.19, PAINT);
        let mut high_lift = [
            [0.818 * side, 0., 0.395, 0.013, 0.088],
            [2.11 * side, 0., 0.395, 0.039, 0.10],
        ];
        if side < 0. {
            high_lift.reverse();
        }
        foil(
            &mut flaps,
            v(-0.553, 2.224, 0.),
            V::X,
            V::Z,
            &high_lift,
            0.128,
            PAINT,
        );
        for z in [0.916, 1.988] {
            let pin = v(-0.539, 2.216 + z * 0.024, side * z);
            m.oval(pin, v(0.11, 0.036, 0.019), 10, DARK);
        }
        strip(m, 4.19, 4.32, KEEL);
        strip(m, 4.32, 4.46, PAINT);
        strip(m, 4.46, 4.82, STRIPE);
        strip(m, 4.82, 5.135, PAINT);
        strip(m, 5.135, 5.461, KEEL);
        m.oval(
            v(0.118, 2.372, 5.43 * side),
            v(0.651, 0.070, 0.114),
            20,
            KEEL,
        );
        let lens = v(0.476, 2.387, 5.497 * side);
        m.oval(lens, v(0.145, 0.052, 0.042), 16, DARK);
        let marker = lens + v(0.041, 0.003, 0.016 * side);
        let color = if side > 0. { GREEN } else { RED };
        m.oval(marker, v(0.09, 0.036, 0.042), 18, color);
        lights::halo(glass, marker, color);
        m.oval(
            lens + v(-0.079, 0., 0.026 * side),
            v(0.036, 0.024, 0.025),
            12,
            WHITE,
        );
        // Wing landing lights. The shader projects a pool along this
        // axis using the aircraft's pitch and bank.
        let aim = v(1., -0.154, 0.).normalize();
        let lamp = v(1.055, 2.301, side * 2.37);
        m.oval(lamp - aim * 0.089, v(0.098, 0.085, 0.135), 16, DARK);
        m.cylinder(lamp - aim * 0.033, lamp, 0.073, 20, ALLOY);
        m.disc(lamp + aim * 0.002, aim, 0.059, 20, WHITE);
        lights::halo(glass, lamp, WHITE);
        // Tiedown ring, pitot probe and flush fuel cap on the top surface.
        let cap = v(0.38, 2.429, side * 1.158);
        m.cylinder(cap - V::Y * 0.035, cap, 0.063, 20, DARK);
        m.disc(cap + V::Y * 0.001, V::Y, 0.055, 20, ALLOY);
        m.block(cap + V::Y * 0.003, v(0.013, 0.008, 0.052), DARK);
        if side < 0. {
            let port = v(0.512, 2.228, -3.37);
            m.block(port, v(0.146, 0.104, 0.024), KEEL);
            m.cylinder(port, port + V::X * 0.607, 0.012, 12, ALLOY);
            m.cylinder(port + V::X * 0.606, port + V::X * 0.65, 0.008, 8, DARK);
        }
        let mut flap = Surface::default();
        let mut edge = [
            [2.125 * side, 0., 0.393, 0.04, 0.1],
            [5.37 * side, 0., 0.237, 0.119, 0.1],
        ];
        if side < 0. {
            edge.reverse();
        }
        foil(
            &mut flap,
            v(-0.559, 2.224, 0.),
            V::X,
            V::Z,
            &edge,
            0.121,
            PAINT,
        );
        frame.add(
            if side < 0. {
                Part::PortAileron
            } else {
                Part::StarboardAileron
            },
            flap,
        );
        for i in 0..4 {
            let r = 2.28 + i as f64;
            m.block(
                v(-0.541, 2.211 + 0.024 * r, r * side),
                v(0.172, 0.039, 0.041),
                DARK,
            );
        }
        // Streamlined wing struts and the smaller jury brace.
        let shoe = v(-1.28, 0.956, side * 0.461);
        let joint = v(-0.583, 2.271, side * 3.067);
        let rod = joint - shoe;
        m.oriented(
            (shoe + joint) * 0.5,
            [v(0.115, 0., 0.), rod, rod.cross(V::X).normalize() * 0.052],
            PAINT,
        );
        m.pipe(shoe + V::Z * side * 0.035, shoe + rod * 0.134, 0.064, KEEL);
        m.pipe(
            shoe + rod * 0.622,
            v(-0.272, 2.182, side * 2.105),
            0.018,
            DARK,
        );
        m.pipe(
            shoe + rod * 0.64,
            v(-0.35, 2.252, side * 2.44),
            0.019,
            ALLOY,
        );
        m.pipe(
            v(-0.192, 2.18, side * 1.625),
            v(0.802, 2.16, side * 1.625),
            0.017,
            DARK,
        );
        // Step beam, non-slip tread and diagonal support.
        let aft = v(-0.45, 0.589, side * 0.612);
        let fore = v(0.36, 0.589, side * 0.817);
        m.cylinder(aft, fore, 0.033, 12, ALLOY);
        m.pipe(aft, v(-0.64, 0.841, side * 0.343), 0.039, KEEL);
        m.oval(aft, V::splat(0.042), 12, DARK);
        m.block(v(0.32, 0.472, side * 0.898), v(0.48, 0.051, 0.22), GRILLE);
        m.pipe(
            v(0.44, 0.48, side * 0.851),
            v(0.46, 0.76, side * 0.479),
            0.034,
            DARK,
        );
        // Two brackets carry the tread down from the step beam.
        for f in [0.79, 0.968] {
            let socket = aft.lerp(fore, f);
            let lug = v(socket.x + 0.062, 0.476, 0.908 * side);
            m.pipe(socket, lug, 0.021, ALLOY);
            m.oval(socket, V::splat(0.033), 10, DARK);
        }
        for i in 0..9 {
            m.block(
                v(0.12 + 0.05 * f64::from(i), 0.5, side * 0.906),
                v(0.016, 0.008, 0.188),
                RUBBER,
            );
        }
        for i in 0..5 {
            let x = 1.5 + i as f64 * 0.061;
            m.oriented(
                v(x, 1.236, side * (0.592 - (x - 1.5) * 0.084)),
                [v(0.034, 0., 0.), v(-0.04, 0.141, 0.), v(0., 0., 0.018)],
                GRILLE,
            );
        }
        let front = v(-0.879, 0.831, side * 0.32);
        let main = pivot(kind, Part::MainGear) + V::Z * side * gear::TRACK;
        legs.oriented(
            (front + main) * 0.5,
            [
                V::X * 0.166,
                main - front,
                (main - front).cross(V::X).normalize() * 0.08,
            ],
            KEEL,
        );
        legs.pipe(v(-0.345, 0.844, 0.491 * side), main, 0.046, ALLOY);
        // The brake disc moves with the axle. The caliper and feed
        // line follow the compression of the strut without spinning.
        let inside = main - V::Z * side * 0.119;
        main_gear.cylinder(inside, inside + V::Z * side * 0.018, 0.132, 24, DARK);
        let caliper = inside + v(-0.075, 0.078, 0.);
        legs.block(caliper, v(0.063, 0.093, 0.061), DARK);
        legs.pipe(caliper, inside, 0.027, DARK);
        let seat = front.lerp(main, 0.763) - V::X * 0.089;
        legs.line(
            &[
                front - V::X * 0.089,
                seat,
                caliper + v(-0.015, 0.005, -side * 0.08),
                caliper,
            ],
            0.009,
            SEAL,
        );
        for f in [0.396, 0.717] {
            let clip = front.lerp(main, f) - V::X * 0.085;
            legs.oval(clip, v(0.021, 0.019, 0.017), 10, ALLOY);
        }
        wheel(&mut main_gear, main, 0.322);
    }
    // Oleo nose strut, torque links and fork.
    fork.cylinder(v(1.78, 0.389, 0.), v(1.737, 0.884, 0.), 0.053, 14, ALLOY);
    m.cylinder(v(1.76, 0.597, 0.), v(1.74, 0.991, 0.), 0.082, 14, PAINT);
    // Scissors prevent the sliding oleo from twisting inside its leg.
    let knee = v(1.59, 0.555, 0.);
    let pin = v(1.752, 0.425, 0.);
    fork.cylinder(knee - V::Z * 0.056, knee + V::Z * 0.056, 0.013, 12, ALLOY);
    for side in [-1., 1.] {
        let shift = V::Z * side * 0.036;
        let top = v(1.736, 0.691, 0.);
        fork.line(&[top + shift, knee + shift, pin + shift], 0.016, DARK);
        fork.pipe(
            v(1.78, 0.557, 0.),
            v(1.72, 0.254, side * 0.104),
            0.034,
            DARK,
        );
    }
    let mut nose = Surface::default();
    wheel(&mut nose, pivot(kind, Part::NoseWheel), 0.255);
    frame.add(Part::NoseFork, fork);
    frame.add(Part::MainLegs, legs);
    frame.add(Part::NoseWheel, nose);
    frame.add(Part::MainGear, main_gear);
    frame.add(Part::Flaps, flaps);
    let rear = v(-4.11, 1.42, 0.);
    foil(
        m,
        rear,
        V::X,
        V::Z,
        &[
            [-2., 0.357, 0.561, 0., 0.],
            [0., 0.815, 1.02, 0., 0.],
            [2., 0.357, 0.561, 0., 0.],
        ],
        0.127,
        PAINT,
    );
    let mut elevator = Surface::default();
    foil(
        &mut elevator,
        rear,
        V::X,
        V::Z,
        &[
            [-1.96, -0.22, 0.237, 0., 0.],
            [0., -0.22, 0.4, 0., 0.],
            [1.96, -0.22, 0.237, 0., 0.],
        ],
        0.142,
        KEEL,
    );
    frame.add(Part::Elevator, elevator);
    for (a, b, mat) in [
        (0., 0.84, KEEL),
        (0.84, 1., STRIPE),
        (1., 1.078, PAINT),
        (1.078, 1.443, KEEL),
    ] {
        let profile = |y| [y, 1.08 - y * 0.77, 1.481 - y * 0.71, 0., 0.];
        foil(m, rear, V::X, V::Y, &[profile(a), profile(b)], 0.16, mat);
    }
    let mut rudder = Surface::default();
    foil(
        &mut rudder,
        rear,
        V::X,
        V::Y,
        &[
            [0.017, -0.415, 0.388, 0., 0.],
            [1.42, -0.504, 0.224, 0., 0.],
        ],
        0.17,
        PAINT,
    );
    frame.add(Part::Rudder, rudder);
    let beacon = v(-4.35, 2.872, 0.);
    m.oval(beacon, v(0.084, 0.045, 0.051), 12, BEACON);
    lights::halo(glass, beacon, BEACON);
    m.pipe(v(-1.42, 1.942, 0.), v(-1.62, 2.547, 0.), 0.015, SEAL);
    let center = pivot(kind, Part::Rotor);
    m.lathe(
        center,
        V::X,
        &[
            [-0.102, 0.183],
            [-0.069, 0.199],
            [0.025, 0.201],
            [0.139, 0.151],
            [0.235, 0.066],
            [0.26, 0.004],
        ],
        32,
        STRIPE,
    );
    m.cylinder(
        center - V::X * 0.075,
        center - V::X * 0.038,
        0.212,
        24,
        ALLOY,
    );
    let mut prop = Surface::default();
    for k in 0..3 {
        let (s, c) = (TAU * k as f64 / 3. + 0.56).sin_cos();
        let radial = v(0., c, s);
        let chord = v(0., -s, c);
        for (a, b, paint) in [
            (0.17, 0.899, INK),
            (0.899, 0.94, PAINT),
            (0.94, 1.016, INK),
            (1.016, 1.109, CAUTION),
        ] {
            let profile = |r: f64| [r, 0.098 - r * 0.051, 0.162 - 0.051 * r, 0., 0.65 - r * 0.47];
            foil(
                &mut prop,
                center,
                chord,
                radial,
                &[profile(a), profile(b)],
                0.175,
                paint,
            );
        }
        prop.cylinder(
            center + radial * 0.084,
            center + radial * 0.278,
            0.051,
            12,
            ALLOY,
        );
    }
    frame.add(Part::Rotor, prop);
    let mut blur = Surface::default();
    blur.disc(center, V::X, 1.105, 80, DISK);
    frame.add(Part::Disc, blur);
}

fn wheel(m: &mut Surface, center: V, r: f64) {
    let tyre = [
        [-0.30, 0.453],
        [-0.34, 0.65],
        [-0.30, 0.873],
        [-0.20, 0.985],
        [0., 1.],
        [0.20, 0.985],
        [0.30, 0.873],
        [0.34, 0.65],
        [0.30, 0.453],
    ];
    let first = m.points.len() / 3;
    m.lathe(center, V::Z, &tyre.map(|[x, y]| [x * r, y * r]), 36, TREAD);
    for uv in m.coords[first * 2..].as_chunks_mut::<2>().0 {
        uv[0] /= r as f32;
    }
    m.cylinder(
        center - V::Z * r * 0.303,
        center + V::Z * r * 0.303,
        r * 0.51,
        24,
        ALLOY,
    );
    m.cylinder(
        center - V::Z * r * 0.33,
        center + V::Z * r * 0.33,
        r * 0.272,
        18,
        DARK,
    );
    for side in [-1., 1.] {
        let face = center + V::Z * (side * r * 0.331);
        m.lathe(
            face,
            V::Z * side,
            &[
                [0., r * 0.238],
                [r * 0.031, r * 0.224],
                [r * 0.065, r * 0.123],
            ],
            24,
            ALLOY,
        );
        m.disc(
            face + V::Z * side * r * 0.065,
            V::Z * side,
            r * 0.123,
            16,
            DARK,
        );
        for i in 0..6 {
            let (s, c) = (TAU * i as f64 / 6.).sin_cos();
            let bolt = face + v(s * 0.189, c * 0.189, side * 0.048) * r;
            m.cylinder(
                bolt - V::Z * side * 0.007,
                bolt + V::Z * side * 0.004,
                r * 0.031,
                6,
                DARK,
            );
            m.disc(
                center + v(s * 0.367, c * 0.367, side * 0.307) * r,
                V::Z * side,
                r * 0.075,
                8,
                INK,
            );
        }
    }
}
