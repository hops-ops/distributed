//! The same stations define the outside skin, windows, door cuts and seals.
//! Openings are omissions in the shell. They remain clear from the cockpit.
use super::*;

type Station = [f64; 4]; // longitudinal position, keel, crown, half beam

const ROTOR: &[Station] = &[
    [-2.96, 1.26, 1.77, 0.30],
    [-2.30, 0.85, 2.02, 0.65],
    [-1.75, 0.58, 2.22, 0.87],
    [-1.4, 0.51, 2.30, 0.98],
    [-0.89, 0.48, 2.37, 1.04],
    [-0.26, 0.46, 2.39, 1.05],
    [-0.10, 0.46, 2.38, 1.055],
    [0.54, 0.46, 2.36, 1.05],
    [1.24, 0.47, 2.28, 0.99],
    [1.56, 0.48, 2.18, 0.92],
    [1.92, 0.51, 1.98, 0.807],
    [2.22, 0.59, 1.68, 0.644],
    [2.43, 0.71, 1.36, 0.43],
    [2.50, 0.81, 1.19, 0.29],
    [2.54, 0.94, 1.06, 0.092],
    [2.55, 0.99, 1.01, 0.014],
];
const WING: &[Station] = &[
    [-4.62, 1.33, 1.48, 0.045],
    [-4.05, 1.245, 1.55, 0.13],
    [-3.0, 1.06, 1.68, 0.254],
    [-2.0, 0.85, 1.90, 0.39],
    [-1.49, 0.75, 2.04, 0.48],
    [-1.25, 0.705, 2.10, 0.54],
    [-0.62, 0.62, 2.19, 0.645],
    [-0.50, 0.61, 2.20, 0.663],
    [0.13, 0.605, 2.21, 0.717],
    [0.85, 0.62, 2.135, 0.67],
    [1.06, 0.66, 1.94, 0.642],
    [1.39, 0.766, 1.61, 0.60],
    [1.56, 0.82, 1.58, 0.585],
    [2.06, 0.865, 1.568, 0.535],
    [2.33, 0.923, 1.53, 0.466],
];

/// Cubic Hermite interpolation with derivatives in metres. Unequal station
/// spacing preserves curvature across the sloped windscreen and the cowl.
pub(super) fn section(rows: &[Station], x: f64) -> Station {
    let i = rows.partition_point(|s| s[0] < x).clamp(1, rows.len() - 1);
    let [a, b, c, d] = [
        rows[i.saturating_sub(2)],
        rows[i - 1],
        rows[i],
        rows[(i + 1).min(rows.len() - 1)],
    ];
    let width = c[0] - b[0];
    let t = ((x - b[0]) / width).clamp(0., 1.);
    let w = t * t * (3. - 2. * t);
    std::array::from_fn(|k| {
        let before = (c[k] - a[k]) * width / (c[0] - a[0]);
        let after = (d[k] - b[k]) * width / (d[0] - b[0]);
        (1. - w) * b[k] + w * c[k] + t * (1. - t) * ((1. - t) * before - t * after)
    })
}

fn ring([x, lo, hi, r]: Station, t: f64, square: f64) -> V {
    let (s, c) = t.sin_cos();
    // A rounded rectangle that becomes elliptical towards the spinner.
    let shoulder = 1. + square * c * c;
    v(
        x,
        (lo + hi) * 0.5 + (hi - lo) * 0.5 * c * (1. + square * s * s),
        r * s * shoulder,
    )
}

pub(super) fn skin_point(kind: Kind, x: f64, t: f64) -> V {
    let (rows, square) = match kind {
        Kind::Helicopter => (ROTOR, 0.21 * (1. - (x - 1.24).max(0.) / 1.3)),
        Kind::Plane => (WING, 0.39 * (1. - (x - 0.85).max(0.) / 2.1)),
    };
    ring(section(rows, x), t, square)
}

/// Clip the floorboards to the inside of the bilge. The nose narrows
/// below the rudder pedals, so a rectangular floor cuts through the hull.
pub(super) fn floor(m: &mut Surface, kind: Kind, level: f64) {
    let (back, front) = match kind {
        Kind::Helicopter => (-1.26, 1.60),
        Kind::Plane => (-0.81, 1.014),
    };
    let edge = |x, h| {
        let (mut lo, mut hi) = (FRAC_PI_2, PI);
        for _ in 0..14 {
            let t = (lo + hi) * 0.5;
            if skin_point(kind, x, t).y > h {
                lo = t;
            } else {
                hi = t;
            }
        }
        let z = (skin_point(kind, x, lo).z - 0.035).max(0.);
        [v(x, h, -z), v(x, h, z)]
    };
    let station = |i| {
        let x = back + (front - back) * f64::from(i) / 30.;
        let [a, b] = edge(x, level + 0.05);
        let [d, c] = edge(x, level - 0.012);
        [a, b, c, d]
    };
    let mut prev = station(0);
    for i in 1..=30 {
        let row = station(i);
        for j in 0..4 {
            let next = (j + 1) % 4;
            m.panel([prev[j], prev[next], row[next], row[j]], RUBBER);
        }
        prev = row;
    }
}

/// A closed, rounded cross section swept along X. End stations can be
/// left open for the throat and lip of a duct.
pub(super) fn fairing(m: &mut Surface, rows: &[Station], z: f64, square: f64, paint: Paint) {
    const STEPS: usize = 32;
    let at = |x, t| ring(section(rows, x), t, square) + V::Z * z;
    let mut prev: Option<[u32; STEPS]> = None;
    for (i, pair) in rows.windows(2).enumerate() {
        let count = ((pair[1][0] - pair[0][0]) * 9.).ceil().max(2.) as usize;
        for j in usize::from(i > 0)..=count {
            let x = pair[0][0] + (pair[1][0] - pair[0][0]) * j as f64 / count as f64;
            let ids: [u32; STEPS] = std::array::from_fn(|k| {
                let t = k as f64 * TAU / STEPS as f64;
                let radial = at(x, t + 0.001) - at(x, t - 0.001);
                let along = at(x + 0.001, t) - at(x - 0.001, t);
                m.point(at(x, t), radial.cross(along), paint, [x as f32, t as f32])
            });
            if let Some(row) = prev {
                for k in 0..STEPS {
                    let next = (k + 1) % STEPS;
                    m.join([row[k], row[next], ids[next], ids[k]], false);
                }
            }
            prev = Some(ids);
        }
    }
}

pub(super) fn skin(kind: Kind, frame: &mut Airframe, hull: &mut Surface, glass: &mut Surface) {
    let heli = kind == Kind::Helicopter;
    let (rows, back, front, rear, split, windshield) = if heli {
        (ROTOR, -0.10, 1.24, -1.4, -0.26, 2.43)
    } else {
        (WING, -0.50, 0.85, -1.49, -0.62, 1.39)
    };
    let at = |x: f64, t: f64| skin_point(kind, x, t);
    let normal = |x: f64, t: f64| {
        let side = at(x, t + 0.001) - at(x, t - 0.001);
        let axis = at(x + 0.001, t) - at(x - 0.001, t);
        side.cross(axis).normalize_or(V::Y)
    };
    // The fixed roof rail carries a battery-backed courtesy lamp.
    // Its aperture remains above the moving door even at full travel.
    let lens = at((back + front) * 0.5, 0.36) - V::Y * 0.045;
    hull.block(lens, v(0.264, 0.082, 0.091), SEAL);
    hull.block(
        lens - V::Y * 0.043,
        v(0.216, 0.017, 0.077),
        Paint(0xffd49b, 0.),
    );
    let mut door = Surface::default();
    let mut panel = Surface::default();
    let shell = if heli { BODY } else { ENAMEL };
    if !heli {
        // The glare shield ends exactly on the curved seal at the base
        // of the windscreen. Close the engine bay from the cabin side.
        let sill = |i: i32| at(windshield, 1.53 * (i as f64 / 24. - 1.));
        let shelf = |p: V| v(0.934, 1.462 - 0.43 * p.z * p.z, p.z * 1.06);
        for i in 0..48 {
            let (a, b) = (sill(i), sill(i + 1));
            let (c, d) = (shelf(b), shelf(a));
            hull.panel([a, b, c, d], RUBBER);
            hull.panel(
                [a, a - V::Y * (a.y - 1.12), b - V::Y * (b.y - 1.12), b],
                SEAL,
            );
            hull.panel([d, c, c - V::Y * 0.221, d - V::Y * 0.221], RUBBER);
        }
    }
    // Traces follow the curved glass and the true edge of the hinged door.
    let outline = |m: &mut Surface, a: f64, b: f64, c: f64, d: f64, r: f64, paint: Paint| {
        let inset = |x, t| at(x, t) + normal(x, t) * 0.006;
        for x in [a, b] {
            let points: Vec<_> = (0..=22)
                .map(|i| inset(x, c + (d - c) * i as f64 / 22.))
                .collect();
            m.line(&points, r, paint);
        }
        for t in [c, d] {
            let points: Vec<_> = (0..=18)
                .map(|i| inset(a + (b - a) * i as f64 / 18., t))
                .collect();
            m.line(&points, r, paint);
        }
    };
    let splits = [0., 0.40, 0.63, 1.53, 1.69, 2.21, 2.45, PI];
    let mut x_samples = Vec::new();
    for row in rows.windows(2) {
        let count = ((row[1][0] - row[0][0]) * 10.).ceil() as usize;
        for k in 0..count {
            x_samples.push(row[0][0] + (row[1][0] - row[0][0]) * k as f64 / count as f64);
        }
    }
    x_samples.push(rows.last().unwrap()[0]);
    for side in [-1., 1.] {
        let mut cowl = Vec::new();
        for row in x_samples.windows(2) {
            let x = (row[0] + row[1]) * 0.5;
            let front_glass = x >= front && x < windshield;
            for (band, pair) in splits.windows(2).enumerate() {
                let starboard = x >= back && x < front && side > 0. && (1..=5).contains(&band);
                let main = x >= back && x < front && band == 2;
                let quarter = x >= rear && x < split && band == 2;
                let screen = front_glass && (band < 3 || (heli && band < 4));
                let clear = main || quarter || screen;
                let dest = match (starboard, clear) {
                    (true, true) => &mut panel,
                    (true, false) => &mut door,
                    (false, true) => &mut *glass,
                    (false, false) => &mut *hull,
                };
                let paint = if clear {
                    GLASS
                } else if band >= 6 {
                    INK
                } else if heli && band == 3 && x < front {
                    PAINT
                } else {
                    shell
                };
                let edges = ((pair[1] - pair[0]) * 9.).ceil() as usize;
                for edge in 0..edges {
                    let angle =
                        |k| side * (pair[0] + (pair[1] - pair[0]) * k as f64 / edges as f64);
                    let [a, b] = [angle(edge), angle(edge + 1)];
                    let ids = [(row[0], a), (row[0], b), (row[1], b), (row[1], a)].map(|(x, t)| {
                        dest.point(at(x, t), normal(x, t), paint, [x as f32, t as f32])
                    });
                    dest.join(ids, side < 0.);
                    // Preserve the exact boundary vertices and their normals.
                    // The face of the cowling turns inward into two air ducts.
                    if !heli && row[1] == rows.last().unwrap()[0] {
                        cowl.push((at(row[1], a), normal(row[1], a)));
                    }
                    // The inner card follows the same loft and opens with
                    // the outer skin. Return the window ledge to its seal.
                    if !clear && x >= rear && x < windshield && band <= 5 {
                        let liner = |x, t| at(x, t) - normal(x, t) * 0.032;
                        let ids =
                            [(row[0], a), (row[0], b), (row[1], b), (row[1], a)].map(|(x, t)| {
                                dest.point(liner(x, t), -normal(x, t), LINING, [x as f32, t as f32])
                            });
                        dest.join(ids, side > 0.);
                        for t in [a, b] {
                            if [0.4, 0.63, 1.53, 2.45]
                                .iter()
                                .any(|k| (t.abs() - k).abs() < 0.0001)
                            {
                                dest.panel(
                                    [
                                        at(row[0], t),
                                        liner(row[0], t),
                                        liner(row[1], t),
                                        at(row[1], t),
                                    ],
                                    SEAL,
                                );
                            }
                        }
                        for x in row {
                            if (*x - back).abs() < 0.0001 || (*x - front).abs() < 0.0001 {
                                dest.panel(
                                    [at(*x, a), liner(*x, a), liner(*x, b), at(*x, b)],
                                    RUBBER,
                                );
                            }
                        }
                    }
                }
            }
        }
        if !heli {
            let x = rows.last().unwrap()[0];
            cowl.push((at(x, side * PI), normal(x, side * PI)));
            plane::cowling::build(hull, side, cowl);
        }
        // Fixed grab handle on the rear jamb. The leading hand stays on
        // this rail while the other hand pulls the leaf past the pilot.
        let mirror = |p: V| v(p.x, p.y, p.z * side);
        let rail = mirror(boarding::jamb(kind));
        let lug = V::Z * -side * 0.138;
        let top = rail + V::Y * 0.115;
        let bottom = rail - V::Y * 0.157;
        let upper = mirror(boarding::overhead(kind));
        hull.line(
            &[bottom + lug, bottom, top, upper, upper - V::X * 0.083],
            0.014,
            ALLOY,
        );
        hull.cylinder(
            upper + V::Z * side * 0.057,
            upper - V::Z * side * 0.044,
            0.017,
            12,
            RUBBER,
        );
        hull.pipe(
            upper - V::Z * side * 0.044,
            at(back - 0.072, side * 0.781),
            0.013,
            ALLOY,
        );
        hull.cylinder(bottom + V::Y * 0.041, top - V::Y * 0.041, 0.018, 12, SEAL);
        for end in [top, bottom] {
            hull.oval(end, V::splat(0.018), 10, ALLOY);
        }
        let target = if side > 0. { &mut door } else { &mut *hull };
        outline(target, back, front, side * 0.40, side * 2.45, 0.013, SEAL);
        outline(target, back, front, side * 0.63, side * 1.53, 0.038, SEAL);
        outline(target, back, front, side * 0.63, side * 1.53, 0.026, INK);
        // Recessed escutcheon, keyed barrel and an over-centre pull.
        let grip = mirror(boarding::outside(kind));
        let outward = V::Z * side;
        let bezel = at(back + 0.235, side * 1.815);
        target.oval(bezel, v(0.155, 0.06, 0.022), 24, SEAL);
        target.oval(bezel + outward * 0.003, v(0.143, 0.049, 0.023), 24, DARK);
        let lock = bezel - V::X * 0.117 + outward * 0.017;
        target.cylinder(lock, lock + outward * 0.008, 0.016, 16, ALLOY);
        target.block(lock + outward * 0.009, v(0.003, 0.016, 0.003), SEAL);
        target.lathe(
            grip,
            V::X,
            &[
                [-0.103, 0.007],
                [-0.098, 0.015],
                [-0.071, 0.018],
                [0.071, 0.018],
                [0.098, 0.016],
                [0.104, 0.007],
            ],
            18,
            ALLOY,
        );
        for end in [-1., 1.] {
            let b = grip + V::X * end * 0.093;
            let a = bezel + v(end * 0.079, 0., side * 0.015);
            target.cylinder(a, b, 0.015, 12, DARK);
            target.oval(b, V::splat(0.016), 12, ALLOY);
        }
        let inside = |x, a, depth| at(x, a * side) - normal(x, a * side) * depth;
        // Stitched arm rest with an inset door pull and release tab.
        let mut arm = Vec::with_capacity(10);
        let mut welt = Vec::with_capacity(10);
        for k in 0..10 {
            let x = back + 0.123 + (front - back - 0.26) * (k as f64 / 9.);
            arm.push(inside(x, 1.922, 0.067));
            welt.push(inside(x, 1.866, 0.093));
        }
        target.line(&arm, 0.056, LEATHER);
        target.line(&welt, 0.0047, DARK);
        let release = inside(front - 0.496, 1.732, 0.041);
        target.block(release, v(0.217, 0.074, 0.033), SEAL);
        let bar = release - V::Z * side * 0.029;
        target.cylinder(bar - V::X * 0.06, bar + V::X * 0.079, 0.011, 12, ALLOY);
        target.block(bar - V::X * 0.08, v(0.017, 0.033, 0.015), STRIPE);
        for x in [-0.092, 0.092] {
            target.disc(
                release + v(x, 0., -side * 0.019),
                -V::Z * side,
                0.0038,
                8,
                ALLOY,
            );
        }
        let pull = mirror(boarding::inside(kind));
        target.cylinder(pull - V::Y * 0.087, pull + V::Y * 0.087, 0.018, 12, LEATHER);
        for sign in [-1., 1.] {
            let corner = pull + V::Y * 0.087 * sign;
            let base = inside(pull.x, 1.723 - 0.082 * sign, 0.035);
            target.oval(base, v(0.048, 0.042, 0.021), 12, DARK);
            target.cylinder(corner, base, 0.015, 12, DARK);
            target.oval(corner, V::splat(0.018), 12, DARK);
            target.cylinder(
                corner - V::Y * 0.02 * sign,
                corner - V::Y * 0.014 * sign,
                0.019,
                12,
                ALLOY,
            );
        }
        for h in [1.1, 2.02] {
            let pin = at(front, side * h) + V::Z * (side * 0.024);
            target.cylinder(pin - V::Y * 0.059, pin + V::Y * 0.059, 0.024, 10, DARK);
        }
        outline(hull, rear, split, side * 0.63, side * 1.53, 0.033, SEAL);
        outline(
            hull,
            front,
            windshield,
            0.,
            side * if heli { 1.69 } else { 1.53 },
            if heli { 0.027 } else { 0.017 },
            INK,
        );
        if heli {
            outline(
                hull,
                rear - 0.09,
                split + 0.05,
                side * 0.46,
                side * 2.46,
                0.008,
                SEAL,
            );
            hull.line(
                &[at(rear, side * 0.49), at(split, side * 0.49)],
                0.023,
                ALLOY,
            );
        }
        // Sliding side sash and narrow contrasting sill.
        let target = if side > 0. { &mut door } else { &mut *hull };
        let x = front - 0.205;
        target.line(
            &(0..=9)
                .map(|i| at(x, side * (0.63 + 0.1 * i as f64)))
                .collect::<Vec<_>>(),
            0.014,
            INK,
        );
        if !heli {
            continue;
        }
        for (left, right) in [(rear, back), (back, front)] {
            let mat = if side > 0. && left == back {
                &mut door
            } else {
                &mut *hull
            };
            let p: Vec<_> = (0..=16)
                .map(|i| {
                    let a = left + (right - left) * (i as f64 / 16.);
                    at(a, side * 1.745) + normal(a, side * 1.745) * 0.005
                })
                .collect();
            mat.line(&p, 0.009, INK);
        }
    }
    frame.add(Part::Door, door);
    frame.add(Part::DoorGlass, panel);
}
