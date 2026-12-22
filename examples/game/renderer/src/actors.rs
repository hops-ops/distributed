//! Low-poly adventurers and the weathered guardians of the sun temple.
//! Shapes are authored feet-first and face +X. Each stone and fabric panel
//! has its own flat normal and pigment, so no textures are needed.
use std::f32::consts::TAU;

type Vec3 = [f32; 3];
type Ring = (Vec3, [f32; 2]);

#[derive(Default)]
pub(crate) struct Actor {
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
}

const BRASS: u32 = 0xc49b49;
const GOLD: u32 = 0xf0c56a;
const DARK: u32 = 0x173136;
const TEAL: u32 = 0x287a7b;
const CLOTH: u32 = 0x24565d;
const LEATHER: u32 = 0x59443c;
const MOSS: u32 = 0x61794b;
const STONE: u32 = 0x677772;
const LIGHT_STONE: u32 = 0x8d9684;
const EYE: u32 = 0xb6fff0;

impl Actor {
    fn face(&mut self, points: &[Vec3], color: u32, shade: f32) {
        let first = (self.positions.len() / 3) as u32;
        let rgb = [16, 8, 0].map(|s| (((color >> s) & 255) as f32 / 255.0 * shade).min(1.0));
        for &point in points {
            self.positions.extend(point);
            self.colors.extend(rgb);
        }
        for i in 1..points.len() as u32 - 1 {
            self.indices.extend([first, first + i, first + i + 1]);
        }
    }

    // An elliptic polygonal loft. Offset successive rings to tip a horn,
    // articulate a limb, or shape a garment without changing the topology.
    fn loft(&mut self, rings: &[Ring], sides: usize, color: u32) {
        let point = |ring: Ring, i: usize| {
            let (centre, radius) = ring;
            let (s, c) = (i as f32 * TAU / sides as f32).sin_cos();
            [
                centre[0] + radius[0] * c,
                centre[1],
                centre[2] + radius[1] * s,
            ]
        };
        for (j, pair) in rings.windows(2).enumerate() {
            for i in 0..sides {
                let shade = 0.84 + ((i * 13 + j * 7) % 9) as f32 * 0.025;
                self.face(
                    &[
                        point(pair[0], i),
                        point(pair[1], i),
                        point(pair[1], i + 1),
                        point(pair[0], i + 1),
                    ],
                    color,
                    shade,
                );
            }
        }
        for (ring, top) in [(rings[0], false), (rings[rings.len() - 1], true)] {
            let mut cap: Vec<_> = (0..sides).map(|i| point(ring, i)).collect();
            if top {
                cap.reverse();
            }
            self.face(&cap, color, if top { 1.12 } else { 0.68 });
        }
    }

    fn rock(&mut self, centre: Vec3, extent: Vec3, sides: usize, color: u32) {
        let [x, y, z] = centre;
        let [rx, ry, rz] = extent;
        self.loft(
            &[
                ([x, y - ry, z], [rx * 0.50, rz * 0.50]),
                ([x - rx * 0.09, y - ry * 0.44, z], [rx * 0.94, rz]),
                ([x, y + ry * 0.28, z], [rx, rz * 0.91]),
                ([x + rx * 0.10, y + ry, z], [rx * 0.51, rz * 0.64]),
            ],
            sides,
            color,
        );
    }

    fn scale(&mut self, radius: f32, height: f32) {
        for p in self.positions.as_chunks_mut::<3>().0 {
            p[0] *= radius;
            p[1] *= height;
            p[2] *= radius;
        }
    }

    // A carved circular sun medallion facing +X, with a ring of gold rays.
    fn sun(&mut self, centre: Vec3, radius: f32, color: u32) {
        let [x, y, z] = centre;
        for i in 0..12 {
            let (s, c) = (i as f32 * TAU / 12.0).sin_cos();
            let (ns, nc) = ((i + 1) as f32 * TAU / 12.0).sin_cos();
            let p = |r: f32, a: f32, b: f32| [x, y + radius * r * a, z + radius * r * b];
            self.face(
                &[p(0.6, c, s), p(1.0, c, s), p(1.0, nc, ns), p(0.6, nc, ns)],
                color,
                0.9 + (i % 2) as f32 * 0.17,
            );
            if i % 2 == 0 {
                self.face(&[p(0.22, c, s), p(0.47, c, s), p(0.47, nc, ns)], GOLD, 1.0);
            }
        }
    }
}

fn adventurer(accent: u32) -> Actor {
    let mut a = Actor::default();
    for side in [-1.0, 1.0] {
        let z = side * 0.145;
        // Broad leather boots with brass shin clasps.
        a.loft(
            &[
                ([0.045, 0.0, z], [0.155, 0.112]),
                ([0.035, 0.13, z], [0.15, 0.108]),
                ([-0.015, 0.30, z], [0.098, 0.092]),
            ],
            7,
            LEATHER,
        );
        a.rock([0.065, 0.24, z], [0.050, 0.073, 0.083], 5, BRASS);
        a.loft(
            &[
                ([-0.015, 0.25, z], [0.091, 0.092]),
                ([0.01, 0.52, z], [0.10, 0.092]),
                ([-0.02, 0.79, z * 0.80], [0.12, 0.10]),
            ],
            6,
            DARK,
        );
        // Sleeves angle forward to the player's existing held weapon.
        a.loft(
            &[
                ([0.23, 0.91, side * 0.27], [0.085, 0.078]),
                ([0.085, 1.11, side * 0.32], [0.094, 0.085]),
                ([-0.015, 1.32, side * 0.28], [0.15, 0.133]),
            ],
            7,
            TEAL,
        );
        a.rock([0.26, 0.96, side * 0.28], [0.10, 0.105, 0.085], 6, LEATHER);
        a.rock([0.00, 1.30, side * 0.30], [0.15, 0.11, 0.136], 6, BRASS);
    }
    a.loft(
        &[
            ([0.0, 0.72, 0.0], [0.19, 0.235]),
            ([0.0, 0.91, 0.0], [0.17, 0.205]),
            ([0.0, 1.24, 0.0], [0.21, 0.285]),
            ([0.0, 1.37, 0.0], [0.13, 0.16]),
        ],
        8,
        TEAL,
    );
    a.loft(
        &[
            ([0.0, 0.80, 0.0], [0.20, 0.23]),
            ([0.0, 0.87, 0.0], [0.20, 0.23]),
        ],
        8,
        LEATHER,
    );
    a.rock([0.21, 0.835, 0.0], [0.035, 0.065, 0.08], 5, GOLD);
    a.rock([-0.16, 1.03, 0.0], [0.15, 0.20, 0.19], 6, LEATHER);
    // Folded travelling cloak, flared at its hem, open over the knees.
    for i in 0..7 {
        let angle = |j: usize| TAU * (0.14 + 0.72 * j as f32 / 7.0);
        let point = |j: usize, y: f32, rx: f32, rz: f32| {
            let (s, c) = angle(j).sin_cos();
            [-0.025 + c * rx, y, s * rz]
        };
        let hem = |j: usize| 0.22 + 0.06 * (j % 2) as f32 + 0.08 * (j.abs_diff(3) as f32 / 4.0);
        let a0 = point(i, hem(i), 0.30, 0.35);
        let a1 = point(i + 1, hem(i + 1), 0.30, 0.35);
        let b0 = point(i, 0.72, 0.27, 0.31);
        let b1 = point(i + 1, 0.72, 0.27, 0.31);
        let c0 = point(i, 1.32, 0.21, 0.27);
        let c1 = point(i + 1, 1.32, 0.21, 0.27);
        let shade = if i % 2 == 0 { 1.15 } else { 0.83 };
        a.face(&[a0, b0, b1, a1], CLOTH, shade);
        a.face(&[b0, c0, c1, b1], CLOTH, shade);
        let h0 = [a0[0], a0[1] + 0.045, a0[2]];
        let h1 = [a1[0], a1[1] + 0.045, a1[2]];
        a.face(&[a0, h0, h1, a1], BRASS, shade);
    }
    // Hood and inset shaded face, dark veil and two amber glints.
    a.rock([-0.02, 1.56, 0.0], [0.215, 0.235, 0.205], 9, CLOTH);
    a.rock([0.142, 1.55, 0.0], [0.092, 0.155, 0.139], 8, DARK);
    a.rock([0.196, 1.57, 0.0], [0.041, 0.09, 0.106], 7, 0xb68e67);
    for side in [-1.0, 1.0] {
        a.rock(
            [0.238, 1.594, side * 0.053],
            [0.014, 0.018, 0.025],
            5,
            0x382e29,
        );
    }
    a.loft(
        &[
            ([0.0, 1.325, 0.0], [0.16, 0.18]),
            ([0.0, 1.425, 0.0], [0.19, 0.185]),
            ([0.015, 1.475, 0.0], [0.19, 0.16]),
        ],
        8,
        accent,
    );
    a.sun([0.217, 1.17, 0.0], 0.09, GOLD);
    // A scarf tail with an obvious silhouette from the chase camera.
    a.face(
        &[
            [-0.19, 1.42, 0.11],
            [-0.54, 1.23, 0.20],
            [-0.39, 1.16, 0.30],
            [-0.13, 1.36, 0.22],
        ],
        accent,
        0.9,
    );
    a.face(
        &[
            [-0.13, 1.36, 0.22],
            [-0.39, 1.16, 0.30],
            [-0.54, 1.23, 0.20],
            [-0.19, 1.42, 0.11],
        ],
        accent,
        0.8,
    );
    a
}

fn guardian(tier: u8, accent: u32) -> Actor {
    let mut a = Actor::default();
    if tier <= 1 {
        // A squat, many-legged mossback. Layered shell and brass eye mask.
        for x in [-0.50, 0.52] {
            for side in [-1.0, 1.0] {
                let z = side * 0.67;
                a.rock([x, 0.18, z], [0.31, 0.18, 0.27], 6, STONE);
                a.rock(
                    [x * 0.76, 0.34, z * 0.88],
                    [0.26, 0.20, 0.25],
                    6,
                    LIGHT_STONE,
                );
            }
        }
        a.rock([-0.20, 0.48, 0.0], [0.72, 0.32, 0.80], 8, STONE);
        a.rock([-0.26, 0.74, 0.0], [0.58, 0.22, 0.67], 7, MOSS);
        a.rock([0.59, 0.46, 0.0], [0.38, 0.25, 0.42], 7, LIGHT_STONE);
        a.rock([0.85, 0.46, 0.0], [0.12, 0.13, 0.40], 6, DARK);
        for side in [-1.0, 1.0] {
            a.rock([0.94, 0.49, 0.19 * side], [0.055, 0.048, 0.12], 6, EYE);
        }
        a.sun([0.95, 0.63, 0.0], 0.09, accent);
        a.scale(0.50, 0.90);
        return a;
    }
    let boss = tier >= 4;
    let sentinel = tier == 3;
    let torso = if sentinel { 0.52 } else { 0.68 };
    // Jointed stone legs, knee plaques and broad split feet.
    for side in [-1.0, 1.0] {
        let z = side * if sentinel { 0.30 } else { 0.43 };
        a.rock([0.16, 0.085, z], [0.37, 0.085, 0.31], 7, DARK);
        a.rock([-0.035, 0.23, z], [0.23, 0.17, 0.24], 6, STONE);
        a.rock([0.14, 0.30, z], [0.15, 0.095, 0.18], 6, BRASS);
        a.rock([-0.02, 0.40, z * 0.85], [0.25, 0.13, 0.27], 6, LIGHT_STONE);
        let arm = side * 0.76;
        a.rock([0.035, 0.55, arm], [0.28, 0.12, 0.25], 7, STONE);
        a.rock([0.13, 0.38, arm], [0.30, 0.13, 0.23], 7, LIGHT_STONE);
        a.rock([0.22, 0.28, arm], [0.30, 0.10, 0.25], 6, DARK);
        a.rock(
            [0.03, 0.68, arm * 0.85],
            [0.35, 0.13, 0.32],
            7,
            if boss { BRASS } else { MOSS },
        );
        a.rock([0.25, 0.56, arm], [0.12, 0.07, 0.16], 5, BRASS);
    }
    a.loft(
        &[
            ([-0.015, 0.38, 0.0], [0.38, torso * 0.62]),
            ([-0.075, 0.49, 0.0], [0.52, torso]),
            ([-0.04, 0.69, 0.0], [0.53, torso]),
            ([-0.04, 0.75, 0.0], [0.30, 0.33]),
        ],
        8,
        STONE,
    );
    a.rock(
        [0.43, 0.59, 0.0],
        [0.15, 0.15, torso * 0.66],
        7,
        if boss { BRASS } else { LIGHT_STONE },
    );
    a.sun([0.59, 0.61, 0.0], if boss { 0.19 } else { 0.13 }, accent);
    let head_y = if sentinel { 0.81 } else { 0.82 };
    a.rock([0.07, head_y, 0.0], [0.38, 0.125, 0.38], 8, STONE);
    a.rock(
        [0.35, head_y - 0.017, 0.0],
        [if sentinel { 0.40 } else { 0.22 }, 0.085, 0.32],
        7,
        DARK,
    );
    let eye_x = if sentinel { 0.62 } else { 0.53 };
    for side in [-1.0, 1.0] {
        a.rock(
            [eye_x, head_y + 0.024, side * 0.20],
            [0.072, 0.025, 0.116],
            5,
            if boss { 0xffad70 } else { EYE },
        );
        // Jackal ears or broken crowns are the signature tier silhouettes.
        if tier >= 3 {
            a.loft(
                &[
                    ([-0.08, 0.87, side * 0.24], [0.18, 0.15]),
                    ([-0.12, 0.94, side * 0.33], [0.12, 0.098]),
                    ([-0.23, 1.0, side * 0.40], [0.023, 0.021]),
                ],
                5,
                if boss { GOLD } else { BRASS },
            );
        } else {
            a.loft(
                &[
                    ([0.04, 0.86, side * 0.27], [0.13, 0.13]),
                    ([0.20, 0.95, side * 0.44], [0.045, 0.055]),
                ],
                5,
                LIGHT_STONE,
            );
        }
    }
    a.rock([0.09, 0.93, 0.0], [0.26, 0.05, 0.26], 6, MOSS);
    if boss {
        // Gilded sunburst fins fan out behind the colossal head.
        for i in 0..7 {
            let angle = (i as f32 - 3.0) * 0.46;
            let (s, c) = angle.sin_cos();
            a.loft(
                &[
                    ([-0.29, 0.76, s * 0.36], [0.12, 0.13]),
                    ([-0.34, 0.80 + 0.12 * c, s * 0.62], [0.085, 0.11]),
                    ([-0.38, 0.89 + 0.11 * c, s * 0.82], [0.018, 0.028]),
                ],
                5,
                GOLD,
            );
        }
    }
    let (radius, height) = match tier {
        2 => (0.70, 1.5),
        3 => (0.80, 2.0),
        _ => (1.20, 2.8),
    };
    a.scale(radius, height);
    a
}

pub(crate) fn build(mob: bool, tier: u8, color: u32) -> Actor {
    if mob {
        guardian(tier, color)
    } else {
        adventurer(color)
    }
}

/// A leather hilt, brass guard and tapered diamond-section blade.
/// The swing pivots at the player origin, with the tip 1.6 m away.
pub(crate) fn sword() -> Actor {
    let mut a = Actor::default();
    a.loft(
        &[
            ([0., -0.66, 0.], [0.06, 0.06]),
            ([0., -0.25, 0.], [0.045, 0.045]),
        ],
        8,
        LEATHER,
    );
    a.rock([0., -0.67, 0.], [0.078, 0.082, 0.078], 6, BRASS);
    a.loft(
        &[
            ([0., -0.31, 0.], [0.14, 0.07]),
            ([0., -0.26, 0.], [0.235, 0.087]),
            ([0., -0.21, 0.], [0.15, 0.065]),
        ],
        6,
        GOLD,
    );
    a.loft(
        &[
            ([0., -0.22, 0.], [0.089, 0.048]),
            ([0., -0.12, 0.], [0.119, 0.051]),
            ([0., 0.54, 0.], [0.075, 0.032]),
            ([0., 0.8, 0.], [0.002, 0.002]),
        ],
        4,
        0xbceaff,
    );
    for p in a.positions.as_chunks_mut::<3>().0 {
        *p = [p[1], -0.76 * p[0] + 0.65 * p[2], 0.65 * p[0] + 0.76 * p[2]];
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blade_keeps_the_original_swing_reach() {
        let a = sword();
        assert_eq!(a.positions.len(), a.colors.len());
        let reach = a
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| p[0] + 0.8)
            .fold(0_f32, f32::max);
        assert!((reach - 1.6).abs() < 1e-6);
    }

    #[test]
    fn all_actors_have_foot_origins_and_bounded_geometry() {
        for (mob, tier, height) in [
            (false, 0, 1.8),
            (true, 1, 0.9),
            (true, 2, 1.5),
            (true, 3, 2.0),
            (true, 4, 2.8),
        ] {
            let a = build(mob, tier, GOLD);
            assert_eq!(a.positions.len(), a.colors.len());
            assert!(
                a.indices.len() / 3 <= 1500,
                "tier {tier} has {} triangles",
                a.indices.len() / 3
            );
            assert!(a
                .indices
                .iter()
                .all(|&i| (i as usize) < a.positions.len() / 3));
            let (low, high) = a
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), p| {
                    (min.min(p[1]), max.max(p[1]))
                });
            assert!(low.abs() < 1e-6);
            assert!(high <= height + 0.01 && high > height * 0.9);
            assert!(a.colors.iter().all(|c| (0.0..=1.0).contains(c)));
        }
    }
}
