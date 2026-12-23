use super::*;

/// A masonry deck in a frame whose length follows the direction of ascent.
/// Its paved surface is tessellated on the exact collision plane, so the
/// decorative bands also work on steep, impassable faces.
pub struct PavedDeck {
    pub origin: [f32; 2],
    pub length: f32,
    pub width: f32,
    pub direction: u8,
    pub bottom: f32,
    pub low: f32,
    pub high: f32,
}

impl PavedDeck {
    fn top(&self, u: f32) -> f32 {
        self.low + (self.high - self.low) * u / self.length
    }

    fn point(&self, u: f32, v: f32, y: f32) -> Point {
        let [x, z] = self.origin;
        match self.direction {
            0 => [x + u, y, z + v],
            1 => [x - u, y, z - v],
            2 => [x - v, y, z + u],
            _ => [x + v, y, z - u],
        }
    }

    fn paving_axis(size: f32) -> Vec<(f32, f32, u8)> {
        let border = (size * 0.11).min(0.18);
        let inner = size - 2. * border;
        let count = (inner / 0.85).ceil() as usize;
        let mut strips = vec![(0., border * 0.66, 2), (border * 0.66, border, 3)];
        let span = inner / count as f32;
        for i in 0..count {
            let a = border + span * i as f32;
            let b = border + span * (i + 1) as f32;
            let gap = if i + 1 == count { 0. } else { 0.018 };
            strips.push((a, b - gap, 0));
            if gap > 0. {
                strips.push((b - gap, b, 1));
            }
        }
        strips.extend([
            (size - border, size - border * 0.66, 3),
            (size - border * 0.66, size, 2),
        ]);
        strips
    }

    pub fn pave(&self, mesh: &mut Mesh, stone: Color, rng: &mut Random) {
        if self.length <= 0. || self.width <= 0. || self.high < self.low || self.low < self.bottom {
            return;
        }
        let across = Self::paving_axis(self.width);
        for (u0, u1, a) in Self::paving_axis(self.length) {
            for &(v0, v1, b) in &across {
                let (color, surface) = match a.max(b) {
                    3 => (DEEP_TEAL, Surface::Roof),
                    2 => (tint(stone, 1.13), Surface::Masonry),
                    1 => (tint(stone, 0.62), Surface::Masonry),
                    _ => (tint(stone, rng.range(0.85, 1.11)), Surface::Masonry),
                };
                let top = |u, v| self.point(u, v, self.top(u));
                let points = [top(u0, v0), top(u0, v1), top(u1, v1), top(u1, v0)];
                mesh.face_as(&points, color, surface);
            }
        }
        let corners = [
            [0., 0.],
            [self.length, 0.],
            [self.length, self.width],
            [0., self.width],
        ];
        // Each side has a shadowed skirt, masonry courses and a contrasting
        // cornice. Courses taper to the ramp's low edge as its height vanishes.
        for i in 0..4 {
            let [u0, v0] = corners[i];
            let [u1, v1] = corners[(i + 1) % 4];
            let span = (u1 - u0).hypot(v1 - v0);
            let count = (span / 1.1).ceil() as usize;
            // Bridge piers have slightly recessed shafts underneath the deck.
            // Cornices remain on the collision box and its walkable plane.
            let pier = self.bottom < 0. && self.low == self.high && self.high - self.bottom >= 2.;
            let (inward_u, inward_v) = (-(v1 - v0) / span, (u1 - u0) / span);
            let course_count = ((self.high - self.bottom) / 0.4).ceil().max(1.) as usize;
            for row in 0..course_count {
                let a = 0.87 * row as f32 / course_count as f32;
                let b = 0.87 * (row + 1) as f32 / course_count as f32;
                for column in 0..count {
                    let t0 = column as f32 / count as f32;
                    let t1 = (column + 1) as f32 / count as f32;
                    let stone_color = tint(stone, rng.range(0.60, 0.91));
                    let face = |mesh: &mut Mesh, t0: f32, t1: f32, a: f32, b: f32, color: Color| {
                        let at = |t: f32, f: f32| {
                            let (u, v) = (u0 + (u1 - u0) * t, v0 + (v1 - v0) * t);
                            let inset = if pier && f <= 0.87 { 0.012 } else { 0. };
                            self.point(
                                u + inward_u * inset,
                                v + inward_v * inset,
                                self.bottom + (self.top(u) - self.bottom) * f,
                            )
                        };
                        let points = [at(t0, a), at(t0, b), at(t1, b), at(t1, a)];
                        if points[0] == points[1] && points[2] == points[3] {
                            return;
                        }
                        if points[0] == points[1] {
                            mesh.face(&[points[0], points[2], points[3]], color);
                        } else if points[2] == points[3] {
                            mesh.face(&points[..3], color);
                        } else {
                            mesh.face(&points, color);
                        }
                    };
                    let seam = (0.018 / span).min((t1 - t0) * 0.25);
                    let joint = (b - a) * 0.055;
                    face(mesh, t0, t1 - seam, a, b - joint, stone_color);
                    face(mesh, t1 - seam, t1, a, b - joint, tint(stone, 0.43));
                    face(mesh, t0, t1, b - joint, b, tint(stone, 0.40));
                    if row + 1 == course_count {
                        mesh.with_surface(Surface::Metal, |mesh| {
                            face(mesh, t0, t1, 0.87, 0.90, GOLD)
                        });
                        mesh.with_surface(Surface::Roof, |mesh| {
                            face(mesh, t0, t1, 0.90, 0.95, DEEP_TEAL)
                        });
                        face(mesh, t0, t1, 0.95, 1., tint(stone, 1.08));
                    }
                }
            }
            if pier {
                // An arched recess in each bridge pier, drawn on the exact
                // outside plane rather than above the stepping surface.
                let at = |t: f32, y: f32| self.point(u0 + (u1 - u0) * t, v0 + (v1 - v0) * t, y);
                let base = self.bottom + (self.high - self.bottom) * 0.12;
                let spring = self.bottom + (self.high - self.bottom) * 0.56;
                let inner = 0.21;
                let outer = 0.27;
                let rise = (span * 0.40).min((self.high - self.bottom) * 0.14);
                let mut panel = vec![at(0.5 - inner, base), at(0.5 + inner, base)];
                for j in 0..=8 {
                    let a = std::f32::consts::PI * j as f32 / 8.;
                    panel.push(at(0.5 + inner * a.cos(), spring + rise * a.sin()));
                }
                panel.reverse();
                mesh.face(&panel, tint(DEEP_TEAL, 0.28));
                for side in [-1., 1.] {
                    let lo = 0.5 + side * inner;
                    let hi = 0.5 + side * outer;
                    mesh.face(
                        &[at(lo, base), at(lo, spring), at(hi, spring), at(hi, base)],
                        tint(stone, 1.17),
                    );
                }
                for j in 0..8 {
                    let a = std::f32::consts::PI * j as f32 / 8.;
                    let b = std::f32::consts::PI * (j + 1) as f32 / 8.;
                    let arc = |theta: f32, outer_edge: bool| {
                        let radius = if outer_edge { outer } else { inner };
                        at(
                            0.5 + radius * theta.cos(),
                            spring + rise * radius / inner * theta.sin(),
                        )
                    };
                    mesh.face_as(
                        &[arc(a, false), arc(a, true), arc(b, true), arc(b, false)],
                        if j == 3 || j == 4 {
                            GOLD
                        } else {
                            tint(stone, 1.15)
                        },
                        if j == 3 || j == 4 {
                            Surface::Metal
                        } else {
                            Surface::Masonry
                        },
                    );
                }
            }
        }
    }
}
