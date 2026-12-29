//! Cast safety-orange panels over a dark telescoping frame. Keep a single
//! indexed draw. UV.x selects paint or a lamp and UV.y selects its joint.
use super::{ARM, CHEST, HEAD, HIPS, LEG};
use crate::training::{slab, Color, Mesh, Point, Surface};

const PAINT: Color = [0.96, 0.115, 0.016];
const RED: Color = [0.48, 0.033, 0.009];
const IVORY: Color = [0.91, 0.85, 0.66];
const RUBBER: Color = [0.012, 0.021, 0.026];
const STEEL: Color = [0.058, 0.092, 0.104];
const CHROME: Color = [0.39, 0.48, 0.5];

fn shell(m: &mut Mesh, [x, y, z]: Point, [w, h, d]: Point, color: Color) {
    let bevel = 0.115 * w.min(d).min(h);
    let ring = |j: f32, cut: f32| {
        let a = w * 0.5 - cut;
        let b = d * 0.5 - cut;
        let c = a.min(b) * 0.4;
        [
            [-a + c, -b],
            [a - c, -b],
            [a, -b + c],
            [a, b - c],
            [a - c, b],
            [-a + c, b],
            [-a, b - c],
            [-a, -b + c],
        ]
        .map(|[i, k]| [x + i, y + j, z + k])
    };
    let bottom = ring(-h * 0.5, bevel);
    let lower = ring(-h * 0.5 + bevel, 0.);
    let upper = ring(h * 0.5 - bevel, 0.);
    let top = ring(h * 0.5, bevel);
    m.face(&bottom, color);
    m.join(&bottom, &lower, color);
    m.join(&lower, &upper, color);
    m.join(&upper, &top, color);
    m.top(&top, color);
}

fn lamp(m: &mut Mesh, at: Point, size: Point) {
    m.with_surface(Surface::Crystal, |m| slab(m, at, size, IVORY));
}

fn chest(m: &mut Mesh) {
    // Spine, accordion seals and a small pack of cooling fins.
    shell(m, [0., 0.12, 0.], [0.207, 0.34, 0.159], STEEL);
    for y in [0.022, 0.068, 0.114, 0.16] {
        slab(m, [0., y, 0.], [0.222, 0.032, 0.178], RUBBER);
    }
    shell(m, [0., 0.30, 0.], [0.321, 0.32, 0.222], RED);
    shell(m, [0., 0.35, 0.021], [0.338, 0.215, 0.226], PAINT);
    shell(m, [0., 0.237, 0.107], [0.245, 0.104, 0.064], IVORY);
    shell(m, [0., 0.334, -0.119], [0.211, 0.26, 0.106], STEEL);
    for i in 0..5 {
        slab(
            m,
            [0., 0.254 + i as f32 * 0.035, -0.173],
            [0.147, 0.017, 0.015],
            RUBBER,
        );
    }
    for side in [-1., 1.] {
        slab(m, [side * 0.081, 0.346, 0.136], [0.02, 0.137, 0.008], IVORY);
        slab(m, [side * 0.125, 0.319, -0.115], [0.02, 0.157, 0.01], IVORY);
    }
    // A painted target around the illuminated centre of mass.
    for (z, r, c) in [
        (0.133, 0.061, IVORY),
        (0.143, 0.049, RUBBER),
        (0.15, 0.037, STEEL),
    ] {
        m.limb([0., 0.343, z - 0.01], [0., 0.343, z + 0.005], [r, r], c, 14);
    }
    m.with_surface(Surface::Crystal, |m| {
        m.limb(
            [0., 0.343, 0.154],
            [0., 0.343, 0.159],
            [0.027; 2],
            IVORY,
            14,
        );
    });
    m.limb([0., 0.439, 0.], [0., 0.565, 0.], [0.071, 0.057], STEEL, 12);
    m.limb([0., 0.481, 0.], [0., 0.502, 0.], [0.073; 2], IVORY, 12);
}

fn helmet(m: &mut Mesh) {
    shell(m, [0., 0., 0.], [0.199, 0.223, 0.183], IVORY);
    shell(m, [0., 0.077, -0.006], [0.211, 0.099, 0.211], PAINT);
    shell(m, [0., 0.016, 0.067], [0.214, 0.083, 0.096], RUBBER);
    slab(m, [0., 0.056, 0.092], [0.193, 0.009, 0.058], STEEL);
    lamp(m, [0., 0.016, 0.116], [0.15, 0.027, 0.004]);
    shell(m, [0., -0.067, 0.087], [0.132, 0.079, 0.052], STEEL);
    for x in [-0.035, 0., 0.035] {
        slab(m, [x, -0.069, 0.113], [0.012, 0.034, 0.005], RUBBER);
    }
    for side in [-1., 1.] {
        m.limb(
            [side * 0.096, 0., -0.012],
            [side * 0.118, 0., -0.012],
            [0.055; 2],
            RUBBER,
            12,
        );
        m.limb(
            [side * 0.117, 0., -0.012],
            [side * 0.122, 0., -0.012],
            [0.034; 2],
            CHROME,
            10,
        );
    }
    lamp(m, [0., 0.012, -0.094], [0.085, 0.021, 0.006]);
}

fn piston(m: &mut Mesh, length: f32, r: f32, cap: Color) {
    m.limb(
        [0., -length, 0.],
        [0., 0., 0.],
        [r * 0.69, r * 0.85],
        CHROME,
        10,
    );
    shell(m, [0., 0., 0.], [r * 1.84, r * 1.9, r * 1.94], RUBBER);
    shell(
        m,
        [0., -length * 0.43, 0.],
        [r * 2., length * 0.56, r * 2.17],
        cap,
    );
    for f in [0.72, 0.85] {
        m.limb(
            [0., -length * f, 0.],
            [0., -length * f + 0.023, 0.],
            [r * 0.91; 2],
            STEEL,
            10,
        );
    }
}

pub fn build() -> (Mesh, Vec<f32>) {
    let mut m = Mesh::default();
    let mut uv = Vec::new();
    let mut part = |id: usize, emit: &dyn Fn(&mut Mesh)| {
        let start = m.materials.len();
        emit(&mut m);
        for mat in &m.materials[start..] {
            uv.extend([f32::from(*mat == Surface::Crystal), id as f32]);
        }
    };
    part(HIPS, &|m| {
        shell(m, [0., 0.012, 0.], [0.298, 0.185, 0.184], STEEL);
        shell(m, [0., 0.066, 0.], [0.316, 0.079, 0.201], RUBBER);
        slab(m, [0., 0.067, 0.104], [0.119, 0.059, 0.018], PAINT);
    });
    part(CHEST, &chest);
    part(HEAD, &helmet);
    for (i, side) in [-1., 1.].into_iter().enumerate() {
        let arm = ARM[i];
        part(arm, &|m| {
            piston(m, 0.294, 0.061, PAINT);
            shell(m, [side * 0.008, 0., 0.], [0.151, 0.147, 0.159], IVORY);
            shell(m, [side * 0.015, -0.014, 0.], [0.167, 0.075, 0.174], PAINT);
        });
        part(arm + 1, &|m| piston(m, 0.288, 0.052, STEEL));
        part(arm + 2, &|m| {
            shell(m, [0., 0., 0.], [0.084, 0.101, 0.105], RUBBER);
            slab(m, [side * 0.038, 0., 0.], [0.017, 0.073, 0.085], IVORY);
            for f in [-0.03, 0., 0.03] {
                slab(m, [-side * 0.018, f, 0.045], [0.061, 0.022, 0.031], STEEL);
            }
        });
        let leg = LEG[i];
        part(leg, &|m| piston(m, 0.407, 0.076, STEEL));
        part(leg + 1, &|m| {
            piston(m, 0.422, 0.062, IVORY);
            shell(m, [0., -0.015, 0.039], [0.13, 0.159, 0.087], PAINT);
            slab(m, [0., -0.205, 0.067], [0.039, 0.119, 0.009], RED);
        });
        part(leg + 2, &|m| {
            shell(m, [0., -0.013, 0.04], [0.141, 0.106, 0.257], STEEL);
            shell(m, [0., -0.049, 0.048], [0.145, 0.051, 0.271], RUBBER);
            shell(m, [0., -0.008, 0.131], [0.143, 0.067, 0.091], RED);
        });
    }
    (m, uv)
}
