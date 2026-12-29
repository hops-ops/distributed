//! Cut-steel guides on the banks and the range's lighting masts. All
//! overhead detail is beyond the side banks. Nothing obstructs a shot.
use super::*;
use glam::Vec2;
use std::f32::consts::PI;

/// Parallel projection of a capsule onto the concrete. A projected
/// spherical end has support matrix I + s sᵀ for the sun slope s. Walk
/// half of each ellipse and let the two common tangents join them.
/// The shadow shares its target's transform and visibility bit.
pub(super) fn cast(m: &mut Mesh, a: Point, b: Point, r: f32) {
    let slope = Vec2::from(light::SLOPE);
    let at = |[x, h, y]: Point| Vec2::new(x, y) + slope * h;
    let (start, end) = (at(a), at(b));
    let axis = end - start;
    let circle = axis.length_squared() < 1e-8;
    let angle = if circle {
        0.
    } else {
        axis.to_angle() - PI * 0.5
    };
    let mut edge = [[0.; 3]; 14];
    for (i, p) in edge.iter_mut().enumerate() {
        let arc = if circle { 7. } else { 6. };
        let n = Vec2::from_angle(angle + (i / 7) as f32 * PI + (i % 7) as f32 * PI / arc);
        let axis = n + slope * slope.dot(n);
        let centre = if i < 7 { end } else { start };
        let q = centre + r * axis / n.dot(axis).sqrt();
        *p = [q.x, 0.009, q.y];
    }
    m.top(&edge, [0.115, 0.105, 0.092]);
}

pub(super) fn markers() -> impl Iterator<Item = (f32, f32, u32, f32)> {
    [10u32, 25, 50, 100].into_iter().flat_map(|distance| {
        let y = range::FIRING_Y + distance as f32;
        let scale = (distance as f32 * 0.017).max(0.53);
        [-9.52, 9.52].map(|x| (x, y, distance, scale))
    })
}

pub(super) fn sign_width(distance: u32, scale: f32) -> f32 {
    scale * (0.74 * (distance.ilog10() + 1) as f32 + 0.38)
}

pub(super) fn sign_x(post: f32, distance: u32, scale: f32) -> f32 {
    (post.abs() * 0.926)
        .min(range::HALF_WIDTH - sign_width(distance, scale) * 0.5 - 0.1)
        .copysign(post)
}

/// Keep the largest light silhouettes in the training ground's sun map.
pub(super) fn masts() -> impl Iterator<Item = (f32, f32, f32)> {
    [
        (-1., 17., 7.2),
        (1., 23., 8.),
        (-1., 52., 9.),
        (1., 82., 9.5),
    ]
    .into_iter()
    .map(|(side, distance, height)| {
        (
            side * (range::HALF_WIDTH + 1.),
            range::FIRING_Y + distance,
            height,
        )
    })
}

pub(super) fn service(m: &mut Mesh) {
    for (x, y, height) in masts() {
        let z = FLOOR + height;
        slab(m, [x, z - height * 0.5, y], [0.17, height, 0.17], GUNMETAL);
        slab(m, [x, z - 0.65, y], [0.3, 0.24, 0.3], YELLOW);
        for s in [-1., 1.] {
            m.limb([x, z - 1.6, y], [x + 0.93 * s, z, y], [0.065; 2], EDGE, 4);
        }
        slab(m, [x, z, y], [2.47, 0.18, 0.3], GUNMETAL);
        slab(m, [x, z + 0.47, y], [2.29, 0.82, 0.17], GUNMETAL);
        for i in -2..=2 {
            for level in [0.29, 0.65] {
                slab(
                    m,
                    [x + 0.43 * i as f32, z + level, y - 0.11],
                    [0.36, 0.29, 0.058],
                    WHITE,
                );
            }
        }
    }
    for side in [-1., 1.] {
        let hue = if side < 0. { VERMILION } else { PETROL };
        let x = side * range::HALF_WIDTH;
        let [start, _, height] = range::BANKS;
        let length = range::BERM[0] - start;
        let mid = range::FIRING_Y + start + length * 0.5;
        // A lane-coloured band at the coping, broken by cast uprights.
        slab(
            m,
            [x, FLOOR + height - 0.28, mid],
            [0.071, 0.23, length],
            hue,
        );
        slab(
            m,
            [x, FLOOR + height - 0.47, mid],
            [0.063, 0.041, length],
            WHITE,
        );
        for i in 1..=16 {
            let along = range::FIRING_Y + i as f32 * 6.;
            slab(
                m,
                [x, FLOOR + height * 0.5, along],
                [0.19, height + 0.06, 0.25],
                GUNMETAL,
            );
            slab(m, [x, FLOOR + 0.33, along], [0.26, 0.66, 0.31], EDGE);
            slab(m, [x, FLOOR + 0.52, along], [0.27, 0.13, 0.32], YELLOW);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_head_casts_downrange_onto_the_floor() {
        let mut mesh = Mesh::default();
        let head = [0., 1.6, 0.];
        cast(&mut mesh, head, head, 0.12);
        assert!(!mesh.positions.is_empty());
        for p in mesh.positions.as_chunks::<3>().0 {
            assert_eq!(p[1], 0.009);
            let axis = Vec2::new(p[0], p[2]) - Vec2::from(light::SLOPE) * 1.6;
            assert!((0.119..0.171).contains(&axis.length()));
        }
        for tri in mesh.indices.as_chunks::<3>().0 {
            let pt = |index: u32| glam::Vec3::from_slice(&mesh.positions[index as usize * 3..]);
            let a = pt(tri[0]);
            assert!((pt(tri[1]) - a).cross(pt(tri[2]) - a).y > 0.);
        }
    }

    #[test]
    fn signs_clear_the_banks_and_the_moving_targets() {
        for (x, _, d, scale) in markers() {
            assert!(sign_x(x, d, scale).abs() + sign_width(d, scale) * 0.5 < range::HALF_WIDTH);
            for t in (0..range::TARGETS).map(range::target) {
                if t.distance == d as f32 {
                    assert!((x - t.across).abs() > t.sweep + 0.5);
                }
            }
        }
    }
}
