use super::*;

/// A retaining wall and hand-set paving in a frame whose length follows
/// ascent. All masonry stays within the authoritative footprint and the
/// paving coincides with the exact collision plane.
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

    fn top_tile(&self, mesh: &mut Mesh, u: [f32; 2], v: [f32; 2], color: Color, role: Surface) {
        let at = |u, v| self.point(u, v, self.top(u));
        mesh.face_as(
            &[
                at(u[0], v[0]),
                at(u[0], v[1]),
                at(u[1], v[1]),
                at(u[1], v[0]),
            ],
            color,
            role,
        );
    }

    fn paving(&self, mesh: &mut Mesh, stone: Color, rng: &mut Random) {
        let border = (self.length.min(self.width) * 0.11).min(0.24);
        let inlay = border * 0.18;
        let rising = self.high > self.low;
        let mortar = tint(stone, 0.55);
        let coping = tint(stone, 1.04);
        // Large coping stones wrap the terrace. A narrow glazed reveal
        // separates the coping from the working surface, with no raised lip.
        for u in [[0., border], [self.length - border, self.length]] {
            for v in courses(self.width, 0.92, false, rng) {
                let joint = if v[1] == self.width {
                    0.
                } else {
                    (v[1] - v[0]).min(0.12) * 0.10
                };
                self.top_tile(
                    mesh,
                    u,
                    [v[0], v[1] - joint],
                    tint(coping, rng.range(0.88, 1.06)),
                    Surface::Masonry,
                );
                if joint > 0. {
                    self.top_tile(mesh, u, [v[1] - joint, v[1]], mortar, Surface::Masonry);
                }
            }
        }
        for (edge, trim) in [
            ([0., border - inlay], [border - inlay, border]),
            (
                [self.width - border + inlay, self.width],
                [self.width - border, self.width - border + inlay],
            ),
        ] {
            self.top_tile(
                mesh,
                [border, self.length - border],
                trim,
                blend(tint(stone, 0.68), DEEP_TEAL, 0.32),
                Surface::Roof,
            );
            for u in courses(self.length - 2. * border, 1.02, true, rng) {
                let u = u.map(|x| x + border);
                let joint = if u[1] >= self.length - border - 1e-5 {
                    0.
                } else {
                    (u[1] - u[0]).min(0.12) * 0.10
                };
                self.top_tile(
                    mesh,
                    [u[0], u[1] - joint],
                    edge,
                    tint(coping, rng.range(0.84, 1.06)),
                    Surface::Masonry,
                );
                if joint > 0. {
                    self.top_tile(mesh, [u[1] - joint, u[1]], edge, mortar, Surface::Masonry);
                }
            }
        }
        // Adjacent courses break their joints. Short, transverse pavers on
        // rising stone provide readable traction bands, even on steep ramps.
        let breadth = self.width - 2. * border;
        let run = self.length - 2. * border;
        let pitch = if rising { 0.59 } else { rng.range(0.76, 1.02) };
        for (i, [a, b]) in courses(run, pitch, false, rng).into_iter().enumerate() {
            let u = [a + border, b + border];
            let seam = if b == run {
                0.
            } else {
                (b - a).min(0.16) * 0.10
            };
            let row = if rising && i % 3 == 2 { 0.84 } else { 1. };
            for [a, b] in courses(breadth, if rising { 1.18 } else { 0.98 }, i % 2 != 0, rng) {
                let v = [a + border, b + border];
                let gap = if b == breadth {
                    0.
                } else {
                    (b - a).min(0.16) * 0.10
                };
                self.top_tile(
                    mesh,
                    [u[0], u[1] - seam],
                    [v[0], v[1] - gap],
                    tint(stone, row * rng.range(0.80, 1.07)),
                    Surface::Masonry,
                );
                if gap > 0. {
                    self.top_tile(
                        mesh,
                        [u[0], u[1] - seam],
                        [v[1] - gap, v[1]],
                        mortar,
                        Surface::Masonry,
                    );
                }
            }
            if seam > 0. {
                self.top_tile(
                    mesh,
                    [u[1] - seam, u[1]],
                    [border, self.width - border],
                    mortar,
                    Surface::Masonry,
                );
            }
        }
    }

    pub fn pave(&self, mesh: &mut Mesh, stone: Color, rng: &mut Random) {
        if self.length <= 0. || self.width <= 0. || self.high < self.low || self.low < self.bottom {
            return;
        }
        self.paving(mesh, stone, rng);
        let height = self.high - self.bottom;
        if height <= 0. {
            return;
        }
        let inset = (self.length.min(self.width) * 0.10).min(rng.range(0.10, 0.17));
        let relief = inset * 0.25;
        let back = inset + relief;
        let base = (0.23 / height).clamp(0.10, 0.18);
        let cap = 1. - (0.22 / height).clamp(0.11, 0.20);
        let lip = cap + (1. - cap) * 0.34;
        let coping = cap + (1. - cap) * 0.80;
        let corners = [
            [0., 0.],
            [self.length, 0.],
            [self.length, self.width],
            [0., self.width],
        ];
        for i in 0..4 {
            let side = Side {
                deck: self,
                start: corners[i],
                end: corners[(i + 1) % 4],
                span: if i % 2 == 0 { self.length } else { self.width },
            };
            // The footing and coping define the collision extent. The shaft
            // recedes between them, with rusticated corner quoins and a
            // shadowed mortar bed under the individual stones.
            side.band(
                mesh,
                [0., 1.],
                [0., base * 0.48],
                [0., 0.],
                tint(stone, 0.57),
                Surface::Masonry,
            );
            side.band(
                mesh,
                [0., 1.],
                [base * 0.48, base],
                [0., back],
                tint(stone, 0.75),
                Surface::Masonry,
            );
            side.band(
                mesh,
                [0., 1.],
                [base, cap],
                [back, back],
                tint(stone, 0.46),
                Surface::Masonry,
            );
            side.band(
                mesh,
                [0., 1.],
                [cap, lip],
                [back, inset * 0.38],
                tint(stone, 0.74),
                Surface::Masonry,
            );
            let corner = (0.15 / side.span).min(0.16);
            for (t, fitting) in [
                ([0., corner], true),
                ([corner, 1. - corner], false),
                ([1. - corner, 1.], true),
            ] {
                // The patinated straps retain the corners of the capstones.
                // Their faces are in the coping, entirely below the walk plane.
                let (color, role) = if fitting {
                    (
                        blend(BRONZE, DEEP_TEAL, rng.range(0.25, 0.62)),
                        Surface::Metal,
                    )
                } else {
                    (tint(stone, 0.94), Surface::Masonry)
                };
                side.band(
                    mesh,
                    t,
                    [lip, coping],
                    [inset * 0.38, inset * 0.38],
                    color,
                    role,
                );
            }
            side.band(
                mesh,
                [0., 1.],
                [coping, 1.],
                [inset * 0.38, 0.],
                tint(stone, 1.07),
                Surface::Masonry,
            );
            side.ashlar(mesh, stone, rng, [base, cap], inset, back);
        }
    }
}

/// Broken-joint courses, with the short end stones retained on alternate rows.
fn courses(span: f32, pitch: f32, shifted: bool, rng: &mut Random) -> Vec<[f32; 2]> {
    let count = (span / pitch).ceil().max(1.) as usize;
    let step = span / count as f32;
    let shift = if shifted && count > 1 { 0.5 } else { 0. };
    let mut out = Vec::with_capacity(count + 1);
    let mut start = 0.;
    for i in 0..count {
        let end = (i as f32 + 1. - shift + rng.range(-0.11, 0.11)) * step;
        if end >= span - step * 0.27 {
            break;
        }
        out.push([start, end]);
        start = end;
    }
    out.push([start, span]);
    out
}

struct Side<'a> {
    deck: &'a PavedDeck,
    start: [f32; 2],
    end: [f32; 2],
    span: f32,
}

impl Side<'_> {
    /// Every course uses the same inset rectangle. Retain a rising ramp's
    /// low end on the ground, so its retaining wall vanishes smoothly there.
    fn uv(&self, t: f32, inset: f32) -> [f32; 2] {
        let deck = self.deck;
        let [u, v] = std::array::from_fn(|i| self.start[i] + (self.end[i] - self.start[i]) * t);
        let low = if deck.low == deck.bottom { 0. } else { inset };
        [
            low + (deck.length - low - inset) * u / deck.length,
            inset + (deck.width - 2. * inset) * v / deck.width,
        ]
    }

    fn point(&self, t: f32, f: f32, inset: f32) -> Point {
        let [u, v] = self.uv(t, inset);
        let y = self.deck.bottom + f * (self.deck.top(u) - self.deck.bottom);
        self.deck.point(u, v, y)
    }

    fn height(&self, t: f32, inset: f32) -> f32 {
        self.deck.top(self.uv(t, inset)[0]) - self.deck.bottom
    }

    fn band(
        &self,
        mesh: &mut Mesh,
        t: [f32; 2],
        f: [f32; 2],
        inset: [f32; 2],
        color: Color,
        role: Surface,
    ) {
        let corners = [
            (t[0], f[0], inset[0]),
            (t[0], f[1], inset[1]),
            (t[1], f[1], inset[1]),
            (t[1], f[0], inset[0]),
        ];
        let depth = |i: usize| {
            let (t, f, inset) = corners[i];
            (1. - f) * self.height(t, inset)
        };
        // Anchor the fan below the walk plane. At a ramp toe, anchoring on
        // the ground could create a coplanar triangle beneath the paving.
        let anchor = (0..4)
            .max_by(|&a, &b| depth(a).total_cmp(&depth(b)))
            .unwrap();
        if depth(anchor) <= 1e-7 {
            return;
        }
        let mut points = corners.map(|(t, f, inset)| self.point(t, f, inset));
        points.rotate_left(anchor);
        face(mesh, &points, color, role);
    }

    fn ashlar(
        &self,
        mesh: &mut Mesh,
        stone: Color,
        rng: &mut Random,
        f: [f32; 2],
        inset: f32,
        back: f32,
    ) {
        let pier = self.deck.bottom < 0. && self.deck.high == self.deck.low;
        let height = self.deck.high - self.deck.bottom;
        let rows = (height / if pier { 0.59 } else { 0.43 }).ceil() as usize;
        let rise = height / rows as f32;
        let pitch = if pier { 1.05 } else { rng.range(1.02, 1.34) };
        for row in 0..rows {
            let joint = (rise * 0.07).min(0.012);
            let low = rise * row as f32 + joint;
            let high = rise * (row + 1) as f32 - joint;
            for [a, b] in courses(self.span, pitch, row % 2 != 0, rng) {
                let quoin = a == 0. || b == self.span;
                let joint = ((b - a) * 0.12).min(0.010);
                let start = (a + if a == 0. { 0. } else { joint }) / self.span;
                let end = (b - if b == self.span { 0. } else { joint }) / self.span;
                let front = if quoin {
                    inset * 0.60
                } else {
                    inset * rng.range(0.85, 1.05)
                };
                let lower = |[t, y]: [f32; 2]| y - self.height(t, front) * f[0];
                let upper = |[t, y]: [f32; 2]| self.height(t, front) * f[1] - y;
                // Horizontal bed joints are clipped by the inclined coping
                // and plinth. No tilted courses or exposed holes at the toe.
                let points = clip(
                    &[[start, low], [start, high], [end, high], [end, low]],
                    lower,
                );
                let points = clip(&points, upper);
                if points.len() < 3 {
                    continue;
                }
                let front_points = points
                    .iter()
                    .map(|&[t, y]| self.point(t, y / self.height(t, front).max(1e-6), front))
                    .collect::<Vec<_>>();
                let back_points = points
                    .iter()
                    .map(|&[t, y]| self.point(t, y / self.height(t, front).max(1e-6), back))
                    .collect::<Vec<_>>();
                let shade = if quoin {
                    rng.range(0.86, 1.04)
                } else {
                    rng.range(0.67, 0.89)
                };
                let color = tint(stone, shade);
                face(mesh, &front_points, color, Surface::Masonry);
                for j in 0..front_points.len() {
                    let k = (j + 1) % front_points.len();
                    face(
                        mesh,
                        &[
                            front_points[j],
                            back_points[j],
                            back_points[k],
                            front_points[k],
                        ],
                        tint(color, 0.73),
                        Surface::Masonry,
                    );
                }
            }
        }
    }
}

/// Cut a convex stone by one straight profile line.
fn clip(points: &[[f32; 2]], distance: impl Fn([f32; 2]) -> f32) -> Vec<[f32; 2]> {
    let Some(&last) = points.last() else {
        return Vec::new();
    };
    let mut previous = last;
    let mut a = distance(previous);
    let mut out = Vec::with_capacity(points.len() + 1);
    for &point in points {
        let b = distance(point);
        if (a < 0.) != (b < 0.) {
            out.push(std::array::from_fn(|i| {
                previous[i] + (point[i] - previous[i]) * a / (a - b)
            }));
        }
        if b >= 0. {
            out.push(point);
        }
        previous = point;
        a = b;
    }
    out
}

/// Degenerate end faces at the ground disappear, leaving a properly wound
/// triangle when just one end of a course meets a ramp's toe.
fn face(mesh: &mut Mesh, points: &[Point], color: Color, role: Surface) {
    let Some(&a) = points.first() else {
        return;
    };
    let valid = |i: usize| {
        let b = points[i];
        let c = points[i + 1];
        let normal = cross(add(b, scaled(a, -1.)), add(c, scaled(a, -1.)));
        normal.iter().map(|n| n * n).sum::<f32>() > 1e-12
    };
    let triangles = 1..points.len().saturating_sub(1);
    if triangles.clone().all(valid) {
        mesh.face_as(points, color, role);
    } else {
        for i in triangles.filter(|&i| valid(i)) {
            mesh.face_as(&[a, points[i], points[i + 1]], color, role);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retaining_decks_preserve_the_walk_plane_and_budget() {
        for (length, width, bottom, low, high) in [
            (1.2, 1.2, -4., 0., 0.),
            (3.2, 3.8, 0., 1.2, 1.2),
            (9., 4., 0., 0., 2.2),
            (1.25, 4., 0., 0., 2.2),
        ] {
            let deck = PavedDeck {
                origin: [0.; 2],
                length,
                width,
                direction: 0,
                bottom,
                low,
                high,
            };
            for seed in [4, 27, 50] {
                let mut mesh = Mesh::default();
                deck.pave(
                    &mut mesh,
                    Palette::for_region(Region::Steppe).stone,
                    &mut Random::new(seed),
                );
                let points = mesh.positions.as_chunks::<3>().0;
                assert!(mesh.indices.len() / 3 < 1800);
                for &[u, y, v] in points {
                    assert!((-1e-5..=length + 1e-5).contains(&u));
                    assert!((-1e-5..=width + 1e-5).contains(&v));
                    assert!((bottom - 1e-5..=deck.top(u) + 1e-5).contains(&y));
                }
                let mut area = 0.;
                for &ids in mesh.indices.as_chunks::<3>().0 {
                    let [a, b, c] = ids.map(|i| points[i as usize]);
                    let normal = cross(add(b, scaled(a, -1.)), add(c, scaled(a, -1.)));
                    assert!(normal.iter().map(|x| x * x).sum::<f32>() > 1e-12);
                    if [a, b, c]
                        .iter()
                        .all(|p| (p[1] - deck.top(p[0])).abs() < 1e-5)
                    {
                        assert!(normal[1] > 0., "{length} {width} {bottom} {low} {high} seed {seed}: {a:?} {b:?} {c:?} normal {normal:?}");
                        area += normal[1] * 0.5;
                    }
                }
                assert!(
                    (area - length * width).abs() < 0.0001,
                    "{length}x{width} {low}..{high} seed {seed}, area={area}"
                );
            }
        }
    }

    #[test]
    fn the_retaining_shaft_is_recessed_beneath_full_width_coping() {
        let deck = PavedDeck {
            origin: [0.; 2],
            length: 4.,
            width: 3.,
            direction: 0,
            bottom: 0.,
            low: 1.4,
            high: 1.4,
        };
        let mut mesh = Mesh::default();
        deck.pave(
            &mut mesh,
            Palette::for_region(Region::Meadow).stone,
            &mut Random::new(19),
        );
        let points = mesh.positions.as_chunks::<3>().0;
        // The coping meets the full collider at foot level. Actual relief
        // under it creates distinguishable mortar, stones and corner quoins.
        assert!(points.contains(&[0., 1.4, 0.]));
        let depths = points
            .iter()
            .filter(|p| p[0] > 0.5 && p[0] < 3.5 && p[1] > 0.35 && p[1] < 0.95 && p[2] < 0.25)
            .map(|p| (p[2] * 1000.).round() as i32)
            .collect::<std::collections::BTreeSet<_>>();
        assert!(depths.len() >= 4);
        assert!(depths.iter().all(|d| *d > 0));
        let plate = |shifted| courses(4., 1., shifted, &mut Random::new(19));
        let even = plate(false);
        let odd = plate(true);
        assert_eq!(even.first().unwrap()[0], 0.);
        assert_eq!(odd.last().unwrap()[1], 4.);
        assert!((even[0][1] - odd[0][1]).abs() > 0.4);
    }
}
