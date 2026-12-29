//! Folded container walls and bolted steel baffles. Work in metres along
//! a face so long and short sides turn with the collision box.
use super::*;

/// Freight waiting beyond the yard wall. Only the upper tiers facing
/// the ring need folds, and even the top tier casts short of the track.
pub(super) fn stacks(m: &mut Mesh) {
    for side in [-1., 1.] {
        for (i, (y, tiers)) in [(-11., 2), (-4.6, 3), (10., 2)].into_iter().enumerate() {
            let (x, z) = (side * 29., side * y);
            for level in 0..tiers {
                let h = FLOOR + level as f32 * 2.6;
                let paint = [[0.31, 0.081, 0.03], [0.044, 0.102, 0.145], EDGE][(level + i) % 3];
                slab(m, [x, h + 1.29, z], [2.45, 2.58, 6.12], paint);
                if level > 0 {
                    let mut face = Face {
                        m,
                        origin: [x - side * 1.225, h, z],
                        normal: [-side, 0.],
                        width: 6.12,
                        height: 2.58,
                    };
                    face.ribs(paint);
                    face.rail(0.091, GUNMETAL);
                    face.rail(2.48, tint(paint, 1.25));
                }
            }
        }
    }
}

struct Face<'a> {
    m: &'a mut Mesh,
    origin: Point,
    normal: [f32; 2],
    width: f32,
    height: f32,
}

impl Face<'_> {
    fn at(&self, [u, h, depth]: Point) -> Point {
        let [a, b] = self.normal;
        let [x, y, z] = self.origin;
        [x - b * u + a * depth, y + h, z + a * u + b * depth]
    }

    fn panel(&mut self, at: Point, [width, height, depth]: Point, color: Color) {
        let size = if self.normal[0] == 0. {
            [width, height, depth]
        } else {
            [depth, height, width]
        };
        slab(self.m, self.at(at), size, color);
    }

    fn skin(&mut self, corners: [Point; 4], color: Color) {
        let corners = corners.map(|p| self.at(p));
        self.m.face(&corners, color);
    }

    fn rail(&mut self, at: f32, color: Color) {
        self.panel([0., at, 0.], [self.width, 0.145, 0.108], color);
    }

    fn ribs(&mut self, paint: Color) {
        let (w, h) = (self.width, self.height);
        let count = (w * 3.6).round() as usize;
        let step = w / count as f32;
        for i in 1..count {
            let x = -w * 0.5 + step * i as f32;
            // Open at the top and bottom, where the rails cap the folds.
            let low = 0.108;
            let high = h - 0.10;
            let fold = [(-0.34, 0.), (-0.18, 0.036), (0.18, 0.036), (0.34, 0.)];
            for pair in fold.windows(2) {
                let (a, z) = pair[0];
                let (b, t) = pair[1];
                let (l, r) = (x + step * a, x + step * b);
                self.skin(
                    [[l, low, z], [l, high, z], [r, high, t], [r, low, t]],
                    tint(paint, if z == t { 1.13 } else { 0.68 }),
                );
            }
        }
        let x = w * 0.5 - 0.63;
        self.panel([x, 1.82, 0.041], [0.71, 0.4, 0.015], GUNMETAL);
        self.panel([x, 1.82, 0.05], [0.65, 0.34, 0.01], WHITE);
        for i in 0..5 {
            let width = if i % 2 == 0 { 0.052 } else { 0.026 };
            self.panel(
                [x + (i as f32 - 2.) * 0.102, 1.84, 0.056],
                [width, 0.17, 0.01],
                GUNMETAL,
            );
        }
        self.panel([x, 1.7, 0.056], [0.51, 0.022, 0.01], GUNMETAL);
    }

    fn doors(&mut self, paint: Color) {
        let (w, h) = (self.width, self.height);
        self.panel([0., h * 0.5, 0.], [0.034, h, 0.025], GUNMETAL);
        for side in [-1., 1.] {
            let middle = side * w * 0.25;
            for level in 1..=4 {
                self.panel(
                    [middle, h * level as f32 / 5., 0.],
                    [w * 0.4, 0.19, 0.028],
                    tint(paint, 0.74),
                );
            }
            for offset in [-0.13, 0.13] {
                let latch = middle + w * offset;
                self.panel([latch, h * 0.5, 0.021], [0.043, h - 0.12, 0.042], EDGE);
                for z in [0.23, h * 0.48, h - 0.23] {
                    self.panel([latch, z, 0.033], [0.116, 0.085, 0.034], GUNMETAL);
                }
            }
            self.panel([middle, h * 0.43, 0.042], [w * 0.28, 0.064, 0.027], EDGE);
        }
    }

    fn container(&mut self, long: bool, paint: Color) {
        let (w, h) = (self.width, self.height);
        if long {
            self.ribs(paint);
        } else {
            self.doors(paint);
        }
        self.rail(0.091, GUNMETAL);
        self.rail(h - 0.078, tint(paint, 1.36));
        for side in [-1., 1.] {
            let x = (w * 0.5 - 0.053) * side;
            self.panel([x, h * 0.5, 0.], [0.114, h, 0.091], GUNMETAL);
            for z in [0.102, h - 0.102] {
                self.panel([x, z, 0.039], [0.145, 0.163, 0.038], EDGE);
                self.panel([x, z, 0.06], [0.069, 0.085, 0.016], GUNMETAL);
            }
        }
    }

    fn baffle(&mut self) {
        let (w, h) = (self.width, self.height);
        let count = (w * 2.).round() as usize;
        let step = w / count as f32;
        let lower = h - 0.155;
        self.panel([0., h - 0.09, 0.], [w, 0.13, 0.046], YELLOW);
        for i in 0..count {
            let x = step * i as f32 - w * 0.5 + 0.06;
            self.skin(
                [
                    [x, lower, 0.026],
                    [x + 0.112, h - 0.024, 0.026],
                    [x + 0.34, h - 0.024, 0.026],
                    [x + 0.228, lower, 0.026],
                ],
                GUNMETAL,
            );
        }
        if h < 1. {
            return;
        }
        let panels = (w / 1.45).round() as usize;
        let brace = [0.085, 0.118, 0.136];
        self.rail(0.10, brace);
        for i in 0..=panels {
            let x = (w - 0.123) * (i as f32 / panels as f32 - 0.5);
            self.panel([x, h * 0.5, 0.], [0.11, h, 0.055], brace);
            for y in [0.31, h * 0.48, h - 0.30] {
                self.panel([x, y, 0.028], [0.048, 0.048, 0.016], EDGE);
            }
        }
    }
}

pub(super) fn trim(m: &mut Mesh, b: yard::Block, paint: Color) {
    m.with_surface(Surface::Metal, |m| {
        for [a, c] in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
            let (width, depth) = if a == 0. { (b.w, b.d) } else { (b.d, b.w) };
            let mut face = Face {
                m,
                origin: [b.x + b.w * a * 0.5, b.z, b.y + b.d * c * 0.5],
                normal: [a, c],
                width,
                height: b.h,
            };
            if b.kind == yard::CONTAINER {
                face.container(width > depth, paint);
            } else if width > depth {
                face.baffle();
            }
        }
    });
}
