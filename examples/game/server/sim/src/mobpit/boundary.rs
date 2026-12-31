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
    upland, PitRoomContext, DOORWAYS, DOOR_HALF, ROOM_SIZE, WALL_THICKNESS,
};
use crate::{arena::HALF, grid};
use distributed_game_world::masonry::{Building, Fence, Piece, Plan};
use std::ops::Range;

/// How long the foot of a gate is on each side of it (m).
pub const JAMB: f32 = 0.92;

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

/// The half of the walls on a [`fenced`] side that stands on the ground of this room.
/// That is level there.
pub fn half(ctx: &PitRoomContext, edge: usize) -> Plan {
    let (bit, (dx, dy)) = DOORWAYS[edge];
    let k = usize::from(dx == 0);
    let out = (dx + dy) as f32;
    let gate = gate(ctx, bit).is_some();
    let build = |(i, wall): (u32, WallPiece)| {
        let span = span(ctx, &wall)?;
        let what = Building::Fence(Fence {
            region: roads::region(span.biome),
            cut: span.treatment != Treatment::Rock,
            gate,
        });
        let [long, deep] = what.size();
        let mut at = [wall.x as f32, wall.y as f32];
        // Up to the post at the corner, and a hair less.
        at[1 - k] = (HALF - WALL_THICKNESS - 0.01 - 0.5 * long).copysign(at[1 - k]);
        at[k] = out * (HALF - 0.5 * deep);
        let site = Site {
            what,
            at,
            // Its front looks into the room.
            turn: (0..4).find(|&turn| Site::facing(turn)[k] == -out)?,
        };
        let key = grid::hash32(ruin::key(ctx) ^ (1 << 16 | (2 * edge as u32 + i)));
        site.plan(key, |_, _| Some(0.))
    };
    let mut both = (0..).zip(walls(bit)).filter_map(build);
    let mut plan = both.next().expect("a wall has a span");
    both.for_each(|wall| plan.join(wall));
    plan
}

/// The other half, on the ground of the next room, in the coordinates of this one.
pub fn other_half(ctx: &PitRoomContext, edge: usize) -> Plan {
    let (_, (dx, dy)) = DOORWAYS[edge];
    let next = PitRoomContext {
        x: ctx.x.wrapping_add(dx),
        y: ctx.y.wrapping_add(dy),
        ..*ctx
    };
    let mut plan = half(&next, edge ^ 1);
    for frame in &mut plan.frames {
        frame.at[0] += dx as f32 * ROOM_SIZE;
        frame.at[1] += dy as f32 * ROOM_SIZE;
    }
    plan
}

/// The seats of the walls on each side in the plan of a room.
pub type Sides = [Range<u16>; 4];

/// What stands in some of the seats of a plan. In what one room tells another they count
/// from the first of them.
pub fn part(standing: &[Piece], seats: &Range<u16>) -> Vec<Piece> {
    let there = standing.iter().filter(|p| seats.contains(&p.seat));
    let from = |p: &Piece| Piece {
        seat: p.seat - seats.start,
        ..*p
    };
    there.map(from).collect()
}

/// All that stands once another room tells what is `left` in some of the seats. Nothing
/// grows again, so it is old news unless that is less.
pub fn less(standing: &[Piece], seats: &Range<u16>, left: &[Piece]) -> Option<Vec<Piece>> {
    let voxels = |pieces: &[Piece]| pieces.iter().map(|p| p.cells.count()).sum::<usize>();
    if voxels(left) >= voxels(&part(standing, seats)) {
        return None;
    }
    let others = standing.iter().filter(|p| !seats.contains(&p.seat));
    let left = left.iter().map(|p| Piece {
        seat: p.seat + seats.start,
        ..*p
    });
    let mut all: Vec<_> = others.copied().chain(left).collect();
    all.sort_by_key(|p| p.seat);
    Some(all)
}

/// Put a half of the walls on each of the `fenced` sides into the plan of a room.
pub fn join(
    ctx: &PitRoomContext,
    fenced: u8,
    half: fn(&PitRoomContext, usize) -> Plan,
    plan: &mut Option<Plan>,
) -> Sides {
    std::array::from_fn(|edge| {
        let seats = |plan: &Option<Plan>| plan.as_ref().map_or(0, |p| p.seats.len() as u16);
        let first = seats(plan);
        if fenced & DOORWAYS[edge].0 != 0 {
            let half = half(ctx, edge);
            match plan {
                Some(plan) => plan.join(half),
                None => *plan = Some(half),
            }
        }
        first..seats(plan)
    })
}

/// Where a gate in a wall of stones stands on the ground, on both sides of the way
/// through it.
pub fn jambs(ctx: &PitRoomContext, fenced: u8) -> Vec<[[f32; 2]; 2]> {
    let sides = DOORWAYS.iter().filter(|(bit, _)| fenced & bit != 0);
    let gates = sides.filter(|(bit, _)| gate(ctx, *bit).is_some());
    let jamb = |&(_, (dx, dy)): &(u8, (i32, i32)), end: f32| {
        let (out, along) = ([dx as f32, dy as f32], [dy as f32, dx as f32]);
        let middle: [f32; 2] =
            std::array::from_fn(|k| out[k] * HALF + end * along[k] * (DOOR_HALF + 0.5 * JAMB));
        let half: [f32; 2] =
            std::array::from_fn(|k| out[k].abs() * WALL_THICKNESS + along[k].abs() * 0.5 * JAMB);
        [-1., 1.].map(|s| std::array::from_fn(|k| middle[k] + s * half[k]))
    };
    gates
        .flat_map(|side| [-1., 1.].map(|end| jamb(side, end)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::{open_sides, room_colliders, RoomMovement, DEFAULT_SEED, LASER_MASK};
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
                gates += usize::from(gate(&ctx, bit).is_some());
                let own = half(&ctx, edge);
                assert_eq!(other_half(&ctx, edge).seats, half(&next, edge ^ 1).seats);
                let jambs = jambs(&ctx, bit);
                assert_eq!(jambs.len(), 2 * usize::from(gate(&ctx, bit).is_some()));
                for seat in 0..own.seats.len() as u16 {
                    for [lo, hi] in own.whole(seat).boxes(&own, &Frame::level([0.; 3])) {
                        // On its own ground, beside the doorway, and up to the posts.
                        let out = dx as f32 * lo[0] + dy as f32 * lo[1];
                        let also = dx as f32 * hi[0] + dy as f32 * hi[1];
                        let along = if dx == 0 {
                            [lo[0], hi[0]]
                        } else {
                            [lo[1], hi[1]]
                        };
                        let near = along.map(f32::abs);
                        let door = DOOR_HALF + if jambs.is_empty() { 0. } else { JAMB };
                        assert!(out.min(also) > HALF - 0.36 && out.max(also) < HALF + 1e-3);
                        assert!(near[0].min(near[1]) > door - 1e-3, "{along:?} {door}");
                        assert!(near[0].max(near[1]) < HALF - WALL_THICKNESS);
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
        // The seats of the own half come first, so that what is saved of what stood in a
        // room before there were such walls still fits.
        let room = RoomMovement::new(ctx);
        let [own, others] = room.walls();
        assert!(own.iter().all(|seats| seats.end <= others[0].start));
        let all = room.ruin().expect("walls").seats.len();
        assert_eq!(usize::from(others[3].end), all);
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
        let room = |y| {
            RoomMovement::new(PitRoomContext {
                seed: DEFAULT_SEED,
                x: 1,
                y,
            })
        };
        let [here, there] = [room(0), room(1)];
        let all = |room: &RoomMovement| -> Vec<Piece> {
            let plan = room.ruin().expect("there are walls around it");
            (0..plan.seats.len() as u16)
                .map(|s| plan.whole(s))
                .collect()
        };
        let far = &here.walls()[1][north];
        let own = &there.walls()[0][south];
        let hole = far.start + 3..far.start + 9;
        let mut left = all(&here);
        left.retain(|p| !hole.contains(&p.seat));
        left = part(&left, far);

        let told = less(&all(&there), own, &left).expect("that is news");
        let mut stands = all(&there);
        stands.retain(|p| !(own.start + 3..own.start + 9).contains(&p.seat));
        assert_eq!(told, stands);
        // Who heard nothing of the hole yet does not close it.
        assert_eq!(less(&told, own, &part(&all(&here), far)), None);
        assert_eq!(less(&told, own, &left), None);
    }
}
