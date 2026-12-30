//! The walls of a house: bricks, blocks or render around the openings, what
//! frames those, and the windows in them. All of it in the coordinates of one
//! front: along it, up, and into the house.
use super::works::*;
use super::*;

/// How high a course of bricks is, as `laid.wgsl` lays them.
pub(super) const COURSE: f32 = city::STOREY / 42.;
/// How far a window stands back in its wall: half a brick.
const REVEAL: f32 = 0.11;
/// How deep and how wide its frame is.
const FRAME: [f32; 2] = [0.07, 0.055];

/// How a house was built, and dressed up since.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Style {
    Brick,
    Render,
    /// Render between timbers.
    Timbered,
    Ashlar,
}

impl Style {
    pub fn of(b: &Building) -> Self {
        if b.trade == Trade::Hall {
            Self::Ashlar
        } else if b.key & 4 == 0 {
            Self::Brick
        } else if b.key & 8 != 0 {
            Self::Timbered
        } else {
            Self::Render
        }
    }
}

/// The front of a house on one side, turned to face the street.
#[derive(Clone, Copy)]
pub(super) struct Front {
    /// Half its width, its plane, and half its height.
    pub wide: f32,
    pub z: f32,
    pub high: f32,
}

/// A hole in a wall for a window.
#[derive(Clone, Copy)]
struct Opening {
    x: f32,
    half: f32,
    sill: f32,
    /// Where its arch begins, and how far that rises.
    spring: f32,
    rise: f32,
}

impl Opening {
    fn crown(self) -> f32 {
        self.spring + self.rise
    }

    fn radius(self) -> f32 {
        (self.half * self.half + self.rise * self.rise) / (2. * self.rise)
    }

    /// How high it is this far from its middle.
    fn top(self, u: f32) -> f32 {
        if self.rise == 0. {
            return self.spring;
        }
        let r = self.radius();
        self.crown() - r + (r * r - u * u).max(0.).sqrt()
    }

    /// The right half of its head from the spring to the crown, or of an arch
    /// that is `more` wider all around: from its middle, and up.
    fn head(self, steps: usize, more: f32) -> Vec<[f32; 2]> {
        if self.rise == 0. {
            return vec![[self.half, self.spring], [0., self.spring]];
        }
        let r = self.radius();
        let half = (self.half / r).min(1.).asin();
        let half = if self.rise >= self.half {
            std::f32::consts::FRAC_PI_2
        } else {
            half
        };
        let turn = |i| half * (1. - i as f32 / steps as f32);
        let at = |a: f32| {
            [
                (r + more) * a.sin(),
                self.crown() - r + (r + more) * a.cos(),
            ]
        };
        (0..=steps).map(|i| at(turn(i))).collect()
    }
}

impl Shop<'_> {
    pub(super) fn way(&self, [x, h, z]: Point) -> Point {
        let ([x, z], [x0, z0]) = (self.b.point(x, z), self.b.center);
        [x - x0, h, z - z0]
    }

    /// How far something that stands `out` before all four walls goes along this
    /// one: around the corner on the front and the back, and up to those on the
    /// other two.
    pub(super) fn around(&self, side: u8, [a, b]: [f32; 2], out: f32) -> [f32; 2] {
        let wide = self.front(side).wide;
        let end = wide + if side.is_multiple_of(2) { out } else { -out };
        [a, b].map(|u| {
            if u.abs() > wide - WALL - 0.01 {
                end.copysign(u)
            } else {
                u
            }
        })
    }

    pub(super) fn front(&self, side: u8) -> Front {
        let (w, d) = (self.b.width, self.b.depth);
        let (wide, z) = if side.is_multiple_of(2) {
            (w, -d)
        } else {
            (d, -w)
        };
        Front {
            wide,
            z,
            high: 0.5 * self.b.roof(),
        }
    }

    /// Do something with one side of the house turned to the front.
    pub(super) fn turned(&mut self, side: u8, mut build: impl FnMut(&mut Self)) {
        let turn = self.b.turn;
        self.b.turn = (turn + side) % 4;
        build(self);
        self.b.turn = turn;
    }

    /// A block fastened to the front, whose back nobody sees.
    pub(super) fn mount(&mut self, p: Point, size: Point, of: Of) {
        self.piece(p, size, of, |axis, far| axis != 2 || !far);
    }

    /// A face in the plane `z`, toward the street or into the house, with each
    /// corner's place on what it is a part of.
    fn flat(
        &mut self,
        points: &[[f32; 2]],
        (z, out): (f32, bool),
        of: Of,
        place: impl Fn([f32; 2]) -> Point,
        half: [f32; 2],
    ) {
        let corners: Vec<_> = points
            .iter()
            .map(|&p| (self.point([p[0], p[1], z]), place(p)))
            .collect();
        let normal = self.way([0., 0., if out { -1. } else { 1. }]);
        self.works
            .face(of, &corners, normal, (2, half), (self.tone, 0.));
    }

    /// Some of a wall. Its courses run on over the whole front.
    pub(super) fn lay(&mut self, points: &[[f32; 2]], front: Front, (z, out): (f32, bool), of: Of) {
        let place = |[u, h]: [f32; 2]| [u, h - front.high, 0.];
        self.flat(points, (z, out), of, place, [front.wide, front.high]);
    }

    /// A wall around an opening and the arch over it, whose outer edge is `ring`.
    fn pierced(
        &mut self,
        [a, b]: [f32; 2],
        [low, top]: [f32; 2],
        hole: Opening,
        ring: &[[f32; 2]],
        mut lay: impl FnMut(&mut Self, &[[f32; 2]]),
    ) {
        let mut rect = |s: &mut Self, u: [f32; 2], h: [f32; 2]| {
            if h[1] > h[0] + 1e-4 {
                lay(s, &[[u[0], h[0]], [u[1], h[0]], [u[1], h[1]], [u[0], h[1]]]);
            }
        };
        rect(self, [a, b], [low, hole.sill]);
        rect(self, [a, hole.x - hole.half], [hole.sill, hole.spring]);
        rect(self, [hole.x + hole.half, b], [hole.sill, hole.spring]);
        rect(self, [a, b], [ring[ring.len() - 1][1], top]);
        for ends in ring.windows(2) {
            let [p, q] = [ends[0], ends[1]];
            if q[1] < p[1] + 1e-4 {
                continue;
            }
            for (sign, edge) in [(-1., a), (1., b)] {
                let [p, q] = [p, q].map(|[u, h]| [hole.x + sign * u, h]);
                lay(self, &[p, [edge, p[1]], [edge, q[1]], q]);
            }
        }
    }

    /// The bricks or stones over an opening, from its head to `ring`.
    fn arch(&mut self, z: f32, hole: Opening, head: &[[f32; 2]], ring: &[[f32; 2]], of: Of) {
        let last = ring[ring.len() - 1];
        let thick = last[1] - hole.crown();
        // Their joints all point to one place, and its two ends lean by `lean`.
        let (radius, lean, of) = if hole.rise > 0. {
            let r = hole.radius();
            (
                r,
                (ring[1][0] / (r + thick)).clamp(-1., 1.).asin(),
                of.with(FAN),
            )
        } else {
            let slope = (ring[1][0] - hole.half) / thick;
            (hole.half / slope, slope, of.with(FLAT))
        };
        let from = hole.crown() - radius;
        let place = |[u, h]: [f32; 2]| [u - hole.x, h - from, lean];
        for (i, o) in head.windows(2).zip(ring.windows(2)) {
            for sign in [-1., 1.] {
                let shape = [i[0], o[0], o[1], i[1]].map(|[u, h]| [hole.x + sign * u, h]);
                let shape = if i[0] == o[0] {
                    &shape[1..]
                } else {
                    &shape[..]
                };
                self.flat(shape, (z, true), of, place, [radius, radius + thick]);
            }
        }
    }

    /// What one sees of the thickness of a wall within an opening, from one depth
    /// to another.
    fn reveal(&mut self, hole: Opening, head: &[[f32; 2]], [from, to]: [f32; 2], of: Of) {
        let front = self.front(0);
        let mut line = vec![[hole.half, hole.sill]];
        line.extend(head);
        let mut run = hole.sill;
        for ends in line.windows(2) {
            let [p, q] = [ends[0], ends[1]];
            let (du, dh) = (q[0] - p[0], q[1] - p[1]);
            let long = du.hypot(dh);
            if long < 1e-4 {
                continue;
            }
            for sign in [-1., 1.] {
                let place = |z: f32, h: f32| [z - from - front.wide, h - front.high, 0.];
                let at = |[u, h]: [f32; 2], z, run| {
                    (self.point([hole.x + sign * u, h, z]), place(z, run))
                };
                let corners = [
                    at(p, from, run),
                    at(p, to, run),
                    at(q, to, run + long),
                    at(q, from, run + long),
                ];
                let normal = self.way([-sign * dh / long, du / long, 0.]);
                let half = [front.wide, front.high];
                self.works
                    .face(of, &corners, normal, (2, half), (self.tone, 0.));
            }
            run += long;
        }
        let corners = [(-1., from), (1., from), (1., to), (-1., to)].map(|(sign, z)| {
            let u = sign * hole.half;
            (self.point([hole.x + u, hole.sill, z]), [u, z - from, 0.])
        });
        self.works
            .face(of, &corners, [0., 1., 0.], (2, [50.; 2]), (self.tone, 0.));
    }

    /// A bar of a window between two places of its plane.
    pub(super) fn bar(&mut self, ends: [[f32; 2]; 2], wide: f32, out: [f32; 2], of: Of) {
        self.stroke(ends, wide, out, of, |axis, _| axis > 0);
    }

    /// A strip fastened to the front. From across the street nobody sees how
    /// thick it is.
    pub(super) fn strip(&mut self, ends: [[f32; 2]; 2], wide: f32, out: [f32; 2], of: Of) {
        let near = self.state.near();
        self.stroke(
            ends,
            wide,
            out,
            of,
            |axis, far| {
                if axis == 2 {
                    !far
                } else {
                    near
                }
            },
        );
    }

    fn stroke(
        &mut self,
        [p, q]: [[f32; 2]; 2],
        wide: f32,
        [from, to]: [f32; 2],
        of: Of,
        shown: impl Fn(usize, bool) -> bool,
    ) {
        let (du, dh) = (q[0] - p[0], q[1] - p[1]);
        let long = du.hypot(dh);
        if long < 1e-4 {
            return;
        }
        let axes = [
            [du / long, dh / long, 0.],
            [-dh / long, du / long, 0.],
            [0., 0., 1.],
        ];
        let middle = [0.5 * (p[0] + q[0]), 0.5 * (p[1] + q[1]), 0.5 * (from + to)];
        let half = [0.5 * long, 0.5 * wide, 0.5 * (to - from)];
        let (middle, axes) = (self.point(middle), axes.map(|a| self.way(a)));
        self.works.block(middle, half, axes, of, 0., shown);
    }

    /// Frame, bars and panes, `cols` by `rows` of them. The second of two sashes
    /// slides behind the first.
    fn window(&mut self, hole: Opening, head: &[[f32; 2]], z: f32, look: Window) {
        let Window {
            cols,
            rows,
            sash,
            frame,
        } = look;
        let [deep, wide] = FRAME;
        let (x, sill) = (hole.x, hole.sill);
        let depth = [z, z + deep];
        let of = [of::painted(1), of::painted(11), of::painted(2), of::IRON][usize::from(frame)];
        // The rebate buries one face of each outside rail. A flat
        // lintel has one continuous bar across both halves of the bay.
        self.stroke(
            [
                [x - hole.half, sill + 0.5 * wide],
                [x + hole.half, sill + 0.5 * wide],
            ],
            1.3 * wide,
            depth,
            of,
            |axis, far| axis == 2 || (axis == 1 && far),
        );
        if hole.rise == 0. {
            let y = hole.spring - 0.5 * wide;
            self.stroke(
                [[x - hole.half, y], [x + hole.half, y]],
                wide,
                depth,
                of,
                |axis, far| axis == 2 || (axis == 1 && !far),
            );
        }
        for sign in [-1., 1.] {
            let u = x + sign * (hole.half - 0.5 * wide);
            self.stroke(
                [[u, sill], [u, hole.spring]],
                wide,
                depth,
                of,
                |axis, far| axis == 2 || (axis == 1 && far == (sign > 0.)),
            );
            if hole.rise == 0. {
                continue;
            }
            for ends in head.windows(2) {
                let [p, q] = [ends[0], ends[1]].map(|[u, h]| {
                    // Half its width within the opening.
                    let k = 1. - 0.5 * wide / hole.half;
                    let low = hole.spring;
                    if hole.rise > 0. {
                        [x + sign * u * k, low + (h - low) * k]
                    } else {
                        [x + sign * u, h - 0.5 * wide]
                    }
                });
                self.bar([p, q], wide, depth, of);
            }
        }
        let high = (hole.crown() - sill) / f32::from(rows);
        let across = 2. * hole.half / f32::from(cols);
        let thin = [z + 0.4 * deep, z + 0.9 * deep];
        for i in 1..cols {
            let u = -hole.half + across * f32::from(i);
            // Two leaves of a casement meet in the middle.
            let post = !sash && cols == 2;
            let (w, d) = if post { (0.07, depth) } else { (0.022, thin) };
            self.bar([[x + u, sill], [x + u, hole.top(u)]], w, d, of);
        }
        for j in 1..rows {
            let h = sill + high * f32::from(j);
            let reach = if h > hole.spring && hole.rise > 0. {
                let r = hole.radius();
                (r * r - (h - hole.crown() + r).powi(2)).max(0.).sqrt()
            } else {
                hole.half
            };
            let (w, d) = if sash && 2 * j == rows {
                (0.045, depth)
            } else {
                (0.022, thin)
            };
            self.bar([[x - reach, h], [x + reach, h]], w, d, of);
        }
        for i in 0..cols {
            for j in 0..rows {
                let u = [i, i + 1].map(|i| -hole.half + across * f32::from(i));
                let h = [j, j + 1].map(|j| sill + high * f32::from(j));
                let top = u.map(|u| hole.top(u).min(h[1]));
                if top.iter().all(|&t| t <= h[0] + 0.01) {
                    continue;
                }
                let shape = [
                    [x + u[0], h[0].min(top[0])],
                    [x + u[1], h[0].min(top[1])],
                    [x + u[1], top[1]],
                    [x + u[0], top[0]],
                ];
                let middle = [x + 0.5 * (u[0] + u[1]), h[0] + 0.5 * high];
                let place = |[u, h]: [f32; 2]| [u - middle[0], h - middle[1], 0.];
                let own = tone(self.point([middle[0], middle[1], z]));
                let house = std::mem::replace(&mut self.tone, own);
                let half = [0.5 * across, 0.5 * high];
                let glass = z + 0.65 * deep;
                self.flat(&shape, (glass, true), of::PANE, place, half);
                self.flat(&shape, (glass + 0.004, false), of::PANE, place, half);
                self.tone = house;
            }
        }
    }

    /// Curtains, drawn back more or less. `window` in `street.wgsl` paints the
    /// same.
    fn curtains(&mut self, hole: Opening, z: f32) {
        let own = self.hangs(hole);
        let wide = hole.half * (1. - self.open(hole));
        let size = [wide, hole.spring - hole.sill - 0.03, 0.035];
        for sign in [-1., 1.] {
            let u = hole.x + sign * (hole.half - 0.5 * wide);
            // Only the free edge and the two sides of the fabric show.
            self.piece(
                [u, hole.sill + 0.02, z],
                size,
                of::cloth(1 + (own * 3.) as u8),
                |axis, far| axis == 2 || (axis == 0 && far == (sign < 0.)),
            );
        }
    }

    /// How far its curtains are drawn back.
    fn open(&self, hole: Opening) -> f32 {
        0.25 + 0.75 * (self.hangs(hole) * 7.).fract()
    }

    /// Something in this front that shines.
    pub(super) fn lamp(&self, at: Point, half: [f32; 2], power: f32) -> Lamp {
        let [x, _, z] = self.way([0., 0., -1.]);
        Lamp {
            at: self.point(at),
            out: [x, z],
            half,
            power,
        }
    }

    /// What one window has of its own, between 0 and 1.
    fn hangs(&self, hole: Opening) -> f32 {
        tone(self.point([hole.x, hole.sill, 0.])).min(0.999)
    }

    /// A window whose bars, and whose room, are only painted on.
    fn distant(&mut self, hole: Opening, head: &[[f32; 2]], z: f32, look: Window, shop: bool) {
        let mut shape = vec![[-hole.half, hole.sill], [hole.half, hole.sill]];
        shape.extend(head);
        shape.extend(head.iter().rev().skip(1).map(|[u, h]| [-u, *h]));
        for p in &mut shape {
            p[0] += hole.x;
        }
        let half = 0.5 * (hole.crown() - hole.sill);
        let place = |[u, h]: [f32; 2]| [u - hole.x, h - hole.sill - half, hole.rise];
        let bits = look.frame | (look.cols - 1) << 2 | (look.rows - 1) << 4 | u8::from(shop) << 7;
        // The upper half is for windows that stay dark.
        let dark = if self.works.is_lit(hole.sill) {
            0.
        } else {
            0.5
        };
        let own = 0.5 * self.hangs(hole) + dark;
        let house = std::mem::replace(&mut self.tone, own);
        self.flat(
            &shape,
            (z, true),
            of::WINDOW.with(bits),
            place,
            [hole.half, half],
        );
        self.tone = house;
    }
}

/// How a window is parted, and what its frame is painted with: white, green, dark
/// red, or iron.
#[derive(Clone, Copy)]
struct Window {
    cols: u8,
    rows: u8,
    sash: bool,
    frame: u8,
}

/// What kind of bay a wall has.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Bay {
    Blind,
    Clock,
    Shop,
    Hall,
    Window,
}

impl Bay {
    pub fn of(b: &Building, member: u16, side: u8, door: bool, [left, right]: [f32; 2]) -> Self {
        let level = city::level(member);
        let ground = level == 0;
        if door {
            Self::Blind
        } else if b.trade == Trade::Hall
            && level == 1
            && matches!(side, 0 | 3)
            && left < -0.90
            && right > 0.90
        {
            Self::Clock
        } else if ground && b.trade == Trade::Hall {
            Self::Hall
        } else if ground && side == 0 {
            Self::Shop
        } else if side % 2 == 1 && (member.is_multiple_of(3) || (ground && side == 1)) {
            Self::Blind
        } else {
            Self::Window
        }
    }

    /// How much of its width is open, and between which parts of its height.
    pub fn hole(self) -> Option<[f32; 3]> {
        match self {
            Self::Blind | Self::Clock => None,
            Self::Shop => Some([0.81, 0.23, 0.85]),
            Self::Hall => Some([0.61, 0.16, 0.89]),
            Self::Window => Some([0.53, 0.245, 0.818]),
        }
    }
}

impl Shop<'_> {
    /// One bay of a wall. Its extents are exactly the box that one collides with.
    pub(super) fn wall(&mut self, p: CitySolid, side: u8, door: bool, grade: u8) {
        let (a, b) = match side {
            0 => (p.x0, p.x1),
            1 => (p.y0, p.y1),
            2 => (-p.x1, -p.x0),
            _ => (-p.y1, -p.y0),
        };
        let first = self.works.solid.colors.len() / 4;
        self.turned(side, |s| {
            s.bay(p, [a, b], side, door, grade);
            s.torn(p, [a, b], side, first);
            if grade == 3 && !door && !s.state.skyline() {
                let at = [0.5 * (a + b), p.base, s.front(side).z + 0.5 * WALL];
                s.rubble(at, b - a, u32::from(p.member), Some(side));
            }
        });
    }

    fn bay(&mut self, p: CitySolid, [a, b]: [f32; 2], side: u8, door: bool, grade: u8) {
        let front = self.front(side);
        let z = front.z;
        let level = city::level(p.member);
        let ground = level == 0;
        let hall = self.b.trade == Trade::Hall;
        let near = self.state.near();
        let kind = Bay::of(&self.b, p.member, side, door, [a, b]);
        let wall = match self.style {
            Style::Brick => of::BRICKWORK,
            // The bricks of the ground floor show under a later coat.
            Style::Render => of::RENDER.with(self.coat),
            Style::Timbered if ground => of::RENDER.with(self.coat),
            Style::Timbered => of::RENDER.with(self.coat | LATHS),
            Style::Ashlar => of::ASHLAR,
        };
        let bare = wall.with(worse(grade));
        let face = if self.quoins { bare.with(QUOINS) } else { bare };
        let lining = if hall { of::ASHLAR } else { of::PLASTER };
        if grade == 3 {
            if !self.state.skyline() {
                self.breach(p, [a, b], side, face, lining);
            }
            return;
        }
        // The walls on the sides end where this one begins.
        let end = if a.abs() > b.abs() { a } else { b };
        if side.is_multiple_of(2) && end.abs() > front.wide - 0.01 {
            let next = if end < 0. { 3 } else { 1 };
            let (low, top) = (p.base, p.top);
            self.turned(next, |s| {
                let f = s.front(next);
                let u = [f.wide - WALL, f.wide].map(|u| if end < 0. { u } else { -u });
                let shape = [[u[0], low], [u[1], low], [u[1], top], [u[0], top]];
                s.lay(&shape, f, (f.z, true), face);
            });
        }
        let back = z + WALL;
        self.ends(p, [a, b], side);
        let found = self.opening(kind, [a, b], p);
        if let Some((hole, _)) = found {
            // Cloth lets a third of the light through.
            let open = if kind == Bay::Window {
                self.open(hole)
            } else {
                1.
            };
            let half = [hole.half, 0.5 * (hole.spring + hole.rise - hole.sill)];
            let power = 4. * half[0] * half[1] * (0.33 + 0.67 * open);
            let lamp = self.lamp([hole.x, hole.sill + half[1], z], half, power);
            self.works.rooms.push(lamp);
            if self.works.is_lit(hole.sill) {
                self.works.lamps.push(lamp);
            }
        }
        let Some((hole, look)) = found else {
            let shape = [[a, p.base], [b, p.base], [b, p.top], [a, p.top]];
            self.lay(&shape, front, (z, true), face);
            if near {
                self.lay(&shape, front, (back, false), lining);
            }
            self.trim(p, [a, b], side, (kind, None), z);
            if kind == Bay::Clock {
                self.guild_clock([0., p.base + 1.46, z]);
            }
            return;
        };
        if self.state.skyline() {
            let shape = [[a, p.base], [b, p.base], [b, p.top], [a, p.top]];
            self.lay(&shape, front, (z, true), face);
            self.distant(hole, &hole.head(3, 0.), z - 0.02, look, kind == Bay::Shop);
            return;
        }
        let steps = if near { 8 } else { 5 };
        let head = hole.head(steps, 0.);
        let bricks = matches!(self.style, Style::Brick | Style::Ashlar) && kind != Bay::Shop;
        let (head, ring) = if !bricks {
            (head.clone(), head)
        } else if hole.rise > 0. {
            let thick = if hall { 0.312 } else { 0.225 };
            let start = head[0];
            let ring = std::iter::once(start)
                .chain(hole.head(steps, thick))
                .collect();
            (std::iter::once(start).chain(head).collect(), ring)
        } else {
            let top = hole.spring + 4. * COURSE;
            let ring = vec![head[0], [hole.half + 0.09, top], [0., top]];
            (vec![head[0], head[0], head[1]], ring)
        };
        let around = [[a, b], [p.base, p.top]];
        self.pierced(around[0], around[1], hole, &ring, |s, shape| {
            s.lay(shape, front, (z, true), face);
        });
        if bricks {
            self.arch(z, hole, &head, &ring, wall);
        }
        let set = z + REVEAL;
        self.reveal(hole, &head, [z, set], bare);
        if near {
            self.window(hole, &head, set, look);
            if kind == Bay::Window {
                self.curtains(hole, back - 0.03);
            }
            let inner = [set + FRAME[0], back];
            self.reveal(hole, &head, inner, of::PLASTER);
            self.pierced(around[0], around[1], hole, &head, |s, shape| {
                s.lay(shape, front, (back, false), lining);
            });
        } else {
            self.distant(hole, &head, set, look, kind == Bay::Shop);
        }
        self.trim(p, [a, b], side, (kind, Some(hole)), z);
    }

    /// The opening of a bay, on the courses of its wall.
    fn opening(&self, kind: Bay, [a, b]: [f32; 2], p: CitySolid) -> Option<(Opening, Window)> {
        let [share, sill, lintel] = kind.hole()?;
        let at = |t: f32| ((p.base + (p.top - p.base) * t) / COURSE).round() * COURSE;
        let (half, sill, top) = (0.5 * share * (b - a), at(sill), at(lintel));
        let ground = p.base == 0.;
        let rise = match kind {
            Bay::Hall => half,
            Bay::Window if ground && self.style == Style::Brick => 0.36 * half,
            _ => 0.,
        };
        let frame = [0, 0, 1, 2][self.b.key as usize >> 9 & 3];
        let brick = self.style == Style::Brick;
        let (cols, rows, sash) = match kind {
            Bay::Hall => (4, 7, false),
            Bay::Shop => (4, 3, false),
            _ if brick => (3, 4, true),
            _ => (2, 3, false),
        };
        let frame = if kind == Bay::Hall { 3 } else { frame };
        let hole = Opening {
            x: 0.5 * (a + b),
            half,
            sill,
            spring: top - rise,
            rise,
        };
        Some((
            hole,
            Window {
                cols,
                rows,
                sash,
                frame,
            },
        ))
    }

    /// Where the next bay is gone one sees what is in the wall.
    fn ends(&mut self, p: CitySolid, [a, b]: [f32; 2], side: u8) {
        let front = self.front(side);
        let z = front.z;
        for (u, sign) in [(a, -1.), (b, 1.)] {
            if u.abs() > front.wide - 0.01 || self.held(p, side, u) {
                continue;
            }
            let corners = [
                (z, p.base),
                (z + WALL, p.base),
                (z + WALL, p.top),
                (z, p.top),
            ]
            .map(|(v, h)| (self.point([u, h, v]), [v - z, h - front.high, 0.]));
            let normal = self.way([sign, 0., 0.]);
            self.works
                .face(of::CORE, &corners, normal, (2, [50.; 2]), (self.tone, 0.));
        }
        if !self.b.covered(&self.state.damage, city::level(p.member)) {
            let corners = [(a, z), (b, z), (b, z + WALL), (a, z + WALL)]
                .map(|(u, v)| (self.point([u, p.top, v]), [u, v - z, 0.]));
            self.works.face(
                of::CORE,
                &corners,
                [0., 1., 0.],
                (2, [50.; 2]),
                (self.tone, 0.),
            );
        }
    }

    /// What is fastened to a bay: plinth, piers, sills and what frames its window.
    fn trim(
        &mut self,
        p: CitySolid,
        [a, b]: [f32; 2],
        side: u8,
        (kind, hole): (Bay, Option<Opening>),
        z: f32,
    ) {
        let hall = self.b.trade == Trade::Hall;
        let near = self.state.near();
        let level = city::level(p.member);
        let (x, w, top) = (0.5 * (a + b), b - a, p.top);
        let back = z + WALL;
        if self.state.skyline() {
            return;
        }
        if p.base > 2. && level == 0 {
            self.door(side == 0, z, top, hall);
        } else if level == 0 {
            let [u, v] = self.around(side, [a, b], 0.105);
            self.mount(
                [0.5 * (u + v), 0., z],
                [v - u, 0.312, 0.21],
                of::ASHLAR.with(8),
            );
            let shop = kind == Bay::Shop;
            if hall {
                self.mount([a + 0.13, 0.312, z], [0.26, top - 0.312, 0.19], of::ASHLAR);
            }
            if near {
                // The wall to the side is as thick as this one.
                let room = self.front(side).wide - WALL;
                let [u, v] = [a.max(-room), b.min(room)];
                self.block([0.5 * (u + v), 0.03, back], [v - u, 0.58, 0.09], of::PANELS);
                self.block([0.5 * (u + v), 0.605, back], [v - u, 0.065, 0.16], of::WOOD);
                self.block([u + 0.08, 0., back], [0.16, top, 0.15], of::WOOD);
            }
            if shop {
                self.fascia([a, b], z);
                if near && a.abs().max(b.abs()) > self.b.width - 0.02 {
                    self.goods(a, b, z);
                }
            }
        }
        // At the front corners, from the gutter down.
        let end = self.front(side).wide;
        let last = b > end - WALL - 0.01;
        if (side == 1 && a < WALL + 0.01 - end) || (side == 3 && last) {
            let x = (end - 0.3).copysign(a);
            self.downpipe(x, [p.base, top + city::JOIST], z);
        }
        if self.style == Style::Timbered && level > 0 {
            self.timbers([a, b], last, [p.base, top], hole, z);
        }
        let Some(hole) = hole else { return };
        if level > 0 && side == 0 {
            self.balcony(p, [x, hole.sill, z], w);
        }
        let sill = 2. * hole.half + 0.16;
        self.mount(
            [x, hole.sill - 0.119, z - 0.02],
            [sill, 0.119, 0.19],
            if kind == Bay::Shop {
                of::painted(self.paint)
            } else {
                of::STONE
            },
        );
        if near {
            self.block(
                [x, hole.sill - 0.05, back + 0.045],
                [sill, 0.05, 0.18],
                of::WOOD,
            );
        }
        let frame = match (kind, self.style) {
            (Bay::Shop, _) => of::painted(self.paint),
            (_, Style::Render) => of::STONE,
            (_, Style::Timbered) if level > 0 => of::OAK,
            (_, Style::Timbered) => of::STONE,
            _ => return,
        };
        let depth = 0.02 + REVEAL;
        let middle = z - 0.02 + 0.5 * depth;
        let wide = 0.13;
        for sign in [-1., 1.] {
            let u = x + sign * (hole.half + 0.5 * wide - 0.012);
            self.piece(
                [u, hole.sill, middle],
                [wide, hole.spring - hole.sill, depth],
                frame,
                |axis, far| axis == 0 || (axis == 2 && !far),
            );
            if level > 0 && self.shutters && side.is_multiple_of(2) && w > 1.85 {
                let leaf = 0.5 * w - hole.half - wide - 0.02;
                self.piece(
                    [u + sign * 0.5 * (wide + leaf), hole.sill + 0.02, z - 0.045],
                    [leaf, hole.spring - hole.sill - 0.03, 0.045],
                    of::boarded(self.paint),
                    |axis, far| if axis == 2 { !far } else { near },
                );
            }
        }
        let long = 2. * (hole.half + wide) - 0.024;
        self.mount([x, hole.spring - 0.012, middle], [long, 0.17, depth], frame);
    }

    /// The course that stands out all around under the floor at this height.
    pub(super) fn course(&mut self, side: u8, h: f32, of: Of) {
        let Front { wide, z, .. } = self.front(side);
        let [a, b] = self.around(side, [-wide, wide], 0.105);
        self.mount([0., h - 0.219, z + 0.0475], [b - a, 0.237, 0.305], of);
    }

    /// The frame of a timbered house: posts, rails and braces, with their faces a
    /// little before the render.
    fn timbers(
        &mut self,
        [a, b]: [f32; 2],
        last: bool,
        [low, top]: [f32; 2],
        hole: Option<Opening>,
        z: f32,
    ) {
        let out = [z - 0.018, z + 0.04];
        let (x, w) = (0.5 * (a + b), b - a);
        let rail = hole.map_or(low + 0.45 * (top - low), |h| h.sill - 0.119 - 0.08);
        for (h, wide) in [(low + 0.09, 0.18), (rail, 0.16), (top - 0.08, 0.16)] {
            self.strip([[a, h], [b, h]], wide, out, of::OAK);
        }
        // Posts and braces lie a little deeper, as if let into the rails.
        let out = [z - 0.012, z + 0.04];
        self.strip([[a + 0.1, low], [a + 0.1, top]], 0.2, out, of::OAK);
        if last {
            self.strip([[b - 0.1, low], [b - 0.1, top]], 0.2, out, of::OAK);
        }
        let [foot, head] = [low + 0.18, rail - 0.08];
        match hole {
            // A cross of Saint Andrew under the sill.
            Some(_) => {
                for k in [-0.5, 0.5] {
                    let reach = k * (w - 0.3).min(1.1);
                    self.strip([[x - reach, foot], [x + reach, head]], 0.12, out, of::OAK);
                }
            }
            None => {
                let reach = (0.5 * w - 0.25).copysign(x);
                let ends = [[x - reach, foot], [x + reach, top - 0.16]];
                self.strip(ends, 0.17, out, of::OAK);
            }
        }
    }
}
