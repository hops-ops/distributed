//! What a bay leaves behind when it is knocked out: torn edges, broken timbers,
//! and a heap below them.
use super::facade::{Front, COURSE};
use super::works::FAR;
use super::*;
use std::f32::consts::TAU;

/// A player walks through a hole this far to both sides of its middle, from
/// `STEP` over the floor, on which they can stand, up to `HEAD` under the deck.
const CLEAR: f32 = 0.78;
const STEP: f32 = 0.33;
const HEAD: f32 = 0.66;

/// The end of the brick in this row that is closest to `u`, on a wall that is
/// `wide` to both sides. `masonry` in laid.wgsl lays them.
fn joint(u: f32, wide: f32, row: i32) -> f32 {
    let step = 2. * wide / (2. * wide / 0.3375).round();
    let shift = 0.5 * (row & 1) as f32;
    let at = (u + wide) / step - shift;
    let end = match at.fract() {
        t if t < 1. / 3. => 0.,
        t if t < 5. / 6. => 2. / 3.,
        _ => 1.,
    };
    (at.floor() + end + shift) * step - wide
}

/// One number after another between 0 and 1, the same for the same key.
fn dice(mut key: u32) -> impl FnMut() -> f32 {
    move || {
        key = grid::hash32(key.wrapping_add(1));
        grid::unit(key)
    }
}

impl Shop<'_> {
    /// Whether another bay stands where this one ends at `u`.
    pub(super) fn held(&self, p: CitySolid, side: u8, u: f32) -> bool {
        let z = self.front(side).z + 0.5 * WALL;
        let [x, y] = [[u, z], [-z, u], [-u, -z], [z, -u]][usize::from(side)];
        let near = 0.5 * WALL + 0.01;
        let mut found = false;
        self.b.parts(|kind, q| {
            found |= matches!(kind, Part::Wall { .. })
                && q.member != p.member
                && q.base < p.top
                && q.top > p.base
                && (q.x0 - near..q.x1 + near).contains(&x)
                && (q.y0 - near..q.y1 + near).contains(&y)
                && self.state.damage.stands(q.member);
        });
        found
    }

    /// Render and bricks are loose and raw where the next bay was torn off, less so
    /// away from there. This is for all that was built of a bay since `first`, or of
    /// what is left of it.
    pub(super) fn torn(&mut self, p: CitySolid, [a, b]: [f32; 2], side: u8, first: usize) {
        let edges = [(a, 1.), (b, -1.)].map(|(u, way)| {
            let far = u.abs() > self.front(side).wide - WALL - 0.01;
            (!far && !self.held(p, side, u))
                .then(|| (self.point([u, 0., 0.]), self.way([way, 0., 0.])))
        });
        let gone = !self.state.damage.stands(p.member);
        let skin = &mut self.works.solid;
        let places = skin.positions.as_chunks::<3>().0.iter();
        let colors = skin.colors.as_chunks_mut::<4>().0.iter_mut();
        let codes = skin.uv1.as_chunks::<2>().0.iter();
        for ((at, color), code) in places.zip(colors).zip(codes).skip(first) {
            if gone {
                color[3] = 1.;
            }
            // Joinery does not come loose from its paint.
            let of = code[1] as u32 % 32;
            if ![of::BRICKWORK, of::RENDER, of::PLASTER]
                .map(|o| u32::from(o.0))
                .contains(&of)
            {
                continue;
            }
            for (edge, way) in edges.iter().flatten() {
                let far = (at[0] - edge[0]) * way[0] + (at[2] - edge[2]) * way[2];
                color[3] = color[3].max(1. - far / 0.6);
            }
        }
    }

    /// Rows of the wall still hang on to the bays beside a hole, and stand on the
    /// floor. Broken timbers stick out of the deck over it.
    pub(super) fn breach(
        &mut self,
        p: CitySolid,
        [a, b]: [f32; 2],
        side: u8,
        face: Of,
        lining: Of,
    ) {
        let level = city::level(p.member);
        let floor = self.b.floor(level);
        let front = self.front(side);
        let near = self.state.near();
        let frame = self.style == Style::Timbered && level > 0;
        // How high a row is, how much longer than the last one it may be, and what
        // both leaves of the wall are.
        let (high, step, thick, of) = if frame {
            (0.072, 0.3, 0.03, of::WOOD)
        } else if self.b.trade == Trade::Hall {
            (0.312, 0.4, 0.5 * WALL, of::STONE)
        } else {
            (COURSE, 0.1125, 0.5 * WALL, of::BRICK)
        };
        let mut draw = dice(self.b.key ^ u32::from(p.member));
        let (x, half) = (0.5 * (a + b), 0.5 * (b - a));
        let tall = 0.5 * (p.top - p.base);
        let hole = [half, tall];
        let light = self.lamp([x, p.base + tall, front.z], hole, 4. * half * tall);
        self.works.rooms.push(light);
        let rows = (p.base / high).round() as i32..(p.top / high).floor() as i32;
        for (edge, sign) in [(a, 1.), (b, -1.)] {
            let held = self.held(p, side, edge);
            let corner = edge.abs() > front.wide - 0.01;
            for leaf in 0..=usize::from(near) {
                let mut reach = if p.base > floor { 0. } else { half };
                for row in rows.clone() {
                    let h = row as f32 * high;
                    let low = h - floor + high < STEP;
                    if !(low || held) {
                        break;
                    }
                    let free = low || h > p.top - HEAD;
                    // The next row stands on this one, so it reaches little farther.
                    let lean = if free && !low { 1.8 } else { 1. };
                    let most = if free { half } else { half - CLEAR };
                    reach = (reach + step * (lean * draw() - 0.5 * lean.min(1.))).clamp(0.03, most);
                    if low {
                        reach = half * (1. - (h - floor) / STEP * draw());
                    }
                    let mut end = edge + sign * reach;
                    if of.0 == of::BRICK.0 {
                        let on = joint(end, front.wide, row);
                        if (free || (on - x).abs() >= CLEAR) && sign * (on - edge) > 0.03 {
                            end = on;
                        }
                    }
                    let (z, out, of_face) = if leaf == 0 {
                        (front.z, true, face)
                    } else {
                        (front.z + WALL, false, lining)
                    };
                    let top = h + high;
                    let shape = [[edge, h], [end, h], [end, top], [edge, top]];
                    self.lay(&shape, front, (z, out), of_face);
                    let middle = z + if out { 0.5 } else { -0.5 } * thick;
                    self.piece(
                        [0.5 * (edge + end), h, middle],
                        [(end - edge).abs(), high, thick],
                        of,
                        |axis, far| match axis {
                            0 => corner || far == (sign > 0.),
                            1 => near,
                            // Its other leaf may have broken off sooner.
                            _ => near && far == (leaf == 0),
                        },
                    );
                }
            }
        }
        if !near || !self.b.covered(&self.state.damage, level) {
            return;
        }
        for _ in 0..9 {
            let (u, z) = (a + 2. * half * draw(), front.z + WALL * draw());
            let drop = 0.03 + 0.26 * draw() * draw();
            let end = [
                u + 0.3 * (draw() - 0.5),
                p.top - drop,
                z + 0.2 * (draw() - 0.5),
            ];
            self.beam([u, p.top, z], end, 0.018 + 0.03 * draw(), of::WOOD);
        }
        if frame {
            // The posts broke off over the sill, and under the rail.
            for (h, long) in [(p.base, 0.3), (p.top, -0.6)] {
                let u = x + half * (draw() - 0.5);
                let end = [
                    u + 0.1 * (draw() - 0.5),
                    h + long * (0.5 + 0.5 * draw()),
                    0.,
                ];
                let z = front.z + 0.12;
                self.beam([u, h, z], [end[0], end[1], z], 0.15, of::OAK);
            }
        }
    }

    /// Something that broke, turned by the first angle and tilted by the second.
    fn shard(&mut self, [x, y, z]: Point, size: Point, [yaw, tilt]: [f32; 2], of: Of) {
        let ((s, c), (u, v)) = (yaw.sin_cos(), tilt.sin_cos());
        let axes = [[c * v, u, s * v], [-c * u, v, -s * u], [-s, 0., c]].map(|a| self.way(a));
        let lift = 0.5 * (size[1] * v + size[0] * u);
        let middle = self.point([x, y + lift, z]);
        self.works
            .block(middle, size.map(|v| 0.5 * v), axes, of, 0.5, |_, _| true);
    }

    /// Larger pieces share the simulation's footing and bearing height.
    /// A broken cross-section, loose voussoirs and split joists disguise
    /// the stair-shaped collider without hiding the edge of each step.
    pub(super) fn broken_course(&mut self, p: CitySolid) {
        let seed = grid::hash32(self.b.key ^ u32::from(p.member) ^ p.top.to_bits());
        let mut draw = dice(seed);
        let (w, d, h) = (p.x1 - p.x0, p.y1 - p.y0, p.top - p.base);
        let [cx, cz] = [(p.x0 + p.x1) * 0.5, (p.y0 + p.y1) * 0.5];
        let stone = self.b.trade == Trade::Hall || self.style == Style::Ashlar;
        let (bed, slab) = if stone {
            (of::ASHLAR, of::STONE)
        } else {
            (of::BRICKWORK, of::BRICK)
        };
        self.block([cx, p.base, cz], [w - 0.08, h - 0.028, d - 0.08], bed);
        if !self.state.near() {
            return;
        }
        for i in 0..12 {
            let u = (i % 3) as f32 / 3. + 0.17;
            let (x, z) = match i / 3 {
                0 => (p.x0 + u * w, p.y0),
                1 => (p.x0 + u * w, p.y1),
                2 => (p.x0, p.y0 + u * d),
                _ => (p.x1, p.y0 + u * d),
            };
            let n = if i < 6 { 0. } else { 0.25 * TAU };
            let size = (if i < 6 { w } else { d }) * (0.16 + 0.15 * draw());
            self.shard(
                [x, p.base + 0.02 * draw(), z],
                [size, 0.11 + 0.08 * draw(), 0.14 + 0.10 * draw()],
                [n + 0.6 * (draw() - 0.5), 0.08 * draw()],
                if i % 3 == 0 { of::CORE } else { slab },
            );
        }
        // Lay the snapped plank across the exposed tread, flush on top.
        let z = if cz < 0. { p.y1 - 0.16 } else { p.y0 + 0.16 };
        self.beam(
            [p.x0 + 0.055, p.top - 0.036, z],
            [cx + 0.22 * w, p.top - 0.034, z + 0.06],
            0.072,
            of::OAK,
        );
        self.shard(
            [cx + 0.29 * w, p.top - 0.078, z],
            [0.25 * w, 0.066, 0.22],
            [0.07, 0.018],
            slab,
        );
    }

    /// The lowest courses of the walls outlast the storey that came down, some of them.
    pub(super) fn stumps(&mut self, floor: f32) {
        let of = if self.b.trade == Trade::Hall {
            of::ASHLAR
        } else {
            of::BRICKWORK
        };
        let mut draw = dice(self.b.key);
        for side in 0..4 {
            self.turned(side, |s| {
                let Front { wide, z, .. } = s.front(side);
                let mut u = -wide;
                while u < wide {
                    let end = (u + 0.25 + 0.9 * draw()).min(wide);
                    let high = COURSE * (5. * draw()).floor();
                    let foot = [0.5 * (u + end), floor, z + 0.5 * WALL];
                    if high > 0. {
                        s.block(foot, [end - u, high, WALL], of);
                    }
                    u = end;
                }
            });
        }
    }

    /// What fell from around `at` lies within `span` along the wall of a `side`, or
    /// all over the lot.
    pub(super) fn rubble(&mut self, [x, y, z]: Point, span: f32, key: u32, side: Option<u8>) {
        // A wall is already rotated to face the street. Restore its lot
        // orientation to locate the actual decks and openings below it.
        let mut floors = Vec::new();
        if y > 0. {
            let mut lot = self.b;
            lot.turn = (lot.turn + 4 - side.unwrap_or(0)) % 4;
            lot.parts(|kind, p| {
                if matches!(kind, Part::Deck | Part::Gallery | Part::Stair)
                    && p.top <= y + 0.01
                    && self.state.damage.stands(p.member)
                {
                    floors.push(lot.world(p));
                }
            });
        }
        let near = self.state.near();
        let collapse = side.is_none();
        let deep = if collapse { self.b.depth } else { 1.1 };
        let mut draw = dice(key);
        // Dust and crumbs of mortar lie under the pieces.
        let high = if collapse { 0.105 } else { 0.2 };
        if y == 0. {
            self.heap([x, z], [0.55 * span, deep], high, key);
        }
        let hall = self.b.trade == Trade::Hall;
        let frame = self.style == Style::Timbered && y > 0.;
        let (lump, whole) = if hall {
            (of::ASHLAR, ([0.42, 0.2, 0.25], of::STONE))
        } else {
            (of::BRICKWORK, ([0.215, 0.065, 0.102], of::BRICK))
        };
        let coat = matches!(self.style, Style::Render | Style::Timbered);
        let count = match (collapse, near) {
            (true, true) => 900,
            (true, _) => 260,
            (_, true) => 150,
            _ => 34,
        };
        for i in 0..count {
            // Most lies close to where the wall stood, or in the middle of the lot.
            let far = draw() + draw() - 1.;
            let mut along = draw();
            if collapse {
                along = 0.5 * (along + draw());
            }
            let (xx, zz) = (x + 1.1 * span * (along - 0.5), z + deep * far);
            let [u, v] = self.b.point(xx, zz);
            let mut y = floors
                .iter()
                .filter(|p| (p.x0..=p.x1).contains(&u) && (p.y0..=p.y1).contains(&v))
                .map(|p| p.top)
                .fold(0_f32, f32::max);
            let mound = high * (1. - far.abs()) * draw();
            let k = 0.25 + 0.75 * draw();
            let (size, of) = match i % 14 {
                0 => ([0.62 * k, 0.225, 0.215], lump),
                1 | 2 if coat => ([0.3 * k, 0.022, 0.24 * k], of::RENDER.with(self.coat)),
                3 | 4 if frame || collapse => {
                    let way = [
                        0.7 * k * (draw() - 0.5),
                        0.12 * draw(),
                        0.9 * k * (draw() - 0.5),
                    ];
                    y += mound;
                    let from = [xx - way[0], y + 0.04, zz - way[2]];
                    let to = [xx + way[0], y + 0.05 + way[1], zz + way[2]];
                    self.beam(from, to, 0.03 + 0.1 * k * draw(), of::WOOD);
                    continue;
                }
                5 | 7 if collapse => ([0.3 * k, 0.014, 0.2], self.cover().1),
                6 if collapse && i < 260 => {
                    // A joist lies across the heap, one end higher than the other.
                    let (s, c) = (TAU * draw()).sin_cos();
                    let half = 0.7 + 1.1 * draw();
                    let ends = [(-half, 0.1), (half, 0.1 + 0.3 * draw())];
                    let [from, to] = ends.map(|(r, up)| [xx + r * c, y + up, zz + r * s]);
                    self.beam(from, to, 0.13, of::WOOD);
                    continue;
                }
                _ => ([whole.0[0] * k, whole.0[1], whole.0[2]], whole.1),
            };
            // The bigger, the flatter it came to lie, and nobody has to climb it.
            let tilt = (0.09 / size[0]) * draw();
            y += mound.min((STEP - size[1] - size[0] * tilt).max(0.));
            self.shard([xx, y, zz], size, [TAU * draw(), tilt], of);
        }
    }

    /// A low mound that ends `wide` and `deep` from its middle.
    fn heap(&mut self, [x, z]: [f32; 2], [wide, deep]: [f32; 2], high: f32, key: u32) {
        const N: i32 = 10;
        let at = |i: i32, j: i32| {
            let [u, v] = [i, j].map(|i| 2. * i as f32 / N as f32 - 1.);
            // A round one, not quite.
            let [s, t] = [u * (1. - 0.5 * v * v).sqrt(), v * (1. - 0.5 * u * u).sqrt()];
            let bump = grid::unit(grid::mix(key, 3, i, j));
            let h = high * (1. - u * u) * (1. - v * v) * (0.3 + bump);
            // Only the angle decides how far it reaches, so that no face folds over.
            let (a, turn) = (s.atan2(t), TAU * grid::unit(key));
            let out = 0.88 + 0.08 * (3. * a + turn).sin() + 0.04 * (7. * a - turn).sin();
            [x + wide * out * s, h, z + deep * out * t]
        };
        let slope = |i: i32, j: i32| {
            let [l, r, n, f] = [at(i - 1, j), at(i + 1, j), at(i, j - 1), at(i, j + 1)];
            let up = [
                (l[1] - r[1]) / (r[0] - l[0]),
                1.,
                (n[1] - f[1]) / (f[2] - n[2]),
            ];
            let long = up.iter().map(|v| v * v).sum::<f32>().sqrt();
            up.map(|v| v / long)
        };
        for (i, j) in (0..N).flat_map(|i| (0..N).map(move |j| (i, j))) {
            let ring = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
            let corners = ring.map(|(i, j)| {
                let p = at(i, j);
                (self.point(p), [p[0], p[2], p[1]])
            });
            let normals = ring.map(|(i, j)| self.way(slope(i, j)));
            self.works.bent(
                of::RENDER.with(128),
                &corners,
                &normals,
                (2, [FAR; 2]),
                (self.tone, 0.),
            );
        }
    }
}
