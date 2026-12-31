//! One articulated mesh per block. The shader uses a slot and pivot per
//! vertex for both colour and depth, including both leaves of a door.
use super::*;
use game_sim::mobpit::street::{Fitting, FITTINGS};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_8, TAU};

/// Enamel of street signs.
const GREEN: Color = [0.020, 0.095, 0.060];
const BRASS: Color = [0.91, 0.68, 0.31];
const CREAM: Color = [0.98, 0.922, 0.801];
const RED: Color = [0.42, 0.022, 0.016];
/// A pole that has stood in the weather for forty years.
const TARRED: Color = [0.165, 0.130, 0.098];

/// One contiguous index range for each scalar pose channel. Both leaves of
/// a doorway move together. Preserve one mesh for colour and shadow passes.
pub(crate) type Ranges = [Range<u32>; 24];

pub(crate) fn batch(
    buildings: &[Building],
    cottage: Option<crate::traffic::hinges::Opening>,
) -> (Architecture, Vec<f32>, Ranges) {
    let mut ranges = Ranges::default();
    let mut m = Architecture::default();
    let mut uv = Vec::new();
    let near = true;
    for (index, (kind, x, z, r, h)) in FITTINGS
        .into_iter()
        .enumerate()
        .filter(|_| !buildings.is_empty())
    {
        let start = m.indices.len() as u32;
        let o = [x, 0.015, z];
        let metal = Surface::Metal;
        let toward = -x.signum();
        let n = if near { 10 } else { 5 };
        match kind {
            Fitting::Utility => {
                // Tarred foot, weathered cedar, climbing pegs, crossarm
                // braces, ceramic insulators and the transformer can.
                let wood = Surface::Timber;
                m.lathe_as(
                    o,
                    &[
                        (0., r * 1.13, INK),
                        (0.45, r * 1.08, INK),
                        (0.49, r, TARRED),
                        (h - 0.15, r * 0.70, TARRED),
                        (h, r * 0.67, TARRED),
                    ],
                    n,
                    0.,
                    0.,
                    wood,
                );
                slab(&mut m, [x, h - 0.62, z], [1.95, 0.135, 0.126], TARRED, wood);
                for k in [-1., 1.] {
                    m.limb_as(
                        [x, h - 1.45, z],
                        [x + 0.74 * k, h - 0.56, z],
                        [0.031; 2],
                        INK,
                        5,
                        metal,
                    );
                    for offset in [0.47, 0.86] {
                        m.lathe_as(
                            [x + k * offset, h - 0.49, z],
                            &[
                                (0., 0.046, INK),
                                (0.11, 0.042, INK),
                                (0.13, 0.088, CREAM),
                                (0.18, 0.051, CREAM),
                                (0.195, 0.083, CREAM),
                                (0.251, 0.044, CREAM),
                                (0.277, 0.05, INK),
                            ],
                            7,
                            0.,
                            0.,
                            Surface::Masonry,
                        );
                    }
                }
                let tx = x + toward * 0.364;
                let tin = [0.59, 0.62, 0.58];
                m.lathe_as(
                    [tx, h - 2.46, z],
                    &[
                        (0., 0.20, INK),
                        (0.047, 0.24, INK),
                        (0.058, 0.22, tin),
                        (0.71, 0.22, tin),
                        (0.72, 0.244, INK),
                        (0.766, 0.233, INK),
                    ],
                    12,
                    0.,
                    0.,
                    metal,
                );
                for n in 0..9 {
                    let side = if n % 2 == 0 { 0.265 } else { -0.265 };
                    m.limb_as(
                        [x, 1.26 + 0.326 * n as f32, z],
                        [x + side, 1.26 + 0.326 * n as f32, z],
                        [0.015; 2],
                        INK,
                        5,
                        metal,
                    );
                }
                slab(
                    &mut m,
                    [x, 1.8, z + 0.161],
                    [0.155, 0.225, 0.016],
                    GOLD,
                    metal,
                );
                slab(
                    &mut m,
                    [x, 1.823, z + 0.172],
                    [0.121, 0.036, 0.012],
                    INK,
                    metal,
                );
            }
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
                    slab(&mut m, [a, 2.88, z], [0.76, 0.23, 0.043], GREEN, metal);
                    for y in [2.89, 3.079] {
                        slab(&mut m, [a, y, z], [0.72, 0.018, 0.054], CREAM, metal);
                    }
                    for k in 0..3 {
                        slab(
                            &mut m,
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
                                let a = x - sign * u;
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
                        let (u, v) = (TAU * i as f32 / 14.).sin_cos();
                        let p = |h| [x + u * r, h, z + v * r];
                        m.limb_as(p(0.081), p(0.649), [0.014; 2], INK, 4, metal);
                    }
                }
            }
        }
        tag(&m, &mut uv, index, [x, z], false);
        ranges[index] = start..m.indices.len() as u32;
    }
    for &b in buildings {
        for rear in [false, true] {
            let slot = FITTINGS.len() + 2 * usize::from(b.lot) + usize::from(rear);
            let start = m.indices.len() as u32;
            for left in [true, false] {
                let hinge = leaf(&mut m, b, rear, left);
                tag(&m, &mut uv, slot, hinge, rear == left);
            }
            ranges[slot] = start..m.indices.len() as u32;
        }
    }
    if let Some(door) = cottage {
        let start = m.indices.len() as u32;
        let hinge = cottage_leaf(&mut m, door);
        tag(
            &m,
            &mut uv,
            FITTINGS.len() + crate::traffic::hinges::COTTAGE,
            hinge,
            false,
        );
        ranges[FITTINGS.len() + crate::traffic::hinges::COTTAGE] = start..m.indices.len() as u32;
    }
    (m, uv, ranges)
}

/// A ledged and braced door for the stone cottage, of boards that the weather
/// got at. The same local basis places an angled rural cottage and the
/// market's rear yard.
fn cottage_leaf(m: &mut Architecture, door: crate::traffic::hinges::Opening) -> [f32; 2] {
    let start = m.positions.len();
    let [x, y, z] = door.centre;
    let [nx, ny] = door.inward;
    let width = door.half * 2. - 0.048;
    let height = door.height - 0.06;
    let old = Surface::Boards;
    let iron = Surface::Metal;
    // How far up the ledges are.
    let ledges = [0.24, height * 0.5, height - 0.29];
    // No two boards came as wide as each other, or stayed as flat.
    let boards = [0.17, 0.23, 0.18, 0.24, 0.18];
    let mut from = -0.5;
    for (i, part) in boards.into_iter().enumerate() {
        let centre = (from + 0.5 * part) * width;
        from += part;
        let tone = (0.13 + 0.37 * i as f32) % 1.;
        let foot = 0.018 + 0.016 * tone;
        slab(
            m,
            [centre, foot, 0.005 * (tone - 0.5)],
            [part * width - 0.006, height - foot, 0.030],
            [tone, 0., centre + 0.5 * width],
            old,
        );
        // The smith's nails went through and were bent over inside.
        for h in ledges {
            for side in [-1., 1.] {
                let at = [centre + side * 0.27 * part * width, h + 0.055 + 0.02 * side];
                let out = |far: f32| [at[0], at[1], -far];
                m.limb_as(out(0.012), out(0.023), [0.010, 0.005], INK, 6, iron);
            }
        }
    }
    for (i, h) in ledges.into_iter().enumerate() {
        slab(
            m,
            [0., h, 0.032],
            [width - 0.05, 0.115, 0.032],
            [0.21 + 0.3 * i as f32, 1., 0.],
            old,
        );
    }
    // Braces rise from the hinges, so that the free side cannot sink.
    for [low, high] in [[ledges[0], ledges[1]], [ledges[1], ledges[2]]] {
        let ends = [[-0.40 * width, low + 0.115], [0.36 * width, high]];
        let [a, b] = [0.016, 0.048].map(|d| {
            let [[u0, v0], [u1, v1]] = ends;
            [[u0, v0], [u0 + 0.12, v0], [u1 + 0.12, v1], [u1, v1]].map(|[u, v]| [u, v, d])
        });
        let lean = (0.76 * width).atan2(high - low - 0.115) / FRAC_PI_2;
        let tone = [0.37 + 0.2 * low, lean, 0.];
        m.join_as(&a, &b, tone, old);
        m.face_as(&b, tone, old);
    }
    // Long straps from the hinges, with a round end.
    for h in [ledges[0], ledges[2]] {
        let [a, b] = [-0.50, 0.24].map(|part| part * width);
        let up = h + 0.055;
        for (from, to, tall) in [(a, a + 0.42 * (b - a), 0.050), (a, b, 0.036)] {
            slab(
                m,
                [(from + to) * 0.5, up - 0.5 * tall, -0.019],
                [to - from, tall, 0.007],
                INK,
                iron,
            );
        }
        let disc = |d: f32| [b, up, -d];
        m.limb_as(disc(0.015), disc(0.023), [0.034, 0.031], INK, 12, iron);
        let pin = a - 0.012;
        m.limb_as(
            [pin, up - 0.05, -0.02],
            [pin, up + 0.05, -0.02],
            [0.013; 2],
            INK,
            8,
            iron,
        );
    }
    // A forged ring hangs on either side and lifts the latch.
    let hub = [0.38 * width, 0.99];
    for sign in [-1., 1.] {
        let at = |u: f32, v: f32, d: f32| [hub[0] + u, hub[1] + v, sign * d];
        m.limb_as(
            at(0., 0., 0.012),
            at(0., 0., 0.021),
            [0.036, 0.033],
            INK,
            14,
            iron,
        );
        m.limb_as(
            at(0., 0., 0.020),
            at(0., 0., 0.043),
            [0.011, 0.009],
            INK,
            8,
            iron,
        );
        let ring = |i: usize| {
            let (s, c) = (TAU * i as f32 / 16.).sin_cos();
            at(0.043 * s, -0.043 - 0.043 * c, 0.034)
        };
        for i in 0..16 {
            m.limb_as(ring(i), ring(i + 1), [0.0062; 2], INK, 6, iron);
        }
    }
    let bar = [hub[0] + 0.03, hub[1] + 0.03, 0.020];
    slab(m, bar, [0.24, 0.028, 0.010], INK, iron);
    let point = |a: f32, b: f32| [x + a * ny + b * nx, y - a * nx + b * ny];
    for p in m.positions[start..].as_chunks_mut::<3>().0 {
        [p[0], p[2]] = point(p[0], p[2]);
        p[1] += z;
    }
    point(-0.5 * width, 0.)
}

/// Encode slot and direction in the integer part of a 64 m cell. Leave
/// two cells at the origin for the tags on ordinary vehicle geometry.
fn tag(m: &Architecture, uv: &mut Vec<f32>, index: usize, [x, z]: [f32; 2], reverse: bool) {
    let slot = index + if reverse { 24 } else { 0 };
    for &mat in &m.materials[uv.len() / 2..] {
        uv.extend([
            (slot + 2) as f32 * 64. + 32. + x,
            (mat as u8) as f32 * 64. + 32. + z,
        ]);
    }
}

/// A panel with a moulding around it and a field that stands out in its middle, on
/// the side `k` of a door.
fn raised(m: &mut Architecture, u: [f32; 2], h: [f32; 2], (z, k): (f32, f32), dye: Color) {
    let ring = |[inset, out]: [f32; 2]| {
        let ([a, b], [low, top]) = ([u[0] + inset, u[1] - inset], [h[0] + inset, h[1] - inset]);
        let mut ring = [[a, low], [a, top], [b, top], [b, low]].map(|[x, h]| [x, h, z + k * out]);
        if k < 0. {
            ring.reverse();
        }
        ring
    };
    let steps = [
        [0., 0.],
        [0.004, 0.016],
        [0.016, 0.018],
        [0.03, 0.003],
        [0.045, 0.003],
        [0.095, 0.017],
    ];
    // Dust lies in the groove, and hands polish what stands out.
    for (ends, worn) in steps.windows(2).zip([1., 1.25, 0.6, 0.45, 1.1]) {
        let dye = tint(dye, worn);
        m.join_as(&ring(ends[0]), &ring(ends[1]), dye, Surface::Timber);
    }
    let mut field = ring(steps[5]);
    field.reverse();
    m.face_as(&field, dye, Surface::Timber);
}

fn leaf(m: &mut Architecture, b: Building, rear: bool, left: bool) -> [f32; 2] {
    let side = if left { -1. } else { 1. };
    let z = (b.depth - 0.5 * WALL) * if rear { 1. } else { -1. };
    let wood = Surface::Timber;
    let first = m.positions.len();
    let dye = if rear {
        [0.125, 0.074, 0.040]
    } else {
        match b.trade {
            Trade::Hall => [0.150, 0.027, 0.020],
            Trade::Inn => [0.034, 0.075, 0.050],
            Trade::Cloth => [0.095, 0.035, 0.055],
            Trade::Books => [0.030, 0.070, 0.115],
        }
    };
    let x = side * 0.55;
    // A raised lower panel, upper glazing bars, lock stile and rails.
    slab(m, [x, 0.033, z], [1.078, 0.831, 0.072], dye, wood);
    slab(m, [x, 2.328, z], [1.078, 0.125, 0.076], dye, wood);
    for k in [-1., 1.] {
        slab(m, [x + 0.48 * k, 0.841, z], [0.123, 1.52, 0.084], dye, wood);
        for u in [x - 0.21, x + 0.21] {
            raised(
                m,
                [u - 0.18, u + 0.18],
                [0.19, 0.74],
                (z + 0.036 * k, k),
                dye,
            );
        }
        slab(
            m,
            [x, 0.055, z + 0.047 * k],
            [0.987, 0.097, 0.015],
            BRASS,
            Surface::Metal,
        );
        // A bar to pull at, on a plate, and the lock under it.
        let latch = side * 0.112;
        slab(
            m,
            [latch, 0.93, z + 0.045 * k],
            [0.058, 0.46, 0.008],
            BRASS,
            Surface::Metal,
        );
        let at = |h: f32, out: f32| [latch, h, z + k * out];
        for (from, to, r) in [
            (at(1.05, 0.045), at(1.05, 0.1), 0.009),
            (at(1.32, 0.045), at(1.32, 0.1), 0.009),
            (at(1.015, 0.1), at(1.355, 0.1), 0.012),
            (at(0.965, 0.045), at(0.965, 0.057), 0.016),
        ] {
            m.limb_as(from, to, [r; 2], BRASS, 8, Surface::Metal);
        }
        for h in [0.83, 2.292] {
            slab(
                m,
                [x, h, z + 0.046 * k],
                [1.08, 0.052, 0.028],
                tint(dye, 1.4),
                wood,
            );
        }
    }
    if rear {
        slab(m, [x, 0.864, z], [0.86, 1.473, 0.065], dye, wood);
        for i in 0..4 {
            slab(
                m,
                [x + 0.169 * (i as f32 - 1.5), 0.94, z],
                [0.142, 1.311, 0.091],
                tint(dye, 1.2),
                wood,
            );
        }
    } else {
        // Blue-grey glazing recessed into the timber frame.
        slab(
            m,
            [x, 0.866, z],
            [0.86, 1.468, 0.025],
            [0.014, 0.018, 0.019],
            Surface::Roof,
        );
        slab(m, [x, 0.855, z], [0.038, 1.46, 0.052], dye, wood);
        for h in [1.46, 1.984] {
            slab(m, [x, h, z], [0.863, 0.045, 0.054], dye, wood);
        }
    }
    if left {
        // It covers the gap between both leaves.
        for k in [-1., 1.] {
            slab(
                m,
                [0., 0.05, z + 0.043 * k],
                [0.045, 2.39, 0.016],
                dye,
                wood,
            );
        }
    }
    for h in [0.25, 1.18, 2.05] {
        m.limb_as(
            [1.085 * side, h, z],
            [1.085 * side, h + 0.137, z],
            [0.032; 2],
            INK,
            6,
            Surface::Metal,
        );
    }
    for p in m.positions[first..].as_chunks_mut::<3>().0 {
        [p[0], p[2]] = b.point(p[0], p[2]);
    }
    b.point(side * 1.088, z)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_post_and_leaf_has_a_valid_pivot_and_room_uniform() {
        for x in 18..=22 {
            for y in -62..=-58 {
                let b = city::buildings(game_sim::mobpit::DEFAULT_SEED, (x, y));
                let (m, uv, ranges) = batch(&b, None);
                let mut total = 0;
                for (slot, range) in ranges.into_iter().enumerate() {
                    let indices = &m.indices[range.start as usize..range.end as usize];
                    assert_eq!(indices.len() % 3, 0);
                    for &index in indices {
                        let tag = (uv[2 * index as usize] / 64.) as usize - 2;
                        assert_eq!(tag % 24, slot);
                    }
                    total += indices.len();
                }
                assert_eq!(total, m.indices.len());
                assert_eq!(m.positions.len() / 3, uv.len() / 2);
                let mut slots = [0; 48];
                for &[a, z] in uv.as_chunks::<2>().0 {
                    let slot = (a / 64.) as usize - 2;
                    slots[slot] += 1;
                    assert!((a % 64. - 32.).abs() < 20. && (z % 64. - 32.).abs() < 20.);
                }
                assert!(slots[..8 + 2 * b.len()].iter().all(|s| *s > 0));
                assert!(slots[32..32 + 2 * b.len()].iter().all(|s| *s > 0));
            }
        }
    }
}
