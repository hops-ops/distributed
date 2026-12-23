//! A shared clinker-built rowing skiff. The hull has a curved keel,
//! individually laid strakes and gunwale, an open working interior, ribs,
//! floorboards, benches and the small seat/oar hardware.
use super::*;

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
    // Stowed oars, oarlocks, rudder board and small bronze fittings.
    for side in [-1., 1.] {
        let z = side * 0.33;
        mesh.beam(
            [-0.83, 0.20, z],
            [0.86, 0.24, z + side * 0.06],
            0.035,
            0.035,
            0xb98b56,
        );
        mesh.beam(
            [0.56, 0.225, z + side * 0.04],
            [1.02, 0.24, z + side * 0.065],
            0.127,
            0.025,
            0x97683b,
        );
        let gun = section(-0.16, 1., side, 0.);
        mesh.beam(
            [gun[0], gun[1] - 0.02, gun[2]],
            [gun[0], gun[1] + 0.099, gun[2]],
            0.032,
            0.032,
            0x9b8967,
        );
        mesh.beam(
            [gun[0] - 0.06, gun[1] + 0.09, gun[2]],
            [gun[0] + 0.06, gun[1] + 0.09, gun[2]],
            0.03,
            0.03,
            0x948267,
        );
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
