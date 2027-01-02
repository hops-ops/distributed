//! What the walls between two rooms are made of. It comes from the signed edge and
//! from the land and the water on both sides of it, so that both rooms know the
//! same.
use super::{
    airfield,
    arms::yard,
    city,
    drainage::survey,
    meadow::{wall_pieces, WallPiece},
    roads,
    ruin::{self, Site},
    upland, PitRoomContext, DOORWAYS, ROOM_SIZE, WALL_THICKNESS,
};
use crate::{arena::HALF, grid};
use distributed_game_world::masonry::{Building, Fence, Gate, Piece, Plan};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Treatment {
    /// Blocks on a plinth.
    Civic,
    /// Blocks in courses.
    Rural,
    /// Field stones, or by the sea a cliff.
    Rock,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub seed: u32,
    pub biome: u8,
    pub sea: f32,
    pub wet: f32,
    pub treatment: Treatment,
}

impl Span {
    /// Whether it is no wall at all, but rock by the sea.
    pub fn is_cliff(&self) -> bool {
        self.treatment == Treatment::Rock && self.sea > 0.25
    }
}

/// Elevation, moisture and biome at a place in a room.
pub fn climate(ctx: &PitRoomContext, owner: (i32, i32), point: [f32; 2]) -> (f32, f32, u8) {
    let local = point.map(|p| (p + HALF) * grid::CELL / ROOM_SIZE);
    let elevation = grid::height(ctx.seed, owner, (local[0], local[1]));
    let moisture = grid::moisture(ctx.seed, owner, (local[0], local[1]));
    (elevation, moisture, grid::biome_of(elevation, moisture))
}

/// What a wall is made of where the land is like this.
pub fn treatment(
    seed: u32,
    biome: u8,
    height: f32,
    moisture: f32,
    sea: f32,
    wet: f32,
) -> Treatment {
    let roll = grid::unit(grid::hash32(seed ^ 8921));
    // High exposed ridges, wetlands and deep woodland carry fractured
    // stone. Dry village and pastoral land retains a human-scale wall.
    let wild = match biome {
        0 => 0.72,
        1 => 0.16,
        2 => 0.55,
        _ => 0.12,
    } + 0.23 * wet
        + 0.15 * ((height - 0.62) / 0.26).clamp(0., 1.)
        + 0.10 * ((moisture - 0.60) / 0.30).clamp(0., 1.);
    if sea > 0.28 {
        if sea < 0.9 && roll > 0.93 {
            Treatment::Rural
        } else {
            Treatment::Rock
        }
    } else if roll < wild.min(0.96) {
        Treatment::Rock
    } else if matches!(biome, 1 | 3) && wet < 0.55 && roll > 0.83 {
        Treatment::Civic
    } else {
        Treatment::Rural
    }
}

/// How the wall is that a piece belongs to. A corner post has none.
pub fn span(ctx: &PitRoomContext, piece: &WallPiece) -> Option<Span> {
    let along_x = piece.width >= piece.depth;
    let length = piece.width.max(piece.depth) as f32;
    if length <= 1. {
        return None;
    }
    let along = if along_x { piece.x } else { piece.y } as f32;
    let edge = if along_x { piece.y } else { piece.x };
    let owner = if along_x {
        (ctx.x, ctx.y.wrapping_sub(i32::from(edge < 0.)))
    } else {
        (ctx.x.wrapping_sub(i32::from(edge < 0.)), ctx.y)
    };
    let salt = 7231 + u32::from(along_x) * 2 + u32::from(along > 0.);
    let seed = grid::mix(ctx.seed, salt, owner.0, owner.1);
    let on_edge = |u, v| if along_x { [u, v] } else { [v, u] };
    let (height, moisture, biome) = climate(ctx, owner, on_edge(along, HALF));
    let next = if along_x {
        (owner.0, owner.1.wrapping_add(1))
    } else {
        (owner.0.wrapping_add(1), owner.1)
    };
    let mut sea = 0.;
    let mut wet = 0.;
    // Survey the banks on both sides of the artificial wall foundation.
    // Coordinates and arithmetic are identical for the opposite owner.
    for dt in [-0.42, -0.21, 0., 0.21, 0.42] {
        let u = along + length * dt;
        for (cell, across) in [(owner, HALF - 1.8), (next, -HALF + 1.8)] {
            let [x, y] = on_edge(u, across);
            let water = survey(ctx.seed, cell, x, y);
            sea += water.sea * 0.1;
            wet += ((water.depth + 0.05) * 4.).clamp(0., 1.) * 0.1;
        }
    }
    Some(Span {
        seed,
        biome,
        sea,
        wet,
        treatment: treatment(seed, biome, height, moisture, sea, wet),
    })
}

/// What stands over the way through a wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateKind {
    Arch,
    Lintel,
}

/// The gate on a side of a room, if there is one, and the biome around it.
pub fn gate(ctx: &PitRoomContext, edge: u8) -> Option<(GateKind, u8)> {
    let (owner, horizontal, salt) = match edge {
        1 => ((ctx.x, ctx.y), false, 7220),
        2 => ((ctx.x.wrapping_sub(1), ctx.y), false, 7220),
        4 => ((ctx.x, ctx.y), true, 7221),
        8 => ((ctx.x, ctx.y.wrapping_sub(1)), true, 7221),
        _ => return None,
    };
    let key = grid::mix(ctx.seed, salt, owner.0, owner.1);
    let on_edge = |along| {
        if horizontal {
            [along, HALF]
        } else {
            [HALF, along]
        }
    };
    let (_, _, biome) = climate(ctx, owner, on_edge(0.));
    let mut river: f32 = 0.;
    let mut sea: f32 = 0.;
    let mut dry = 0;
    let neighbor = if horizontal {
        (owner.0, owner.1.wrapping_add(1))
    } else {
        (owner.0.wrapping_add(1), owner.1)
    };
    for along in [-2.2, 0., 2.2] {
        for (cell, across) in [(owner, HALF - 2.), (owner, HALF), (neighbor, -HALF + 2.)] {
            let [x, y] = if horizontal {
                [along, across]
            } else {
                [across, along]
            };
            let water = survey(ctx.seed, cell, x, y);
            river = river.max(water.flow);
            sea = sea.max(water.sea);
            dry += usize::from(water.depth < 0.);
        }
    }
    // A framed river prospect is a regional landmark in its own right.
    // Deep marine openings and wild ridges otherwise stay mostly bare.
    let roll = grid::unit(grid::hash32(key ^ 151));
    let drawn = |room| super::wonders::look(ctx.seed, room).is_some();
    let kind = if drawn(owner) || drawn(neighbor) || (river > 0.38 && sea < 0.38) {
        GateKind::Arch
    } else if sea > 0.38 {
        (roll < 0.10).then_some(GateKind::Arch)?
    } else if dry >= 6 && matches!(biome, 1 | 3) {
        if roll < 0.24 {
            GateKind::Arch
        } else if roll < 0.52 {
            GateKind::Lintel
        } else {
            return None;
        }
    } else if roll < 0.09 {
        GateKind::Arch
    } else if roll < 0.22 {
        GateKind::Lintel
    } else {
        return None;
    };
    Some((kind, biome))
}

/// The sides of a room, among those that are not `open`, on which walls of stones stand
/// that come apart, as [`DOORWAYS`] bits. They stand where both rooms are level and
/// nothing special. Each room has the half on its own ground.
pub fn fenced(ctx: &PitRoomContext, open: u8) -> u8 {
    let plain = |room| {
        let upland = upland::upland(ctx.seed, room);
        upland.level()
            && upland.cave().is_none()
            && city::block(ctx.seed, room).is_none()
            && !yard::practice(room)
            && room != airfield::ROOM
    };
    let here = (ctx.x, ctx.y);
    if open == 15 || !plain(here) {
        return 0;
    }
    let stands = |&(bit, (dx, dy)): &(u8, _)| {
        open & bit == 0
            && plain((here.0.wrapping_add(dx), here.1.wrapping_add(dy)))
            && walls(bit).all(|wall| span(ctx, &wall).is_some_and(|span| !span.is_cliff()))
    };
    let sides = DOORWAYS.iter().filter(|side| stands(side));
    sides.fold(0, |bits, (bit, _)| bits | bit)
}

/// The two walls on a side, without the posts at the corners.
fn walls(side: u8) -> impl Iterator<Item = WallPiece> {
    let all = wall_pieces(15 & !side).into_iter();
    all.filter(|wall| wall.width.max(wall.depth) > 1.)
}

/// Half of something that stands on a [`fenced`] side, on the ground of this room: that
/// is level there. `along` the edge is how far its middle is from that of the edge.
fn build(ctx: &PitRoomContext, edge: usize, what: Building, along: f32, key: u32) -> Option<Plan> {
    let (_, (dx, dy)) = DOORWAYS[edge];
    let k = usize::from(dx == 0);
    let out = (dx + dy) as f32;
    let mut at = [along; 2];
    at[k] = out * (HALF - 0.5 * what.size()[1]);
    let site = Site {
        what,
        at,
        // Its front looks into the room.
        turn: (0..4).find(|&turn| Site::facing(turn)[k] == -out)?,
    };
    let key = grid::hash32(ruin::key(ctx) ^ (1 << 16 | key));
    site.plan(key, |_, _| Some(0.))
}

/// Its half of the walls on a side.
fn half(ctx: &PitRoomContext, edge: usize) -> Option<Plan> {
    let (bit, (dx, _)) = DOORWAYS[edge];
    let gate = gate(ctx, bit).is_some();
    let wall = |(i, wall): (u32, WallPiece)| {
        let span = span(ctx, &wall)?;
        let what = Building::Fence(Fence {
            region: roads::region(span.biome),
            cut: span.treatment != Treatment::Rock,
            gate,
        });
        let along = if dx == 0 { wall.x } else { wall.y } as f32;
        // Up to the post at the corner, and a hair less.
        let end = HALF - WALL_THICKNESS - 0.01;
        let along = (end - 0.5 * what.size()[0]).copysign(along);
        build(ctx, edge, what, along, 2 * edge as u32 + i)
    };
    let mut both = (0..).zip(walls(bit)).filter_map(wall);
    let mut plan = both.next()?;
    both.for_each(|wall| plan.join(wall));
    Some(plan)
}

/// Its half of the gate between those, if there is one.
fn half_gate(ctx: &PitRoomContext, edge: usize) -> Option<Plan> {
    let (kind, biome) = gate(ctx, DOORWAYS[edge].0)?;
    let what = Building::Gate(Gate {
        region: roads::region(biome),
        arch: kind == GateKind::Arch,
    });
    build(ctx, edge, what, 0., 8 + edge as u32)
}

/// The other half, on the ground of the next room, in the coordinates of this one.
fn beyond(
    ctx: &PitRoomContext,
    edge: usize,
    half: fn(&PitRoomContext, usize) -> Option<Plan>,
) -> Option<Plan> {
    let (_, (dx, dy)) = DOORWAYS[edge];
    let next = PitRoomContext {
        x: ctx.x.wrapping_add(dx),
        y: ctx.y.wrapping_add(dy),
        ..*ctx
    };
    let mut plan = half(&next, edge ^ 1)?;
    for frame in &mut plan.frames {
        frame.at[0] += dx as f32 * ROOM_SIZE;
        frame.at[1] += dy as f32 * ROOM_SIZE;
    }
    Some(plan)
}

/// The seats of what the next rooms have to say about.
pub fn theirs(others: &Sides) -> Range<u16> {
    others[0].walls.start..others[3].gate.end
}

/// The seats of a half of what stands on a side, in the plan of a room.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Side {
    pub walls: Range<u16>,
    pub gate: Range<u16>,
}

pub type Sides = [Side; 4];

impl Side {
    pub fn seats(&self) -> impl Iterator<Item = u16> {
        self.walls.clone().chain(self.gate.clone())
    }

    pub fn contains(&self, seat: u16) -> bool {
        self.walls.contains(&seat) || self.gate.contains(&seat)
    }
}

/// What stands in the seats of a side. In what one room tells another they count from the
/// first of them.
pub fn part(standing: &[Piece], side: &Side) -> Vec<Piece> {
    let there = standing.iter().filter(|p| side.contains(p.seat));
    let gate = side.gate.start.wrapping_sub(side.walls.len() as u16);
    let from = |p: &Piece| Piece {
        seat: match side.walls.contains(&p.seat) {
            true => p.seat - side.walls.start,
            false => p.seat - gate,
        },
        ..*p
    };
    there.map(from).collect()
}

/// All that stands once another room tells what is `left` on a side. Nothing grows
/// again, so it is old news unless that is less.
pub fn less(standing: &[Piece], side: &Side, left: &[Piece]) -> Option<Vec<Piece>> {
    let voxels = |pieces: &[Piece]| pieces.iter().map(|p| p.cells.count()).sum::<usize>();
    if voxels(left) >= voxels(&part(standing, side)) {
        return None;
    }
    let seats: Vec<_> = side.seats().collect();
    let others = standing.iter().filter(|p| !side.contains(p.seat));
    let left = left.iter().map(|p| Piece {
        seat: seats[usize::from(p.seat)],
        ..*p
    });
    let mut all: Vec<_> = others.copied().chain(left).collect();
    all.sort_by_key(|p| p.seat);
    Some(all)
}

/// Put something on each of the `fenced` sides into the plan of a room, and tell where in
/// that it is.
fn join(
    fenced: u8,
    build: impl Fn(usize) -> Option<Plan>,
    plan: &mut Option<Plan>,
) -> [Range<u16>; 4] {
    let seats = |plan: &Option<Plan>| plan.as_ref().map_or(0, |p| p.seats.len() as u16);
    std::array::from_fn(|edge| {
        let first = seats(plan);
        if fenced & DOORWAYS[edge].0 != 0 {
            match (plan.as_mut(), build(edge)) {
                (Some(plan), Some(more)) => plan.join(more),
                (None, more) => *plan = more,
                _ => {}
            }
        }
        first..seats(plan)
    })
}

fn sides(walls: [Range<u16>; 4], gates: [Range<u16>; 4]) -> Sides {
    std::array::from_fn(|i| Side {
        walls: walls[i].clone(),
        gate: gates[i].clone(),
    })
}

/// Add the halves of the walls and gates that are the room's own. Damage is saved by the
/// number of a seat, and what is built of pieces came in this order: the walls, what is
/// put `between`, and the gates.
pub fn own(
    ctx: &PitRoomContext,
    fenced: u8,
    plan: &mut Option<Plan>,
    between: impl FnOnce(&mut Option<Plan>),
) -> Sides {
    let walls = join(fenced, |edge| half(ctx, edge), plan);
    between(plan);
    let gates = join(fenced, |edge| half_gate(ctx, edge), plan);
    sides(walls, gates)
}

/// Add the next rooms' halves, after all that is its own.
pub fn others(ctx: &PitRoomContext, fenced: u8, plan: &mut Option<Plan>) -> Sides {
    let walls = join(fenced, |edge| beyond(ctx, edge, half), plan);
    let gates = join(fenced, |edge| beyond(ctx, edge, half_gate), plan);
    sides(walls, gates)
}

#[cfg(test)]
mod tests {
    use super::super::{
        open_sides, room_colliders, RoomMovement, DEFAULT_SEED, DOOR_HALF, LASER_MASK,
    };
    use super::*;
    use distributed_game::collide::Ray;
    use distributed_game_world::masonry::{wire, Frame};

    fn rooms() -> impl Iterator<Item = (PitRoomContext, u8)> {
        let all = (-6..6).flat_map(|x| (-6..6).map(move |y| (x, y)));
        all.map(|(x, y)| {
            let seed = DEFAULT_SEED;
            let ctx = PitRoomContext { seed, x, y };
            (ctx, fenced(&ctx, open_sides(seed, (x, y))))
        })
    }

    #[test]
    fn both_rooms_know_the_same_walls_and_each_has_its_half() {
        let (mut sides, mut gates) = (0, 0);
        for (ctx, bits) in rooms() {
            for (edge, (bit, (dx, dy))) in DOORWAYS.into_iter().enumerate() {
                let next = PitRoomContext {
                    x: ctx.x + dx,
                    y: ctx.y + dy,
                    ..ctx
                };
                let there = fenced(&next, open_sides(ctx.seed, (next.x, next.y)));
                let back = DOORWAYS[edge ^ 1].0;
                assert_eq!(bits & bit != 0, there & back != 0, "{ctx:?} {bit}");
                if bits & bit == 0 || (ctx.x + ctx.y) % 3 != 0 {
                    continue;
                }
                sides += 1;
                let gate = gate(&ctx, bit);
                gates += usize::from(gate.is_some());
                let own = [half, half_gate].map(|half| {
                    let seats = |plan: Option<Plan>| plan.map(|plan| plan.seats);
                    let there = seats(beyond(&ctx, edge, half));
                    assert_eq!(there, seats(half(&next, edge ^ 1)));
                    half(&ctx, edge)
                });
                assert_eq!(own[1].is_some(), gate.is_some());
                let [_, deep] = Building::Gate(Gate {
                    region: roads::region(0),
                    arch: true,
                })
                .size();
                let pier = if gate.is_some() { 0.91 } else { 0. };
                for (own, [from, to], deep) in [
                    (&own[0], [DOOR_HALF + pier, HALF - WALL_THICKNESS], 0.36),
                    (&own[1], [0., DOOR_HALF + 0.92], deep + 0.06),
                ] {
                    let Some(own) = own else {
                        continue;
                    };
                    for seat in 0..own.seats.len() as u16 {
                        // On its own ground, beside the doorway, and up to the posts.
                        for [lo, hi] in own.whole(seat).boxes(own, &Frame::level([0.; 3])) {
                            let out = [lo, hi].map(|p| dx as f32 * p[0] + dy as f32 * p[1]);
                            assert!(out.iter().all(|v| (HALF - deep..HALF + 1e-3).contains(v)));
                            let along = [lo, hi].map(|p| p[usize::from(dx != 0)].abs());
                            let ends = from - 1e-3..to + 1e-3;
                            let there = along.iter().all(|v| ends.contains(v));
                            assert!(there, "{along:?} {ends:?}");
                        }
                    }
                }
            }
        }
        assert!(sides > 40 && gates > 4, "{sides} sides, {gates} gates");
    }

    #[test]
    fn stones_stop_a_shot_at_a_wall_and_let_it_go_over_that() {
        let (ctx, _) = rooms().find(|(_, bits)| bits & 1 != 0).expect("a wall");
        let solids = room_colliders(ctx.seed, (ctx.x, ctx.y));
        let shot = |z: f32| {
            let ray = Ray::new([HALF - 2., 9., z], [1., 0., 0.], 2.6).mask(LASER_MASK);
            solids.raycast(&ray).map(|hit| hit.point[0])
        };
        let at = shot(0.8).expect("a stone");
        assert!((at - HALF).abs() < 0.4, "{at}");
        assert_eq!(shot(2.5), None);
    }

    /// What is saved of a room from before there were such walls, or gates in them, still
    /// fits.
    #[test]
    fn what_came_later_is_behind_what_was_there() {
        let (mut steps, mut gates) = (0, 0);
        for (ctx, _) in rooms().filter(|(ctx, bits)| *bits != 0 && ctx.x % 2 == 0) {
            let room = RoomMovement::new(ctx);
            let all = room.ruin().expect("walls").seats.len();
            let [own, others] = room.walls();
            let mut last = own[0].walls.start;
            for side in own {
                assert_eq!(side.walls.start, last);
                last = side.walls.end;
            }
            steps += usize::from(own[0].gate.start - last);
            last = own[0].gate.start;
            let own = own.iter().map(|side| &side.gate);
            let walls = others.iter().map(|side| &side.walls);
            let others = others.iter().map(|side| &side.gate);
            for seats in own.chain(walls).chain(others) {
                assert_eq!(seats.start, last);
                last = seats.end;
            }
            gates += usize::from(all as u16 - room.walls()[1][3].walls.end);
            assert_eq!(usize::from(last), all);
        }
        assert!(steps > 100 && gates > 100, "{steps} {gates}");
    }

    #[test]
    fn a_shot_goes_through_a_hole_and_stops_beside_it() {
        let (ctx, _) = rooms().find(|(_, bits)| bits & 1 != 0).expect("a wall");
        let mut room = RoomMovement::new(ctx);
        let plan = room.ruin().expect("walls").clone();
        let mut left: Vec<_> = (0..plan.seats.len() as u16)
            .map(|s| plan.whole(s))
            .collect();
        left.retain(|p| {
            let [lo, hi] = plan.box_of(p.seat(&plan));
            let hole = [[HALF - 0.6, 8.6, 0.5], [HALF + 0.6, 9.4, 1.1]];
            (0..3).any(|k| hi[k] < hole[0][k] || lo[k] > hole[1][k])
        });
        room.tell(&ruin::PiecesReport {
            seed: ctx.seed,
            x: ctx.x,
            y: ctx.y,
            damage: wire::pack_damage(&plan, &left).concat(),
            ..Default::default()
        });
        let solids = room.colliders();
        let shot = |y: f32| {
            let ray = Ray::new([HALF - 2., y, 0.8], [1., 0., 0.], 2.6).mask(LASER_MASK);
            solids.raycast(&ray).map(|hit| hit.point[0])
        };
        assert_eq!(shot(9.), None);
        let at = shot(11.).expect("a stone");
        assert!((at - HALF).abs() < 0.4, "{at}");
    }

    #[test]
    fn a_room_knows_of_the_far_half_of_a_wall_by_the_seats_of_that_room() {
        let (north, south) = (2, 3);
        let gated = |(ctx, bits): &(_, u8)| bits & 4 != 0 && gate(ctx, 4).is_some();
        let (ctx, _) = rooms().find(gated).expect("a gate");
        let next = PitRoomContext {
            y: ctx.y + 1,
            ..ctx
        };
        let [here, there] = [ctx, next].map(RoomMovement::new);
        let all = |room: &RoomMovement| -> Vec<Piece> {
            let plan = room.ruin().expect("there are walls around it");
            (0..plan.seats.len() as u16)
                .map(|s| plan.whole(s))
                .collect()
        };
        let far = &here.walls()[1][north];
        let own = &there.walls()[0][south];
        // A few stones of the wall, and one of the gate.
        let hole = |side: &Side| {
            let few = side.walls.start + 3..side.walls.start + 9;
            let one = side.gate.start + 5;
            move |p: &Piece| few.contains(&p.seat) || p.seat == one
        };
        let mut left = all(&here);
        left.retain(|p| !hole(far)(p));
        left = part(&left, far);

        let told = less(&all(&there), own, &left).expect("that is news");
        let mut stands = all(&there);
        stands.retain(|p| !hole(own)(p));
        assert_eq!(told, stands);
        // Who heard nothing of the hole yet does not close it.
        assert_eq!(less(&told, own, &part(&all(&here), far)), None);
        assert_eq!(less(&told, own, &left), None);
    }
}
