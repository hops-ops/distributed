//! One continuous terrain sheet. Inside the operations area its triangles
//! are identical to the authority's collision sampler. The outer rows widen
//! towards the horizon. Scatter is a compact GPU instance table.
use super::*;
use game_sim::mobpit::airfield::islands::*;

// Keep the pitch and bounds in sync with the chart address in chart.wgsl.
const N: i32 = COAST;
pub const CHART_SAMPLES: usize = (2 * N + 1) as usize * (2 * N + 1) as usize;

pub fn coast(seed: u32) -> Surface {
    let axis = |i: i32| axis(i - N);
    let side = (N * 2 + 1) as u32;
    let mut heights = Vec::with_capacity((side * side) as usize);
    for y in 0..=2 * N {
        for x in 0..=2 * N {
            heights.push(post(seed, axis(x), axis(y)));
        }
    }
    let h = |x: i32, y: i32| {
        heights[(y.clamp(0, N * 2) as u32 * side + x.clamp(0, N * 2) as u32) as usize]
    };
    let mut m = Surface::default();
    for y in 0..=2 * N {
        for x in 0..=2 * N {
            let dx = (h(x + 1, y) - h(x - 1, y)) / (axis(x + 1) - axis(x - 1));
            let dy = (h(x, y + 1) - h(x, y - 1)) / (axis(y + 1) - axis(y - 1));
            let height = h(x, y);
            let shade =
                (h(x - 2, y + 2) - height).max(0.) + (h(x - 4, y + 4) - height - 6.).max(0.) * 0.5;
            let id = m.point(
                v(axis(x) as f64, height as f64, -axis(y) as f64),
                v(-f64::from(dx), 1., f64::from(dy)),
                PAINT,
                [height, shade],
            );
            // The ocean is a single independent sheet intersecting the
            // land. Avoid submitting submerged triangles to the rasterizer.
            if x > 0
                && y > 0
                && height
                    .max(h(x - 1, y))
                    .max(h(x, y - 1))
                    .max(h(x - 1, y - 1))
                    >= SEA
            {
                m.indices
                    .extend([id - side - 1, id - side, id - 1, id - 1, id - side, id]);
            }
        }
    }
    m
}

pub fn water() -> Surface {
    let mut sea = Surface::default();
    let corner = |x: f64, z: f64| v(12000. * x, SEA as f64, 12000. * z);
    sea.panel(
        [
            corner(-1., 1.),
            corner(1., 1.),
            corner(1., -1.),
            corner(-1., -1.),
        ],
        Paint(0x244853, 35.),
    );
    sea
}

pub fn trees(seed: u32) -> Vec<[f32; 4]> {
    let mut trees = Vec::new();
    for i in -GROVE_RADIUS..GROVE_RADIUS {
        for j in -GROVE_RADIUS..GROVE_RADIUS {
            if let Some([x, y, h, r]) = pine(seed, i, j) {
                trees.push([x, h, -y, r]);
            }
        }
    }
    trees
}

/// A clump of overlapping ribbons. The tip bends away from the root,
/// then the instance shader sets the height, wind and rotor response.
pub fn tuft() -> Surface {
    let mut m = Surface::default();
    for (i, (length, tint)) in [
        (0.93, 0x854200),
        (0.74, 0x173600),
        (1., 0x42bd00),
        (0.68, 0x989800),
    ]
    .into_iter()
    .enumerate()
    {
        let (s, c) = (i as f64 * 2.4).sin_cos();
        let axis = v(c, 0., s);
        let edge = v(-s, 0., c);
        let start = m.points.len() as u32 / 3;
        for (j, (y, width, bend)) in [
            (0., 0.012, 0.027),
            (0.57, 0.010, 0.043),
            (1., 0.0004, 0.103),
        ]
        .into_iter()
        .enumerate()
        {
            let at = V::Y * (y * length) + axis * bend;
            for sign in [-1., 1.] {
                m.point(
                    at + edge * (sign * width),
                    axis,
                    Paint(tint, 0.),
                    [sign as f32, y as f32],
                );
            }
            if j > 0 {
                let k = start + (j as u32 - 1) * 2;
                m.join([k, k + 1, k + 3, k + 2], false);
            }
        }
    }
    m
}

pub fn fir() -> Surface {
    let mut m = Surface::default();
    for i in 0..3 {
        let (s, c) = (PI * (i as f64) / 3.).sin_cos();
        let right = v(c, 0., s) * 0.238;
        m.panel([-right, right, right + V::Y, V::Y - right], PAINT);
    }
    m
}

pub fn airport() -> Surface {
    let mut m = Surface::default();
    let siding = Paint(0xb8bdb4, 30.);
    let roof = Paint(0x34424b, 30.);
    let curb = Paint(0x98968e, 31.);
    for (i, h) in HANGARS.iter().enumerate() {
        let door = Paint(
            [0x3f5961, 0x77868a, 0x536462, 0x4c5d66, 0x896453, 0x3f5964][i],
            30.,
        );
        let trim = if i == 1 || i == 5 { KEEL } else { STRIPE };
        let base = v(
            h.center[0] as f64,
            match i {
                4 => f64::from(NORTH_HEIGHT),
                5 => f64::from(EAST_HEIGHT),
                _ => 0.,
            },
            -h.center[1] as f64,
        );
        if i == 2 {
            tower(&mut m, base);
            continue;
        }
        let (x, z) = if i < 2 || i == 5 {
            (V::X, V::Z)
        } else if i == 3 {
            (-V::Z, V::X)
        } else {
            (V::Z, -V::X)
        };
        let [w, d] = h.half.map(f64::from);
        let [w, d] = if i < 2 || i == 5 { [w, d] } else { [d, w] };
        let y = V::Y;
        let height = f64::from(h.height);
        let eave = height * 0.794;
        let p = |a: f64, b: f64, c: f64| base + x * a + y * b + z * c;
        m.oriented(
            p(0., eave * 0.5, 0.),
            [x * w * 2., y * eave, z * d * 2.],
            siding,
        );
        m.oriented(
            p(0., 0.23, 0.),
            [x * (2. * w + 0.16), y * 0.46, z * (2. * d + 0.16)],
            curb,
        );
        for sign in [-1., 1.] {
            let end = w * sign;
            m.oriented(
                p((w + 0.32) * 0.5 * sign, (height + eave) * 0.5, 0.),
                [
                    x * (w + 0.4) + y * ((eave - height) * sign),
                    y * 0.21,
                    z * (2. * d + 0.67),
                ],
                roof,
            );
            for c in [-d, d] {
                m.panel(
                    [
                        p(0., height, c),
                        p(end, eave, c),
                        p(end, eave - 0.1, c),
                        p(0., eave - 0.1, c),
                    ],
                    siding,
                );
            }
            // Braced gables, overhanging ridge cap and opaque skylight
            // frames. Real geometry catches the low, raking sun.
            for s in [-1., 1.] {
                let edge = s * (d + 0.37);
                m.oriented(
                    p(end * 0.508, (height + eave) * 0.5 - 0.036, edge),
                    [
                        x * (w + 0.51) + y * ((eave - height) * sign),
                        y * 0.264,
                        z * 0.091,
                    ],
                    DARK,
                );
                let ground = p(end + 0.15 * sign, 0.1, s * (d - 0.68));
                m.cylinder(ground, ground + y * (eave - 0.19), 0.081, 8, DARK);
                for j in 1..4 {
                    let fix = ground + y * (eave * 0.23 * j as f64);
                    m.cylinder(fix, fix + y * 0.052, 0.103, 8, ALLOY);
                }
            }
            for j in 0..5 {
                let q = d * (j as f64 * 0.38 - 0.76);
                let center = p(end * 0.36, height * 0.64 + eave * 0.36 + 0.132, q);
                let span = x * w * 0.42 + y * (eave - height) * 0.42 * sign;
                m.oriented(center, [span, y * 0.115, z * d * 0.216], INK);
                m.oriented(
                    center + y * 0.064,
                    [span * 0.956, y * 0.014, z * d * 0.191],
                    Paint(0x7d9ea6, 33.),
                );
                for k in [-1., 0., 1.] {
                    m.oriented(
                        center + y * 0.08 + span * (k * 0.252),
                        [x * 0.056, y * 0.037, z * d * 0.216],
                        DARK,
                    );
                }
            }
            m.oriented(
                p(end + 0.32 * sign, eave - 0.166, 0.),
                [x * 0.22, y * 0.21, z * (2. * d + 0.52)],
                ALLOY,
            );
            for j in -2..=2 {
                let c = d * j as f64 * 0.389;
                m.oriented(
                    p(end + 0.079 * sign, eave * 0.48, c),
                    [x * 0.108, y * (eave * 0.966), z * 0.139],
                    DARK,
                );
            }
            m.oriented(
                p(end * 0.436, eave * 0.454, d + 0.034),
                [x * w * 0.863, y * eave * 0.901, z * 0.142],
                door,
            );
            m.oriented(
                p(end * 0.96, eave * 0.5, d + 0.094),
                [x * 0.187, y * eave, z * 0.192],
                INK,
            );
            for j in 1..=7 {
                let at = end * (j as f64 / 8.49);
                m.oriented(
                    p(at, eave * 0.661, d + 0.129),
                    [x * w * 0.112, y * 0.726, z * 0.063],
                    INK,
                );
                m.oriented(
                    p(at, eave * 0.661, d + 0.17),
                    [x * w * 0.096, y * 0.58, z * 0.047],
                    Paint(0x436278, 33.),
                );
                m.oriented(
                    p(at, eave * 0.661, d + 0.202),
                    [x * 0.034, y * 0.64, z * 0.035],
                    ALLOY,
                );
                m.oriented(
                    p(at + sign * w * 0.055, eave * 0.452, d + 0.136),
                    [x * 0.063, y * eave * 0.9, z * 0.052],
                    DARK,
                );
                m.oriented(
                    p(end + sign * 0.028, eave * 0.72, d * (j as f64 / 4. - 1.)),
                    [x * 0.11, y * 0.84, z * d * 0.214],
                    INK,
                );
            }
            m.oriented(
                p(end * 0.87, eave * 0.448, d + 0.154),
                [x * 0.147, y * (0.907 * eave), z * 0.18],
                INK,
            );
            m.oriented(
                p(end * 0.5, 0.135, d + 0.178),
                [x * w * 0.726, y * 0.152, z * 0.142],
                DARK,
            );
            m.oriented(
                p(end * 0.915, 1.019, d + 0.125),
                [x * w * 0.078, y * 2.028, z * 0.189],
                trim,
            );
            m.oriented(
                p(end * 0.915, 1.476, d + 0.233),
                [x * w * 0.054, y * 0.441, z * 0.045],
                Paint(0x697b85, 33.),
            );
            m.oriented(
                p(end * 0.91, 0.967, d + 0.249),
                [x * 0.207, y * 0.047, z * 0.053],
                ALLOY,
            );
            m.oriented(
                p(end * 0.918, 2.164, d + 0.224),
                [x * 0.416, y * 0.134, z * 0.12],
                GREEN,
            );
            m.oriented(
                p(end * 0.78, eave * 0.94, d + 0.28),
                [x * 1.27, y * 0.104, z * 0.44],
                DARK,
            );
            m.oriented(
                p(end * 0.78, eave * 0.91, d + 0.32),
                [x * 1.13, y * 0.048, z * 0.323],
                WHITE,
            );
        }
        m.oriented(
            p(0., eave, d + 0.18),
            [x * w * 1.96, y * 0.242, z * 0.24],
            trim,
        );
        m.oriented(
            p(0., height + 0.123, 0.),
            [x * 0.311, y * 0.168, z * (2. * d + 0.83)],
            ALLOY,
        );
        for f in [0.836, 0.879] {
            m.oriented(
                p(0., eave * f, d + 0.208),
                [x * (w * 1.781), y * 0.068, z * 0.189],
                DARK,
            );
        }
        m.oriented(
            p(0., eave * 0.415, d + 0.19),
            [x * 0.223, y * eave * 0.831, z * 0.11],
            INK,
        );
        if i == 1 || i == 5 {
            m.oriented(
                p(0., eave + 0.29, d + 0.32),
                [x * 6.2, y * 0.854, z * 0.152],
                INK,
            );
            m.stencil(
                "KESTREL",
                p(0.33, eave + 0.285, d + 0.414),
                x,
                y,
                0.48,
                PAINT,
            );
            // Echo the flight wing insignia on the main doors.
            for s in [-1., 1.] {
                let center = p(-2.146, eave + 0.292, d + 0.431);
                let wing = |a, b| center + x * (a * s) + y * b;
                m.panel(
                    [
                        wing(0., -0.251),
                        wing(0.309, 0.186),
                        wing(0.113, 0.186),
                        wing(0., -0.024),
                    ],
                    CAUTION,
                );
                m.panel(
                    [
                        wing(0.189, 0.057),
                        wing(0.441, 0.057),
                        wing(0.535, 0.186),
                        wing(0.234, 0.186),
                    ],
                    CAUTION,
                );
            }
        }
        m.stencil(
            &format!("0{}", i + 1),
            p(-0.35 * w, eave * 0.369, d + 0.216),
            x,
            y,
            1.69,
            PAINT,
        );
        for k in -3..=3 {
            if k == 0 {
                continue;
            }
            let a = p(k as f64 * w * 0.30, 0., d + 0.68);
            m.cylinder(a, a + y * 0.83, 0.108, 10, CAUTION);
            m.cylinder(a + y * 0.42, a + y * 0.61, 0.115, 10, INK);
        }
    }
    apron::furnish(&mut m);
    // Recessed white edge lights, blue apron lamps and the threshold bar.
    for side in [-1., 1.] {
        for i in 0..=30 {
            lamp(&mut m, v(2070. + i as f64 * 18., 24., 10.28 * side), WHITE);
        }
        for i in 0..=24 {
            let a = v(i as f64 * 18., 0., 8.27 * side);
            lamp(&mut m, a, WHITE);
            if i < 20 {
                lamp(
                    &mut m,
                    v(603. + 9.28 * side, 18., -336. - 18. * i as f64),
                    WHITE,
                );
            }
        }
        for i in 0..=6 {
            lamp(
                &mut m,
                v(
                    -42. + i as f64 * 10.,
                    0.,
                    side * if side > 0. { 22.3 } else { 16.3 },
                ),
                Paint(0x2587ea, 14.),
            );
        }
    }
    for i in -4..=4 {
        lamp(&mut m, v(432.5, 0., 1.78 * i as f64), RED);
    }
    // Hilltop radio station behind a second helicopter pad.
    let top = v(RIDGE[0] as f64, RIDGE[2] as f64, -RIDGE[1] as f64);
    mast(&mut m, top + v(10., 0., -8.), 26.);
    m.block(top + v(-8., 1.46, -10.), v(6., 2.92, 3.2), siding);
    m.block(top + v(-8., 3., -10.), v(6.4, 0.19, 3.5), STRIPE);
    cape(&mut m);
    // Wind cone and fabric ribs. Its free end waves in the vertex shader.
    let foot = v(48., 0., -14.);
    m.cylinder(foot, foot + V::Y * 7.1, 0.075, 12, ALLOY);
    let axis = v(1., -0.271, 0.16).normalize();
    let at = foot + V::Y * 6.5;
    for k in 0..7 {
        let t = k as f64;
        m.lathe(
            at,
            axis,
            &[
                [t * 0.42, 0.49 - 0.044 * t],
                [(t + 1.) * 0.42, 0.446 - 0.044 * t],
            ],
            20,
            Paint(if k % 2 == 0 { 0xe95116 } else { 0xfff8d7 }, 32.),
        );
    }
    m.oval(foot + V::Y * 7.21, V::splat(0.106), 10, BEACON);
    m
}

fn lamp(m: &mut Surface, a: V, paint: Paint) {
    m.cylinder(a, a + V::Y * 0.142, 0.083, 8, DARK);
    m.oval(a + V::Y * 0.168, v(0.083, 0.064, 0.083), 8, paint);
}

fn tower(m: &mut Surface, base: V) {
    let y = V::Y;
    let panel = Paint(0xdddacc, 30.);
    m.block(base + y * 5.1, v(5.4, 10.2, 5.4), panel);
    for s in [-1., 1.] {
        m.block(base + v(2.7 * s, 5., 0.), v(0.21, 9.93, 1.2), INK);
        m.block(base + v(0., 5., 2.7 * s), v(1.24, 9.93, 0.23), STRIPE);
        for j in 0..5 {
            m.block(
                base + v(-1.52, 1.47 + j as f64 * 1.72, 2.7 * s),
                v(1.42, 0.74, 0.18),
                KEEL,
            );
        }
    }
    for (h, r, paint) in [
        (10.42, 4.34, INK),
        (10.76, 3.64, PAINT),
        (14., 4.19, INK),
        (14.31, 4.28, STRIPE),
        (14.62, 3140. / 1000., DARK),
    ] {
        m.cylinder(base + y * h, base + y * (h + 0.33), r, 12, paint);
    }
    m.lathe(
        base,
        y,
        &[[11., 3.398], [14., 3.88]],
        12,
        Paint(0x28424e, 33.),
    );
    for i in 0..12 {
        let (s, c) = (i as f64 * TAU / 12.).sin_cos();
        let axis = v(s, 0., c);
        m.pipe(
            base + y * 11. + axis * 3.40,
            base + y * 14. + axis * 3.89,
            0.075,
            DARK,
        );
        m.pipe(
            base + y * 10.69 + axis * 4.23,
            base + y * 11.72 + axis * 4.23,
            0.031,
            ALLOY,
        );
        let (s, c) = ((i + 1) as f64 * TAU / 12.).sin_cos();
        m.pipe(
            base + y * 11.72 + axis * 4.23,
            base + y * 11.72 + v(s, 0., c) * 4.23,
            0.037,
            ALLOY,
        );
    }
    m.oval(base + y * 15.8, V::splat(1.08), 24, PAINT);
    mast(m, base + v(1.92, 14.88, -1.4), 4.);
}

fn mast(m: &mut Surface, at: V, height: f64) {
    for k in 0..8 {
        let a = k as f64 * height / 8.;
        let b = a + height / 8.;
        for i in 0..3 {
            let direction = |i| {
                let (s, c) = (i as f64 * TAU / 3.).sin_cos();
                v(c, 0., s)
            };
            let a0 = at + direction(i) * 0.53 + V::Y * a;
            let top = at + direction(i) * 0.53 + V::Y * b;
            let next = at + direction(i + 1) * 0.53 + V::Y * b;
            let paint = if k % 2 == 1 { RED } else { PAINT };
            m.pipe(a0, top, 0.07, paint);
            m.pipe(top, next, 0.042, paint);
            m.pipe(a0, next, 0.032, paint);
        }
    }
    m.oval(at + V::Y * height, V::splat(0.186), 10, BEACON);
}

fn cape(m: &mut Surface) {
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
    for i in -3..4 {
        for s in [-1., 1.] {
            lamp(m, pad + v(6.83 * s, 0., i as f64 * 2.), GREEN);
        }
    }
}
