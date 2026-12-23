//! Native source fixtures and workpiece geometry. Dimensions and the
//! timeline follow FireyJS hearths.js, wicks.js, fantasy.js, hot-metal.js,
//! metalwork.js and propulsion.js (MIT).
use super::*;
use crate::architecture::{add, tint, Mesh as Geometry};
use std::f32::consts::TAU;

pub const FIXTURE_NAMES: [FirePreset; 17] = [
    FirePreset::Campfire,
    FirePreset::Embers,
    FirePreset::Torch,
    FirePreset::Sconce,
    FirePreset::Barrel,
    FirePreset::Brazier,
    FirePreset::Stove,
    FirePreset::Gas,
    FirePreset::Balloon,
    FirePreset::Candle,
    FirePreset::Lamp,
    FirePreset::Match,
    FirePreset::Lighter,
    FirePreset::Spark,
    FirePreset::Wall,
    FirePreset::Dragon,
    FirePreset::Magic,
];
pub fn fixture_names() -> impl Iterator<Item = &'static str> {
    FIXTURE_NAMES.into_iter().map(FirePreset::id)
}
pub struct FixtureMesh {
    pub geometry: Geometry,
    pub mount: [f64; 3],
    pub ports: Vec<FirePort>,
}
const IRON: [f32; 3] = [0.20, 0.19, 0.20];
const STEEL: [f32; 3] = [0.52, 0.55, 0.60];
const BRASS: [f32; 3] = [0.77, 0.46, 0.19];
const BARK: [f32; 3] = [0.39, 0.20, 0.09];
const BRICK: [f32; 3] = [0.49, 0.23, 0.13];
const COAL: [f32; 3] = [0.085, 0.047, 0.037];
fn box_mesh(mesh: &mut Geometry, p: [f32; 3], s: [f32; 3], c: [f32; 3]) {
    let [x, y, z] = s.map(|v| v * 0.5);
    let points = [
        [-x, -y, -z],
        [x, -y, -z],
        [x, -y, z],
        [-x, -y, z],
        [-x, y, -z],
        [x, y, -z],
        [x, y, z],
        [-x, y, z],
    ]
    .map(|v| add(p, v));
    for (j, ids) in [
        [0, 1, 2, 3],
        [4, 7, 6, 5],
        [0, 4, 5, 1],
        [1, 5, 6, 2],
        [2, 6, 7, 3],
        [3, 7, 4, 0],
    ]
    .into_iter()
    .enumerate()
    {
        mesh.face(
            &ids.map(|i| points[i]),
            tint(c, if j == 1 { 1.13 } else { 0.89 + 0.03 * j as f32 }),
        );
    }
}
fn lathe(mesh: &mut Geometry, p: [f32; 3], profile: &[[f32; 2]], c: [f32; 3], segments: usize) {
    let points = profile
        .iter()
        .enumerate()
        .map(|(i, &[r, y])| (y, r, tint(c, 0.88 + 0.14 * (i % 3) as f32)))
        .collect::<Vec<_>>();
    mesh.lathe(p, &points, segments, TAU / segments as f32 * 0.5, 0.);
}
fn ring(mesh: &mut Geometry, p: [f32; 3], r: f32, w: f32, c: [f32; 3]) {
    lathe(
        mesh,
        p,
        &[
            [r - w, -w * 0.55],
            [r, -w * 0.78],
            [r + w, 0.],
            [r, w * 0.78],
            [r - w, w * 0.55],
            [r - w, -w * 0.55],
        ],
        c,
        18,
    );
}
fn limb(mesh: &mut Geometry, a: [f32; 3], b: [f32; 3], r: f32, tip: f32, c: [f32; 3], n: usize) {
    mesh.limb(a, b, [r, tip], c, n);
}
fn ember_color(glow: f64) -> [f32; 3] {
    [
        0.12 + 0.84 * glow as f32,
        0.045 + 0.30 * glow as f32,
        0.018 + 0.035 * glow as f32,
    ]
}
fn logs(mesh: &mut Geometry, p: [f32; 3], r: f32, count: usize, seed: u32, fuel: f64, glow: f64) {
    let mut rng = Random::new(seed);
    let scale = (0.45 + 0.55 * fuel.max(0.).sqrt()) as f32;
    for i in 0..24 {
        let a = i as f32 * 2.399;
        let radius = r * 0.86 * (i as f32 / 24.).sqrt();
        let h = r * (0.035 + 0.12 * rng.next() as f32);
        let pos = add(p, [radius * a.cos(), h * 0.33, radius * a.sin()]);
        let width = r * (0.069 + 0.075 * rng.next() as f32);
        lathe(
            mesh,
            pos,
            &[
                [width * 0.61, -h * 0.3],
                [width, h * 0.23],
                [width * 0.75, h * 0.87],
                [0., h],
            ],
            tint(COAL, 0.8 + 0.65 * rng.next() as f32),
            6,
        );
        if i % 3 == 0 {
            mesh.face(
                &[
                    add(pos, [-width * 0.6, h * 0.77, width * 0.1]),
                    add(pos, [width * 0.4, h * 0.88, -width * 0.3]),
                    add(pos, [width * 0.62, h * 0.4, width * 0.1]),
                ],
                ember_color(glow),
            );
        }
    }
    for i in 0..count {
        let a = i as f32 * TAU / count as f32 + 0.24;
        let (s, c) = a.sin_cos();
        let len = r * (0.68 + 0.23 * rng.next() as f32) * scale;
        let width = r * (0.12 + 0.065 * rng.next() as f32) * scale;
        let base = add(p, [c * len, 0.07 + r * 0.08, s * len]);
        let tip = add(p, [-c * len * 0.4, 0.11 + r * 0.10, -s * len * 0.4]);
        let col = super::mix(0.4, 0.96, fuel) as f32;
        limb(mesh, base, tip, width, width * 0.75, tint(BARK, col), 9);
        // Grain rings on the split end and irregular incandescent seams.
        let cap = add(base, [c * 0.002, 0., s * 0.002]);
        let up = [0., 1., 0.];
        let side = [-s, 0., c];
        for k in 0..5 {
            let phase = k as f32 * TAU / 5.;
            let rr = width * 0.81;
            let point = |a: f32, r: f32| {
                add(
                    cap,
                    [
                        side[0] * a.cos() * r,
                        up[1] * a.sin() * r,
                        side[2] * a.cos() * r,
                    ],
                )
            };
            mesh.face(
                &[cap, point(phase, rr), point(phase + TAU / 5., rr)],
                tint([0.68, 0.39, 0.16], 0.65 + 0.35 * fuel as f32),
            );
        }
        for k in 0..5 {
            let t = (k as f32 + 0.5) / 5.;
            let q = std::array::from_fn(|j| base[j] + (tip[j] - base[j]) * t);
            let l = add(q, [-s * width * 0.83, width * 0.45, c * width * 0.83]);
            let rr = add(q, [s * width * 0.83, width * 0.45, -c * width * 0.83]);
            mesh.face(
                &[l, add(l, [-c * width * 0.05, 0.015, -s * width * 0.05]), rr],
                ember_color(glow * (1. - fuel * 0.58)),
            );
        }
    }
}
fn decorated_table(mesh: &mut Geometry, height: f32, size: [f32; 2]) {
    let [x, z] = size;
    box_mesh(mesh, [0., height - 0.035, 0.], [x, 0.07, z], STEEL);
    for i in [-1., 1.] {
        for j in [-1., 1.] {
            box_mesh(
                mesh,
                [i * x * 0.43, height * 0.45, j * z * 0.43],
                [0.065, height * 0.90, 0.065],
                IRON,
            );
            box_mesh(
                mesh,
                [i * x * 0.43, 0.013, j * z * 0.43],
                [0.11, 0.026, 0.11],
                STEEL,
            );
        }
    }
    box_mesh(
        mesh,
        [0., height * 0.25, 0.],
        [x * 0.83, 0.038, z * 0.82],
        IRON,
    );
}
pub fn fixture_mesh(
    preset: FirePreset,
    seed: u32,
    fuel: f64,
    glow: f64,
) -> Result<FixtureMesh, &'static str> {
    if !FIXTURE_NAMES.contains(&preset) || !(0. ..=1.).contains(&fuel) || !glow.is_finite() {
        return Err("invalid fixture");
    }
    let mut mesh = Geometry::default();
    let mut mount = [0.; 3];
    let mut ports = default_ports(preset, seed);
    let glow = glow.clamp(0., 1.);
    let mut rng = Random::new(seed);
    match preset {
        FirePreset::Campfire | FirePreset::Embers => {
            let spent = preset == FirePreset::Embers;
            logs(
                &mut mesh,
                [0., 0., 0.],
                0.485,
                if spent { 4 } else { 5 },
                seed,
                fuel,
                glow,
            );
            mount[1] = if spent { 0.059 } else { 0.063 } * (0.45 + 0.55 * fuel);
            if !spent {
                ports[0].width = 1.119;
                ports[0].height = 1.307;
            }
            for i in 0..13 {
                let a = i as f32 * TAU / 13.;
                let p = [a.cos() * 0.59, 0.02, a.sin() * 0.59];
                lathe(
                    &mut mesh,
                    p,
                    &[[0.07, 0.], [0.10, 0.04], [0.08, 0.11], [0.035, 0.14]],
                    [0.32, 0.29, 0.25],
                    6,
                );
            }
        }
        FirePreset::Torch | FirePreset::Sconce => {
            let sconce = preset == FirePreset::Sconce;
            let z = if sconce { 0.14 } else { 0. };
            limb(
                &mut mesh,
                [0., 0., z],
                [0., 0.66, z],
                0.022,
                0.036,
                BARK,
                16,
            );
            limb(
                &mut mesh,
                [0., 0., z],
                [0., 0.056, z],
                0.024,
                0.021,
                IRON,
                12,
            );
            for [y, r] in [
                [0.021, 0.023],
                [0.052, 0.024],
                [0.483, 0.034],
                [0.537, 0.036],
                [0.574, 0.036],
            ] {
                ring(&mut mesh, [0., y, z], r, 0.0031, BRASS);
            }
            lathe(
                &mut mesh,
                [0., 0., z],
                &[
                    [0.041, 0.574],
                    [0.045, 0.59],
                    [0.053, 0.652],
                    [0.065, 0.732],
                    [0.038, 0.737],
                    [0., 0.731],
                ],
                tint(COAL, 1.3),
                24,
            );
            for i in 0..8 {
                let a = i as f32 * TAU / 8.;
                let (s, c) = a.sin_cos();
                limb(
                    &mut mesh,
                    [c * 0.036, 0.537, z + s * 0.036],
                    [c * 0.074, 0.732, z + s * 0.074],
                    0.0043,
                    0.003,
                    IRON,
                    6,
                );
            }
            for [r, y] in [
                [0.047, 0.58],
                [0.056, 0.603],
                [0.066, 0.688],
                [0.073, 0.726],
            ] {
                ring(&mut mesh, [0., y, z], r, 0.005, IRON);
            }
            for i in 0..9 {
                let a = i as f32 * TAU / 9.;
                limb(
                    &mut mesh,
                    [a.cos() * 0.045, 0.66, z + a.sin() * 0.045],
                    [
                        a.cos() * 0.053,
                        0.736 + rng.next() as f32 * 0.018,
                        z + a.sin() * 0.053,
                    ],
                    0.002,
                    0.0008,
                    ember_color(glow),
                    4,
                );
            }
            if sconce {
                box_mesh(&mut mesh, [0., 0.32, -0.013], [0.105, 0.38, 0.026], IRON);
                limb(
                    &mut mesh,
                    [0., 0.19, 0.],
                    [0., 0.3, 0.18],
                    0.014,
                    0.014,
                    IRON,
                    8,
                );
                ring(&mut mesh, [0., 0.35, 0.18], 0.041, 0.009, BRASS);
            }
            mount = [0., 0.691, f64::from(z)];
        }
        FirePreset::Brazier => {
            lathe(
                &mut mesh,
                [0.; 3],
                &[
                    [0., 0.163],
                    [0.091, 0.163],
                    [0.176, 0.176],
                    [0.268, 0.21],
                    [0.356, 0.277],
                    [0.431, 0.365],
                    [0.46, 0.427],
                    [0.461, 0.439],
                    [0.447, 0.438],
                    [0.42, 0.372],
                    [0.34, 0.285],
                    [0.258, 0.222],
                    [0.153, 0.191],
                    [0., 0.181],
                ],
                STEEL,
                36,
            );
            ring(&mut mesh, [0., 0.437, 0.], 0.456, 0.0098, IRON);
            ring(&mut mesh, [0., 0.412, 0.], 0.454, 0.004, BRASS);
            for i in 0..3 {
                let a = i as f32 * TAU / 3. + 0.21;
                let [x, z] = [a.cos(), a.sin()];
                limb(
                    &mut mesh,
                    [x * 0.193, 0.188, z * 0.193],
                    [x * 0.321, 0.011, z * 0.321],
                    0.021,
                    0.017,
                    IRON,
                    10,
                );
            }
            logs(&mut mesh, [0., 0.267, 0.], 0.354, 4, seed, fuel, glow);
            mount[1] = 0.29 + 0.072 * (0.45 + 0.55 * fuel);
        }
        FirePreset::Barrel => {
            for i in 0..32 {
                let a = i as f32 * TAU / 32.;
                let b = a + TAU / 32.;
                let at = |a: f32, y: f32| [a.cos() * 0.289, y, a.sin() * 0.289];
                let c = tint([0.37, 0.29, 0.23], 0.75 + 0.38 * rng.next() as f32);
                for (lo, hi) in [(0., 0.07), (0.11, 0.736), (0.78, 0.85)] {
                    mesh.face(&[at(a, lo), at(a, hi), at(b, hi), at(b, lo)], c);
                }
                for y in [0.089, 0.758] {
                    let a0 = a + 0.015;
                    let a1 = b - 0.015;
                    mesh.face(
                        &[
                            at(a0, y - 0.016),
                            at(a0, y + 0.016),
                            at(a1, y + 0.016),
                            at(a1, y - 0.016),
                        ],
                        if i % 2 == 0 {
                            ember_color(glow * 0.3)
                        } else {
                            IRON
                        },
                    );
                }
            }
            for y in [0.014, 0.257, 0.584, 0.844] {
                ring(&mut mesh, [0., y, 0.], 0.289, 0.014, IRON);
                ring(&mut mesh, [0., y + 0.004, 0.], 0.301, 0.0037, BRASS);
            }
            logs(&mut mesh, [0., 0.716, 0.], 0.265, 5, seed, fuel, glow);
            mount[1] = 0.76;
        }
        FirePreset::Stove => {
            for x in [-0.268, 0.268] {
                for z in [-0.179, 0.179] {
                    limb(
                        &mut mesh,
                        [x, 0.13, z],
                        [x * 1.09, 0.018, z * 1.08],
                        0.034,
                        0.024,
                        IRON,
                        8,
                    );
                }
            }
            for (p, size) in [
                ([0., 0.15, 0.], [0.65, 0.07, 0.43]),
                ([0., 0.63, 0.], [0.67, 0.06, 0.44]),
                ([0., 0.39, -0.20], [0.64, 0.46, 0.04]),
                ([-0.305, 0.39, 0.], [0.04, 0.46, 0.43]),
                ([0.305, 0.39, 0.], [0.04, 0.46, 0.43]),
            ] {
                box_mesh(&mut mesh, p, size, IRON);
            }
            for x in [-0.23, -0.08, 0.08, 0.23] {
                limb(
                    &mut mesh,
                    [x, 0.19, 0.22],
                    [x, 0.59, 0.22],
                    0.018,
                    0.018,
                    STEEL,
                    8,
                );
            }
            ring(&mut mesh, [0., 0.68, -0.11], 0.08, 0.016, STEEL);
            limb(
                &mut mesh,
                [0., 0.68, -0.11],
                [0., 1.35, -0.11],
                0.083,
                0.079,
                IRON,
                18,
            );
            logs(&mut mesh, [0., 0.23, 0.], 0.21, 3, seed, fuel, glow);
            mount[1] = 0.319;
        }
        FirePreset::Gas | FirePreset::Balloon => {
            box_mesh(
                &mut mesh,
                [0., 0.04, 0.],
                [
                    if preset == FirePreset::Gas {
                        0.48
                    } else {
                        0.70
                    },
                    0.08,
                    0.37,
                ],
                IRON,
            );
            let n = if preset == FirePreset::Gas { 1 } else { 2 };
            for j in 0..n {
                let x = (j as f32 - (n - 1) as f32 * 0.5) * 0.462;
                let r = if n == 1 { 0.042 } else { 0.11 };
                lathe(
                    &mut mesh,
                    [x, 0.08, 0.],
                    &[
                        [0., 0.],
                        [r * 1.3, 0.],
                        [r * 1.36, 0.035],
                        [r, 0.052],
                        [0., 0.052],
                    ],
                    STEEL,
                    28,
                );
                ring(&mut mesh, [x, 0.136, 0.], r, 0.009, BRASS);
                for i in 0..4 {
                    let a = i as f32 * TAU / 4.;
                    limb(
                        &mut mesh,
                        [x + a.cos() * r * 1.7, 0.10, a.sin() * r * 1.7],
                        [x + a.cos() * r * 0.43, 0.13, a.sin() * r * 0.43],
                        0.007,
                        0.006,
                        IRON,
                        6,
                    );
                }
            }
            mount[1] = if n == 1 { 0.138 } else { 0.491 };
            if n == 2 {
                ports = vec![
                    FirePort {
                        position: [-0.231, 0., 0.],
                        width: 1.09,
                        tilt: [0.075, 0.],
                        ..FirePort::new(preset)
                    },
                    FirePort {
                        position: [0.231, 0., 0.],
                        width: 1.09,
                        tilt: [-0.075, 0.],
                        ..FirePort::new(preset)
                    },
                ];
            }
        }
        FirePreset::Candle => {
            lathe(
                &mut mesh,
                [0.; 3],
                &[
                    [0., 0.],
                    [0.054, 0.],
                    [0.056, 0.003],
                    [0.051, 0.008],
                    [0.031, 0.011],
                    [0.024, 0.016],
                    [0.021, 0.024],
                    [0.014, 0.033],
                    [0.019, 0.037],
                    [0.053, 0.046],
                    [0.059, 0.052],
                    [0.053, 0.049],
                    [0.032, 0.044],
                    [0., 0.044],
                ],
                BRASS,
                28,
            );
            let h = 0.012 + 0.077 * fuel as f32;
            lathe(
                &mut mesh,
                [0., 0.044, 0.],
                &[
                    [0., 0.],
                    [0.025, 0.],
                    [0.026, 0.002],
                    [0.026, h - 0.002],
                    [0.024, h + 0.002],
                    [0.018, h - 0.002],
                    [0.009, h - 0.003],
                    [0., h - 0.002],
                ],
                [0.80, 0.65, 0.45],
                32,
            );
            let y = 0.044 + h;
            limb(
                &mut mesh,
                [0., y - 0.002, 0.],
                [-0.00065, y + 0.006, 0.],
                0.0009,
                0.0006,
                ember_color(glow),
                6,
            );
            for i in 0..5 {
                let a = i as f32 * 2.399;
                let s = a.sin();
                let c = a.cos();
                limb(
                    &mut mesh,
                    [c * 0.026, y - 0.001, s * 0.026],
                    [c * 0.026, y - 0.014 * (1. + i as f32 * 0.2), s * 0.026],
                    0.0017,
                    0.0007,
                    [0.84, 0.72, 0.54],
                    6,
                );
            }
            mount = [-0.00065, f64::from(y + 0.006), 0.];
        }
        FirePreset::Match => {
            let len = 0.006 + 0.036 * fuel as f32;
            let p = [-0.024, 0.002, 0.];
            let tip = add(p, [len * 0.796, len * 0.605, 0.]);
            limb(&mut mesh, p, tip, 0.00117, 0.00117, [0.86, 0.63, 0.36], 4);
            let burned = add(tip, [0.012 * (1. - fuel) as f32, 0.003, 0.]);
            limb(&mut mesh, tip, burned, 0.0011, 0.0007, COAL, 5);
            lathe(
                &mut mesh,
                burned,
                &[
                    [0., -0.0038],
                    [0.00197, -0.0015],
                    [0.0019, 0.002],
                    [0., 0.0038],
                ],
                ember_color(glow),
                12,
            );
            mount = burned.map(f64::from);
        }
        FirePreset::Lighter => {
            box_mesh(&mut mesh, [0., 0.022, 0.], [0.032, 0.044, 0.013], BRASS);
            box_mesh(&mut mesh, [0., 0.047, 0.], [0.032, 0.010, 0.014], STEEL);
            for x in [-0.012, 0.012] {
                box_mesh(&mut mesh, [x, 0.052, 0.], [0.004, 0.014, 0.013], IRON);
            }
            limb(
                &mut mesh,
                [0.01, 0.051, -0.006],
                [0.01, 0.051, 0.006],
                0.005,
                0.005,
                STEEL,
                16,
            );
            mount = [-0.004, 0.049, 0.];
        }
        FirePreset::Lamp => {
            lathe(
                &mut mesh,
                [0.; 3],
                &[
                    [0., 0.],
                    [0.051, 0.],
                    [0.057, 0.012],
                    [0.047, 0.053],
                    [0.031, 0.077],
                    [0.021, 0.093],
                    [0.023, 0.104],
                    [0., 0.104],
                ],
                BRASS,
                32,
            );
            ring(&mut mesh, [0., 0.023, 0.], 0.052, 0.003, STEEL);
            ring(&mut mesh, [0., 0.091, 0.], 0.031, 0.004, BRASS);
            for i in 0..4 {
                let a = i as f32 * TAU / 4.;
                limb(
                    &mut mesh,
                    [a.cos() * 0.041, 0.094, a.sin() * 0.041],
                    [a.cos() * 0.032, 0.201, a.sin() * 0.032],
                    0.0028,
                    0.0028,
                    BRASS,
                    6,
                );
            }
            ring(&mut mesh, [0., 0.201, 0.], 0.032, 0.003, BRASS);
            limb(
                &mut mesh,
                [0., 0.10, 0.],
                [0., 0.1112, 0.],
                0.004,
                0.002,
                COAL,
                9,
            );
            mount[1] = 0.1112;
        }
        FirePreset::Spark => {
            box_mesh(&mut mesh, [0., 0.005, 0.], [0.071, 0.01, 0.035], IRON);
            for sign in [-1., 1.] {
                limb(
                    &mut mesh,
                    [sign * 0.024, 0.009, 0.],
                    [sign * 0.0045, 0.01939, 0.],
                    0.003,
                    0.0009,
                    STEEL,
                    10,
                );
            }
            mount[1] = 0.01939;
        }
        FirePreset::Wall => {
            for row in 0..3 {
                for j in 0..16 {
                    box_mesh(
                        &mut mesh,
                        [
                            (j as f32 - 7.5) * 0.43 + row as f32 * 0.19,
                            0.055 + row as f32 * 0.09,
                            0.,
                        ],
                        [0.421, 0.085, 0.38],
                        tint(BRICK, 0.77 + 0.36 * rng.next() as f32),
                    );
                }
            }
            for j in 0..9 {
                logs(
                    &mut mesh,
                    [(j as f32 - 4.) * 0.79, 0.203, 0.],
                    0.31,
                    2,
                    seed ^ j as u32,
                    fuel,
                    glow,
                );
            }
            mount[1] = 0.203;
        }
        FirePreset::Magic => {
            lathe(
                &mut mesh,
                [0.; 3],
                &[
                    [0., 0.],
                    [0.43, 0.],
                    [0.46, 0.035],
                    [0.39, 0.12],
                    [0.31, 0.16],
                    [0.32, 0.18],
                    [0., 0.18],
                ],
                IRON,
                20,
            );
            ring(&mut mesh, [0., 0.17, 0.], 0.33, 0.018, [0.19, 0.65, 0.86]);
            for i in 0..8 {
                let a = i as f32 * TAU / 8.;
                let p = [a.cos() * 0.41, 0.12, a.sin() * 0.41];
                lathe(
                    &mut mesh,
                    p,
                    &[[0.025, 0.], [0.05, 0.07], [0.042, 0.19], [0., 0.26]],
                    [0.26, 0.67, 0.83],
                    5,
                );
            }
            mount[1] = 0.18;
        }
        FirePreset::Dragon => {
            let scales = [0.27, 0.48, 0.23];
            limb(
                &mut mesh,
                [0.42, -0.12, 0.],
                [0.0, 0.20, 0.],
                0.29,
                0.26,
                scales,
                10,
            );
            limb(
                &mut mesh,
                [0., 0.20, 0.],
                [-0.48, -0.065, 0.],
                0.23,
                0.15,
                scales,
                10,
            );
            limb(
                &mut mesh,
                [0., -0.02, 0.],
                [-0.48, -0.23, 0.],
                0.17,
                0.11,
                tint(scales, 0.8),
                9,
            );
            for sign in [-1., 1.] {
                limb(
                    &mut mesh,
                    [0.08, 0.22, sign * 0.14],
                    [0.29, 0.61, sign * 0.32],
                    0.081,
                    0.009,
                    BRASS,
                    7,
                );
                box_mesh(
                    &mut mesh,
                    [-0.11, 0.132, sign * 0.203],
                    [0.093, 0.051, 0.025],
                    ember_color(1.),
                );
                for i in 0..6 {
                    let x = -0.48 + i as f32 * 0.07;
                    limb(
                        &mut mesh,
                        [x, -0.084, sign * 0.11],
                        [x, -0.16, sign * 0.11],
                        0.015,
                        0.001,
                        [0.91, 0.81, 0.58],
                        5,
                    );
                }
            }
            for i in 0..5 {
                limb(
                    &mut mesh,
                    [0.04 + i as f32 * 0.075, 0.32 - i as f32 * 0.045, 0.],
                    [0.19 + i as f32 * 0.075, 0.48 - i as f32 * 0.045, 0.],
                    0.055,
                    0.002,
                    BRASS,
                    5,
                );
            }
            mount = [-0.544, -0.148, 0.];
        }
        _ => unreachable!(),
    }
    Ok(FixtureMesh {
        geometry: mesh,
        mount,
        ports,
    })
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FixtureState {
    pub time: f64,
    pub power: f64,
    pub glow: f64,
    pub fuel: f64,
    pub lit: bool,
    pub thermal: Option<ThermalState>,
}
pub struct Fixture {
    pub fire: FireSource,
    pub state: FixtureState,
    pub body: Option<ThermalBody>,
    pub burn_rate: f64,
    pub repeat: bool,
    extinguished: f64,
    desired_power: f64,
}
impl Fixture {
    pub fn new(
        preset: FirePreset,
        seed: u32,
        burn_rate: f64,
        repeat: bool,
    ) -> Result<Self, &'static str> {
        if !(0. ..=40.).contains(&burn_rate) {
            return Err("invalid fixture burn rate");
        }
        let geometry = fixture_mesh(preset, seed, 1., 1.)?;
        let mut fire = FireSource::with_options(
            preset,
            seed,
            FireOptions {
                capacity: geometry.ports.len().max(default_ports(preset, seed).len()),
                repeat,
                ..FireOptions::default()
            },
        )?;
        fire.set_ports(geometry.ports)?;
        let material = if preset == FirePreset::Candle {
            Some(ThermalMaterial::Wax)
        } else if matches!(
            preset,
            FirePreset::Campfire
                | FirePreset::Embers
                | FirePreset::Brazier
                | FirePreset::Stove
                | FirePreset::Barrel
                | FirePreset::Match
        ) {
            Some(ThermalMaterial::Wood)
        } else {
            None
        };
        let body = material.map(|m| {
            ThermalBody::with_initial(
                m,
                seed,
                ThermalInitial {
                    heat: 0.91,
                    char: if m == ThermalMaterial::Wood { 0.38 } else { 0. },
                    ..ThermalInitial::default()
                },
            )
            .unwrap()
        });
        let state = FixtureState {
            time: 0.,
            power: 1.,
            glow: 1.,
            fuel: 1.,
            lit: true,
            thermal: body.as_ref().map(|b| b.state),
        };
        Ok(Self {
            fire,
            state,
            body,
            burn_rate,
            repeat,
            extinguished: f64::NEG_INFINITY,
            desired_power: 1.,
        })
    }
    pub fn geometry(&self) -> FixtureMesh {
        fixture_mesh(
            self.fire.preset,
            self.fire.seed,
            self.state.fuel,
            self.state.glow,
        )
        .expect("validated fixture")
    }
    pub fn set_intensity(&mut self, intensity: f64) {
        if (0. ..=2.).contains(&intensity) {
            self.desired_power = intensity;
        }
    }
    pub fn reset(&mut self) {
        if let Some(body) = &mut self.body {
            body.reset();
        }
        self.fire.reset();
        self.state.time = 0.;
        self.state.fuel = 1.;
        self.extinguished = f64::NEG_INFINITY;
    }
    pub fn ignite(&mut self) {
        if let Some(body) = &mut self.body {
            if body.state.fuel < 0.03 {
                body.reset();
            }
        }
        self.fire.ignite(self.state.time);
        self.state.lit = true;
    }
    pub fn extinguish(&mut self) {
        self.extinguished = self.state.time;
        self.fire.extinguish(self.state.time);
        self.state.lit = false;
    }
    pub fn update(&mut self, time: f64) -> Result<&FixtureState, &'static str> {
        if !time.is_finite() || time < 0. {
            return Err("invalid fixture time");
        }
        if time < self.state.time {
            self.reset();
        }
        let old = self.state.time;
        let elapsed = time - old;
        let wick = matches!(self.fire.preset, FirePreset::Candle | FirePreset::Match);
        if self.repeat
            && self.fire.preset == FirePreset::Spark
            && self.fire.state.lit
            && (time / 1.82).floor() != (old / 1.82).floor()
        {
            self.fire.burst((time / 1.82).floor() * 1.82, 1.);
        }
        if let Some(body) = &mut self.body {
            if self.burn_rate > 0. && elapsed > 0. {
                let dt = elapsed * self.burn_rate;
                let hot = ThermalControls {
                    power: self.desired_power.clamp(0., 1.),
                    ..ThermalControls::default()
                };
                let cold = ThermalControls {
                    power: 0.,
                    cooling: 0.78,
                    oxygen: 0.,
                };
                if !self.fire.state.lit {
                    body.step(dt, cold)?;
                } else {
                    let before = body.state;
                    if body.step(dt, hot)?.fuel <= 0.018 {
                        let mut lo = 0.;
                        let mut hi = dt;
                        for _ in 0..30 {
                            if hi - lo <= 0.0001 {
                                break;
                            }
                            let mid = (lo + hi) * 0.5;
                            body.state = before;
                            if body.step(mid, hot)?.fuel > 0.018 {
                                lo = mid;
                            } else {
                                hi = mid;
                            }
                        }
                        body.state = before;
                        body.step(hi, hot)?;
                        self.extinguished = old + hi / self.burn_rate;
                        self.fire.extinguish(self.extinguished);
                        body.step(dt - hi, cold)?;
                    }
                }
            }
        }
        let fuel = self.body.as_ref().map_or(1., |b| b.state.fuel);
        let feed = if wick {
            smooth(0.018, 0.316, fuel).powf(0.316)
        } else {
            smooth(0.018, 0.58, fuel)
        };
        let mut controls = self.fire.controls;
        controls.intensity = self.desired_power * feed;
        self.fire.set(controls)?;
        let fire = *self.fire.update(time)?;
        let wood = self
            .body
            .as_ref()
            .is_some_and(|b| b.state.material == ThermalMaterial::Wood);
        let residual = if fire.lit {
            0.
        } else {
            (-(time - self.extinguished)
                * if wick {
                    1.86
                } else if wood {
                    0.67
                } else {
                    2.4
                })
            .exp()
        };
        let retained = if wood {
            0.82 * smooth(0.001, 0.14, fuel)
        } else if self.body.is_some() {
            feed
        } else {
            0.
        };
        let embers = if wood && !wick && fire.lit {
            smooth(0.002, 0.124, fuel) * 0.76
        } else {
            0.
        };
        self.state = FixtureState {
            time,
            power: fire.power,
            glow: fire
                .power
                .max(self.desired_power * embers.max(residual * retained)),
            fuel,
            lit: fire.lit,
            thermal: self.body.as_ref().map(|b| b.state),
        };
        Ok(&self.state)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThrusterPreset {
    Afterburner,
    Methalox,
    Vacuum,
    Hall,
}
impl ThrusterPreset {
    pub const ALL: [Self; 4] = [Self::Afterburner, Self::Methalox, Self::Vacuum, Self::Hall];
    pub fn id(self) -> &'static str {
        self.fire_preset().id()
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }
    pub fn fire_preset(self) -> FirePreset {
        match self {
            Self::Afterburner => FirePreset::Afterburner,
            Self::Methalox => FirePreset::Methalox,
            Self::Vacuum => FirePreset::Vacuum,
            Self::Hall => FirePreset::Hall,
        }
    }
    pub fn dimensions(self) -> [f32; 3] {
        match self {
            Self::Afterburner => [0.514, 2.27, 0.161],
            Self::Methalox => [0.411, 2.26, 0.139],
            Self::Vacuum => [0.787, 3.37, 0.176],
            Self::Hall => [0.239, 0.55, 0.08],
        }
    }
}
pub fn thruster_names() -> impl Iterator<Item = &'static str> {
    ThrusterPreset::ALL.into_iter().map(ThrusterPreset::id)
}
#[allow(clippy::approx_constant)] // Source nozzle radius 0.318 m.
pub fn thruster_mesh(preset: ThrusterPreset, glow: f64) -> Geometry {
    let mut mesh = Geometry::default();
    let [r, length, throat] = preset.dimensions();
    let hot = ember_color(glow.clamp(0., 1.));
    match preset {
        ThrusterPreset::Afterburner => {
            lathe(
                &mut mesh,
                [0.; 3],
                &[
                    [0., -2.27],
                    [0.626, -2.27],
                    [0.697, -2.18],
                    [0.728, -1.84],
                    [0.704, -1.15],
                    [0.699, -0.77],
                    [0.636, -0.67],
                    [0.59, -0.66],
                ],
                STEEL,
                32,
            );
            for [y, rad, w] in [
                [-2.22, 0.74, 0.018],
                [-2.13, 0.748, 0.012],
                [-1.85, 0.735, 0.012],
                [-1.31, 0.721, 0.021],
                [-1.23, 0.721, 0.021],
                [-0.85, 0.706, 0.031],
                [-0.69, 0.67, 0.053],
            ] {
                ring(&mut mesh, [0., y, 0.], rad, w, IRON);
            }
            lathe(
                &mut mesh,
                [0.; 3],
                &[
                    [0.54, -0.65],
                    [0.59, -0.64],
                    [0.51, -0.01],
                    [0.49, -0.01],
                    [0.52, -0.63],
                ],
                IRON,
                36,
            );
            for i in 0..18 {
                let a = i as f32 * TAU / 18.;
                let (s, c) = a.sin_cos();
                let b = a + TAU / 18. * 0.82;
                let at = |a: f32, r: f32, y: f32| [a.cos() * r, y, a.sin() * r];
                mesh.face(
                    &[
                        at(a, 0.692, -0.725),
                        at(b, 0.692, -0.725),
                        at(b, 0.553, 0.014),
                        at(a, 0.553, 0.014),
                    ],
                    tint(STEEL, 0.8 + 0.12 * (i % 3) as f32),
                );
                limb(
                    &mut mesh,
                    [c * 0.73, -0.84, s * 0.73],
                    [c * 0.642, -0.478, s * 0.642],
                    0.027,
                    0.023,
                    IRON,
                    7,
                );
                if i % 2 == 0 {
                    limb(
                        &mut mesh,
                        [c * 0.737, -2., s * 0.737],
                        [c * 0.731, -1.36, s * 0.731],
                        0.013,
                        0.014,
                        BRASS,
                        7,
                    );
                }
            }
            lathe(
                &mut mesh,
                [0.; 3],
                &[[0., -0.594], [0.52, -0.594], [0.52, -0.58], [0., -0.58]],
                hot,
                28,
            );
        }
        ThrusterPreset::Methalox | ThrusterPreset::Vacuum => {
            let h = if preset == ThrusterPreset::Vacuum {
                2.16
            } else {
                1.04
            };
            let bell = |t: f32| throat + (r - throat) * (0.08 * t + 0.92 * t.powf(0.721));
            let mut profile = (0..=24)
                .map(|i| {
                    let t = i as f32 / 24.;
                    [bell(t), -h * (1. - t)]
                })
                .collect::<Vec<_>>();
            profile.push([r + 0.025, 0.]);
            profile.extend((0..=24).rev().map(|i| {
                let t = i as f32 / 24.;
                [bell(t) + 0.025, -h * (1. - t)]
            }));
            lathe(&mut mesh, [0.; 3], &profile, [0.43, 0.40, 0.50], 36);
            for i in 0..if preset == ThrusterPreset::Vacuum {
                21
            } else {
                8
            } {
                let count = if preset == ThrusterPreset::Vacuum {
                    21.
                } else {
                    8.
                };
                let t = (i as f32 + 0.41) / count;
                ring(
                    &mut mesh,
                    [0., -h * (1. - t), 0.],
                    bell(t) + 0.028,
                    if i % 4 == 0 { 0.009 } else { 0.005 },
                    if i % 4 == 0 { STEEL } else { IRON },
                );
            }
            ring(&mut mesh, [0., -0.016, 0.], r + 0.017, 0.019, BRASS);
            lathe(
                &mut mesh,
                [0.; 3],
                &[
                    [0., -length],
                    [0.29, -length],
                    [0.324, -length + 0.078],
                    [0.318, -h - 0.66],
                    [0.249, -h - 0.59],
                    [0.234, -h - 0.259],
                    [throat + 0.027, -h - 0.093],
                    [throat + 0.025, -h + 0.02],
                ],
                STEEL,
                28,
            );
            for i in 0..12 {
                let a = i as f32 * TAU / 12.;
                let (s, c) = a.sin_cos();
                let mut p = [c * (bell(0.) + 0.032), -h, s * (bell(0.) + 0.032)];
                for j in 1..=7 {
                    let t = j as f32 / 7.;
                    let a = a + 0.13 * t;
                    let q = [
                        a.cos() * (bell(t) + 0.033),
                        -h * (1. - t),
                        a.sin() * (bell(t) + 0.033),
                    ];
                    limb(
                        &mut mesh,
                        p,
                        q,
                        0.009,
                        0.009,
                        if i % 2 == 0 { BRASS } else { STEEL },
                        5,
                    );
                    p = q;
                }
            }
            lathe(
                &mut mesh,
                [0.; 3],
                &[
                    [0., -h + 0.008],
                    [throat, -h + 0.008],
                    [throat, -h + 0.018],
                    [0., -h + 0.018],
                ],
                hot,
                24,
            );
        }
        ThrusterPreset::Hall => {
            lathe(
                &mut mesh,
                [0.; 3],
                &[
                    [0., -0.55],
                    [0.307, -0.55],
                    [0.328, -0.31],
                    [0.349, -0.21],
                    [0.341, -0.03],
                    [0.239, 0.],
                    [0.08, 0.],
                    [0.085, -0.09],
                    [0., -0.10],
                ],
                STEEL,
                32,
            );
            for [r, y, w] in [
                [0.33, -0.504, 0.014],
                [0.353, -0.355, 0.015],
                [0.352, -0.29, 0.009],
                [0.343, -0.193, 0.016],
                [0.356, -0.078, 0.017],
            ] {
                ring(&mut mesh, [0., y, 0.], r, w, IRON);
            }
            for i in 0..24 {
                let a = i as f32 * TAU / 24.;
                box_mesh(
                    &mut mesh,
                    [a.cos() * 0.347, -0.228, a.sin() * 0.347],
                    [0.034, 0.228, 0.012],
                    if i % 3 == 0 { BRASS } else { STEEL },
                );
            }
            for r in [0.083, 0.135, 0.20, 0.238] {
                ring(
                    &mut mesh,
                    [0., 0.003, 0.],
                    r,
                    0.007,
                    tint([0.18, 0.46, 0.9], glow as f32),
                );
            }
        }
    }
    mesh
}
pub struct Thruster {
    pub preset: ThrusterPreset,
    pub fire: FireSource,
    pub throttle: f64,
    pub gimbal: [f64; 2],
    pub hot: f64,
    pub liner: f64,
    pub hardware: bool,
}
impl Thruster {
    pub fn new(preset: ThrusterPreset, seed: u32) -> Self {
        Self {
            preset,
            fire: FireSource::new(preset.fire_preset(), seed),
            throttle: 1.,
            gimbal: [0.; 2],
            hot: 0.,
            liner: 0.,
            hardware: true,
        }
    }
    pub fn set(
        &mut self,
        throttle: f64,
        gimbal: [f64; 2],
        pressure: f64,
    ) -> Result<(), &'static str> {
        if !(0. ..=1.35).contains(&throttle) || gimbal.iter().any(|v| !v.is_finite()) {
            return Err("invalid thruster control");
        }
        let mut c = self.fire.controls;
        c.intensity = throttle;
        c.pressure = pressure;
        self.fire.set(c)?;
        self.throttle = throttle;
        self.gimbal = gimbal.map(|a| a.clamp(-0.39, 0.39));
        Ok(())
    }
    pub fn geometry(&self) -> Geometry {
        if self.hardware {
            thruster_mesh(self.preset, self.hot)
        } else {
            Geometry::default()
        }
    }
    pub fn update(&mut self, t: f64) -> Result<&FireState, &'static str> {
        let f = self.fire.update(t)?;
        let glow = f.power * f.radiance;
        self.hot = glow
            * match self.preset {
                ThrusterPreset::Hall => 1.24,
                ThrusterPreset::Afterburner => 0.979,
                _ => 1.62,
            };
        self.liner =
            glow * match self.preset {
                ThrusterPreset::Vacuum => 1.23,
                ThrusterPreset::Afterburner => 0.245,
                _ => 1.56,
            } + f.liner_heat * 0.31;
        let r = f64::from(self.preset.dimensions()[0]);
        // The emitted energy and nozzle scale are preserved for host lighting.
        self.fire.state.light = glow
            * r
            * r
            * if self.preset == ThrusterPreset::Hall {
                1.1
            } else {
                9.25
            };
        self.fire.state.light_position = [0., 0.87 * r, 0.];
        self.fire.state.light_distance = r * 8.6;
        Ok(&self.fire.state)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetalworkPreset {
    Forge,
    Forging,
    Temper,
    Weld,
    Melt,
    Cast,
}
impl MetalworkPreset {
    pub const ALL: [Self; 6] = [
        Self::Forge,
        Self::Forging,
        Self::Temper,
        Self::Weld,
        Self::Melt,
        Self::Cast,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::Forge => "forge",
            Self::Forging => "forging",
            Self::Temper => "temper",
            Self::Weld => "weld",
            Self::Melt => "melt",
            Self::Cast => "cast",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }
}
pub fn metalwork_names() -> impl Iterator<Item = &'static str> {
    MetalworkPreset::ALL.into_iter().map(MetalworkPreset::id)
}
pub const STRIKES: [[f64; 3]; 8] = [
    [0.557, 0.97, 0.019],
    [1.742, 0.81, 0.053],
    [2.539, 0.49, 0.078],
    [3.926, 1., 0.038],
    [5.493, 0.92, 0.013],
    [6.563, 0.74, 0.056],
    [7.23, 0.42, 0.072],
    [8.574, 0.899, 0.058],
];
pub const STRIKE_PERIOD: f64 = 9.68;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HammerBeat {
    pub time: f64,
    pub hits: i64,
    pub strength: f64,
    pub height: f64,
    pub lean: f64,
    pub x: f64,
    pub contact: f64,
}
pub fn hammer_beat(t: f64) -> HammerBeat {
    let cycle = (t / STRIKE_PERIOD).floor();
    let local = t - cycle * STRIKE_PERIOD;
    let next = STRIKES
        .iter()
        .position(|s| local + 1e-10 < s[0])
        .unwrap_or(STRIKES.len());
    let n = STRIKES.len();
    let [stamp, weight, x] = STRIKES[(next + n - 1) % n];
    let [due, force, target] = STRIKES[next % n];
    let previous = stamp + if next > 0 { cycle } else { cycle - 1. } * STRIKE_PERIOD;
    let following = due + if next == n { cycle + 1. } else { cycle } * STRIKE_PERIOD;
    let since = (t - previous).max(0.);
    let period = following - previous;
    let descent = 0.129 + force * 0.168;
    let lift = smooth(0.058, period - descent - 0.021, since);
    let fall = (1. - (following - t) / descent).clamp(0., 1.);
    let height = (0.081 + 0.346 * force) * lift * (1. - fall * fall);
    let recoil = (0.025 + 0.037 * weight) * (1. - (-since * 21.56).exp());
    let kick = recoil * (-since * 2.39).exp() * (1. - lift);
    HammerBeat {
        time: previous,
        hits: cycle as i64 * n as i64 + next as i64,
        strength: weight,
        height: height + kick,
        lean: 0.973 * height + 0.648 * kick,
        x: x + (target - x) * lift,
        contact: x,
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MetalworkState {
    pub time: f64,
    pub elapsed: f64,
    pub lit: bool,
    pub power: f64,
    pub heat: f64,
    pub cooling: f64,
    pub liquid: f64,
    pub temper: f64,
    pub progress: f64,
    pub strength: f64,
    pub contact_x: f64,
    pub arc: f64,
    pub flow: f64,
    pub radiance: f64,
}
pub struct Metalwork {
    pub preset: MetalworkPreset,
    pub state: MetalworkState,
    pub fire: Option<FireSource>,
    pub strip: Option<ThermalStrip>,
    pub body: Option<ThermalBody>,
    pub intensity: f64,
    pub cooling: f64,
    pub temper: Vec<f32>,
    last_hit: i64,
    seed: u32,
}
impl Metalwork {
    pub fn new(preset: MetalworkPreset, seed: u32) -> Self {
        let strip = match preset {
            MetalworkPreset::Forge => Some((72, 0.34)),
            MetalworkPreset::Forging => Some((72, 1.55)),
            MetalworkPreset::Temper => Some((112, 0.94)),
            MetalworkPreset::Weld => Some((96, 0.34)),
            _ => None,
        }
        .map(|(n, k)| ThermalStrip::new(ThermalMaterial::Steel, n, 0., k).unwrap());
        let body = matches!(preset, MetalworkPreset::Melt | MetalworkPreset::Cast).then(|| {
            ThermalBody::with_initial(
                ThermalMaterial::Copper,
                seed,
                ThermalInitial {
                    heat: if preset == MetalworkPreset::Cast {
                        0.929
                    } else {
                        0.29
                    },
                    ..ThermalInitial::default()
                },
            )
            .unwrap()
        });
        let source = match preset {
            MetalworkPreset::Forge | MetalworkPreset::Melt => Some(FirePreset::Forge),
            MetalworkPreset::Forging => Some(FirePreset::Spark),
            MetalworkPreset::Weld => Some(FirePreset::Weld),
            MetalworkPreset::Cast => Some(FirePreset::Embers),
            MetalworkPreset::Temper => None,
        };
        let mut fire = source.map(|p| {
            FireSource::with_options(
                p,
                seed,
                FireOptions {
                    cold_start: preset == MetalworkPreset::Weld,
                    initial_burst: false,
                    spark_pattern: if preset == MetalworkPreset::Forging {
                        SparkPattern::Scale
                    } else {
                        SparkPattern::Flare
                    },
                    ..FireOptions::default()
                },
            )
            .unwrap()
        });
        if let Some(f) = &mut fire {
            let mut p = FirePort::new(f.preset);
            p.position = match preset {
                MetalworkPreset::Forge => [0.054, 0.709, 0.],
                MetalworkPreset::Forging => [0.025, 0.97, 0.],
                MetalworkPreset::Weld => [-0.197, 0.835, 0.],
                _ => [0., 0.91, 0.],
            };
            if preset == MetalworkPreset::Forging {
                p.height = 0.39;
            }
            if preset == MetalworkPreset::Cast {
                p.height = 0.15;
                p.width = 0.15;
            }
            let _ = f.set_ports(vec![p]);
        }
        let n = strip.as_ref().map_or(0, |s| s.heat.len());
        let mut effect = Self {
            preset,
            state: MetalworkState {
                lit: true,
                ..MetalworkState::default()
            },
            fire,
            strip,
            body,
            intensity: 1.,
            cooling: 0.,
            temper: vec![0.; n],
            last_hit: -1,
            seed,
        };
        effect.reset();
        effect
    }
    pub fn reset(&mut self) {
        self.state = MetalworkState {
            lit: true,
            ..MetalworkState::default()
        };
        self.last_hit = -1;
        self.temper.fill(0.);
        if let Some(s) = &mut self.strip {
            s.reset();
            if self.preset == MetalworkPreset::Forge {
                let n = s.heat.len();
                for (i, h) in s.heat.iter_mut().enumerate() {
                    *h = (0.12 + 0.782 * smooth(0.28, 0.92, i as f64 / n as f64)) as f32;
                }
            }
            if self.preset == MetalworkPreset::Forging {
                s.heat.fill(0.51);
            }
        }
        if let Some(b) = &mut self.body {
            b.reset();
        }
        if let Some(f) = &mut self.fire {
            f.reset();
        }
    }
    pub fn ignite(&mut self) {
        self.state.lit = true;
        if let Some(f) = &mut self.fire {
            f.ignite(self.state.time);
        }
    }
    pub fn extinguish(&mut self) {
        self.state.lit = false;
        if let Some(f) = &mut self.fire {
            f.extinguish(self.state.time);
        }
    }
    pub fn update(&mut self, time: f64) -> Result<&MetalworkState, &'static str> {
        if !time.is_finite() || time < 0. {
            return Err("invalid metalwork time");
        }
        if time < self.state.time {
            self.reset();
        }
        let dt = time - self.state.time;
        let power = if self.state.lit {
            self.intensity.clamp(0., 1.)
        } else {
            0.
        };
        let chill = if self.state.lit {
            self.cooling.clamp(0., 1.)
        } else {
            1.
        };
        self.state.power = power;
        self.state.cooling = chill;
        let pieces = (dt * 30.).ceil().min(3600.) as usize;
        for k in 0..pieces {
            let step = dt / pieces as f64;
            let clock = self.state.elapsed
                + if power > 0. {
                    (k + 1) as f64 * step
                } else {
                    0.
                };
            if let Some(strip) = &mut self.strip {
                let n = strip.heat.len();
                let mut source = vec![0.; n];
                let mut cooling = chill;
                for (i, p) in source.iter_mut().enumerate() {
                    let u = i as f64 / (n - 1) as f64;
                    *p = match self.preset {
                        MetalworkPreset::Forge => (power * smooth(0.24, 0.81, u)) as f32,
                        MetalworkPreset::Forging => (0.41 * power * smooth(0.2, 0.62, u)) as f32,
                        MetalworkPreset::Temper => {
                            (power * smooth(0.035, 0.98, u) * (1. - smooth(5.5, 6.4, clock)) * 0.82)
                                as f32
                        }
                        _ => 0.,
                    };
                }
                if self.preset == MetalworkPreset::Forging {
                    cooling = 0.041 + chill * 0.95;
                }
                if self.preset == MetalworkPreset::Temper {
                    cooling = (chill + smooth(6.11, 7.23, clock) * 0.79).clamp(0., 1.);
                }
                if self.preset == MetalworkPreset::Weld {
                    cooling = (0.65 + chill).clamp(0., 1.);
                }
                strip.step(
                    step,
                    StripControl::Cells(&source),
                    StripControl::Scalar(cooling),
                )?;
                if self.preset == MetalworkPreset::Weld {
                    let u = clock.rem_euclid(5.8);
                    let f = (u / 4.55).clamp(0., 1.);
                    let count = (f * (n - 1) as f64).floor() as usize;
                    for i in 0..=count {
                        let strength = 1. - smooth(0., 0.057, (i as f64 / n as f64 - f).abs());
                        strip.heat[i] = strip.heat[i]
                            .max((strength * power * (1. - smooth(4.5, 4.7, u))) as f32);
                        self.temper[i] = self.temper[i].max(0.69 * strip.heat[i]);
                    }
                } else if self.preset == MetalworkPreset::Temper {
                    for (t, h) in self.temper.iter_mut().zip(&strip.heat) {
                        *t = t.max((smooth(0.113, 0.604, f64::from(*h)) * 0.928) as f32);
                    }
                }
            }
            if let Some(body) = &mut self.body {
                let cast = self.preset == MetalworkPreset::Cast;
                body.step(
                    step,
                    ThermalControls {
                        power: power
                            * if cast {
                                1. - smooth(4.4, 5.3, clock)
                            } else {
                                1.
                            },
                        cooling: (chill
                            + if cast {
                                smooth(5., 6., clock) * 0.63
                            } else {
                                0.
                            })
                        .clamp(0., 1.),
                        oxygen: 1.,
                    },
                )?;
            }
        }
        if power > 0. {
            self.state.elapsed += dt;
        }
        let t = self.state.elapsed;
        if let Some(strip) = &self.strip {
            self.state.heat = f64::from(*strip.heat.last().unwrap());
            self.state.temper = f64::from(*self.temper.last().unwrap());
        }
        match self.preset {
            MetalworkPreset::Forging => {
                let beat = hammer_beat(t);
                let squash = 0.28 * (1. - (-beat.hits.max(0) as f64 * 0.42).exp());
                self.state.strength = beat.strength;
                self.state.contact_x = beat.contact;
                self.state.progress = squash / 0.28;
                if self.state.lit && beat.hits != self.last_hit {
                    self.last_hit = beat.hits;
                    if beat.hits > 0 {
                        if let Some(f) = &mut self.fire {
                            f.burst((time - (t - beat.time)).max(0.), beat.strength);
                        }
                    }
                }
                if let Some(strip) = &self.strip {
                    let i = (strip.heat.len() as f64 * 0.72) as usize;
                    self.state.heat = f64::from(strip.heat[i])
                        + 0.163 * beat.strength * (-(t - beat.time).max(0.) * 9.2).exp() * power;
                }
            }
            MetalworkPreset::Temper => self.state.progress = (t / 9.).clamp(0., 1.),
            MetalworkPreset::Weld => {
                let u = t.rem_euclid(5.8);
                let f = (u / 4.55).clamp(0., 1.);
                self.state.progress = f;
                self.state.contact_x = -0.198 + 0.396 * f;
                self.state.arc = power * smooth(0., 0.046, u) * (1. - smooth(4.493, 4.562, u));
                self.state.radiance = self.state.arc
                    * (0.937
                        + 0.077 * (32.7 * t + 0.94 * (9.38 * t).sin()).sin()
                        + 0.054 * (13.13 * t).sin());
                if let Some(strip) = &self.strip {
                    self.state.heat =
                        f64::from(strip.heat[(f * (strip.heat.len() - 1) as f64) as usize]);
                }
                if let Some(fire) = &mut self.fire {
                    let mut p = fire.ports[0];
                    p.position = [self.state.contact_x, 0.835, 0.];
                    fire.set_ports(vec![p])?;
                    if self.state.lit {
                        if u >= 4.513 {
                            fire.extinguish((time - (u - 4.513)).max(0.));
                        } else if !fire.state.lit {
                            fire.ignite((time - u).max(0.));
                        }
                    }
                }
            }
            MetalworkPreset::Melt | MetalworkPreset::Cast => {
                let model = self.body.as_ref().unwrap().state;
                self.state.heat = model.heat;
                self.state.liquid = model.liquid;
                if self.preset == MetalworkPreset::Cast {
                    let progress = smooth(1.148, 4.981, t);
                    let rise = 0.007 + 0.087 * progress;
                    let travel = (2. * (1.158 - 0.731 - rise) / 9.81).sqrt();
                    let arrival = t - travel;
                    let valve = smooth(0.846, 1.13, t) * (1. - smooth(4.513, 4.813, t));
                    let impact =
                        smooth(0.846, 1.13, arrival) * (1. - smooth(4.513, 4.813, arrival));
                    self.state.progress = progress;
                    self.state.flow = model.liquid * (0.271 * valve + 0.729 * impact);
                    self.state.contact_x = 0.025 + 0.052 * impact + 0.011 * (t * 5.61).sin();
                } else {
                    self.state.progress = model.liquid;
                }
            }
            _ => {}
        }
        self.state.time = time;
        if let Some(fire) = &mut self.fire {
            let mut c = fire.controls;
            c.intensity = if self.preset == MetalworkPreset::Cast {
                self.state.flow
            } else {
                power
            };
            fire.set(c)?;
            fire.update(time)?;
        }
        Ok(&self.state)
    }
    pub fn geometry(&self) -> Geometry {
        let mut mesh = Geometry::default();
        let s = self.state;
        let hot = sample_thermal_color(
            ThermalMaterial::Steel,
            s.heat.clamp(0., 1.),
            s.temper.clamp(0., 1.),
        )
        .unwrap()
        .map(|x| x.min(1.) as f32);
        match self.preset {
            MetalworkPreset::Forge => {
                decorated_table(&mut mesh, 0.631, [1.32, 0.81]);
                for row in 0..4 {
                    for i in 0..6 {
                        box_mesh(
                            &mut mesh,
                            [(i as f32 - 2.5) * 0.216, 0.684 + row as f32 * 0.104, -0.361],
                            [0.211, 0.1, 0.114],
                            BRICK,
                        );
                    }
                }
                for side in [-1., 1.] {
                    for j in 0..3 {
                        box_mesh(
                            &mut mesh,
                            [side * 0.593, 0.684, (j as f32 - 1.) * 0.201],
                            [0.114, 0.106, 0.196],
                            BRICK,
                        );
                    }
                }
                logs(&mut mesh, [0., 0.631, 0.], 0.393, 0, self.seed, 1., s.power);
                box_mesh(&mut mesh, [-0.248, 0.747, 0.092], [0.95, 0.025, 0.081], hot);
                limb(
                    &mut mesh,
                    [0.639, 0.719, -0.07],
                    [1.046, 0.463, -0.07],
                    0.071,
                    0.071,
                    STEEL,
                    14,
                );
            }
            MetalworkPreset::Forging => {
                lathe(
                    &mut mesh,
                    [0.; 3],
                    &[[0., 0.], [0.309, 0.], [0.281, 0.538], [0., 0.538]],
                    BARK,
                    18,
                );
                box_mesh(&mut mesh, [0., 0.56, 0.], [0.43, 0.05, 0.21], IRON);
                box_mesh(&mut mesh, [0., 0.74, 0.], [0.18, 0.35, 0.17], STEEL);
                box_mesh(&mut mesh, [0., 0.914, 0.], [0.511, 0.022, 0.197], STEEL);
                limb(
                    &mut mesh,
                    [0.213, 0.856, 0.],
                    [0.536, 0.903, 0.],
                    0.075,
                    0.006,
                    STEEL,
                    22,
                );
                box_mesh(
                    &mut mesh,
                    [-0.103, 0.947, 0.],
                    [
                        0.641 * (1. + 0.19 * s.progress as f32),
                        0.044 * (1. - 0.28 * s.progress as f32),
                        0.073,
                    ],
                    hot,
                );
                let b = hammer_beat(s.elapsed);
                let p = [b.x as f32, 0.969 + b.height as f32, 0.];
                box_mesh(
                    &mut mesh,
                    add(p, [0., 0.126, 0.]),
                    [0.137, 0.157, 0.137],
                    IRON,
                );
                limb(
                    &mut mesh,
                    add(p, [0.063, 0.132, 0.]),
                    add(p, [0.83, 0.15, 0.07]),
                    0.032,
                    0.024,
                    BARK,
                    12,
                );
            }
            MetalworkPreset::Temper => {
                decorated_table(&mut mesh, 0.792, [1.16, 0.62]);
                box_mesh(&mut mesh, [0.079, 0.91, 0.], [0.709, 0.024, 0.112], hot);
                limb(
                    &mut mesh,
                    [-0.481, 0.91, 0.],
                    [-0.273, 0.91, 0.],
                    0.041,
                    0.038,
                    BARK,
                    12,
                );
                box_mesh(&mut mesh, [-0.274, 0.911, 0.], [0.026, 0.077, 0.224], BRASS);
            }
            MetalworkPreset::Weld => {
                decorated_table(&mut mesh, 0.786, [0.76, 0.58]);
                for sign in [-1., 1.] {
                    box_mesh(
                        &mut mesh,
                        [0., 0.810, 0.078 * sign],
                        [0.452, 0.048, 0.149],
                        STEEL,
                    );
                }
                for i in 0..(s.progress * 52.) as usize {
                    let x = -0.198 + i as f32 * 0.396 / 52.;
                    lathe(
                        &mut mesh,
                        [x, 0.84, 0.],
                        &[[0.005, -0.001], [0.009, 0.001], [0.006, 0.006], [0., 0.006]],
                        hot,
                        7,
                    );
                }
                let x = s.contact_x as f32;
                limb(
                    &mut mesh,
                    [x, 0.835, 0.],
                    [x, 1.08, 0.],
                    0.011,
                    0.041,
                    BRASS,
                    12,
                );
            }
            MetalworkPreset::Melt | MetalworkPreset::Cast => {
                decorated_table(&mut mesh, 0.707, [1.12, 0.78]);
                let cast = self.preset == MetalworkPreset::Cast;
                let radius = if cast { 0.146 } else { 0.192 };
                let height = if cast { 0.222 } else { 0.265 };
                let p = [
                    if cast { -0.231 } else { 0. },
                    if cast { 0.92 } else { 0.714 },
                    0.,
                ];
                lathe(
                    &mut mesh,
                    p,
                    &[
                        [0., 0.],
                        [radius * 0.68, 0.],
                        [radius, height],
                        [radius * 0.89, height],
                        [radius * 0.57, 0.035],
                        [0., 0.035],
                    ],
                    [0.19, 0.15, 0.12],
                    28,
                );
                let liquid = sample_thermal_state_color(&self.body.as_ref().unwrap().state)
                    .map(|x| x.min(1.) as f32);
                lathe(
                    &mut mesh,
                    p,
                    &[
                        [0., height * 0.80],
                        [radius * 0.82, height * 0.80],
                        [radius * 0.82, height * 0.82],
                        [0., height * 0.82],
                    ],
                    liquid,
                    28,
                );
                if cast {
                    box_mesh(&mut mesh, [0.067, 0.731, 0.], [0.493, 0.026, 0.301], IRON);
                    for z in [-0.129, 0.129] {
                        box_mesh(&mut mesh, [0.067, 0.783, z], [0.492, 0.105, 0.041], IRON);
                    }
                    for x in [-0.154, 0.288] {
                        box_mesh(&mut mesh, [x, 0.783, 0.], [0.052, 0.105, 0.231], IRON);
                    }
                    let rise = (0.007 + 0.087 * s.progress) as f32;
                    box_mesh(
                        &mut mesh,
                        [0.067, 0.731 + rise * 0.5, 0.],
                        [0.391, rise, 0.219],
                        liquid,
                    );
                    if s.flow > 0.01 {
                        let q = [s.contact_x as f32, 0.731 + rise, 0.];
                        let mut prev = [-0.25, 1.158, 0.];
                        for i in 1..=12 {
                            let u = i as f32 / 12.;
                            let point = [
                                -0.25 + (q[0] + 0.25) * u,
                                1.158 + (q[1] - 1.158) * u * u,
                                q[2] * u,
                            ];
                            limb(
                                &mut mesh,
                                prev,
                                point,
                                0.0193 * s.flow as f32,
                                0.018 * s.flow as f32,
                                liquid,
                                6,
                            );
                            prev = point;
                        }
                    }
                } else {
                    for j in 0..14 {
                        let a = j as f32 * TAU / 14.;
                        box_mesh(
                            &mut mesh,
                            [a.cos() * 0.252, 0.789, a.sin() * 0.252],
                            [0.112, 0.151, 0.093],
                            BRICK,
                        );
                    }
                }
            }
        }
        mesh
    }
}
