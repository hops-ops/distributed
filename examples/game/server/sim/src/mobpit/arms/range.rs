//! Fathom Range (ARMS-REQ-025): a 100 m lane on the plain west of Fathom
//! Yard, with still and moving targets at 10, 25, 50 and 100 m and a wall
//! that keeps the marks of a burst. The table is
//! `client/src/mobpit/arms/range.json`, read here and by
//! `client/src/mobpit/arms/range.ts`; `client/tests/range-cases.json` holds
//! where each target stands at given room ticks, which both sides must answer
//! alike.
//!
//! **A target is a body the room owns and nobody replicates.** It has the
//! standing capsules of `regions` facing the firing line, so it is
//! struck, and names its region, exactly as a person is. Where a moving one
//! stands is a function of the room tick alone (a sine across the lane), so
//! the room, rewound to the tick a shooter saw, and every client, drawing the
//! tick it shows, put it in the same place without a byte on the wire.
//!
//! The rows, all in centimetres unless named:
//!
//! - 0, the lane: the x of its centre line, the y of the firing line, half
//!   its width between the banks, the distance from the firing line to the
//!   berm's near face, the berm's depth and its height.
//! - 1, the banks and stations: the distance from the firing line where the
//!   side banks begin, their width and height; the targets' station and the
//!   wall's station, across the lane from its centre line (east positive);
//!   how long a fallen target lies before it stands again (ms).
//! - 2, the recoil wall: its distance, its centre across the lane, its width,
//!   height, the height of its foot above the floor and its thickness.
//! - 3 on, the targets: distance, centre across the lane, how far it sweeps
//!   either side of that (0 for a still target), the sweep's period in room
//!   ticks, its health, and a spare column.
use super::regions::{Pose, Stance};
use super::yard::FLOOR;

pub(crate) const TABLE: [[i32; 6]; 11] =
    include!("../../../../../client/src/mobpit/arms/range.json");
/// Rows before the targets.
const HEAD: usize = 3;
/// The targets on the lane.
pub const TARGETS: usize = TABLE.len() - HEAD;

const fn m(cm: i32) -> f32 {
    cm as f32 / 100.
}

/// The lane's centre line (room-local x) and its firing line (room-local y).
pub const LANE_X: f32 = m(TABLE[0][0]);
pub const FIRING_Y: f32 = m(TABLE[0][1]);
/// Half the lane's width between its banks.
pub const HALF_WIDTH: f32 = m(TABLE[0][2]);
/// From the firing line to the berm's near face, the berm's depth and its height.
pub const BERM: [f32; 3] = [m(TABLE[0][3]), m(TABLE[0][4]), m(TABLE[0][5])];
/// Where the side banks begin past the firing line, their width and height.
pub const BANKS: [f32; 3] = [m(TABLE[1][0]), m(TABLE[1][1]), m(TABLE[1][2])];
/// Room-local: where a traveller stands to fire at the targets, and at the wall.
pub const STATION: [f32; 2] = [LANE_X + m(TABLE[1][3]), FIRING_Y];
pub const WALL_STATION: [f32; 2] = [LANE_X + m(TABLE[1][4]), FIRING_Y];
/// How long a fallen target lies before it stands again (ms).
pub const RISE_MS: u64 = TABLE[1][5] as u64;
/// The recoil wall: its centre (room-local x, y), width, height, foot and thickness.
pub const WALL: Board = Board {
    x: LANE_X + m(TABLE[2][1]),
    y: FIRING_Y + m(TABLE[2][0]),
    width: m(TABLE[2][2]),
    height: m(TABLE[2][3]),
    foot: m(TABLE[2][4]),
    thickness: m(TABLE[2][5]),
};
/// How tall a target stands: the standing reference height, so its capsules are a person's.
pub const HEIGHT: f32 = Stance::Standing.reference();
/// A target faces the firing line (south).
pub const FACING: f32 = -std::f32::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Board {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub foot: f32,
    pub thickness: f32,
}

/// One target as the table states it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// From the firing line (m).
    pub distance: f32,
    /// Across the lane from its centre line, east positive (m).
    pub across: f32,
    /// How far it sweeps either side (m): 0 for a still target.
    pub sweep: f32,
    /// The sweep's period in room ticks.
    pub period: u32,
    pub health: u8,
}

pub fn target(i: usize) -> Target {
    let r = TABLE[HEAD + i];
    Target {
        distance: m(r[0]),
        across: m(r[1]),
        sweep: m(r[2]),
        period: r[3] as u32,
        health: r[4] as u8,
    }
}

impl Target {
    pub fn moving(&self) -> bool {
        self.sweep > 0. && self.period > 0
    }

    /// Where its feet are at room tick `tick` (fractional), room-local.
    pub fn feet(&self, tick: f64) -> [f32; 3] {
        let across = if self.moving() {
            let p = f64::from(self.period);
            let phase = tick.rem_euclid(p) / p;
            f64::from(self.across) + f64::from(self.sweep) * (std::f64::consts::TAU * phase).sin()
        } else {
            f64::from(self.across)
        };
        [
            (f64::from(LANE_X) + across) as f32,
            FIRING_Y + self.distance,
            FLOOR,
        ]
    }

    /// How it stands: a person's capsules, facing the firing line.
    pub fn pose(&self) -> Pose {
        Pose::new(Stance::Standing, HEIGHT, FACING)
    }
}

/// Room-local: on the lane between its banks, from `margin` behind the firing line to the berm.
pub fn on_lane(x: f32, y: f32, margin: f32) -> bool {
    (x - LANE_X).abs() < HALF_WIDTH + margin && y > FIRING_Y - margin && y < FIRING_Y + BERM[0]
}

/// The lane's pieces, centimetres from the lane's centre line and firing line:
/// x, y, width, depth, height, kind (`yard.rs` kinds).
pub fn pieces() -> impl Iterator<Item = [f32; 6]> {
    use super::yard::{BANK, BOARD, MARK};
    let bank_long = BERM[0] - BANKS[0];
    let bank_y = BANKS[0] + bank_long / 2.;
    let side = HALF_WIDTH + BANKS[1] / 2.;
    [
        // The backstop: earth, which stops every round, wider than the lane.
        [
            0.,
            BERM[0] + BERM[1] / 2.,
            2. * (HALF_WIDTH + BANKS[1]),
            BERM[1],
            BERM[2],
            BANK as f32,
        ],
        // Side banks the length of the lane, so nothing leaves it sideways at a standing eye.
        [-side, bank_y, BANKS[1], bank_long, BANKS[2], BANK as f32],
        [side, bank_y, BANKS[1], bank_long, BANKS[2], BANK as f32],
        // The recoil wall: a timber board too thick for any round, which keeps a burst's marks.
        [
            WALL.x - LANE_X,
            WALL.y - FIRING_Y,
            WALL.width,
            WALL.thickness,
            WALL.height,
            BOARD as f32,
        ],
        // Where to stand: for the targets, and for the wall.
        [STATION[0] - LANE_X, 0., 1.2, 1.2, 0., MARK as f32],
        [WALL_STATION[0] - LANE_X, 0., 1.2, 1.2, 0., MARK as f32],
    ]
    .into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_distances_each_with_a_still_and_a_moving_target() {
        let mut seen = Vec::new();
        for i in 0..TARGETS {
            let t = target(i);
            seen.push((t.distance as i32, t.moving()));
            // Every target stands on the lane, clear of the banks across its whole sweep.
            for tick in 0..240 {
                let [x, y, _] = t.feet(f64::from(tick));
                assert!(
                    on_lane(x, y, 0.) && (x - LANE_X).abs() < HALF_WIDTH - 0.5,
                    "{i} at {x} {y}"
                );
            }
        }
        for d in [10, 25, 50, 100] {
            assert!(
                seen.contains(&(d, false)) && seen.contains(&(d, true)),
                "{d} m: {seen:?}"
            );
        }
    }

    /// From the station's eye every target's head and chest are in sight past every other target, at
    /// every tick of every sweep: no target hides another. (Solids: `yard.rs::the_lane_is_level_and_clear`.)
    #[test]
    fn no_target_hides_another_from_the_station() {
        let eye = [STATION[0], STATION[1], FLOOR + 1.5];
        for tick in 0..2520 {
            let tick = f64::from(tick);
            for i in 0..TARGETS {
                let shape = target(i).pose().shape();
                let feet = target(i).feet(tick);
                for capsule in [0, 1] {
                    let c = shape.capsules[capsule];
                    let at = [
                        feet[0] + (c.a[0] + c.b[0]) / 2.,
                        feet[1] + (c.a[1] + c.b[1]) / 2.,
                        feet[2] + (c.a[2] + c.b[2]) / 2.,
                    ];
                    let to = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
                    let n = to[0].hypot(to[1]).hypot(to[2]);
                    let dir = to.map(|v| v / n);
                    for j in (0..TARGETS).filter(|&j| j != i) {
                        let other = target(j);
                        let met = other.pose().shape().meet(other.feet(tick), eye, dir, n);
                        assert!(
                            met.is_none(),
                            "target {j} hides target {i}'s capsule {capsule} at tick {tick}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_moving_target_is_where_the_shared_cases_put_it() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../client/tests/range-cases.json"))
                .unwrap();
        let cases = cases.as_array().unwrap();
        assert!(cases.len() >= 16);
        for case in cases {
            let i = case["target"].as_u64().unwrap() as usize;
            let tick = case["tick"].as_f64().unwrap();
            let [x, y, z] = target(i).feet(tick);
            let want = case["feet"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap() as f32)
                .collect::<Vec<_>>();
            let off = (x - want[0]).hypot(y - want[1]).hypot(z - want[2]);
            assert!(
                off < 1e-3,
                "target {i} at tick {tick}: {:?} against {want:?}",
                [x, y, z]
            );
        }
    }
}
