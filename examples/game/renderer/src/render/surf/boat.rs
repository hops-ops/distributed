//! A shared clinker-built rowing skiff. The hull has a curved keel,
//! individually laid strakes and gunwale, an open working interior, ribs,
//! floorboards, benches and the small seat/oar hardware.
use super::*;
use crate::pose::Rowing;

pub use game_sim::mobpit::living::{
    SKIFF_HALF_LENGTH as HALF_LENGTH, SKIFF_HALF_WIDTH as HALF_WIDTH, SKIFF_HULL_DRAFT as DRAFT,
};

#[derive(Default)]
struct Hull {
    positions: Vec<f32>,
    colors: Vec<f32>,
    uv: Vec<f32>,
    indices: Vec<u32>,
}
impl Hull {
    fn quad(&mut self, points: [[f32; 3]; 4], color: u32) {
        let a = (self.positions.len() / 3) as u32;
        let c = palette(color).0.as_vec3().to_array();
        for (p, uv) in points
            .into_iter()
            .zip([[0., 0.], [1., 0.], [1., 1.], [0., 1.]])
        {
            self.positions.extend(p);
            self.colors.extend(c);
            self.uv.extend(uv);
        }
        self.indices.extend([a, a + 1, a + 2, a, a + 2, a + 3]);
    }
    fn beam(&mut self, a: [f32; 3], b: [f32; 3], width: f32, height: f32, color: u32) {
        let a = Vector3::new(f64::from(a[0]), f64::from(a[1]), f64::from(a[2]));
        let b = Vector3::new(f64::from(b[0]), f64::from(b[1]), f64::from(b[2]));
        let d = (b - a).normalize_or_zero();
        let across = if d.y.abs() > 0.95 {
            Vector3::X
        } else {
            d.cross(Vector3::Y).normalize_or_zero()
        };
        let up = across.cross(d).normalize_or_zero();
        let ring = |p: Vector3| {
            [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|q| {
                (p + across * q[0] * f64::from(width) * 0.5 + up * q[1] * f64::from(height) * 0.5)
                    .as_vec3()
                    .to_array()
            })
        };
        let aa = ring(a);
        let bb = ring(b);
        self.quad(aa, color);
        self.quad([bb[3], bb[2], bb[1], bb[0]], color);
        for i in 0..4 {
            let j = (i + 1) % 4;
            self.quad([aa[i], bb[i], bb[j], aa[j]], color);
        }
    }
    fn geometry(self) -> Result<Arc<BufferGeometry>, String> {
        debug_assert!(self.positions.as_chunks::<3>().0.iter().all(|p| {
            p.iter().map(|v| v * v).sum::<f32>()
                <= game_sim::mobpit::living::SKIFF_CLEARANCE_RADIUS.powi(2)
        }));
        let mut geom = mesh_from(self.positions, self.uv, self.indices)?;
        set_colors(&mut geom, self.colors)?;
        Ok(Arc::new(geom))
    }
}

fn section(t: f32, h: f32, side: f32, inset: f32) -> [f32; 3] {
    let x = t * HALF_LENGTH;
    // The stern retains a short flat transom, and the bow narrows into a
    // pronounced stem while lifting above the centreline's waterline.
    let spread = (1. - t * t).max(0.).sqrt() * (1. - 0.25 * t) + 0.12 * (1. - t) * 0.5;
    let z =
        (HALF_WIDTH * spread * (0.12 + 0.88 * (h * std::f32::consts::FRAC_PI_2).sin().powf(0.82))
            - inset)
            .max(0.008)
            * side;
    let sheer = 0.13 * t.abs().powi(3) + 0.09 * t.max(0.).powi(4);
    let y = -DRAFT + 0.57 * h + sheer + inset;
    [x, y, z]
}

pub fn geometry() -> Result<Arc<BufferGeometry>, String> {
    const SECTIONS: usize = 18;
    let mut mesh = Hull::default();
    let strakes = [0x713e25, 0x925f39, 0xa87343, 0xbe8752, 0x9b663c, 0xb27e49];
    let t = |i: usize| -1. + 2. * i as f32 / SECTIONS as f32;
    for side in [-1., 1.] {
        for x in 0..SECTIONS {
            let a = t(x);
            let b = t(x + 1);
            for (band, &color) in strakes.iter().enumerate() {
                let low = band as f32 / strakes.len() as f32;
                let high = (band + 1) as f32 / strakes.len() as f32;
                // A tiny overlap of successive clinker planks casts a
                // dark, physical seam instead of painting stripes on a hull.
                let p = [
                    section(a, low, side, -0.005),
                    section(b, low, side, -0.005),
                    section(b, high - 0.012, side, -0.013),
                    section(a, high - 0.012, side, -0.013),
                ];
                mesh.quad(p, color);
                mesh.quad(
                    [
                        section(a, high - 0.012, side, -0.013),
                        section(b, high - 0.012, side, -0.013),
                        section(b, high, side, 0.001),
                        section(a, high, side, 0.001),
                    ],
                    0x4d2c1d,
                );
                mesh.quad(
                    [
                        section(a, low, side, 0.041),
                        section(a, high, side, 0.041),
                        section(b, high, side, 0.041),
                        section(b, low, side, 0.041),
                    ],
                    if band % 2 == 0 { 0xb28758 } else { 0xa27449 },
                );
            }
            mesh.beam(
                section(a, 1., side, 0.006),
                section(b, 1., side, 0.006),
                0.074,
                0.065,
                0x4b2b1d,
            );
            mesh.beam(
                section(a, 0.86, side, 0.04),
                section(b, 0.86, side, 0.04),
                0.024,
                0.027,
                0xbf9a62,
            );
        }
        // Curved interior ribs follow the plank cross-section.
        for x in [2, 5, 8, 11, 14, 16] {
            for j in 0..5 {
                mesh.beam(
                    section(t(x), j as f32 / 5., side, 0.065),
                    section(t(x), (j + 1) as f32 / 5., side, 0.065),
                    0.045,
                    0.035,
                    0x8a6034,
                );
            }
        }
    }
    // Transom and shaped stem close the shell.
    for (j, &strake) in strakes.iter().enumerate() {
        let a = j as f32 / 6.;
        let b = (j + 1) as f32 / 6.;
        mesh.quad(
            [
                section(-1., a, -1., 0.),
                section(-1., a, 1., 0.),
                section(-1., b, 1., 0.),
                section(-1., b, -1., 0.),
            ],
            strake,
        );
        mesh.quad(
            [
                section(1., a, 1., 0.),
                section(1., a, -1., 0.),
                section(1., b, -1., 0.),
                section(1., b, 1., 0.),
            ],
            0x5c3922,
        );
    }
    mesh.beam(
        [-1.27, -0.08, 0.],
        [1.28, -0.07, 0.],
        0.066,
        0.088,
        0x4a3028,
    );
    // Interior sole with exposed narrow individual oak boards.
    for j in -3..=3 {
        let z = j as f32 * 0.091;
        mesh.beam(
            [-0.82 + z.abs() * 0.34, -0.077, z],
            [0.87 - z.abs() * 0.64, -0.077, z],
            0.086,
            0.026,
            if j % 2 == 0 { 0xb99564 } else { 0x967146 },
        );
    }
    for x in [-0.61, 0.08, 0.68] {
        let width = section(x / HALF_LENGTH, 0.57, 1., 0.04)[2];
        for dx in [-0.095, 0.0, 0.095] {
            mesh.beam(
                [x + dx, 0.15, -width],
                [x + dx, 0.15, width],
                0.086,
                0.055,
                0xa98250,
            );
        }
        for side in [-1., 1.] {
            mesh.beam(
                [x, 0.14, width * side * 0.82],
                [x, -0.055, width * side * 0.57],
                0.052,
                0.046,
                0x5e422b,
            );
        }
    }
    // Reinforcing pads on the gunwales and pivoting bronze rowlocks.
    for side in [-1., 1.] {
        let [x, y, z] = Rowing::lock(side);
        let [_, rail, gun] = section(x / HALF_LENGTH, 1., side, 0.);
        mesh.beam(
            [x - 0.095, rail, gun],
            [x + 0.095, rail, gun],
            0.11,
            0.036,
            0x62412b,
        );
        mesh.beam([x, rail, gun], [x, y - 0.029, z], 0.041, 0.041, 0xb69153);
        mesh.beam(
            [x - 0.049, y - 0.034, z],
            [x + 0.049, y - 0.034, z],
            0.034,
            0.021,
            0xb58648,
        );
        for sign in [-1., 1.] {
            mesh.beam(
                [x + sign * 0.041, y - 0.035, z],
                [x + sign * 0.048, y + 0.035, z],
                0.025,
                0.019,
                0xd8b87a,
            );
        }
    }
    mesh.beam([-1.30, 0.10, 0.], [-1.42, -0.22, 0.], 0.045, 0.10, 0x613d26);
    mesh.beam(
        [-1.38, -0.10, 0.],
        [-1.39, -0.28, 0.],
        0.048,
        0.17,
        0x775134,
    );
    // Rope coil and bow mooring cleat.
    for i in 0..24 {
        let ring = |k: usize| {
            let a = k as f32 * std::f32::consts::TAU / 12.;
            let r = 0.046 + 0.003 * k as f32;
            [0.76 + r * a.cos(), 0.213, r * a.sin()]
        };
        mesh.beam(ring(i), ring(i + 1), 0.014, 0.014, 0xc3a46c);
    }
    mesh.beam(
        [1.02, 0.20, -0.085],
        [1.02, 0.20, 0.085],
        0.043,
        0.043,
        0x58412a,
    );
    mesh.geometry()
}

// Shared port/starboard mesh in rowlock space. An octagonal ash loom
// tapers into a broad spoon. Wrapped grips and a painted tip are separate
// bands of the same surface so the finish survives grazing angles.
pub fn oar_geometry() -> Result<Arc<BufferGeometry>, String> {
    let mut mesh = Hull::default();
    let stops = [
        (-0.448, 0.017, 0.017, 0xb7925c),
        (-0.436, 0.023, 0.023, 0xe3b36b),
        (-0.426, 0.023, 0.023, 0x95673e),
        (-0.326, 0.022, 0.022, 0x583822),
        (-0.311, 0.025, 0.025, 0xdcb060),
        (-0.090, 0.022, 0.022, 0xbf8444),
        (-0.068, 0.027, 0.027, 0xdab06e),
        (0.058, 0.027, 0.027, 0x644228),
        (0.074, 0.024, 0.024, 0xe5c780),
        (0.406, 0.021, 0.021, 0xc5985e),
        (0.441, 0.021, 0.025, 0x89592f),
        (0.518, 0.018, 0.061, 0xd6a861),
        (0.685, 0.013, 0.082, 0xe6bf7d),
        (0.701, 0.013, 0.082, 0x4d3422),
        (0.726, 0.012, 0.081, 0xe5cd90),
        (0.785, 0.010, 0.077, 0x266263),
        (Rowing::TIP, 0.007, 0.060, 0xb78243),
    ];
    let ring = |(x, h, w, _): (f32, f32, f32, u32)| -> [[f32; 3]; 8] {
        std::array::from_fn(|k| {
            let (s, c) = (k as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            [x, h * c, w * s]
        })
    };
    for section in stops.windows(2) {
        let a = ring(section[0]);
        let b = ring(section[1]);
        for i in 0..8 {
            let j = (i + 1) % 8;
            mesh.quad([a[i], a[j], b[j], b[i]], section[1].3);
        }
    }
    for (end, start) in [(stops[0], true), (stops[stops.len() - 1], false)] {
        let r = ring(end);
        for i in [1, 3, 5] {
            let mut quad = [r[0], r[i], r[i + 1], r[i + 2]];
            if start {
                quad.reverse();
            }
            mesh.quad(quad, end.3);
        }
    }
    mesh.geometry()
}

pub fn rotation(stroke: Rowing, side: f32) -> Quaternion {
    let [x, y, z] = stroke.direction(side).map(f64::from);
    // Broadside in the drive, feathered flat on the return. Twist about
    // the shaft last in local coordinates to keep the handle on its target.
    let drive = (0.56 + 0.78 * stroke.phase.sin()).clamp(0., 1.);
    let feather = 1.38 * side * stroke.effort * drive;
    Quaternion::from_rotation_y(-z.atan2(x))
        * Quaternion::from_rotation_z(y.asin())
        * Quaternion::from_rotation_x(f64::from(feather))
}
