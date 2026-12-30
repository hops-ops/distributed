//! What masons, joiners and roofers built, in the format of the pieces of a
//! house, so that the same program draws it (`render/ruin/stones.wgsl`).
use super::*;
use crate::architecture::stones::Skin;
use distributed_game_world::masonry::{Material, V3};

/// What a part is made of: the number of its material in `stones.wgsl`, and its
/// paint. Those from 26 up are no `Material`, but surfaces on which the shader
/// lays many pieces (`laid.wgsl`).
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Of(pub u8, pub u8);

impl Of {
    const fn new(material: Material, paint: u8) -> Self {
        Self(material as u8, paint)
    }

    /// The same with more of its paint's bits set.
    pub const fn with(self, bits: u8) -> Self {
        Self(self.0, self.1 | bits)
    }
}

pub(super) mod of {
    use super::{Material::*, Of};
    pub const OAK: Of = Of::new(Oak, 0);
    /// Joinery in a house, and what people walk on or put their hands on.
    pub const WOOD: Of = Of::new(Pine, 5);
    pub const BOARD: Of = Of::new(Pine, 4);
    pub const STONE: Of = Of::new(Limestone, 3);
    pub const GRANITE: Of = Of::new(Granite, 0);
    /// Cast iron under black paint.
    pub const IRON: Of = Of::new(Iron, 64);
    pub const PLASTER: Of = Of::new(Plasterboard, 1);
    pub const SLATE: Of = Of::new(Slate, 0);
    pub const TILE: Of = Of::new(Tile, 0);
    /// A pane that has a street before it.
    pub const PANE: Of = Of::new(Glass, 5);
    /// White glass before a flame.
    pub const LAMP: Of = Of::new(Glass, 1);
    /// Paper over hoops, with a flame in it.
    pub const PAPER: Of = Of::new(Glass, 6);
    /// How a lamp lights the air around it.
    pub const GLOW: Of = Of::new(Glass, 7);
    pub const DIAL: Of = Of::new(Tin, 7);
    /// Bricks and lime, as a wall is inside.
    pub const CORE: Of = Of::new(Concrete, 1);
    pub const BRICKWORK: Of = Of(26, 0);
    /// One by itself.
    pub const BRICK: Of = Of(26, 1);
    pub const ASHLAR: Of = Of(26, 4);
    pub const RENDER: Of = Of(27, 0);
    pub const FLOOR: Of = Of(28, 4);
    pub const PANELS: Of = Of(28, 5);
    pub const COPPER: Of = Of(29, 0);
    pub const BRASS: Of = Of(29, 1);
    pub const SLATES: Of = Of(30, 0);
    pub const TILES: Of = Of(30, 1);
    pub const WINDOW: Of = Of(31, 0);

    /// Red, undyed or blue, from 1 on.
    pub const fn cloth(paint: u8) -> Of {
        Of::new(Glasswool, paint)
    }

    pub const fn painted(paint: u8) -> Of {
        Of::new(Pine, paint)
    }

    /// Boards side by side.
    pub const fn boarded(paint: u8) -> Of {
        Of(28, paint)
    }
}

/// How pieces lie on a wall, in the paint of `BRICKWORK` and `ASHLAR`: around an
/// arch, or as a flat one over a window. Otherwise in courses.
pub(super) const FAN: u8 = 2;
pub(super) const FLAT: u8 = 3;
/// Dressed stones at the corners of a house.
pub(super) const QUOINS: u8 = 64;
/// Render on laths, not on bricks.
pub(super) const LATHS: u8 = 8;
/// How bad it is damaged, from 0 to 2.
pub(super) const fn worse(grade: u8) -> u8 {
    grade << 4
}

/// Where the places on a card that turns to the eye begin, far off any pane.
const CARD: f32 = 1000.;
/// A half extent that no edge of a face comes near.
pub(super) const FAR: f32 = 50.;

/// What shines into a street in the evening: a lamp, or a window of a lit room.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) struct Lamp {
    pub at: Point,
    /// Away from the wall that it is on, or nowhere if light gets out all around.
    pub out: [f32; 2],
    /// Half of its width and of its height.
    pub half: [f32; 2],
    /// How much light it sends out, 1 for a square metre of white wall by day.
    pub power: f32,
}

#[derive(Default)]
pub(crate) struct Works {
    pub solid: Skin,
    pub panes: Skin,
    /// Indices of a continuous street slab in the ordinary masonry mesh.
    pub paving: Option<Range<usize>>,
    pub lamps: Vec<Lamp>,
    /// What lights the rooms: by day windows and holes, in the evening lanterns.
    pub rooms: Vec<Lamp>,
    /// Between the walls of the house that is built now: x, y, x, y, and where
    /// its roof is.
    pub(super) hall: [f32; 5],
    /// Where somebody has a light on in the evening, a bit for each floor.
    pub(super) lit: u32,
    /// The tone of its walls.
    pub(super) tone: f32,
}

/// A corner of a face: where it is, and where on its piece.
pub(super) type Corner = (Point, V3);

fn add(p: V3, v: V3, k: f32) -> V3 {
    std::array::from_fn(|i| p[i] + v[i] * k)
}

fn cross(u: V3, v: V3) -> V3 {
    std::array::from_fn(|i| {
        let (a, b) = ((i + 1) % 3, (i + 2) % 3);
        u[a] * v[b] - u[b] * v[a]
    })
}

fn dot(u: V3, v: V3) -> f32 {
    (0..3).map(|i| u[i] * v[i]).sum()
}

fn norm(v: V3) -> V3 {
    let long = dot(v, v).sqrt().max(1e-9);
    v.map(|v| v / long)
}

/// A number between 0 and 1 that belongs to a place.
pub(super) fn tone([x, y, z]: Point) -> f32 {
    let [x, y, z] = [x, y, z].map(|v| (v * 64.).round() as i32);
    grid::unit(grid::mix(911, y as u32, x, z))
}

impl Works {
    pub(super) fn is_lit(&self, height: f32) -> bool {
        self.lit >> (height / city::STOREY) as u32 & 1 == 1
    }

    /// What the shader calls a room that a place is in: -4, or -3 where it is lit
    /// in the evening. Those of other houses are from -1 to -2 (`Skin::blacken`).
    fn room(&self, [x, y, z]: Point) -> Option<f32> {
        let [x0, z0, x1, z1, top] = self.hall;
        let inside = (x0..x1).contains(&x) && (z0..z1).contains(&z) && (0. ..top).contains(&y);
        inside.then(|| if self.is_lit(y) { -3. } else { -4. })
    }

    /// A flame behind glass or paper, and the air that it lights this far around.
    /// All corners of that card lie in the lamp: `glazing.wgsl` turns it to the eye.
    pub(super) fn flame(&mut self, lamp: Lamp, wide: f32) {
        let card = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]
            .map(|[u, v]| (lamp.at, [CARD + u * wide, CARD + v * wide, 0.]));
        let own = tone(lamp.at);
        self.face(of::GLOW, &card, [0., 1., 0.], (2, [wide; 2]), (own, 0.));
        self.lamps.push(lamp);
    }

    /// A flat face with its corners in order. `across` is which side of its piece
    /// it is: 0 a short end, 1 a narrow side, 2 a wide one, 3 a break.
    pub(super) fn face(
        &mut self,
        of: Of,
        corners: &[Corner],
        normal: V3,
        (across, half): (usize, [f32; 2]),
        (tone, fresh): (f32, f32),
    ) {
        self.bent(of, corners, &[normal], (across, half), (tone, fresh));
    }

    pub(super) fn bent(
        &mut self,
        of: Of,
        corners: &[Corner],
        normals: &[V3],
        (across, half): (usize, [f32; 2]),
        (tone, fresh): (f32, f32),
    ) {
        // A flat face repeats one normal. A curved face has one per corner.
        debug_assert!(normals.len() == 1 || normals.len() == corners.len());
        let normal = normals[0];
        let share = 1. / corners.len() as f32;
        let middle = corners.iter().fold([0.; 3], |m, c| add(m, c.0, share));
        let room = self.room(add(middle, normal, 0.09));
        let skin = if of.0 == of::PANE.0 {
            &mut self.panes
        } else {
            &mut self.solid
        };
        let first = skin.positions.len() as u32 / 3;
        let code = f32::from(of.0) + 32. * f32::from(of.1) + 8192. * (across + 1) as f32;
        for (&(p, q), &n) in corners.iter().zip(normals.iter().cycle()) {
            skin.positions.extend(p);
            skin.normals.extend(n);
            skin.uv.extend([q[0], q[1]]);
            skin.uv1.extend([q[2], code]);
            skin.uv2.extend(half);
            let up = room.unwrap_or(n[1].max(0.));
            skin.colors.extend([tone, p[1], up, fresh]);
        }
        // Two corners may lie in one place, so look at all of it.
        let edge = |c: &Corner| add(c.0, corners[0].0, -1.);
        let area = corners[1..]
            .windows(2)
            .map(|c| dot(cross(edge(&c[0]), edge(&c[1])), normal));
        let turns = area.sum::<f32>() > 0.;
        for i in 1..corners.len() as u32 - 1 {
            let [p, q, r] = [first, first + i, first + i + 1];
            skin.indices
                .extend(if turns { [p, q, r] } else { [p, r, q] });
        }
    }

    /// A box around `middle`: half of its size along each of `axes`. `shown` says
    /// which sides anybody can see.
    pub(super) fn block(
        &mut self,
        middle: Point,
        half: V3,
        axes: [V3; 3],
        of: Of,
        fresh: f32,
        shown: impl Fn(usize, bool) -> bool,
    ) {
        let mut order = [0, 1, 2];
        order.sort_by(|&a, &b| half[b].total_cmp(&half[a]));
        let mut own = tone(middle);
        if of.0 == of::BRICKWORK.0 {
            // From the same kiln as those of the walls: `clay` in laid.wgsl.
            own = ((self.tone * 7.3).fract() + (7. * own).floor()) / 7.3;
        }
        for (across, k) in order.into_iter().enumerate() {
            let mut sides = order.into_iter().filter(|&o| o != k);
            let (a, b) = (sides.next().unwrap(), sides.next().unwrap());
            for far in [false, true] {
                if !shown(k, far) {
                    continue;
                }
                let sign = if far { 1. } else { -1. };
                let corners = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[i, j]| {
                    let mut on = [0.; 3];
                    on[k] = sign * half[k];
                    on[a] = i * half[a];
                    on[b] = j * half[b];
                    let p = (0..3).fold(middle, |p, k| add(p, axes[k], on[k]));
                    (p, order.map(|o| on[o]))
                });
                let normal = axes[k].map(|v| v * sign);
                self.face(
                    of,
                    &corners,
                    normal,
                    (across, [half[a], half[b]]),
                    (own, fresh),
                );
            }
        }
    }

    /// A timber or a rod between two places, this thick on both sides.
    pub(super) fn beam(&mut self, a: Point, b: Point, thick: f32, of: Of) {
        let way = add(b, a, -1.);
        let along = norm(way);
        let level = if along[1].abs() > 0.99 {
            [1., 0., 0.]
        } else {
            [0., 1., 0.]
        };
        let aside = norm(cross(along, level));
        let axes = [along, aside, cross(aside, along)];
        let half = [0.5 * dot(way, way).sqrt(), 0.5 * thick, 0.5 * thick];
        self.block(add(a, way, 0.5), half, axes, of, 0., |_, _| true);
    }

    /// Something round that stands at `foot`: how high and how wide it is from
    /// there on up.
    pub(super) fn turned(&mut self, foot: Point, profile: &[[f32; 2]], sides: usize, of: Of) {
        let own = tone(foot);
        let round = |i: usize| (i as f32 * std::f32::consts::TAU / sides as f32).sin_cos();
        let at = |[h, r]: [f32; 2], i: usize| {
            let (s, c) = round(i);
            let q = [h, r * c, r * s];
            (add(foot, [q[1], q[0], q[2]], 1.), q)
        };
        for ends in profile.windows(2) {
            let [low, high] = [ends[0], ends[1]];
            let lean = (low[1] - high[1]) / (high[0] - low[0]).max(1e-4);
            for i in 0..sides {
                let normals = [i, i + 1].map(|i| {
                    let (s, c) = round(i);
                    norm([c, lean, s])
                });
                let corners = [at(low, i), at(low, i + 1), at(high, i + 1), at(high, i)];
                let normals = [normals[0], normals[1], normals[1], normals[0]];
                let across = if normals[0][0].abs() > normals[0][2].abs() {
                    1
                } else {
                    2
                };
                let half = [FAR, FAR];
                self.bent(of, &corners, &normals, (across, half), (own, 0.));
            }
        }
        let last = profile[profile.len() - 1];
        let lid: Vec<_> = (0..sides).map(|i| at(last, i)).collect();
        self.face(of, &lid, [0., 1., 0.], (0, [last[1]; 2]), (own, 0.));
    }
}
