//! City blocks share the room lattice only at their boundaries. The streets,
//! shops and gallery are ordinary walkable space, including during a handoff.
use super::{drainage, grid, ruin, upland, GameRecord};
use std::cell::Cell;

type Room = (i32, i32);
type Cached = Option<(u32, Room, bool)>;
thread_local! {
    static DISTRICT: Cell<Cached> = const { Cell::new(None) };
}

/// A candidate every 80 rooms. Test the entire district before reserving any
/// of it so a coastline or mountain never cuts a street in two. This survey
/// precedes drainage and building placement and must not depend on either.
pub fn block(seed: u32, room: Room) -> Option<Room> {
    let offset = |v: i32| v.rem_euclid(80) - 20;
    let local = (offset(room.0), offset(room.1));
    if local.0.abs().max(local.1.abs()) > 2 {
        return None;
    }
    let hub = (room.0 - local.0, room.1 - local.1);
    if hub.0.abs().max(hub.1.abs()) < 40 {
        return None;
    }
    DISTRICT.with(|cache| {
        if let Some((s, r, built)) = cache.get() {
            if (s, r) == (seed, hub) {
                return built.then_some(local);
            }
        }
        let built = (-2..=2).all(|i| {
            (-2..=2).all(|j| {
                let at = (hub.0 + i, hub.1 + j);
                upland::upland(seed, at).level() && drainage::survey(seed, at, 0., 0.).sea < 0.6
            })
        });
        cache.set(Some((seed, hub, built)));
        built.then_some(local)
    })
}

/// The old mason's yard occupies the southwest corner of the market.
pub(super) fn cottage(local: Room) -> Option<ruin::Site> {
    (local == (0, 0)).then_some(ruin::Site::Cottage([-10., -10.], 2))
}

pub const CITY: u8 = 7;
pub const STOREY: f32 = 3.;
pub const CEILING: f32 = 3.9;
pub const DOOR: f32 = 1.12;
pub const STEPS: usize = 9;
pub const RISE: f32 = 0.28;
pub const RUN: f32 = 0.48;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trade {
    Hall,
    Books,
    Cloth,
    Inn,
}

/// Shop coordinates run from the front (-depth) to the back (+depth).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Building {
    pub center: [f32; 2],
    pub turn: u8,
    pub width: f32,
    pub depth: f32,
    pub floors: u8,
    pub trade: Trade,
    pub key: u32,
}

/// The same boxes drive prediction, creature movement, rays and simple
/// renderers. An elevated base leaves space under lintels and galleries.
#[derive(Debug, Clone, Copy, PartialEq, GameRecord)]
pub struct CitySolid {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub base: f32,
    pub top: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Wall,
    Upper,
    Counter,
    Shelves,
    Stair,
    Gallery,
}

impl Building {
    pub fn point(self, x: f32, y: f32) -> [f32; 2] {
        let [a, b] = match self.turn {
            0 => [x, y],
            1 => [-y, x],
            2 => [-x, -y],
            _ => [y, -x],
        };
        [self.center[0] + a, self.center[1] + b]
    }
    pub fn ceiling(self) -> f32 {
        if self.trade == Trade::Hall {
            6.8
        } else {
            CEILING
        }
    }
    pub fn roof(self) -> f32 {
        self.ceiling() + STOREY * f32::from(self.floors)
    }
    pub fn parts(self, mut emit: impl FnMut(Part, CitySolid)) {
        let (w, d, h) = (self.width, self.depth, self.ceiling());
        let mut put = |kind, x0, y0, x1, y1, base, top| {
            let [x, y] = self.point(x0, y0);
            let [u, v] = self.point(x1, y1);
            emit(
                kind,
                CitySolid {
                    x0: x.min(u),
                    y0: y.min(v),
                    x1: x.max(u),
                    y1: y.max(v),
                    base,
                    top,
                },
            );
        };
        let t = 0.28;
        put(Part::Wall, -w, -d, -w + t, d, 0., h);
        put(Part::Wall, w - t, -d, w, d, 0., h);
        // A through passage gives each shop a service door on the alley.
        for y in [-d, d - t] {
            put(Part::Wall, -w + t, y, -DOOR, y + t, 0., h);
            put(Part::Wall, DOOR, y, w - t, y + t, 0., h);
            put(Part::Wall, -DOOR, y, DOOR, y + t, 2.85, h);
        }
        put(Part::Upper, -w, -d, w, d, h, self.roof());
        if self.trade == Trade::Hall {
            let landing = d - 2.55;
            let up = STEPS as f32 * RISE;
            for i in 0..STEPS {
                let y = landing - (STEPS - i) as f32 * RUN;
                put(
                    Part::Stair,
                    -w + t,
                    y,
                    -w + 2.25,
                    y + RUN,
                    0.,
                    (i + 1) as f32 * RISE,
                );
            }
            put(Part::Gallery, -w + t, landing, w - t, d - t, up - 0.22, up);
        } else {
            put(Part::Counter, -w + 0.55, -1.6, -w + 1.35, 1.55, 0., 1.03);
        }
        put(Part::Shelves, w - 0.9, -d + 1.1, w - t, d - 1.1, 0., 2.45);
    }
}

pub fn buildings(seed: u32, room: Room) -> Vec<Building> {
    let Some((i, j)) = block(seed, room) else {
        return Vec::new();
    };
    let market = (i, j) == (0, 0);
    let mut lots = Vec::with_capacity(8);
    let district = grid::mix(seed, 65112, room.0, room.1);
    for q in 0..4 {
        if market && q == 0 {
            continue;
        }
        let a = if q & 1 == 0 { -1. } else { 1. };
        let b = if q & 2 == 0 { -1. } else { 1. };
        let key = grid::hash32(district ^ q);
        let hall = market && q == 3;
        let across = hall || key & 1 == 0;
        let turn = if across {
            if b > 0. {
                0
            } else {
                2
            }
        } else if a > 0. {
            3
        } else {
            1
        };
        let split = !hall && key % 5 < 3;
        let radius = i.abs().max(j.abs());
        // Narrow neighbouring shops share a building line but vary in depth.
        for n in 0..=u32::from(split) {
            let key = grid::hash32(key ^ n.wrapping_mul(0x9e37_79b9));
            let along = if split { 7.85 + 6.85 * n as f32 } else { 11. };
            let depth = if hall {
                6.
            } else {
                3.4 + 2.45 * grid::unit(key)
            };
            let front = if hall {
                5.
            } else {
                5.1 + 0.94 * grid::unit(grid::hash32(key))
            };
            let center = if across {
                [a * along, b * (front + depth)]
            } else {
                [a * (front + depth), b * along]
            };
            let width = if split {
                2.98
            } else if hall {
                5.85
            } else {
                4.3 + 1.5 * grid::unit(grid::hash32(key ^ 55))
            };
            let floors = if hall {
                6
            } else {
                1 + ((key >> 4) % (7 - 2 * radius as u32)) as u8
            };
            let trade = if hall {
                Trade::Hall
            } else {
                [Trade::Books, Trade::Cloth, Trade::Inn][((key >> 12) % 3) as usize]
            };
            lots.push(Building {
                center,
                turn,
                width,
                depth,
                floors,
                trade,
                key,
            });
        }
    }
    lots
}

pub(super) fn solids(seed: u32, room: Room) -> Vec<CitySolid> {
    let mut out = Vec::new();
    for building in buildings(seed, room) {
        building.parts(|_, solid| out.push(solid));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{
        open_sides, pit_room, PitInput, PitRoomContext, PitState, RoomMovement, DEFAULT_SEED,
        DOORWAYS, LAYER_PIECE,
    };
    use distributed_game::collide::Ray;

    const HUB: Room = (20, -60);
    fn context((x, y): Room) -> PitRoomContext {
        PitRoomContext {
            seed: DEFAULT_SEED,
            x,
            y,
        }
    }

    #[test]
    fn city_streets_are_dry_connected_and_clear() {
        let mut count = 0;
        for x in -2..=2 {
            for y in -2..=2 {
                let at = (HUB.0 + x, HUB.1 + y);
                let ctx = context(at);
                let layout = pit_room(&ctx);
                assert_eq!(layout.pattern, CITY);
                assert_eq!(layout, pit_room(&ctx));
                let room = RoomMovement::new(ctx);
                assert_eq!(room.ruin().is_some(), at == HUB);
                for (bit, step) in DOORWAYS {
                    let next = (at.0 + step.0, at.1 + step.1);
                    let opposite = DOORWAYS
                        .iter()
                        .find(|(_, d)| *d == (-step.0, -step.1))
                        .unwrap()
                        .0;
                    let open = layout.open & bit != 0;
                    assert_eq!(open, open_sides(ctx.seed, next) & opposite != 0);
                    assert_eq!(open, block(ctx.seed, next).is_some());
                }
                for p in &layout.city {
                    assert!(p.x0 < p.x1 && p.y0 < p.y1 && p.base < p.top);
                    assert!(p.x1 < -4. || p.x0 > 4.);
                    assert!(p.y1 < -4. || p.y0 > 4.);
                }
                for mob in &layout.mobs {
                    assert!(!room
                        .ground()
                        .overlaps([mob.x, mob.y], 1., [0.4, 1.6], LAYER_PIECE));
                }
                // An outer wall can border a trench on the far side. At the
                // boundary sample the open gates and all internal streets.
                for i in -20_i32..=20 {
                    for j in -20_i32..=20 {
                        if (x * i == 40 && j.abs() > 2) || (y * j == 40 && i.abs() > 2) {
                            continue;
                        }
                        assert_eq!(
                            room.ground()
                                .terrain()
                                .unwrap()
                                .height_at([i as f32, j as f32])
                                .unwrap_or_else(|| panic!("missing: {at:?} {i} {j}"))
                                .0,
                            0.,
                            "{at:?} {i} {j}"
                        );
                    }
                }
                count += buildings(ctx.seed, at).len();
            }
        }
        assert!((100..200).contains(&count));
    }

    #[test]
    fn entrances_pass_people_and_rays_but_walls_stop_both() {
        for at in [HUB, (21, -60), (19, -61)] {
            let room = RoomMovement::new(context(at));
            for b in buildings(DEFAULT_SEED, at) {
                for (offset, clear) in [(0., true), (1.65, false)] {
                    let [x, y] = b.point(offset, -b.depth - 1.);
                    let [u, v] = b.point(offset, b.depth + 1.);
                    let delta = |v: f32| if v == 0. { 0. } else { v.signum() };
                    let dir = [delta(u - x), delta(v - y)];
                    let ray = Ray::new([x, y, 1.35], [dir[0], dir[1], 0.], 2. * b.depth + 1.5)
                        .mask(LAYER_PIECE);
                    assert_eq!(room.ground().raycast(&ray).is_none(), clear, "{b:?}");
                    let mut s = PitState {
                        x,
                        y,
                        ..PitState::default()
                    };
                    for _ in 0..160 {
                        s = room.step(
                            s,
                            PitInput {
                                mx: (dir[0] * 127.) as i8,
                                my: (dir[1] * 127.) as i8,
                                ..PitInput::default()
                            },
                        );
                        if (s.x - u).hypot(s.y - v) < 0.3 {
                            break;
                        }
                    }
                    let distance = (s.x - x).hypot(s.y - y);
                    assert!(
                        if clear {
                            distance > 2. * b.depth + 1.
                        } else {
                            distance < 1.
                        },
                        "{b:?} {s:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn aiming_before_the_first_damage_report_sees_the_intact_market_cottage() {
        let ctx = context(HUB);
        let room = RoomMovement::new(ctx);
        let aimed = RoomMovement::aimed(ctx);
        let ray = Ray::new([-10., 0., 1.], [0., -1., 0.], 18.).mask(LAYER_PIECE);
        let hit = room.colliders().raycast(&ray).expect("cottage");
        assert_eq!(aimed.ground().raycast(&ray).unwrap().point, hit.point);
    }

    #[test]
    fn hall_gallery_is_walkable_above_the_rear_exit() {
        let room = RoomMovement::new(context(HUB));
        let hall = buildings(DEFAULT_SEED, HUB)
            .into_iter()
            .find(|b| b.trade == Trade::Hall)
            .unwrap();
        let [x, y] = hall.point(-hall.width + 1.25, -2.);
        let mut s = PitState {
            x,
            y,
            ..PitState::default()
        };
        for _ in 0..75 {
            s = room.step(
                s,
                PitInput {
                    my: 127,
                    ..PitInput::default()
                },
            );
            if s.y > hall.center[1] + 4. {
                break;
            }
        }
        assert!((s.z - STEPS as f32 * RISE).abs() < 0.01, "{s:?}");
    }
}
