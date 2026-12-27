//! Industrial practice grounds, built from the room's collision recipe.
//! Architecture uses x, up, north. A room root reflects north into WebGPU.
//! The floor, line paint, gantries, cover and range signs share one mesh.
pub mod light;
use distributed_game_world::architecture::{tint, Color, Mesh, Point};
use game_sim::mobpit::arms::{
    range,
    yard::{self, FLOOR},
};

const GUNMETAL: Color = [0.045, 0.067, 0.078];
const EDGE: Color = [0.28, 0.35, 0.34];
const CONCRETE: Color = [0.32, 0.31, 0.27];
const WHITE: Color = [0.86, 0.79, 0.60];
const YELLOW: Color = [1., 0.47, 0.036];
const VERMILION: Color = [0.93, 0.087, 0.014];
const PETROL: Color = [0.022, 0.21, 0.24];
const CYAN: Color = [0.056, 0.78, 0.91];

fn slab(m: &mut Mesh, [x, h, y]: Point, [w, r, d]: Point, color: Color) {
    let ring = |v| {
        [
            [x - w * 0.5, v, y - d * 0.5],
            [x + w * 0.5, v, y - d * 0.5],
            [x + w * 0.5, v, y + d * 0.5],
            [x - w * 0.5, v, y + d * 0.5],
        ]
    };
    let (bottom, top) = (ring(h - r * 0.5), ring(h + r * 0.5));
    m.face(&bottom, tint(color, 0.48));
    m.join(&bottom, &top, color);
    m.top(&top, tint(color, 1.08));
}

fn paint(m: &mut Mesh, x: f32, y: f32, w: f32, d: f32, shade: Color) {
    let (w, d) = (w * 0.5, d * 0.5);
    let z = FLOOR + 0.005;
    m.top(
        &[
            [x - w, z, y - d],
            [x + w, z, y - d],
            [x + w, z, y + d],
            [x - w, z, y + d],
        ],
        shade,
    );
}

/// Seven-segment distance numerals in front of a dark fascia.
fn sign(m: &mut Mesh, x: f32, h: f32, y: f32, distance: u32, scale: f32) {
    let digits = distance.to_string();
    let w = scale * 0.74 * digits.len() as f32;
    slab(
        m,
        [x, h, y],
        [w + scale * 0.38, scale * 1.37, 0.09],
        GUNMETAL,
    );
    for (i, d) in digits.bytes().enumerate() {
        let mask = [0x3f, 6, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 7, 0x7f, 0x6f][(d - b'0') as usize];
        let left = x - w * 0.5 + (i as f32 + 0.5) * scale * 0.74;
        for (bit, (dx, dy)) in [
            (0., 0.45),
            (0.23, 0.23),
            (0.23, -0.23),
            (0., -0.45),
            (-0.23, -0.23),
            (-0.23, 0.23),
            (0., 0.),
        ]
        .into_iter()
        .enumerate()
        {
            if mask & (1 << bit) == 0 {
                continue;
            }
            let (a, b) = if dx == 0. { (0.44, 0.09) } else { (0.095, 0.4) };
            slab(
                m,
                [left + dx * scale, h + dy * scale, y - 0.055],
                [a * scale, b * scale, 0.022],
                YELLOW,
            );
        }
    }
}

fn cover(m: &mut Mesh, b: yard::Block) {
    let (x, y, h, w, d) = (b.x, b.y, b.h, b.w, b.d);
    let z = FLOOR;
    if b.kind == yard::MARK {
        let color = if x > 1. { VERMILION } else { CYAN };
        for s in [-1., 1.] {
            paint(m, x + s * w * 0.5, y, 0.08, d, color);
            paint(m, x, y + s * d * 0.5, w, 0.08, color);
        }
        return;
    }
    let paintwork = match b.kind {
        yard::CONTAINER => {
            if x > 0. {
                [0.55, 0.119, 0.027]
            } else {
                PETROL
            }
        }
        yard::CRATE => [0.39, 0.20, 0.073],
        yard::MIRROR => [0.38, 0.71, 0.77],
        yard::BOARD => [0.57, 0.33, 0.13],
        yard::BAFFLE => GUNMETAL,
        yard::BANK => [0.25, 0.21, 0.153],
        _ => CONCRETE,
    };
    // Feet darken toward the slab. Offset the footprint slightly so the
    // contact stays readable in the grid renderer without shadow maps.
    paint(
        m,
        x + 0.035,
        y + 0.07,
        w + 0.17,
        d + 0.22,
        [0.055, 0.061, 0.059],
    );
    slab(m, [x, z + h * 0.5, y], [w, h, d], paintwork);
    let along_x = w > d;
    let (l, r) = if along_x { (w, d) } else { (d, w) };
    let mut strip = |u: f32, v: f32, t: f32, a: f32, c: f32, e: f32, color: Color| {
        let (xx, yy, ww, dd) = if along_x {
            (x + u, y + t, a, e)
        } else {
            (x + t, y + u, e, a)
        };
        slab(m, [xx, z + v, yy], [ww, c, dd], color);
    };
    for side in [-1., 1.] {
        let f = r * side * 0.5;
        match b.kind {
            yard::CONTAINER => {
                // A shipping container's corrugations, corner castings
                // and double top and bottom rails.
                let count = (l * 4.).round() as i32;
                for i in 1..count {
                    strip(
                        -l * 0.5 + l * i as f32 / count as f32,
                        h * 0.5,
                        f,
                        0.102,
                        h - 0.2,
                        0.073,
                        tint(paintwork, 0.61),
                    );
                }
                for end in [-1., 1.] {
                    strip(
                        end * (l - 0.105) * 0.5,
                        h * 0.5,
                        f,
                        0.114,
                        h,
                        0.096,
                        GUNMETAL,
                    );
                    strip(
                        end * l * 0.5,
                        h * 0.51,
                        side * r * 0.28,
                        0.068,
                        h - 0.3,
                        0.048,
                        EDGE,
                    );
                }
                strip(0., 0.091, f, l, 0.145, 0.108, GUNMETAL);
                strip(0., h - 0.078, f, l, 0.145, 0.108, tint(paintwork, 1.44));
                strip(0., 1.8, f + 0.043 * side, 0.66, 0.30, 0.019, WHITE);
                for i in 0..5 {
                    strip(
                        i as f32 * 0.101 - 0.202,
                        1.79,
                        f + 0.059 * side,
                        0.045,
                        0.164,
                        0.016,
                        GUNMETAL,
                    );
                }
            }
            yard::CRATE => {
                for i in 1..6 {
                    strip(0., h * i as f32 / 6., f, l, 0.018, 0.02, GUNMETAL);
                }
                for end in [-1., 1.] {
                    strip(end * l * 0.33, h * 0.5, f, 0.068, h, 0.04, EDGE);
                    strip(end * l * 0.5, h * 0.5, side * r * 0.34, 0.04, h, 0.07, EDGE);
                }
                strip(0., h - 0.08, f, l, 0.08, 0.06, YELLOW);
            }
            yard::BOARD => {
                for i in 1..12 {
                    strip(
                        (i as f32 / 12. - 0.5) * l,
                        h * 0.5,
                        f,
                        0.009,
                        h,
                        0.009,
                        tint(paintwork, 0.52),
                    );
                }
                for i in 1..10 {
                    strip(
                        0.,
                        i as f32 * h / 10.,
                        f,
                        l,
                        0.009,
                        0.01,
                        tint(paintwork, 0.56),
                    );
                }
            }
            yard::MIRROR => {
                strip(0., 0.055, f, l, 0.11, 0.07, GUNMETAL);
                strip(0., h - 0.04, f, l, 0.08, 0.075, CYAN);
                for end in [-1., 1.] {
                    strip(l * 0.48 * end, h * 0.5, f, 0.117, h, 0.07, GUNMETAL);
                }
            }
            yard::BAFFLE => {
                strip(0., h - 0.081, f, l, 0.095, 0.052, YELLOW);
                for i in 0..(l * 2.) as usize {
                    strip(
                        -l * 0.5 + 0.24 + i as f32 * 0.5,
                        h - 0.08,
                        f + 0.03 * side,
                        0.19,
                        0.102,
                        0.024,
                        GUNMETAL,
                    );
                }
            }
            _ => {
                strip(0., 0.15, f, l, 0.31, 0.048, tint(paintwork, 0.56));
                strip(0., h - 0.051, f, l, 0.116, 0.076, EDGE);
                let n = (l / 2.4).ceil() as usize;
                for i in 1..n {
                    strip(
                        (i as f32 / n as f32 - 0.5) * l,
                        h * 0.5,
                        f,
                        0.039,
                        h - 0.03,
                        0.035,
                        tint(paintwork, 0.49),
                    );
                }
                if b.kind == yard::WALL {
                    strip(
                        0.,
                        h * 0.66,
                        f,
                        l,
                        0.32,
                        0.066,
                        if x > 0. { VERMILION } else { PETROL },
                    );
                    strip(0., h * 0.58, f, l, 0.049, 0.071, WHITE);
                }
            }
        }
    }
}

fn horizon(m: &mut Mesh, lane: bool) {
    // Distant rock spires and service stacks, all outside the firing area.
    use std::f32::consts::TAU;
    for i in 0..76 {
        let a = i as f32 * TAU / 76.;
        let n = ((i * 151 + 57) % 71) as f32 / 71.;
        let radius = 47. + n * 18.;
        let h = 4. + n * n * 15.;
        let y = if lane {
            36. + a.cos() * 83.
        } else {
            a.cos() * radius
        };
        let x = a.sin() * radius;
        if lane && x.abs() < 18. && y < 100. {
            continue;
        }
        let stone = tint([0.14, 0.207, 0.23], 0.79 + n * 0.65);
        m.lathe(
            [x, 0., y],
            &[
                (0., 13., stone),
                (0.72 * h, 8., stone),
                (h, 2.1 + n * 4., tint(stone, 1.17)),
            ],
            6,
            n,
            0.13,
        );
        if i % 9 == 1 {
            m.lathe(
                [x, h - 1., y],
                &[
                    (0., 1., GUNMETAL),
                    (8., 0.68, EDGE),
                    (8.65, 0.64, VERMILION),
                    (9.2, 0.62, WHITE),
                    (9.68, 0.62, VERMILION),
                ],
                10,
                0.,
                0.,
            );
        }
    }
}

pub fn build(room: (i32, i32), sky: bool) -> Mesh {
    let mut m = Mesh::default();
    let lane = room == yard::RANGE;
    let (w, d, y) = if lane {
        (24., 114., 37.)
    } else {
        (40., 40., 0.)
    };
    slab(
        &mut m,
        [0., FLOOR - 0.159, y],
        [w, 0.31, d],
        [0.088, 0.105, 0.109],
    );
    let width = (w / 4.) as usize;
    let count = (d / 3.) as usize;
    for i in 0..width {
        for j in 0..count {
            let noise = (i * 39 + j * 47 + i * j * 31) % 19;
            let base = if lane && j > 2 {
                [0.33, 0.285, 0.203]
            } else {
                [0.175, 0.199, 0.195]
            };
            let (x, y) = (
                i as f32 * 4. - w * 0.5 + 2.,
                y - d * 0.5 + j as f32 * 3. + 1.5,
            );
            let color = tint(base, 0.90 + noise as f32 * 0.008);
            slab(&mut m, [x, FLOOR - 0.02, y], [3.974, 0.04, 2.978], color);
        }
    }
    for b in yard::blocks(room) {
        cover(&mut m, b);
    }
    if lane {
        let line = range::FIRING_Y;
        paint(&mut m, 0., line + 0.92, 20., 0.105, YELLOW);
        // Station roof, blackened beams and luminous strips.
        slab(
            &mut m,
            [0., FLOOR + 3.85, line - 0.98],
            [21., 0.17, 6.2],
            GUNMETAL,
        );
        for dx in -2..=2 {
            let x = dx as f32 * 4.;
            slab(&mut m, [x, FLOOR + 3.64, line - 1.], [0.14, 0.28, 6.], EDGE);
            slab(
                &mut m,
                [x, FLOOR + 3.47, line - 0.5],
                [0.086, 0.065, 3.2],
                WHITE,
            );
        }
        for distance in [10u32, 25, 50, 100] {
            let y = line + distance as f32;
            let s = (distance as f32 * 0.017).max(0.53);
            // Distance panels are high enough not to mask the moving lanes.
            for side in [-1., 1.] {
                let x = side * 9.52;
                slab(
                    &mut m,
                    [x, FLOOR + 1.76, y + 0.4],
                    [0.113, 3.52, 0.12],
                    GUNMETAL,
                );
                sign(
                    &mut m,
                    x * 0.926,
                    FLOOR + 2.85 + s * 0.55,
                    y + 0.31,
                    distance,
                    s,
                );
                paint(&mut m, side * 9.31, y, 1.35, 0.11, YELLOW);
            }
            for i in -8..=8 {
                paint(&mut m, i as f32, y + 0.3, 0.46, 0.056, WHITE);
            }
        }
        for i in 0..range::TARGETS {
            let t = range::target(i);
            let y = line + t.distance;
            slab(
                &mut m,
                [t.across, FLOOR + 0.026, y],
                [t.sweep * 2. + 0.59, 0.052, 0.32],
                GUNMETAL,
            );
            paint(
                &mut m,
                t.across,
                y - 0.234,
                t.sweep * 2. + 0.54,
                0.067,
                if t.moving() { CYAN } else { YELLOW },
            );
        }
    } else {
        for i in -8..=8 {
            paint(&mut m, 0., i as f32 * 2., 0.079, 0.87, WHITE);
        }
        for side in [-1., 1.] {
            for k in -2..=2 {
                let (x, y) = (side * 18.9, k as f32 * 7.9);
                slab(&mut m, [x, FLOOR + 2.8, y], [0.25, 5.6, 0.25], GUNMETAL);
                slab(&mut m, [x, FLOOR + 5.55, y], [0.4, 0.67, 2.1], EDGE);
                slab(
                    &mut m,
                    [x - side * 0.232, FLOOR + 5.55, y],
                    [0.08, 0.41, 1.86],
                    WHITE,
                );
            }
            for i in -5..=5 {
                paint(&mut m, side * 11.45, i as f32 * 3., 0.11, 2.23, YELLOW);
            }
        }
    }
    horizon(&mut m, lane);
    // The material shades the inside of this hull as a sky. It belongs to
    // the room so it is disposed at the same time as the yard.
    if sky {
        slab(&mut m, [0., 0., 0.], [420., 420., 420.], WHITE);
    }
    m
}

pub fn target(moving: bool) -> Mesh {
    let mut m = Mesh::default();
    let shade = if moving { CYAN } else { VERMILION };
    let shape = range::target(0).pose().shape();
    for (i, c) in shape.capsules.iter().enumerate() {
        let convert = |p: Point| [p[0], p[2], p[1]];
        let a = convert(c.a);
        let b = convert(c.b);
        let norm = (0..3)
            .map(|i| (b[i] - a[i]).powi(2))
            .sum::<f32>()
            .sqrt()
            .max(1e-6);
        let at = |u: f32| std::array::from_fn(|i| a[i] + u * (b[i] - a[i]) / norm);
        let r = c.radius;
        let color = if i < 2 { shade } else { GUNMETAL };
        m.limb(at(-r), a, [0.56 * r, r], color, 10);
        m.limb(a, b, [r, r], color, 10);
        m.limb(b, at(norm + r), [r, 0.56 * r], color, 10);
        if i < 2 {
            let y = (a[1] + b[1]) * 0.5;
            for (j, scale) in [1., 0.71, 0.36].into_iter().enumerate() {
                let z = a[2] - r - 0.0035 * j as f32;
                let radius = r * 0.88 * scale;
                m.limb(
                    [a[0], y, z],
                    [a[0], y, z - 0.003],
                    [radius; 2],
                    [GUNMETAL, WHITE, shade][j],
                    18,
                );
            }
        }
    }
    slab(&mut m, [0., 0.067, 0.], [0.52, 0.116, 0.29], EDGE);
    slab(&mut m, [0., 0.07, -0.148], [0.36, 0.043, 0.012], shade);
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_training_and_impact_materials_are_valid_wgsl() {
        for source in [
            include_str!("render/training.wgsl"),
            include_str!("render/particles.wgsl"),
        ] {
            let hooks = String::from(
                r#"
            struct VertexOut { local_normal: vec3f, position: vec3f, local_position:vec3f, uv:vec2f }
            struct Uniforms { camera:vec4f, model:mat4x4f, custom:array<vec4f,16> }
            @group(0) @binding(0) var<uniform> u:Uniforms;
            "#,
            ) + source;
            let shader = naga::front::wgsl::parse_str(&hooks)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&hooks)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&shader)
            .unwrap();
        }
    }
    #[test]
    fn each_training_mesh_fits_a_single_batch_and_uses_valid_indices() {
        for m in [
            build(yard::ROOM, true),
            build(yard::RANGE, true),
            target(false),
            target(true),
        ] {
            assert!(m.indices.len() > 90 && m.indices.len() / 3 < 30000);
            assert_eq!(m.positions.len(), m.colors.len());
            assert!(m.positions.iter().all(|x| x.is_finite()));
            assert!(m
                .indices
                .iter()
                .all(|&i| i as usize * 3 < m.positions.len()));
        }
    }
}
