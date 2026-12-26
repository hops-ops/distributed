//! Fathom Yard and Range. Fit Meridian's two arenas to Mob Pit's grid.
//! The yard retains its mirrored cover and full vertical dimensions. The
//! shooting gallery extends beyond its walkable apron in the same room.

use super::super::LAYER_PIECE;
use super::{
    range,
    surface::{Stuff, Surface},
};
use distributed_game::collide::{Collider, Colliders};

pub const ROOM: (i32, i32) = (-29324, -49066);
pub const RANGE: (i32, i32) = (-29325, -49066);
pub const FLOOR: f32 = 2.;
pub const SX: f32 = 0.6;
pub const SY: f32 = 0.9;

pub fn practice(room: (i32, i32)) -> bool {
    matches!(room, ROOM | RANGE)
}

/// Ordinary grid rooms bordering a reserved site have a continuous
/// perimeter on that side, with no doorway into a private practice lane.
pub fn sealed(room: (i32, i32)) -> u8 {
    super::super::DOORWAYS
        .into_iter()
        .filter(|&(_, (dx, dy))| practice((room.0 + dx, room.1 + dy)))
        .fold(0, |s, (bit, _)| s | bit)
}

pub const WALL: u8 = 0;
pub const CONTAINER: u8 = 1;
pub const CRATE: u8 = 2;
pub const BAFFLE: u8 = 3;
pub const BERM: u8 = 4;
pub const MIRROR: u8 = 5;
/// A painted mark. Nothing stands on it and nothing is stopped by it.
pub const MARK: u8 = 6;
/// A bank of earth on Fathom Range (ARMS-REQ-025): the backstop and the side banks.
pub const BANK: u8 = 7;
/// The range's recoil wall: a timber board too thick for any round.
pub const BOARD: u8 = 8;

/// What each kind of piece is made of, as a round meets it (ARMS-REQ-008): the
/// poured walls and berms are concrete, containers and baffles steel, crates
/// timber and the plates polished steel. The floor is the graded land: earth.
/// The range's banks are earth and its recoil wall solid timber.
/// And what a round crosses passing through it (ARMS-REQ-016): a crate is two
/// 25 mm boards round an empty middle, so rounds pass it; every other piece is
/// solid to a round. The containers are loaded behind their skin, the baffles
/// and plates are thick steel, and concrete and earth stop every round.
pub fn surface(kind: u8) -> Surface {
    match kind {
        CONTAINER | BAFFLE | MIRROR => Surface::new(Stuff::Metal),
        CRATE => Surface::thin(Stuff::Wood, CRATE_BOARDS),
        BANK => Surface::new(Stuff::Earth),
        BOARD => Surface::new(Stuff::Wood),
        _ => Surface::new(Stuff::Stone),
    }
}
/// Timber a round crosses through a crate, side to side: two boards (mm).
pub const CRATE_BOARDS: u16 = 50;

/// Centimetres from the yard's centre: x, y, width, depth, height, kind.
/// Every piece of cover has its twin through the centre, so neither side
/// of a match starts with the better ground.
const BLOCKS: [[i32; 6]; 24] = [
    // The enclosure, open at a gate in the south wall.
    [0, 2030, 6120, 60, 320, 0],
    [-1655, -2030, 2810, 60, 320, 0],
    [1655, -2030, 2810, 60, 320, 0],
    [-3030, 0, 60, 4000, 320, 0],
    [3030, 0, 60, 4000, 320, 0],
    // No line from one start to the other.
    [0, 0, 250, 900, 270, 1],
    [-2000, 1350, 700, 250, 270, 1],
    [2000, -1350, 700, 250, 270, 1],
    [-900, 700, 50, 600, 230, 3],
    [900, -700, 50, 600, 230, 3],
    [-1600, -400, 50, 700, 115, 4],
    [1600, 400, 50, 700, 115, 4],
    [-1300, -1400, 600, 50, 115, 4],
    [1300, 1400, 600, 50, 115, 4],
    [-800, -800, 150, 150, 110, 2],
    [800, 800, 150, 150, 110, 2],
    [-450, 1200, 150, 150, 110, 2],
    [450, -1200, 150, 150, 110, 2],
    [-2350, -1150, 150, 150, 110, 2],
    [2350, 1150, 150, 150, 110, 2],
    // Polished plates: a beam leaves them as cleanly as it arrived.
    [0, 1600, 500, 30, 260, 5],
    [0, -1600, 500, 30, 260, 5],
    [-2500, 0, 300, 300, 0, 6],
    [2500, 0, 300, 300, 0, 6],
];

/// One piece of the yard in room-local metres: its centre, the elevation of
/// its base and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
    pub d: f32,
    pub h: f32,
    pub kind: u8,
    /// What it is made of: the byte a hit on it reports (`surface::Stuff`).
    pub material: u8,
    /// Millimetres of it a round crosses passing through, 0 for a piece no round passes (ARMS-REQ-016).
    pub thickness: u16,
}

fn block([x, y, w, d, h]: [f32; 5], kind: u8) -> Block {
    Block {
        x,
        y,
        z: FLOOR,
        w,
        d,
        h,
        kind,
        material: surface(kind).stuff as u8,
        thickness: surface(kind).thickness,
    }
}

/// The yard's own pieces: its walls and cover.
fn yard_pieces() -> impl Iterator<Item = Block> {
    BLOCKS.iter().map(|&[x, y, w, d, h, kind]| {
        block(
            [
                SX * x as f32 / 100.,
                SY * y as f32 / 100.,
                SX * w as f32 / 100.,
                SY * d as f32 / 100.,
                h as f32 / 100.,
            ],
            kind as u8,
        )
    })
}

/// Render and collide against the same ordered set. Keeping the first
/// indices stable lets a ray recover a surface from its collider index.
pub fn blocks(room: (i32, i32)) -> impl Iterator<Item = Block> {
    let yard = yard_pieces().chain([block([0., -18.27, 3., 0.54, 3.2], WALL)]);
    let gallery = range::pieces()
        .map(|[x, y, w, d, h, kind]| {
            block(
                [range::LANE_X + x, range::FIRING_Y + y, w, d, h],
                kind as u8,
            )
        })
        .chain([
            block([0., -19.5, 22., 0.5, 3.8], WALL),
            block([-10.5, -17.75, 1., 3.5, 3.8], WALL),
            block([10.5, -17.75, 1., 3.5, 3.8], WALL),
            block([0., range::FIRING_Y + 2.5, 20., 0.22, 0.38], BAFFLE),
        ]);
    yard.filter(move |_| room == ROOM)
        .chain(gallery.filter(move |_| room == RANGE))
}

impl Block {
    pub fn exit_distance(&self, from: [f32; 3], dir: [f32; 3]) -> f32 {
        let centre = [self.x, self.y, self.z + self.h * 0.5];
        let size = [self.w, self.d, self.h];
        (0..3)
            .filter(|&i| dir[i].abs() > 1e-6)
            .map(|i| (centre[i] + size[i] * 0.5 * dir[i].signum() - from[i]) / dir[i])
            .fold(f32::INFINITY, f32::min)
            .max(0.)
    }
    pub fn solid(&self) -> Collider {
        Collider::aabb(
            [self.x - self.w * 0.5, self.y - self.d * 0.5],
            [self.x + self.w * 0.5, self.y + self.d * 0.5],
            self.z + self.h,
        )
        .on_layers(LAYER_PIECE)
    }
}
pub fn obstacles(room: (i32, i32)) -> impl Iterator<Item = Block> {
    blocks(room).filter(|b| b.h > 0.)
}

pub fn build(room: (i32, i32), bed: &mut Colliders) {
    for b in obstacles(room) {
        bed.push_with_base(b.solid(), b.z);
    }
}

pub fn spawn(room: (i32, i32)) -> Option<[f32; 3]> {
    match room {
        ROOM => Some(start(0).0),
        RANGE => Some([range::STATION[0], range::STATION[1], FLOOR]),
        _ => None,
    }
}

pub fn inside(x: f32, y: f32, margin: f32) -> bool {
    x.abs() <= 30. * SX + margin && y.abs() <= 20. * SY + margin
}

/// Where each side starts a round, and the bearing it faces.
pub fn start(side: usize) -> ([f32; 3], f32) {
    let sign = if side == 0 { -1. } else { 1. };
    (
        [sign * 25. * SX, 0., FLOOR],
        if side == 0 { 0. } else { std::f32::consts::PI },
    )
}

/// A team's starts, in decimetres from its end's mark (`start`), the west
/// team's way round; the east team's are the same turned through the centre.
/// Close enough together that every line from one end to the other crosses
/// the central container, so neither end sees the other (ARMS-REQ-020).
const TEAM: [[i16; 2]; 8] = [
    [0, 0],
    [0, 24],
    [0, -24],
    [-22, 12],
    [-22, -12],
    [22, 12],
    [22, -12],
    [-22, 36],
];
/// Starts each team has.
pub const TEAM_STARTS: usize = TEAM.len();

/// Where the `slot`th fighter of `team` (0 west, 1 east) starts a team round, and the bearing it faces: the start
/// of a duel's side for the first of each team.
pub fn team_start(team: usize, slot: usize) -> ([f32; 3], f32) {
    let ([x, y, z], face) = start(team);
    let [dx, dy] = TEAM[slot % TEAM_STARTS].map(|d| f32::from(d) / 10.);
    let sign = if team == 0 { 1. } else { -1. };
    ([x + sign * dx * SX, y + sign * dy * SY, z], face)
}

/// Free-for-all starts in decimetres from the centre, each at least 9 m from
/// every other, ordered so the first few are spread wide: a smaller match
/// takes the first of them.
const FREE: [[i16; 2]; 16] = [
    [-290, -190],
    [280, 190],
    [-290, 50],
    [280, -70],
    [-50, 190],
    [40, -190],
    [-50, -50],
    [40, 70],
    [-235, 190],
    [190, -190],
    [-200, -70],
    [205, 60],
    [-140, 70],
    [115, -60],
    [-110, -190],
    [130, 190],
];
/// Free-for-all starts the floor holds.
pub const FREE_STARTS: usize = FREE.len();
/// The least distance between two free-for-all starts (m).
pub const FREE_APART: f32 = 9.;

/// Where the `slot`th fighter of a free-for-all starts a round, facing the centre.
pub fn free_start(slot: usize) -> ([f32; 3], f32) {
    let [dx, dy] = FREE[slot % FREE_STARTS].map(|d| f32::from(d) / 10.);
    ([dx * SX, dy * SY, FLOOR], (-dy * SY).atan2(-dx * SX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{pit_room, PitInput, PitRoomContext, PitState, RoomMovement, LASER_MASK};
    use distributed_game::collide::Ray;

    fn course((x, y): (i32, i32)) -> RoomMovement {
        let context = PitRoomContext { seed: 17, x, y };
        let layout = pit_room(&context);
        assert!(layout.mobs.is_empty() && layout.portals.is_empty() && !layout.boss);
        assert!(layout.platforms.is_empty() && layout.holes.is_empty() && layout.ramps.is_empty());
        let movement = RoomMovement::new(context);
        assert!(movement.ruin().is_none());
        movement
    }
    #[test]
    fn team_lines_are_blind_and_every_start_is_clear_of_the_scaled_cover() {
        let yard = course(ROOM);
        let colliders = yard.colliders();
        let check = |[x, y, z]: [f32; 3]| {
            assert!(inside(x, y, 0.));
            assert!(
                !colliders.overlaps([x, y], 0.34, [z, z + 1.74], LAYER_PIECE),
                "{x} {y} in cover"
            );
        };
        for i in 0..TEAM_STARTS {
            let a = team_start(0, i).0;
            check(a);
            for j in 0..TEAM_STARTS {
                let b = team_start(1, j).0;
                check(b);
                let dir = [b[0] - a[0], b[1] - a[1], 0.];
                let ray =
                    Ray::new([a[0], a[1], FLOOR + 1.5], dir, dir[0].hypot(dir[1])).mask(LASER_MASK);
                assert!(
                    colliders.raycast(&ray).is_some(),
                    "unfair sight line {i} to {j}"
                );
            }
        }
        for i in 0..FREE_STARTS {
            let a = free_start(i).0;
            check(a);
            for j in 0..i {
                let b = free_start(j).0;
                assert!((a[0] - b[0]).hypot(a[1] - b[1]) >= FREE_APART - 0.001);
            }
        }
    }

    #[test]
    fn the_range_stops_players_at_the_rail_and_rounds_at_the_backstop() {
        let land = course(RANGE);
        let colliders = land.colliders();
        let [x, y, z] = spawn(RANGE).unwrap();
        let mut p = PitState {
            x,
            y,
            z,
            ..PitState::default()
        };
        for i in 0..120 {
            p = land.step(
                p,
                PitInput {
                    my: 127,
                    buttons: if i % 18 == 0 { PitInput::JUMP } else { 0 },
                    ..PitInput::default()
                },
            );
            assert!(land.onward(p).is_none());
        }
        assert!((p.y - (y + 2.)).abs() < 0.25, "rail at {}", p.y);
        let north = Ray::new([x, y, z + 1.5], [0., 1., 0.], 110.).mask(LASER_MASK);
        let stop = colliders.raycast(&north).unwrap();
        assert!((stop.distance - range::BERM[0]).abs() < 0.01);
        let recoil =
            Ray::new([range::WALL_STATION[0], y, z + 1.5], [0., 1., 0.], 20.).mask(LASER_MASK);
        assert!((colliders.raycast(&recoil).unwrap().distance - 14.85).abs() < 0.01);
    }

    #[test]
    fn a_crate_exit_follows_the_ray_to_the_first_far_face() {
        let c = obstacles(ROOM).find(|b| b.kind == CRATE).unwrap();
        let p = [c.x - c.w * 0.5, c.y, FLOOR + 0.9];
        assert_eq!(surface(c.kind).thickness, 50);
        assert!((c.exit_distance(p, [1., 0., 0.]) - c.w).abs() < 0.001);
        assert!((c.exit_distance(p, [0.6, 0., 0.8]) - 0.25).abs() < 0.001);
    }
}
