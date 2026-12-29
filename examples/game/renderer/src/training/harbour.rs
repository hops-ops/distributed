//! Background silhouettes, outside the playable walls. Everything shares
//! the training ground's indexed batch, including the crane's lattice.
use super::*;
use distributed_game_world::architecture::Random;
use std::f32::consts::TAU;

pub(super) fn horizon(m: &mut Mesh, lane: bool) {
    let mut rng = Random::new(0x8a62_c715);
    // The old quarry has broken terraces, with a low gap behind each
    // crane. Join irregular rings so the light catches individual ledges.
    for i in 0..36 {
        let a = (i as f32 + rng.range(-0.37, 0.37)) * TAU / 36.;
        let distance = rng.range(55., 69.);
        let x = a.sin() * distance;
        let y = if lane {
            37. + a.cos() * (distance + 28.)
        } else {
            a.cos() * distance
        };
        let r = rng.range(10., 16.);
        let shoulder = (1. - (a * 3. + 0.3).cos()) * 0.5;
        let h = rng.range(5., 11.) + rng.range(6., 16.) * shoulder;
        let stone = tint([0.10, 0.154, 0.173], rng.range(0.81, 1.18));
        let mut lower = [[0.; 3]; 8];
        let ridge = rng.range(-0.32, 0.32);
        for (level, (height, radius, value)) in [
            (0., 1., 1.),
            (0.38, 0.84, 1.),
            (0.46, 0.82, 0.74),
            (0.55, 0.65, 1.17),
            (0.95, 0.49, 0.91),
            (1., 0.40, 1.20),
        ]
        .into_iter()
        .enumerate()
        {
            let mut ring = [[0.; 3]; 8];
            for (j, p) in ring.iter_mut().enumerate() {
                let (s, c) = (a + j as f32 * TAU / 8.).sin_cos();
                let wide = r * radius * rng.range(0.86, 1.13);
                *p = [
                    x + c * wide,
                    height * h * (1. + ridge * c) + rng.range(-0.17, 0.17),
                    y + s * wide,
                ];
            }
            if level > 0 {
                m.join_as(&lower, &ring, tint(stone, value), Surface::Rock);
            }
            lower = ring;
        }
        m.top_as(&lower, tint(stone, 1.27), Surface::Rock);
    }
    let far = if lane { 108. } else { 35. };
    for (x, y, h) in [
        (-24., far, 19.),
        (-18., far + 2., 23.),
        (-32., -24., 21.),
        (25., -33., 15.),
    ] {
        stack(m, x, y, h);
    }
    crane(m, lane);
    if !lane {
        freight::stacks(m);
    }
}

fn stack(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let clay = [0.47, 0.105, 0.047];
    m.lathe(
        [x, 0., y],
        &[
            (0., 1.75, GUNMETAL),
            (h - 6.5, 1., EDGE),
            (h - 6.2, 1.28, GUNMETAL),
            (h - 6., 1.28, EDGE),
            (h - 5.97, 1., GUNMETAL),
            (h - 4.5, 0.95, clay),
            (h - 3., 0.9, WHITE),
            (h - 1.5, 0.87, clay),
            (h - 0.4, 0.85, WHITE),
            (h, 0.88, GUNMETAL),
        ],
        12,
        0.,
        0.,
    );
    m.lathe(
        [x, 0., y],
        &[(0., 3., EDGE), (6., 3., GUNMETAL), (8., 1.1, EDGE)],
        10,
        0.,
        0.,
    );
    for dy in [-0.22, 0.22] {
        slab(m, [x - 1.15, h - 9., y + dy], [0.084, 15., 0.1], GUNMETAL);
    }
}

fn crane(m: &mut Mesh, lane: bool) {
    let pier = [0.057, 0.138, 0.152];
    let rust = [0.57, 0.127, 0.042];
    // Swing the jib along the back of each ground. Neither the tower nor
    // the hanging block projects into the range's 10.5 m half-width.
    let p = |u: f32, h: f32, v: f32| {
        if lane {
            [31. - u, h, 65. + v]
        } else {
            [38. + v, h, 19. - u]
        }
    };
    let size = |w, h, d| if lane { [w, h, d] } else { [d, h, w] };
    let bar = |m: &mut Mesh, a: Point, b: Point, r: f32, c: Color| m.limb(a, b, [r; 2], c, 4);
    for v in [-1.4, 1.4] {
        for side in [-1., 1.] {
            bar(m, p(side * 3.6, 0., v), p(side * 1.2, 12., v), 0.53, pier);
            bar(m, p(side * 2.8, 4., v), p(-side * 1.65, 10., v), 0.16, EDGE);
        }
        bar(m, p(-1.2, 13., v), p(0., 23.5, v), 0.32, rust);
        bar(m, p(2.8, 13., v), p(0., 23.5, v), 0.32, rust);
        bar(m, p(-7., 15., v), p(0., 23.5, v), 0.088, GUNMETAL);
        bar(m, p(0., 23.5, v), p(16., 15.3, v), 0.088, GUNMETAL);
        for j in -3..7 {
            let a = j as f32 * 2.5;
            let color = if j >= 5 { WHITE } else { rust };
            bar(m, p(a, 13.6, v), p(a + 2.5, 13.6, v), 0.21, color);
            bar(m, p(a, 15.25, v), p(a + 2.5, 15.25, v), 0.20, color);
            let (h, k) = if j % 2 == 0 {
                (13.6, 15.25)
            } else {
                (15.25, 13.6)
            };
            bar(m, p(a, h, v), p(a + 2.5, k, v), 0.14, color);
        }
        bar(
            m,
            p(14.6, 13.45, v * 0.32),
            p(14.6, 8.55, v * 0.32),
            0.064,
            GUNMETAL,
        );
    }
    for (u, h, w, t, d, c) in [
        (0., 12.25, 7., 1.6, 5., pier),
        (-6., 13., 3.4, 2.6, 3.5, CONCRETE),
        (3.65, 12.6, 2.1, 2., 3.8, rust),
        (3.74, 12.94, 2.2, 0.78, 3.86, GUNMETAL),
        (14.6, 13.5, 1.9, 0.7, 3.2, YELLOW),
        (14.6, 8.5, 1.1, 0.62, 1.1, YELLOW),
        (14.6, 8., 0.25, 0.6, 0.25, GUNMETAL),
        (0., 23.45, 0.67, 0.5, 3.4, rust),
    ] {
        slab(m, p(u, h, 0.), size(w, t, d), c);
    }
}
