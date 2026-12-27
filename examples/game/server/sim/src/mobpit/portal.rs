//! Other maps, and the portals that lead to them. A map is a layer of the
//! same room lattice, [`LAYER`] rooms east of the one above it: so far that
//! nobody walks between them, while every generator, address and check keeps
//! its `(seed, x, y)` form. A portal stands at the same place in the same
//! room of two layers. Stepping through changes the layer and nothing else.
use super::*;

/// Rooms from one layer to the next, along x.
pub const LAYER: i32 = 400_000;
/// Half the clear width of a portal.
pub const OPENING: f32 = 1.7;
/// Height at which its round top begins.
pub const SPRING: f32 = 2.2;
/// The stones that hold it up: how far from its middle, and their radius.
const JAMB: (f32, f32) = (2.15, 0.45);
/// Where it may stand. It is crossed along y.
const SPOTS: [(f32, f32); 4] = [(3.9, 7.9), (-3.9, 7.9), (-3.9, -7.9), (3.9, -7.9)];
const SALT: u32 = 41_203;

/// Whether a room belongs to the temple, the layer below the first.
pub fn temple(room: (i32, i32)) -> bool {
    room.0.wrapping_add(LAYER / 2).div_euclid(LAYER) == -1
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Portal {
    /// Its middle, in the coordinates of its room on both sides.
    pub x: f32,
    pub y: f32,
    /// The room on the other side.
    pub to: (i32, i32),
}

/// The portal of a room, if one stands there.
pub fn portal(seed: u32, room: (i32, i32)) -> Option<Portal> {
    let below = temple(room);
    let (above, to) = if below {
        let above = (room.0 + LAYER, room.1);
        (above, above)
    } else {
        (room, (room.0.wrapping_sub(LAYER), room.1))
    };
    let h = grid::mix(seed, SALT, above.0, above.1);
    if yard::practice(above)
        || !h.is_multiple_of(16)
        || super::city::block(seed, above).is_some()
        || !below && !temple(to)
        || above
            .0
            .unsigned_abs()
            .saturating_add(above.1.unsigned_abs())
            < 2
        || boss_room(seed, hood_of(above)) == above
        || !upland::upland(seed, above).level()
        || wonders::look(seed, above).is_some()
        || drainage::offshore_room(seed, above)
        || !room_holes(seed, above).is_empty()
    {
        return None;
    }
    let mut keep = KEEP.to_vec();
    let flat = ramp_and_platform_circles(seed, above);
    keep.extend(flat.into_iter().map(|(x, y, r)| (x, y, r + GAP)));
    // The creatures of the room may live beside it.
    keep.extend(mob_slots(seed, above).iter().map(|m| (m.x, m.y, 1.)));
    (0..4)
        .map(|i| SPOTS[((h >> 8) as usize % 4) ^ i])
        .find(|&(x, y)| {
            let dry =
                |dx: f32, dy: f32| drainage::survey(seed, above, x + dx, y + dy).depth < -0.075;
            jambs(x, y).iter().all(|o| fits(o.x, o.y, o.r, &keep, &[]))
                && [-3., 0., 3.].iter().all(|&dy| dry(-2., dy) && dry(2., dy))
        })
        .map(|(x, y)| Portal { x, y, to })
}

fn jambs(x: f32, y: f32) -> [Obstacle; 2] {
    let (out, r) = JAMB;
    [-out, out].map(|dx| Obstacle {
        x: x + dx,
        y,
        r,
        look: temple::UNLISTED_LOOK,
    })
}

/// A portal as the page knows it.
#[derive(Clone, Debug, PartialEq, GameRecord)]
pub struct PortalSite {
    pub x: f32,
    pub y: f32,
    /// How much higher the ground stands on the other side (m).
    pub rise: f32,
    /// The room on the other side.
    pub to_x: i32,
    pub to_y: i32,
}

impl PortalSite {
    pub(super) fn of(seed: u32, room: (i32, i32)) -> Vec<Self> {
        portal(seed, room)
            .map(|Portal { x, y, to }| Self {
                x,
                y,
                rise: Portal::sill(seed, to) - Portal::sill(seed, room),
                to_x: to.0,
                to_y: to.1,
            })
            .into_iter()
            .collect()
    }
}

impl Portal {
    pub(super) fn jambs(&self) -> [Obstacle; 2] {
        jambs(self.x, self.y)
    }

    /// The approach on both sides, which other obstacles keep clear of.
    pub(super) fn approach(&self) -> [(f32, f32, f32); 3] {
        [-2.6, 0., 2.6].map(|dy| (self.x, self.y + dy, 1.5))
    }

    /// Height of the ground it stands on, in one of its two rooms.
    pub fn sill(seed: u32, room: (i32, i32)) -> f32 {
        if temple(room) {
            temple::FLOOR
        } else {
            // Its jambs come first in the room.
            obstacle_levels(seed, room)[0]
        }
    }

    /// Where a player comes out who would pass through on the next step.
    pub(super) fn through(&self, seed: u32, room: (i32, i32), s: PitState) -> Option<PitState> {
        let ahead = self.y - s.y;
        let reach = 1.5 * s.vy * arena::DT;
        let passes = s.vy != 0. && ahead * reach >= 0. && ahead.abs() <= reach.abs();
        if !passes || (s.x - self.x).abs() > OPENING {
            return None;
        }
        let rise = s.z - Self::sill(seed, room);
        (-1. ..SPRING + 1.).contains(&rise).then(|| {
            canonicalize(PitState {
                y: self.y + 0.05_f32.copysign(s.vy),
                z: Self::sill(seed, self.to) + rise.max(0.),
                ..s
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movement((x, y): (i32, i32)) -> RoomMovement {
        RoomMovement::new(PitRoomContext {
            seed: DEFAULT_SEED,
            x,
            y,
        })
    }

    fn near() -> Vec<((i32, i32), Portal)> {
        (-9..=9)
            .flat_map(|y| (-9..=9).map(move |x| (x, y)))
            .filter_map(|room| Some((room, portal(DEFAULT_SEED, room)?)))
            .collect()
    }

    /// Walks `my` from two metres before a portal until it leads on.
    fn cross(room: (i32, i32), p: Portal, my: i8) -> ((i32, i32), PitState) {
        let here = movement(room);
        let y = p.y - 2.5 * f32::from(my.signum());
        let mut s = canonicalize(PitState {
            x: p.x,
            y,
            z: here
                .ground()
                .ground_at([p.x, y], GROUND_MASK)
                .unwrap()
                .height,
            ..PitState::default()
        });
        let input = PitInput {
            my,
            ..PitInput::default()
        };
        for _ in 0..90 {
            s = here.step(s, input);
            if let Some(next) = here.onward(s) {
                return next;
            }
        }
        panic!("{room:?}: stopped at {s:?}");
    }

    #[test]
    fn a_portal_leads_to_the_same_place_below_and_back() {
        let found = near();
        assert!((4..40).contains(&found.len()), "{}", found.len());
        for (room, p) in found {
            assert!(!temple(room) && temple(p.to));
            let other = portal(DEFAULT_SEED, p.to).unwrap();
            assert_eq!((other.x, other.y, other.to), (p.x, p.y, room));
            for my in [127, -127] {
                let (below, s) = cross(room, p, my);
                assert_eq!(below, p.to);
                assert!((s.z - temple::FLOOR).abs() < 0.5, "{room:?}: {s:?}");
                // It carries on the way it was going, and not back.
                assert_eq!(s.y > p.y, my > 0);
                assert_eq!(movement(below).onward(s), None);
                let (above, _) = cross(below, other, my);
                assert_eq!(above, room);
            }
        }
    }

    /// What chases a player through the halls goes round the stone.
    #[test]
    fn creatures_keep_to_the_floor() {
        let halls = movement(near()[0].1.to);
        for (from, to) in [
            ([0., 0.], [9., 9.]),
            ([5., 9.], [16., 9.]),
            ([-13., 2.], [-9., -9.]),
        ] {
            let mut at: [f32; 2] = from;
            for _ in 0..200 {
                let way = [to[0] - at[0], to[1] - at[1]];
                let k = 0.15 / way[0].hypot(way[1]).max(0.15);
                at = halls.tread(at, [at[0] + way[0] * k, at[1] + way[1] * k], 0.8);
                assert_eq!(temple::ground(at[0], at[1]), temple::FLOOR, "{at:?}");
            }
            assert_ne!(at, from);
        }
    }

    /// The halls and aisles of a room are one floor that runs on into the
    /// next room on every side.
    #[test]
    fn the_temple_is_one_connected_floor() {
        let room = near()[0].1.to;
        let open = |x: f32, y: f32| temple::ground(x, y) == temple::FLOOR;
        const N: usize = 81;
        let at = |i: usize| i as f32 * 0.5 - arena::HALF;
        let mut seen = vec![false; N * N];
        let mut queue = vec![(N / 2, N / 2)];
        while let Some((i, j)) = queue.pop() {
            if i >= N || j >= N || seen[i + j * N] || !open(at(i), at(j)) {
                continue;
            }
            seen[i + j * N] = true;
            queue.extend([
                (i + 1, j),
                (i.wrapping_sub(1), j),
                (i, j + 1),
                (i, j.wrapping_sub(1)),
            ]);
        }
        let floor = (0..N * N).filter(|&k| open(at(k % N), at(k / N)));
        assert!(floor.clone().count() > 3000);
        assert!(floor.into_iter().all(|k| seen[k]));
        assert_eq!(open_sides(DEFAULT_SEED, room), 15);
        let layout = pit_room(&PitRoomContext {
            seed: DEFAULT_SEED,
            x: room.0,
            y: room.1,
        });
        assert!(layout.mobs.iter().all(|m| open(m.x, m.y)));
        assert!(layout.obstacles.iter().all(|o| open(o.x, o.y)));
    }

    /// No river, hill or bank reaches the halls: whoever walks there stands on
    /// the floor that is drawn, in every room.
    #[test]
    fn the_living_stand_on_the_temple_floor() {
        for (_, p) in near() {
            for room in [p.to, (p.to.0 + 1, p.to.1), (p.to.0, p.to.1 + 1)] {
                let ground = room_ground(DEFAULT_SEED, room);
                for i in 0..81 * 81 {
                    let [x, y] = [i % 81, i / 81].map(|i| i as f32 * 0.5 - arena::HALF);
                    let height = ground.ground_at([x, y], GROUND_MASK).unwrap().height;
                    if temple::ground(x, y) == temple::FLOOR {
                        assert_eq!(height, temple::FLOOR, "{room:?} {x} {y}");
                    } else {
                        assert!(height > temple::FLOOR, "{room:?} {x} {y}");
                    }
                }
            }
        }
    }
}
