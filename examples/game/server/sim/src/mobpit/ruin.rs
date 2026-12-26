//! Old walls of single stones, in one level room of six. The rules here are
//! the place of a wall and what its stones block. What happens to them is up
//! to the authority of the room.
use super::{drainage::BASIN, living::Sites, PitRoomContext, PitRoomLayout, LAYER_PIECE};
use crate::grid;
use distributed_game::collide::Collider;
use distributed_game_world::masonry::{wall, wire, Loose, Piece, Plan, CELL};

/// A wall's length and height, in cells of its lattice.
const SIZE: [i16; 2] = [120, 41];
/// How deep the lowest stones lie in the ground (m).
const BURIED: f32 = 0.2;
const RUIN: u32 = 28_403;

/// The lattice cell where a room's wall begins, clear of everything else.
pub(super) fn site(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    others: &Sites,
    ground: impl Fn(f32, f32) -> Option<f32>,
) -> Option<[i16; 2]> {
    let room = (ctx.x, ctx.y);
    if !grid::mix(ctx.seed, RUIN, ctx.x, ctx.y).is_multiple_of(6)
        || layout.boss
        || !super::upland::upland(ctx.seed, room).level()
        || super::drainage::offshore_room(ctx.seed, room)
        || super::wonders::wood(ctx.seed, room)
        || super::wonders::look(ctx.seed, room).is_some()
    {
        return None;
    }
    let long = f32::from(SIZE[0]) * CELL;
    let deep = f32::from(wall::DEEP) * CELL;
    // Beside the ways between the doors.
    let mut best: Option<(f32, [i16; 2])> = None;
    for i in 0..48 {
        let key = grid::mix(ctx.seed ^ RUIN, i, ctx.x, ctx.y);
        let roll = |k: u32| grid::unit(grid::hash32(key ^ k.wrapping_mul(0x9e37_79b9)));
        let x = if i & 1 == 0 { 4.6 } else { -4.6 - long }
            + (roll(1) - 0.5) * 2.
            + if i & 1 == 0 { 2.4 } else { -2.4 };
        let y = (6.4 + 8. * roll(2)) * if i & 2 == 0 { 1. } else { -1. };
        let cell = [x, y].map(|v| (v / CELL).round() as i16);
        let [x, y] = cell.map(|v| f32::from(v) * CELL);
        // Whether something of this size is far enough from the wall.
        let clear = |[a, b]: [f32; 2], r: f32| {
            let dx = a - a.clamp(x, x + long);
            let dy = b - b.clamp(y, y + deep);
            dx * dx + dy * dy > r * r
        };
        let apart = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
            x0 > x + long + r || x1 < x - r || y0 > y + deep + r || y1 < y - r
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
        let Some([low, high]) = relief([x, y], &ground) else {
            continue;
        };
        if low < BASIN.level() + 0.15 || high - low > 0.3 {
            continue;
        }
        if best.is_none_or(|(level, _)| high - low < level) {
            best = Some((high - low, cell));
        }
    }
    best.map(|b| b.1)
}

/// Lowest and highest ground along a wall that begins at a point.
fn relief([x, y]: [f32; 2], ground: impl Fn(f32, f32) -> Option<f32>) -> Option<[f32; 2]> {
    let mut found = [f32::MAX, f32::MIN];
    for i in 0..=12 {
        for side in [-1., 0., 1.] {
            let along = i as f32 / 12. * f32::from(SIZE[0]) * CELL;
            let across = (0.5 + side) * f32::from(wall::DEEP) * CELL;
            let h = ground(x + along, y + across)?;
            found = [found[0].min(h), found[1].max(h)];
        }
    }
    Some(found)
}

/// The stones of a room's wall, as they were laid.
pub fn plan(
    ctx: &PitRoomContext,
    sites: &Sites,
    ground: impl Fn(f32, f32) -> Option<f32>,
) -> Option<Plan> {
    let cell = sites.wall?;
    let [low, _] = relief(cell.map(|v| f32::from(v) * CELL), ground)?;
    let key = grid::mix(ctx.seed, RUIN + 1, ctx.x, ctx.y);
    Some(wall::wall(key, cell, SIZE, low - BURIED))
}

/// What the stones block. A stone that lies askew blocks a little less than
/// the box around it.
pub fn solids(plan: &Plan, standing: &[Piece], loose: &[Loose]) -> Vec<(Collider, f32)> {
    let block = |[lo, hi]: [[f32; 3]; 2]| {
        (
            Collider::aabb([lo[0], lo[1]], [hi[0], hi[1]], hi[2]).on_layers(LAYER_PIECE),
            lo[2],
        )
    };
    let mut out: Vec<_> = standing.iter().map(|p| block(p.bounds(plan))).collect();
    for lying in loose {
        out.extend(lying.boxes(plan).into_iter().map(|[lo, hi]| {
            let less = |k: usize| 0.08 * (hi[k] - lo[k]);
            block([
                [lo[0] + less(0), lo[1] + less(1), lo[2]],
                [hi[0] - less(0), hi[1] - less(1), hi[2] - less(2)],
            ])
        }));
    }
    out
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
}

impl PiecesReport {
    pub(super) fn of(&self, ctx: &PitRoomContext) -> bool {
        (self.seed, self.x, self.y) == (ctx.seed, ctx.x, ctx.y)
    }

    pub(super) fn solids(&self, plan: &Plan) -> Vec<(Collider, f32)> {
        solids(
            plan,
            &wire::unpack_damage(plan, &self.damage),
            &wire::unpack_loose(plan, &self.loose),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::{PitInput, PitState, RoomMovement, DEFAULT_SEED, GRAVITY, JUMP_SPEED};
    use super::*;
    use distributed_game_world::masonry::V3;

    fn walled() -> impl Iterator<Item = (PitRoomContext, RoomMovement)> {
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

    /// A room with its wall, and what is left of it after `gone` is taken out.
    fn breached(gone: impl Fn(V3) -> bool) -> (RoomMovement, [f32; 3]) {
        let (context, mut room) = walled().next().expect("a wall");
        let plan = room.ruin().unwrap().clone();
        let [x, y, z] = plan.corner([
            room.sites().wall.unwrap()[0],
            room.sites().wall.unwrap()[1],
            0,
        ]);
        let standing: Vec<_> = plan
            .built()
            .pieces
            .into_iter()
            .filter(|p| {
                let c = p.center(&plan);
                !gone([c[0] - x, c[1] - y, c[2] - z - BURIED])
            })
            .collect();
        room.tell(&PiecesReport {
            seed: context.seed,
            x: context.x,
            y: context.y,
            damage: wire::pack_damage(&plan, &standing),
            loose: Vec::new(),
        });
        (room, [x, y, z + BURIED])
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
    fn walls_stand_in_some_rooms_and_near_the_entrance() {
        let rooms: Vec<_> = walled()
            .map(|(c, r)| ((c.x, c.y), r.sites().wall))
            .collect();
        println!("{rooms:?}");
        assert!((6..30).contains(&rooms.len()));
        assert!(rooms.iter().any(|((x, y), _)| x.abs() + y.abs() <= 3));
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
    fn a_head_meets_the_stones_above() {
        let (room, [x, y, _]) = breached(|[a, _, c]| (a - 6.).abs() < 0.9 && c < 1.9);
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
}
