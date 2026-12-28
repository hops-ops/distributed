//! Gates and arches, and the houses of a concept.
use super::*;
use std::f32::consts::{FRAC_PI_2, PI};

mod buildings;
pub use buildings::{BuildingStyle, RoofForm};

#[derive(Clone, Copy)]
struct Frame {
    origin: Point,
    angle: f32,
}

impl Frame {
    fn point(self, p: Point) -> Point {
        let (s, c) = self.angle.sin_cos();
        add(
            self.origin,
            [c * p[0] - s * p[2], p[1], s * p[0] + c * p[2]],
        )
    }

    fn turn(self, angle: f32) -> Self {
        Self {
            angle: self.angle + angle,
            ..self
        }
    }

    fn block(self, mesh: &mut Mesh, center: Point, size: Point, color: Color) {
        self.block_as(mesh, center, size, color, Surface::Masonry);
    }

    fn block_as(self, mesh: &mut Mesh, center: Point, size: Point, color: Color, surface: Surface) {
        let ring = |y| {
            [[1., 1.], [-1., 1.], [-1., -1.], [1., -1.]]
                .map(|[x, z]| self.point(add(center, [x * size[0] / 2., y, z * size[2] / 2.])))
        };
        let lo = ring(0.);
        let hi = ring(size[1]);
        mesh.join_as(&lo, &hi, color, surface);
        mesh.top_as(&hi, tint(color, 1.12), surface);
    }
}

fn roof_color(region: Region) -> Color {
    match region {
        Region::Highlands => [0.21, 0.36, 0.46],
        Region::Steppe => [0.63, 0.24, 0.12],
        Region::Forest => [0.13, 0.40, 0.29],
        Region::Meadow => [0.14, 0.43, 0.56],
    }
}

/// Extruded voussoirs follow an arch curve.
fn arch(
    mesh: &mut Mesh,
    frame: Frame,
    spring: f32,
    [inner, outer]: [f32; 2],
    depth: f32,
    stone: Color,
) {
    // One stone from `a` to `b`, or the mortar that stands back between two.
    let mut wedge = |[a, b]: [f32; 2], back: f32, color: Color| {
        let at = |r: f32, theta: f32, z: f32| {
            frame.point([r * theta.cos(), spring + r * theta.sin(), z])
        };
        let side = |z| {
            let (inner, outer) = (inner + back, outer - back);
            [
                at(inner, a, z),
                at(outer, a, z),
                at(outer, b, z),
                at(inner, b, z),
            ]
        };
        let front = side(depth / 2. - back);
        let back = side(back - depth / 2.);
        mesh.face(&front, color);
        mesh.face(&[back[3], back[2], back[1], back[0]], color);
        for k in 0..4 {
            let j = (k + 1) % 4;
            mesh.face(&[front[k], back[k], back[j], front[j]], color);
        }
    };
    const COUNT: usize = 15;
    const JOINT: f32 = 0.007;
    let step = PI / COUNT as f32;
    for i in 0..COUNT {
        let (a, b) = (step * i as f32, step * (i + 1) as f32);
        let color = tint(stone, 0.86 + 0.07 * ((i * 7) % 5) as f32);
        wedge([a + JOINT, b - JOINT], 0., color);
        if i + 1 < COUNT {
            wedge([b - 2. * JOINT, b + 2. * JOINT], 0.012, tint(stone, 0.4));
        }
    }
}

/// Monumental gate over an existing opening. Pillars sit to either side of
/// the clear span and the arch begins at 3.9 m, preserving ordinary movement
/// below it. Each caller can generate its half of a shared wall's thickness.
/// `angle` is the heading of the opening's horizontal axis.
pub fn gateway(
    mesh: &mut Mesh,
    origin: Point,
    angle: f32,
    half_opening: f32,
    depth: f32,
    region: Region,
) {
    let frame = Frame { origin, angle };
    let stone = Palette::for_region(region).stone;
    let inner = half_opening;
    let outer = inner + 0.53;
    let spring = 3.9;
    for side in [-1., 1.] {
        let x = side * (inner + outer) / 2.;
        let width = outer - inner;
        frame.block(mesh, [x, 1.49, 0.], [width, 0.165, depth], stone);
        // Mortar, a little behind the faces.
        let core = [width - 0.045, 2.2, depth - 0.04];
        frame.block(mesh, [x, 1.64, 0.], core, tint(stone, 0.4));
        for i in 0..7 {
            frame.block(
                mesh,
                [x, 1.66 + i as f32 * 0.31, 0.],
                [width - 0.015, 0.294, depth - 0.008],
                tint(stone, 0.87 + (i % 3) as f32 * 0.075),
            );
        }
        frame.block(mesh, [x, 3.83, 0.], [width, 0.066, depth], stone);
    }
    arch(mesh, frame, spring, [inner, outer], depth, stone);
}

/// The ring of a portal: two stacks of heavy blocks and a round top, clear
/// for `half_opening` to both sides and up to `spring` before it curves in.
pub fn portal_ring(mesh: &mut Mesh, origin: Point, half_opening: f32, spring: f32, region: Region) {
    let frame = Frame { origin, angle: 0. };
    let stone = tint(Palette::for_region(region).stone, 0.82);
    let (inner, outer) = (half_opening, half_opening + 0.82);
    let (middle, width) = ((inner + outer) / 2., outer - inner);
    const COURSES: usize = 5;
    let foot = 0.34;
    let course = (spring - foot) / COURSES as f32;
    for side in [-1., 1.] {
        // The footing reaches into sloping ground.
        frame.block(
            mesh,
            [side * (middle + 0.08), -0.6, 0.],
            [width + 0.16, foot + 0.6, 1.06],
            tint(stone, 0.8),
        );
        let core = [width - 0.08, spring - foot, 0.74];
        frame.block(mesh, [side * middle, foot, 0.], core, tint(stone, 0.4));
        for i in 0..COURSES {
            let odd = i % 2 == 1;
            frame.block(
                mesh,
                [side * middle, foot + i as f32 * course, 0.],
                [
                    width - if odd { 0.05 } else { 0. },
                    course - 0.016,
                    if odd { 0.78 } else { 0.84 },
                ],
                tint(stone, if odd { 1.08 } else { 0.94 }),
            );
        }
    }
    arch(mesh, frame, spring, [inner, outer], 0.84, stone);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portal_ring_leaves_its_opening_clear() {
        let mut mesh = Mesh::default();
        portal_ring(&mut mesh, [0.; 3], 1.7, 2.2, Region::Meadow);
        for [x, y, _] in mesh.positions.as_chunks::<3>().0 {
            let r = if *y > 2.2 { x.hypot(y - 2.2) } else { x.abs() };
            assert!(r >= 1.7 - 1e-3, "{x} {y}");
        }
    }
}
