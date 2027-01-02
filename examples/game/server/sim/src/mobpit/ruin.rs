//! Buildings of single pieces, each in some of the level rooms.
//! The rules here are where they stand and what their pieces block. What
//! happens to them is up to the authority of the room.
use super::{
    boundary, drainage::BASIN, living::Sites, PitRoomContext, PitRoomLayout, LAYER_PIECE,
    LAYER_SOFT, LAYER_SOLID, SLIM, STONE_STEP, STREET_SOLIDS, TALL, TOUCH,
};
use crate::grid;
use distributed_game::collide::{Collider, Colliders, Ray, RayHit};
use distributed_game_world::masonry::{
    wire::{self, PART},
    Building, Firm, Frame, House, Loose, Piece, Plan, CELL, V3,
};
use std::f32::consts::FRAC_1_SQRT_2;

const RUIN: u32 = 28_403;

/// What stands in a room, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub what: Building,
    /// Its middle.
    pub at: [f32; 2],
    /// By how many quarter turns its front is turned from -y.
    pub turn: u8,
}

impl Site {
    /// Which way a front looks that is turned by so many quarters.
    pub fn facing(turn: u8) -> [f32; 2] {
        [[0., -1.], [1., 0.], [0., 1.], [-1., 0.]][usize::from(turn % 4)]
    }

    /// The ground that it covers: lowest and highest x and y.
    pub fn area(&self) -> [[f32; 2]; 2] {
        let mut half = self.what.size().map(|v| 0.5 * v);
        if self.turn % 2 == 1 {
            half.reverse();
        }
        [-1., 1.].map(|s| std::array::from_fn(|k| self.at[k] + s * half[k]))
    }

    /// The parts of that where nothing grows.
    pub fn covers(&self) -> impl Iterator<Item = [[f32; 2]; 2]> {
        let frame = self.frame(0.);
        self.what.covers().into_iter().map(move |corners| {
            let [[a, b, _], [c, d, _]] = corners.map(|[x, y]| frame.place([x, y, 0.]));
            [[a.min(c), b.min(d)], [a.max(c), b.max(d)]]
        })
    }

    /// Whether something of size `r` is outside of it.
    pub fn clear(&self, [a, b]: [f32; 2], r: f32) -> bool {
        let [[x0, y0], [x1, y1]] = self.area();
        let dx = a - a.clamp(x0, x1);
        let dy = b - b.clamp(y0, y1);
        dx * dx + dy * dy > r * r
    }

    /// Lowest and highest ground below and beside it.
    pub fn relief(&self, ground: impl Fn(f32, f32) -> Option<f32>) -> Option<[f32; 2]> {
        relief(self.area(), ground)
    }

    /// Its pieces, as they were laid. The same key gives the same ones. On a steep bank
    /// it stands in the ground on one side rather than above it on the other.
    pub fn plan(&self, key: u32, ground: impl Fn(f32, f32) -> Option<f32>) -> Option<Plan> {
        let [low, high] = self.relief(ground)?;
        let level = low.min(high - self.what.depth());
        Some(self.what.plan(key, self.frame(level)))
    }

    /// The lattice of its pieces, with level 0 at a height.
    fn frame(&self, level: f32) -> Frame {
        const HALF: f32 = FRAC_1_SQRT_2;
        let [z, w] = [[0., 1.], [HALF, HALF], [1., 0.], [HALF, -HALF]][usize::from(self.turn % 4)];
        let middle = Frame {
            at: [self.at[0], self.at[1], level],
            turn: [0., 0., z, w],
        };
        let [x, y] = self.what.size().map(|v| -0.5 * v);
        Frame::level([x, y, 0.]).on(&middle)
    }
}

/// What a room might have. Near the entrance there is one of each.
fn kind(seed: u32, room: (i32, i32)) -> Option<Building> {
    let roll = grid::mix(seed, RUIN, room.0, room.1);
    // With this number those next to the entrance have little in common.
    let house = || Building::House(House::new(grid::mix(seed, RUIN + 2353, room.0, room.1)));
    Some(match (room, roll % 6, roll >> 29) {
        ((1, 2), ..) => house(),
        ((1, 1), ..) => Building::Shop,
        ((-3, 2), ..) => Building::Temple,
        ((-2, 2), ..) => Building::Castle,
        ((2, 2), ..) => Building::Workshop,
        // The atlas sends people there for something else.
        ((4, -17) | (-22, 15) | (0, -10), ..) => return None,
        (_, 0, _) => Building::Wall,
        (_, 1, _) => Building::Cottage,
        (_, 2, 0..=2) | (_, 3, _) => house(),
        (_, 2, 3 | 4) => Building::Shop,
        (_, 2, 5) => Building::Temple,
        (_, 2, _) => Building::Castle,
        _ => return None,
    })
}

/// The building of a room. It is there first: hills, rocks and everything else
/// keep clear of it. An old wall stands where they left room for one.
pub fn building(seed: u32, room: (i32, i32)) -> Option<Site> {
    if let Some(local) = super::city::block(seed, room) {
        return super::city::cottage(local);
    }
    lot(seed, room).filter(|_| {
        !super::drainage::offshore_room(seed, room) && super::wonders::look(seed, room).is_none()
    })
}

/// Dry and level ground for a building. What keeps one away may depend on the
/// trenches of a room, and those make way for this.
pub(super) fn lot(seed: u32, room: (i32, i32)) -> Option<Site> {
    // Ramps, trenches, homes and obstacles all reserve the same footprint.
    // A dry-site survey can sample hundreds of points. Cache failed lots
    // as well, since those check the most candidates.
    type Lot = ((u32, (i32, i32)), Option<Site>);
    thread_local! {
        static LOTS: [std::cell::Cell<Option<Lot>>; 16] = const {
            [const { std::cell::Cell::new(None) }; 16]
        };
    }
    let key = (seed, room);
    let index = (room.0.rem_euclid(4) + 4 * room.1.rem_euclid(4)) as usize;
    LOTS.with(|lots| {
        if let Some((found, site)) = lots[index].get() {
            if found == key {
                return site;
            }
        }
        let site = survey_lot(seed, room);
        lots[index].set(Some((key, site)));
        site
    })
}

fn survey_lot(seed: u32, room: (i32, i32)) -> Option<Site> {
    let what = kind(seed, room).filter(|&what| what != Building::Wall)?;
    if !super::settled(seed, room)
        || super::portal::temple(room)
        || super::boss_room(seed, super::hood_of(room)) == room
    {
        return None;
    }
    let key = grid::mix(seed, RUIN + 2, room.0, room.1);
    (0..12)
        .map(|i| {
            let roll = |k: u32| grid::unit(grid::hash32(key ^ (4 * i + k)));
            let side = [1, 2].map(|bit| if (key ^ i) & bit == 0 { 1. } else { -1. });
            // The door is toward one of the ways between the doors.
            let turn = if roll(2) < 0.5 {
                1. - side[1]
            } else {
                2. + side[0]
            };
            let mut site = Site {
                what,
                at: [0.; 2],
                turn: turn as u8,
            };
            // Between the ways and the wall of the room, if it is not too large.
            let half = site.area()[1];
            site.at = std::array::from_fn(|k| {
                let [from, to] = [4.7 + half[k], 18. - half[k]];
                let at = 9.4 + 2.2 * roll(k as u32);
                if from > to {
                    0.
                } else {
                    at.clamp(from, to) * side[k]
                }
            });
            site
        })
        .find(|site| {
            // Deep foundations may stand a little lower.
            let deepest = if what.depth() < 0.6 { -0.12 } else { -0.02 };
            let dry = |x, y| super::drainage::survey(seed, room, x, y).depth < deepest;
            let [from, to] = site.area();
            let steps = ((to[0] - from[0]).max(to[1] - from[1]) / 1.6).ceil() as i32;
            (0..=steps).all(|i| {
                (0..=steps).all(|j| {
                    let at = |k: usize, n: i32| {
                        from[k] - 1. + (to[k] - from[k] + 2.) * n as f32 / steps as f32
                    };
                    dry(at(0, i), at(1, j))
                })
            })
        })
}

/// The circle around a building that is kept clear.
pub(super) fn yard(seed: u32, room: (i32, i32)) -> Option<(f32, f32, f32)> {
    let site = building(seed, room)?;
    let [from, to] = site.area();
    let half = [0, 1].map(|k| 0.5 * (to[k] - from[k]));
    let r = (half[0] * half[0] + half[1] * half[1]).sqrt();
    Some((site.at[0], site.at[1], r + site.what.eaves()))
}

/// Where a wall stands in a room, clear of everything else.
pub(super) fn wall(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    others: &Sites,
    ground: impl Fn(f32, f32) -> Option<f32>,
) -> Option<Site> {
    let room = (ctx.x, ctx.y);
    if kind(ctx.seed, room) != Some(Building::Wall)
        || layout.boss
        || !super::upland::upland(ctx.seed, room).level()
        || super::drainage::offshore_room(ctx.seed, room)
        || super::wonders::wood(ctx.seed, room)
        || super::wonders::look(ctx.seed, room).is_some()
    {
        return None;
    }
    let [long, deep] = Building::Wall.size();
    // Beside the ways between the doors.
    let mut best: Option<(f32, Site)> = None;
    for i in 0..48 {
        let key = grid::mix(ctx.seed ^ RUIN, i, ctx.x, ctx.y);
        let roll = |k: u32| grid::unit(grid::hash32(key ^ k.wrapping_mul(0x9e37_79b9)));
        let x = if i & 1 == 0 { 4.6 } else { -4.6 - long }
            + (roll(1) - 0.5) * 2.
            + if i & 1 == 0 { 2.4 } else { -2.4 };
        let y = (6.4 + 8. * roll(2)) * if i & 2 == 0 { 1. } else { -1. };
        let site = Site {
            what: Building::Wall,
            at: [x + 0.5 * long, y + 0.5 * deep],
            turn: 0,
        };
        let area = site.area();
        let [[x0, y0], [x1, y1]] = area;
        let clear = |at, r| site.clear(at, r);
        let apart = |a0: f32, b0: f32, a1: f32, b1: f32, r: f32| {
            a0 > x1 + r || a1 < x0 - r || b0 > y1 + r || b1 < y0 - r
        };
        let free = layout
            .obstacles
            .iter()
            .all(|o| clear([o.x, o.y], o.r + 1.2))
            && layout.mobs.iter().all(|m| clear([m.x, m.y], 1.6))
            && layout
                .ramps
                .iter()
                .all(|r| apart(r.x0, r.y0, r.x1, r.y1, 1.2))
            && layout
                .platforms
                .iter()
                .all(|r| apart(r.x0, r.y0, r.x1, r.y1, 1.2))
            && layout
                .holes
                .iter()
                .all(|r| apart(r.x0, r.y0, r.x1, r.y1, 1.5))
            && layout.portals.iter().all(|p| clear([p.x, p.y], 6.))
            && others.garden.is_none_or(|g| clear(g.center, 4.4))
            && others.smithy.is_none_or(|p| clear(p, 3.4))
            && others.tree.is_none_or(|p| clear(p, 2.6))
            && others.fall.is_none();
        if !free {
            continue;
        }
        let Some([low, high]) = relief(area, &ground) else {
            continue;
        };
        if low < BASIN.level() + 0.15 || high - low > 0.3 {
            continue;
        }
        if best.is_none_or(|(level, _)| high - low < level) {
            best = Some((high - low, site));
        }
    }
    best.map(|b| b.1)
}

/// Lowest and highest ground below and beside an area.
fn relief([from, to]: [[f32; 2]; 2], ground: impl Fn(f32, f32) -> Option<f32>) -> Option<[f32; 2]> {
    const BESIDE: f32 = 0.28;
    let steps: [i32; 2] =
        std::array::from_fn(|k| ((to[k] - from[k] + 2. * BESIDE) / 0.6).round() as i32);
    let mut found = [f32::MAX, f32::MIN];
    for i in 0..=steps[0] {
        for j in 0..=steps[1] {
            let at = |k: usize, n: i32| {
                let part = n as f32 / steps[k] as f32;
                from[k] - BESIDE + (to[k] - from[k] + 2. * BESIDE) * part
            };
            let h = ground(at(0, i), at(1, j))?;
            found = [found[0].min(h), found[1].max(h)];
        }
    }
    Some(found)
}

/// What the pieces of a room come from.
pub fn key(ctx: &PitRoomContext) -> u32 {
    grid::mix(ctx.seed, RUIN + 1, ctx.x, ctx.y)
}

/// The pieces of all that stands in a room, as they were laid, and the seats of the walls
/// around it. Damage is saved by the number of a seat: what is built of pieces from now on
/// comes after the gates in those.
pub fn all(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    sites: &Sites,
    village: &[Option<Site>],
    fenced: u8,
    ground: impl Fn(f32, f32) -> Option<f32>,
) -> (Option<Plan>, boundary::Sides) {
    let mut all = plan(ctx, sites, village, ground);
    let steps = |all: &mut _| super::village::raise(ctx, layout, all);
    let walls = boundary::own(ctx, fenced, &mut all, steps);
    (all, walls)
}

/// The pieces of what a room has a lot for, and then of its
/// [`village`](super::village::sites), by the rank of each.
pub fn plan(
    ctx: &PitRoomContext,
    sites: &Sites,
    village: &[Option<Site>],
    ground: impl Fn(f32, f32) -> Option<f32>,
) -> Option<Plan> {
    let key = key(ctx);
    let mut small: Vec<_> = (1..).zip(village).collect();
    small.sort_by_key(|(_, site)| match site.map(|site| site.what) {
        Some(Building::Village(village)) => village.rank(),
        _ => 0,
    });
    let small = (small.into_iter()).map(|(i, site)| (grid::hash32(key ^ i), site));
    let mut plans = [(key, &sites.ruin)]
        .into_iter()
        .chain(small)
        .filter_map(|(key, site)| site.as_ref()?.plan(key, &ground));
    let mut all = plans.next()?;
    plans.for_each(|plan| all.join(plan));
    Some(all)
}

/// What is lighter than this gives way to a body where it lies (kg).
const LIGHT: f32 = 2.;
/// What the pieces block. One that lies askew blocks a little less than the
/// boxes around it.
pub fn solids(plan: &Plan, standing: &[Piece], loose: &[Loose]) -> Vec<(Collider, f32)> {
    let block = |layer: u32| {
        move |[lo, hi]: [V3; 2]| {
            let solid = Collider::aabb([lo[0], lo[1]], [hi[0], hi[1]], hi[2]);
            (solid.on_layers(layer), lo[2])
        }
    };
    let soft = |p: &Piece| p.seat(plan).gives_way();
    let (easy, hard): (Vec<_>, Vec<_>) = standing.iter().partition(|p| soft(p));
    let mut out = Vec::new();
    for (pieces, layer) in [(hard, LAYER_PIECE), (easy, LAYER_SOFT)] {
        let firm = Firm::of(plan, pieces);
        out.extend(firm.iter().flat_map(|f| f.boxes(plan)).map(block(layer)));
    }
    for lying in loose {
        let mass: f32 = lying.pieces.iter().map(|p| p.mass(plan)).sum();
        let light = mass < LIGHT || lying.pieces.iter().all(soft);
        let less = |[lo, hi]: [V3; 2]| {
            let less = |k: usize| 0.08 * (hi[k] - lo[k]);
            [
                [lo[0] + less(0), lo[1] + less(1), lo[2]],
                [hi[0] - less(0), hi[1] - less(1), hi[2] - less(2)],
            ]
        };
        let layer = if light { LAYER_SOFT } else { LAYER_PIECE };
        out.extend(lying.boxes(plan).into_iter().map(less).map(block(layer)));
    }
    out
}

/// How high the eyes of a player are (m).
pub const EYES: f32 = 1.5;
/// The furthest that somebody hits who looks down at what lies there (m).
const DOWN: f32 = 2.2;
/// How close together a blow feels for what is in the way (m). Nothing there is
/// thinner: one voxel, less what [`solids`] takes off.
const CLOSE: f32 = 0.8 * CELL;

/// Somebody strikes with a blade or a fist.
#[derive(Clone, Copy, Debug)]
pub struct Strike {
    /// Where they stand.
    pub at: V3,
    pub face: f32,
    /// How far up they look, if they aim.
    pub pitch: Option<f32>,
    /// Which cut of the three.
    pub cut: u8,
    /// With a sword, or with bare hands.
    pub sword: bool,
}

/// Where a strike ends.
#[derive(Clone, Copy, Debug)]
pub struct Landing {
    pub hit: RayHit,
    /// Which way it came.
    pub way: V3,
}

/// The solid thing that ends a strike. The authority breaks what is there, and
/// everybody sees the blade stop there.
///
/// Each cut comes in at a height of its own. It gets whatever would keep a body
/// from walking on, the closest first, so that a hole grows until its maker
/// fits through. A player who aims hits what they aim at.
pub fn lands(solids: &Colliders, strike: Strike) -> Option<Landing> {
    let Strike { at, face, .. } = strike;
    // From the middle of the body to the tip or the knuckles (m).
    let reach = if strike.sword { 1.4 } else { 0.95 };
    let (s, c) = face.sin_cos();
    let cast = |up: f32, side: f32, pitch: f32| {
        let way = [c * pitch.cos(), s * pitch.cos(), pitch.sin()];
        let far = (reach / pitch.cos()).clamp(reach, DOWN);
        let from = [at[0] - s * side, at[1] + c * side, at[2] + up];
        let ray = Ray::new(from, way, far).mask(STREET_SOLIDS | LAYER_SOFT | LAYER_SOLID);
        let hit = solids.raycast(&ray)?;
        Some(Landing { hit, way })
    };
    if let Some(pitch) = strike.pitch {
        return cast(EYES, 0., pitch);
    }
    let height = match (strike.sword, strike.cut) {
        (true, 1) => 0.75,
        (true, 2) => 1.1,
        (true, _) => 1.45,
        (false, _) => 1.4,
    };
    // Who steps up needs room for the head there.
    let step = |i: i32| {
        let far = CLOSE * i as f32;
        let on = [at[0] + far * c, at[1] + far * s];
        solids.ground_below(on, at[2] + STONE_STEP + TOUCH, LAYER_PIECE)
    };
    let up = (0..=11).filter_map(step);
    let up = up.map(|g| g.height - at[2]).fold(0., f32::max);
    // A little more than what is in the way, to each side as well: a stone that
    // a blow misses by a hair would stop its maker for good.
    let [low, high, wide] = [STONE_STEP, up + TALL + TOUCH, SLIM + TOUCH];
    let [rows, half] = [high - low, wide].map(|v| (v / CLOSE).ceil() as i32);
    let ups = (0..=rows).map(|i| low + (high - low) * i as f32 / rows as f32);
    let sides = |up| (-half..=half).map(move |i| (up, wide * i as f32 / half as f32));
    std::iter::once(height)
        .chain(ups)
        .flat_map(sides)
        .filter_map(|(up, side)| {
            let land = cast(up, side, 0.)?;
            let off = (up - height).abs() + side.abs();
            Some((land.hit.distance + 0.1 * off, land))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, land)| land)
}

/// What of a room's wall a client has been told.
#[derive(Debug, Clone, Default, PartialEq, distributed_game::GameRecord)]
pub struct PiecesReport {
    /// World seed.
    pub seed: u32,
    /// Room x.
    pub x: i32,
    /// Room y.
    pub y: i32,
    /// Seats whose stones are gone or broken ([`wire::pack_damage`]).
    pub damage: Vec<u8>,
    /// Stones that lie still ([`wire::pack_loose`]).
    pub loose: Vec<u8>,
    /// Damage to the city buildings in the same room.
    pub city: Vec<u8>,
    /// The current parked vehicles, empty for the original layout.
    pub parking: Vec<u8>,
    /// What players built there ([`super::camp::Built`]). Its seats come after all others.
    pub built: Vec<u8>,
}

/// What stands of each [`PART`] of a building, and its [`solids`].
pub(super) type Stands = Vec<(Vec<Piece>, Vec<(Collider, f32)>)>;

impl PiecesReport {
    pub(super) fn of(&self, ctx: &PitRoomContext) -> bool {
        (self.seed, self.x, self.y) == (ctx.seed, ctx.x, ctx.y)
    }

    /// The [`solids`] of what stands. The parts that stand as they `did` keep
    /// theirs: to make all of them takes long.
    pub(super) fn standing<'a>(
        &self,
        plan: &Plan,
        did: &'a mut Stands,
    ) -> impl Iterator<Item = (Collider, f32)> + 'a {
        did.resize_with(plan.seats.len().div_ceil(PART), Default::default);
        let all = wire::unpack_damage(plan, &self.damage);
        let mut left = &all[..];
        for (part, (did, blocks)) in did.iter_mut().enumerate() {
            let here = left.partition_point(|p| usize::from(p.seat) / PART <= part);
            let (stands, rest) = left.split_at(here);
            left = rest;
            if *did != stands {
                (*did, *blocks) = (stands.to_vec(), solids(plan, stands, &[]));
            }
        }
        did.iter().flat_map(|(_, blocks)| blocks).copied()
    }

    pub(super) fn lying(&self, plan: &Plan) -> Vec<(Collider, f32)> {
        solids(plan, &[], &wire::unpack_loose(plan, &self.loose))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{PitInput, PitState, RoomMovement, DEFAULT_SEED, GRAVITY, JUMP_SPEED};
    use super::*;
    use distributed_game_world::masonry::{cottage as house, Material, Seat};

    fn rooms() -> impl Iterator<Item = (PitRoomContext, RoomMovement)> {
        (-6..=6)
            .flat_map(|x| (-6..=6).map(move |y| (x, y)))
            .filter_map(|(x, y)| {
                let context = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                let room = RoomMovement::new(context);
                room.ruin().is_some().then_some((context, room))
            })
    }

    fn is(room: &RoomMovement, what: Building) -> bool {
        // No two houses are the same.
        let kind = std::mem::discriminant::<Building>;
        let ruin = room.sites().ruin;
        ruin.is_some_and(|site| kind(&site.what) == kind(&what))
    }

    fn is_wall((_, room): &(PitRoomContext, RoomMovement)) -> bool {
        is(room, Building::Wall)
    }

    /// A room with its wall, and what is left of it after `gone` is taken out.
    fn breached(gone: impl Fn(V3) -> bool) -> (RoomMovement, [f32; 3]) {
        let (context, mut room) = rooms().find(is_wall).expect("a wall");
        let plan = room.ruin().unwrap().clone();
        let [x, y] = room.sites().ruin.unwrap().area()[0];
        // The grass at its foot.
        let z = super::super::ground(room.ground(), x + 6., y - 1.5).0;
        let standing: Vec<_> = plan
            .built()
            .pieces
            .into_iter()
            .filter(|p| {
                let c = p.center(&plan);
                !gone([c[0] - x, c[1] - y, c[2] - z])
            })
            .collect();
        room.tell(&PiecesReport {
            seed: context.seed,
            x: context.x,
            y: context.y,
            damage: wire::pack_damage(&plan, &standing).concat(),
            loose: Vec::new(),
            city: Vec::new(),
            parking: Vec::new(),
            built: Vec::new(),
        });
        (room, [x, y, z])
    }

    /// Walk toward +y for two seconds from in front of a wall.
    fn walk(room: &RoomMovement, x: f32, y: f32, jump: bool) -> PitState {
        let z = super::super::ground(room.ground(), x, y).0;
        let mut s = PitState {
            x,
            y,
            z,
            ..PitState::default()
        };
        for i in 0..60 {
            let buttons = if jump && i % 2 == 0 {
                PitInput::JUMP
            } else {
                0
            };
            s = room.step(
                s,
                PitInput {
                    my: 127,
                    buttons,
                    ..PitInput::default()
                },
            );
        }
        s
    }

    #[test]
    fn each_building_stands_in_some_rooms() {
        let rooms: Vec<_> = rooms().collect();
        for what in Building::ALL {
            let at = rooms.iter().filter(|(_, r)| is(r, what));
            let at: Vec<_> = at.map(|(c, _)| (c.x, c.y)).collect();
            println!("{what:?} {at:?}");
            assert!((1..30).contains(&at.len()));
        }
    }

    /// Every blow is news to the room and to all who are in it.
    #[test]
    fn a_blow_makes_only_the_part_that_it_hits_anew() {
        let (context, mut room) = rooms().find(|(_, r)| is(r, Building::Shop)).unwrap();
        let plan = room.ruin().unwrap().clone();
        let mut standing = plan.built().pieces;
        standing.remove(3 * PART + 5);
        let news = PiecesReport {
            seed: context.seed,
            x: context.x,
            y: context.y,
            damage: wire::pack_damage(&plan, &standing).concat(),
            ..PiecesReport::default()
        };
        let made = |room: &RoomMovement| -> Vec<_> {
            room.stands
                .iter()
                .map(|(_, blocks)| blocks.as_ptr())
                .collect()
        };
        let before = made(&room);
        room.tell(&news);
        let anew = before.iter().zip(made(&room)).map(|(a, b)| *a != b);
        let anew: Vec<_> = anew.enumerate().filter(|(_, anew)| *anew).collect();
        assert_eq!(anew, [(3, true)]);
        // Whoever comes later finds the same.
        let mut late = RoomMovement::new(context);
        late.tell(&news);
        assert_eq!(late.ground, room.ground);
    }

    #[test]
    fn a_wall_stops_a_player_and_a_hole_lets_them_through() {
        // The high end of the wall.
        let along = 6.;
        let whole = breached(|_| false);
        for jump in [false, true] {
            let ([x, y, _], room) = (whole.1, &whole.0);
            let s = walk(room, x + along, y - 1.5, jump);
            assert!(s.y < y, "{jump} {s:?}");
        }
        let (room, [x, y, z]) = breached(|[a, _, c]| (a - along).abs() < 0.75 && c < 1.75);
        for jump in [false, true] {
            let s = walk(&room, x + along, y - 1.5, jump);
            assert!(s.y > y + 1.5, "{jump} {s:?}");
            assert!(jump || s.z < z + 0.4, "under the stones, not on top: {s:?}");
        }
        // Beside the hole it still holds.
        assert!(walk(&room, x + along - 2.2, y - 1.5, false).y < y);
    }

    #[test]
    fn a_blow_lands_at_the_same_point_for_everybody() {
        let (context, mut room) = rooms().find(is_wall).unwrap();
        let plan = room.ruin().unwrap().clone();
        let [[x0, y], [x1, _]] = room.sites().ruin.unwrap().area();
        let strike = |x: f32, away: f32, cut: u8, sword: bool| {
            let at = [x, y - away, super::super::ground(room.ground(), x, y).0];
            Strike {
                at,
                face: std::f32::consts::FRAC_PI_2,
                pitch: None,
                cut,
                sword,
            }
        };
        let middle = 0.5 * (x0 + x1);
        let solids = room.colliders();
        // Each cut has its height, and hands do not reach as far as a sword.
        let height = |cut, sword| {
            let strike = strike(middle, 0.8, cut, sword);
            lands(&solids, strike).unwrap().hit.point[2] - strike.at[2]
        };
        let heights = [height(1, true), height(2, true), height(3, true)];
        assert!(heights.windows(2).all(|w| w[1] > w[0] + 0.3), "{heights:?}");
        assert!(height(1, false) > 1.3);
        assert!(lands(&solids, strike(middle, 1.25, 2, true)).is_some());
        assert!(lands(&solids, strike(middle, 1.25, 2, false)).is_none());

        let whole = lands(&solids, strike(middle, 0.8, 2, true)).unwrap();
        let gone = |p: &Piece| {
            let c = p.center(&plan);
            (0..3).all(|k| (c[k] - whole.hit.point[k]).abs() < 0.5)
        };
        let standing: Vec<_> = (0..plan.seats.len() as u16)
            .map(|seat| plan.whole(seat))
            .filter(|p| !gone(p))
            .collect();
        let report = PiecesReport {
            seed: context.seed,
            x: context.x,
            y: context.y,
            damage: wire::pack_damage(&plan, &standing).concat(),
            loose: Vec::new(),
            city: Vec::new(),
            parking: Vec::new(),
            built: Vec::new(),
        };
        let strikes = (0..60).map(|i| {
            let x = x0 + (x1 - x0) * i as f32 / 59.;
            strike(x, 0.7, i % 3 + 1, i % 2 == 0)
        });
        let strikes: Vec<_> = strikes.collect();
        let point = |l: Landing| (l.hit.point, l.hit.normal);
        // A client asks once before the news, so that it has to take them in.
        let before = super::super::strike_lands(context, strikes[30]).map(point);
        assert_eq!(before, lands(&solids, strikes[30]).map(point));
        room.tell(&report);
        super::super::tell_pieces(&report);
        // A doorway can deliver the report before the first input replay.
        // A cached terrain grid must never restore the missing stones.
        assert!(super::super::prime_prediction(
            context,
            &room.terrain().heights
        ));
        super::super::PREDICTED_ROOMS.with_borrow(|rooms| {
            assert_eq!(rooms.last().unwrap().ground().len(), room.ground().len());
        });
        let solids = room.colliders();
        let after: Vec<_> = strikes
            .iter()
            .map(|s| lands(&solids, *s).map(point))
            .collect();
        for (strike, after) in strikes.iter().zip(&after) {
            assert_eq!(
                super::super::strike_lands(context, *strike).map(point),
                *after
            );
        }
        assert_ne!(after[30], before, "it goes into the hole");
        assert!(after.iter().flatten().count() > 40);

        // News for a warm room must reach it even while predicting next door.
        let next = PitRoomContext {
            x: context.x + 1,
            ..context
        };
        super::super::pit_step(&Default::default(), &Default::default(), &next, 0.);
        let restored = PiecesReport {
            damage: Vec::new(),
            ..report
        };
        room.tell(&restored);
        super::super::tell_pieces(&restored);
        super::super::PREDICTED_ROOMS.with_borrow(|rooms| {
            let warm = rooms.iter().find(|r| r.context == context).unwrap();
            assert_eq!(warm.ground().len(), room.ground().len());
        });
    }

    /// So that a room with a large building is no slower than others.
    #[test]
    fn a_wall_is_a_few_boxes_and_as_solid_as_its_pieces() {
        let mut most = 0.;
        for what in Building::ALL {
            let plan = what.plan(3, Frame::level([0.; 3]));
            let pieces = plan.built().pieces;
            let mut all = Colliders::new();
            let solids = solids(&plan, &pieces, &[]);
            let count = solids.len();
            for (solid, base) in solids {
                all.push_with_base(solid, base);
            }
            for piece in &pieces {
                let c = piece.center(&plan);
                let hits = [LAYER_PIECE, LAYER_SOFT].map(|layer| {
                    all.overlaps([c[0], c[1]], 0.001, [c[2] - 0.001, c[2] + 0.001], layer)
                });
                let seat = piece.seat(&plan);
                let soft = seat.gives_way();
                // The middle of a worktop with a sink in it is empty.
                let whole = seat.form.is_box() && piece.cells.count() == seat.volume();
                assert!(!whole || hits[usize::from(soft)], "{what:?} {piece:?}");
            }
            println!("{what:?}: {} pieces, {count} boxes", pieces.len());
            most = f32::max(most, pieces.len() as f32 / count as f32);
        }
        assert!(most > 2.5, "{most}");
    }

    #[test]
    fn wool_stops_a_blade_and_no_body() {
        let mut plan = Plan::new(Frame::level([-0.5, 0.5, 0.]));
        plan.seats
            .push(Seat::new([0, 0, 0], [1000, 100, 2400], Material::Glasswool));
        let mut all = Colliders::new();
        for (solid, base) in solids(&plan, &plan.built().pieces, &[]) {
            all.push_with_base(solid, base);
        }
        assert!(!super::super::stones_block(&all, (0., 0.), (0., 1.), 0.));
        let strike = Strike {
            at: [0.; 3],
            face: std::f32::consts::FRAC_PI_2,
            pitch: None,
            cut: 2,
            sword: true,
        };
        assert!(lands(&all, strike).is_some());
    }

    /// Else its maker stays there for good, whatever they do.
    #[test]
    fn a_blow_meets_whatever_stops_a_body() {
        let snap = |v| crate::arena::snap(super::super::POS, v);
        let mut stops = 0;
        for key in 0..15_000 {
            let mut rolls = 0;
            let mut roll = |lo: f32, hi: f32| {
                rolls += 1;
                lo + (hi - lo) * grid::unit(grid::mix(key, RUIN, rolls, 0))
            };
            // A stone somewhere, and one below it to step on. Many are as thin
            // as they get.
            let mut stones = Colliders::new();
            for up in [[0., 2.1], [-0.3, 0.3]] {
                let thin = [0.84, 0.84, 0.92].map(|v| v * CELL);
                let size = thin.map(|v| if roll(0., 1.) < 0.3 { v } else { roll(v, 0.7) });
                let lo = [roll(-0.8, 0.5), roll(-0.8, 0.5), roll(up[0], up[1])];
                let hi: V3 = std::array::from_fn(|k| lo[k] + size[k]);
                let stone = Collider::aabb([lo[0], lo[1]], [hi[0], hi[1]], hi[2]);
                stones.push_with_base(stone.on_layers(LAYER_PIECE), lo[2]);
            }
            let [x, y] = [0; 2].map(|_| snap(roll(-0.2, 0.2)));
            let (face, far) = (roll(-3.1, 3.1), roll(0.01, 0.12));
            let to = (x + far * face.cos(), y + far * face.sin());
            if !super::super::stones_block(&stones, (x, y), to, 0.) {
                continue;
            }
            stops += 1;
            for sword in [false, true] {
                let strike = Strike {
                    at: [x, y, 0.],
                    face,
                    pitch: None,
                    cut: 1,
                    sword,
                };
                let missed = || format!("{key}: {strike:?} {far} {stones:?}");
                assert!(lands(&stones, strike).is_some(), "{}", missed());
            }
        }
        println!("{stops} were stopped");
        assert!(stops > 3_000);
    }

    #[test]
    fn a_head_meets_the_stones_above() {
        let (room, [x, y, _]) = breached(|[a, _, c]| (a - 6.).abs() < 0.9 && c < 2.3);
        let (x, y) = (x + 6., y + 0.28);
        let z = super::super::ground(room.ground(), x, y).0;
        let mut s = PitState {
            x,
            y,
            z,
            ..PitState::default()
        };
        let mut top = z;
        for _ in 0..40 {
            s = room.step(
                s,
                PitInput {
                    buttons: PitInput::JUMP,
                    ..PitInput::default()
                },
            );
            top = top.max(s.z);
        }
        let free = z + JUMP_SPEED * JUMP_SPEED / (2. * GRAVITY);
        assert!(top < free - 0.3 && top > z, "{top} of {free}");
        assert_eq!(s.z, z);
    }

    #[test]
    fn stones_on_the_ground_are_steps() {
        let (room, [x, y, z]) = breached(|[_, _, c]| c > 0.22);
        let s = walk(&room, x + 6., y - 1.5, false);
        assert!(s.y > y + 1.5, "{s:?}");
        // Halfway across, it stood on them.
        let on = super::super::footing(room.ground(), x + 6., y + 0.28, z, 0).0;
        assert!(on > z + 0.05, "{on} {z}");
    }

    #[test]
    fn who_is_caught_in_a_stone_gets_out() {
        let (room, [x, y, z]) = breached(|_| false);
        for dy in [-0.1, 0.28, 0.6] {
            let mut s = PitState {
                x: x + 6.,
                y: y + dy,
                z,
                ..PitState::default()
            };
            for _ in 0..60 {
                s = room.step(
                    s,
                    PitInput {
                        my: if dy < 0. { -127 } else { 127 },
                        ..PitInput::default()
                    },
                );
            }
            assert!(s.y < y - 1. || s.y > y + 1.5, "{dy}: {s:?}");
        }
    }

    /// A room with its building. The points of `gone` are on the building's own
    /// lattice, in metres from its front corner.
    fn home(what: Building, gone: impl Fn(V3) -> bool) -> (RoomMovement, Frame) {
        let (context, mut room) = rooms().find(|(_, r)| is(r, what)).expect("a home");
        let plan = room.ruin().unwrap().clone();
        let on = plan.frames[0];
        let standing: Vec<_> = (0..plan.seats.len() as u16)
            .map(|seat| plan.whole(seat))
            .filter(|p| !gone(on.find(p.center(&plan))))
            .collect();
        room.tell(&PiecesReport {
            seed: context.seed,
            x: context.x,
            y: context.y,
            damage: wire::pack_damage(&plan, &standing).concat(),
            loose: Vec::new(),
            city: Vec::new(),
            parking: Vec::new(),
            built: Vec::new(),
        });
        (room, on)
    }

    /// Walk from one place of a building toward another one, on the lattice of
    /// that.
    fn stroll(room: &RoomMovement, on: &Frame, from: V3, to: [f32; 2]) -> V3 {
        let [a, b] = [from, [to[0], to[1], from[2]]].map(|p| on.place(p));
        let way = [b[0] - a[0], b[1] - a[1]];
        let far = way[0].hypot(way[1]);
        let mut s = PitState {
            x: a[0],
            y: a[1],
            z: super::super::footing(room.ground(), a[0], a[1], a[2], 0).0,
            ..PitState::default()
        };
        for _ in 0..(far / 0.1) as u32 {
            let input = PitInput {
                mx: (way[0] / far * 127.) as i8,
                my: (way[1] / far * 127.) as i8,
                ..PitInput::default()
            };
            s = room.step(s, input);
            if (b[0] - s.x).hypot(b[1] - s.y) < 0.1 {
                break;
            }
        }
        on.find([s.x, s.y, s.z])
    }

    #[test]
    fn a_building_stands_level_and_clear() {
        for (context, room) in rooms().filter(|r| !is_wall(r)) {
            // Those of a village stand on its plots.
            let Some(site) = room.sites().ruin else {
                continue;
            };
            // Who lives in a castle is within its walls.
            let castle = site.what == Building::Castle;
            let height = |x, y| Some(room.ground().terrain()?.height_at([x, y])?.0);
            let [low, high] = relief(site.area(), height).expect("ground");
            assert!(high - low < site.what.depth(), "{context:?} {low} {high}");
            let layout = super::super::pit_room(&context);
            for o in &layout.obstacles {
                assert!(site.clear([o.x, o.y], o.r + 0.8), "{context:?} {o:?}");
            }
            for m in &layout.mobs {
                assert!(castle || site.clear([m.x, m.y], 1.), "{context:?} {m:?}");
            }
            assert!(layout.holes.is_empty());
        }
    }

    fn castles() -> impl Iterator<Item = (PitRoomContext, RoomMovement, Frame)> {
        let all = rooms().filter(|(_, r)| is(r, Building::Castle));
        all.map(|(context, room)| {
            let on = room.ruin().unwrap().frames[0];
            (context, room, on)
        })
    }

    #[test]
    fn a_castle_is_open_toward_every_door_of_its_room() {
        for (context, room, on) in castles() {
            for (from, to) in [
                ([15., -1.], [15., 8.]),
                ([31., 15.], [22., 15.]),
                ([15., 31.], [15., 22.]),
                ([-1., 15.], [8., 15.]),
            ] {
                for (from, to) in [(from, to), (to, from)] {
                    let at = stroll(&room, &on, [from[0], from[1], 0.5], to);
                    let off = (at[0] - to[0]).hypot(at[1] - to[1]);
                    assert!(off < 0.6, "{context:?} {from:?} {to:?} {at:?}");
                }
            }
        }
    }

    #[test]
    fn nobody_appears_in_a_stone_of_a_castle() {
        for (context, room, _) in castles() {
            let solids = room.colliders();
            let layout = super::super::pit_room(&context);
            let players = [-4.5, 4.5].map(|x| [[x, -4.5], [x, 4.5], [0., x * 5.5 / 4.5]]);
            let mobs = layout.mobs.iter().map(|m| ([m.x, m.y], 0.8));
            for (at, r) in players
                .as_flattened()
                .iter()
                .map(|&p| (p, SLIM))
                .chain(mobs)
            {
                let out = solids.push_out(at, r, LAYER_PIECE);
                assert_eq!(out, at, "{context:?}");
            }
        }
    }

    #[test]
    fn the_stairs_of_a_castle_lead_up_to_a_walk_through_its_towers() {
        for (context, room, on) in castles() {
            let way = [
                [4.4, 14.6],
                [4.4, 6.3],
                [3.1, 6.2],
                [2.9, 2.9],
                [6.5, 3.],
                [10., 2.9],
                [10.9, 3.5],
                [19.1, 3.5],
                [20., 2.9],
                [27.1, 2.9],
                [27.1, 6.],
            ];
            let mut at = [way[0][0], way[0][1], 0.5];
            for to in &way[1..] {
                at = stroll(&room, &on, at, *to);
                let off = (at[0] - to[0]).hypot(at[1] - to[1]);
                assert!(off < 0.6, "{context:?} {to:?} {at:?}");
            }
            assert!((at[2] - 5.5).abs() < 0.05, "{context:?} {at:?}");
            // The rooms below are entered from the yard.
            for (from, to) in [([6.2, 6.2], [2.9, 2.9]), ([9.3, 7.], [10.6, 2.9])] {
                let at = stroll(&room, &on, [from[0], from[1], 0.5], to);
                let off = (at[0] - to[0]).hypot(at[1] - to[1]);
                assert!(off < 0.3, "{context:?} {to:?} {at:?}");
            }
        }
    }

    #[test]
    fn a_cottage_is_entered_through_its_door() {
        let (room, on) = home(Building::Cottage, |_| false);
        let plan = room.ruin().unwrap();
        // Its door is where the step is.
        let step = |s: &&Seat| s.at[1..] == [0, 0] && s.size[2] == 70 * house::FLOOR;
        let door = plan.seats.iter().find(step).expect("a step");
        let x = (f32::from(door.at[0]) + 0.5 * f32::from(door.size[0])) * 1e-3;
        let floor = f32::from(house::FLOOR) * CELL;
        let inside = stroll(&room, &on, [x, -1.6, 0.5], [x, 2.4]);
        assert!(inside[1] > 1.9, "{inside:?}");
        assert!((inside[2] - floor).abs() < 0.02, "{inside:?}");
        // Along the room and against each wall.
        let [w, d] = [house::LONG, house::DEEP].map(|v| f32::from(v) * CELL);
        for (to, k, most) in [
            ([w + 1., 2.4], 0, w),
            ([-1., 2.4], 0, 0.),
            ([x, d + 1.], 1, d),
        ] {
            let there = stroll(&room, &on, [x, 2.4, 0.5], to);
            assert!(
                (there[k] - most).abs() < 1.2 && (there[k] - most).abs() > 0.35,
                "{there:?}"
            );
        }
        // Not through the wall beside the door, nor through a window.
        for x in [0.6, 4.3, 5.6] {
            assert!(stroll(&room, &on, [x, -1.6, 0.5], [x, 2.4])[1] < 0., "{x}");
        }
    }

    #[test]
    fn a_house_is_entered_through_its_gate_and_its_door() {
        let mut seen = std::collections::HashSet::new();
        let mut higher = 0;
        for (_, room) in rooms() {
            let Some(Building::House(house)) = room.sites().ruin.map(|site| site.what) else {
                continue;
            };
            let on = room.ruin().unwrap().frames[0];
            // Along the slabs and over the steps into the living room.
            let [from, to] = Building::House(house).covers()[2];
            let x = 0.5 * (from[0] + to[0]);
            let inside = stroll(&room, &on, [x, -1.2, 1.1], [x, 5.]);
            assert!(inside[1] > 4.8, "{inside:?} {house:?}");
            assert!((inside[2] - 1.06).abs() < 0.03, "{inside:?} {house:?}");
            // On into the kitchen, if that is at the front.
            if !house.behind {
                let way = if house.mirrored { -2.7 } else { 2.7 };
                let kitchen = stroll(&room, &on, [x, 5., 1.1], [x + way, 5.]);
                assert!((kitchen[0] - x).abs() > 2.5, "{kitchen:?} {house:?}");
            }
            // And up the stairs, if there are any.
            if house.lift() > 0 {
                let end = 3.58 + 1e-3 * f32::from(house.landing());
                let x = if house.mirrored {
                    house.size()[0] - 0.7
                } else {
                    0.7
                };
                let above = stroll(&room, &on, [x, end - 4.1, 1.1], [x, end + 0.5]);
                let up = 1e-3 * f32::from(house.lift());
                assert!((above[2] - 1.06 - up).abs() < 0.03, "{above:?} {house:?}");
                higher += 1;
            }
            // Not through a fence beside the gate.
            for x in [x - 2.1, x + 2.5] {
                let inside = stroll(&room, &on, [x, -1.2, 1.1], [x, 3.])[1] > 0.1;
                assert_eq!(inside, !house.fenced, "{x} {house:?}");
            }
            seen.insert(house);
        }
        // Hardly any two are the same, and some have a second storey.
        assert!(seen.len() > 5 && higher > 1, "{higher} of {seen:?}");
    }

    #[test]
    fn a_way_out_can_be_hewn_through_a_cottage() {
        // With what stood in front of it.
        let (room, on) = home(Building::Cottage, |[x, y, z]| {
            y > 3.4 && (x - 2.).abs() < 0.8 && z < 1.9 && z > 0.
        });
        let out = stroll(&room, &on, [2., 2.4, 0.5], [2., 6.4]);
        assert!(out[1] > 5.4, "{out:?}");
    }

    #[test]
    fn a_temple_is_entered_up_its_steps() {
        let (_, room) = rooms()
            .find(|(_, r)| is(r, Building::Temple))
            .expect("a temple");
        let on = room.ruin().unwrap().frames[0];
        // From the front between two columns and through the door, then onto the
        // floor from a side and from the back. A frame ends anywhere before a
        // step.
        for off in [0., 0.03, 0.06, 0.09, 0.12, 0.15] {
            for (from, to) in [
                ([4.836, -2. - off], [4.836, 6.4]),
                ([-2. - off, 4.836], [1.3, 4.836]),
                ([4.836, 13.5 + off], [4.836, 10.4]),
            ] {
                let at = stroll(&room, &on, [from[0], from[1], 0.5], to);
                let far = (at[0] - to[0]).hypot(at[1] - to[1]);
                assert!(far < 0.3, "{from:?} {to:?} {at:?}");
                assert!((at[2] - 1.24).abs() < 0.02, "{at:?}");
            }
        }
    }

    #[test]
    fn nobody_has_to_aim_at_the_door_of_a_shop() {
        for (context, room) in rooms().filter(|(_, r)| is(r, Building::Shop)) {
            let on = room.ruin().unwrap().frames[0];
            // From the clear ground around it to anywhere behind the door, and
            // straight in.
            for to in [2.4, 2.75, 3.1] {
                for from in [-0.5, 0.8, 2., 3.4, 4.7, 5.9] {
                    let inside = stroll(&room, &on, [from, -1.6, 0.5], [to, 0.9]);
                    assert!(inside[1] > 0.55, "{context:?} {from} to {to}: {inside:?}");
                }
                let inside = stroll(&room, &on, [to, -1.6, 0.5], [to, 1.6]);
                assert!(inside[1] > 1.2, "{context:?} {to}: {inside:?}");
            }
        }
    }

    #[test]
    fn nobody_gets_caught_on_the_stairs_of_a_shop() {
        let (_, room) = rooms()
            .find(|(_, r)| is(r, Building::Shop))
            .expect("a shop");
        let on = room.ruin().unwrap().frames[0];
        let inside = stroll(&room, &on, [2.75, -0.8, 0.5], [2.75, 2.]);
        assert!(inside[1] > 1.5, "{inside:?}");
        // From the door to their foot, between the window and the newel.
        for y in [0.55, 0.7, 0.85] {
            let foot = stroll(&room, &on, [2.75, 0.7, 0.5], [4.65, y]);
            assert!(foot[0] > 4.4, "{y}: {foot:?}");
        }
        // Up along the rail, in the middle, and along the wall. A player slides
        // along these only if nothing at all sticks out of them.
        for (from, to) in [(4.6, 3.8), (4.7, 4.7), (4.8, 5.6)] {
            let up = stroll(&room, &on, [from, 0.75, 0.5], [to, 5.5]);
            assert!(up[2] > 2.9, "{from}: {up:?}");
        }
    }
}
