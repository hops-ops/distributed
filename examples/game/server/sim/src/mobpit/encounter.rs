//! A run of waves in an arena room. Everything here is pure: the room
//! tells the director what it sees each tick and acts on the cue it gets
//! back. Which rooms are arenas, what a wave holds and what it drops follow
//! from the seed, so the authority, a restored room and a page agree.

use super::{boss_room, hood_of, ramp_and_platform_circles, room_holes, room_obstacles};
use crate::grid;

/// Waves in one run.
pub const WAVES: u8 = 3;
/// A wave is announced this long before its mobs appear (1.2 s).
pub const TELEGRAPH_TICKS: u16 = 36;
/// Time to breathe after a wave (8 s). The rune ends it early.
pub const BREATHER_TICKS: u16 = 240;
/// The rune in the middle of an arena: standing on it starts a run or the
/// next wave.
pub const RUNE: (f32, f32) = (0.0, 0.0);
/// How long a player stands on the rune before it counts (0.8 s). The
/// middle of an arena is where the fight is and where its loot falls, so
/// walking across the rune asks for nothing.
pub const RUNE_TICKS: u16 = 24;
/// Radius of the rune (m).
pub const RUNE_RADIUS: f32 = 1.6;
/// How close a player must come to what lies on the floor (m).
pub const PICKUP_RADIUS: f32 = 1.1;
/// A drop flies this long before anyone can take it (0.5 s).
pub const DROP_TICKS: u64 = 15;
/// It lands this far from where the last mob fell, away from the nearest
/// fighter, so that it is seen to land and has to be walked to (m).
pub const DROP_POP: f32 = 2.6;
/// Most drops on the floor of one room; the oldest goes first.
pub const MAX_DROPS: usize = 8;
/// The deepest level a run counts to.
pub const MAX_DEPTH: u8 = 63;

/// Chosen with the `choose_a_salt` test, so that the curated rooms stay as
/// they are and an arena lies three rooms from the entrance.
const SALT_ARENA: u32 = 29_128;
const SALT_WAVE: u32 = 920;
const SALT_DROP: u32 = 930;
/// An arena three rooms from the entrance of the default world, for guides
/// and tests.
pub const NEAREST: (i32, i32) = (1, 3);
/// One room in this many is an arena.
const ARENA_ONE_IN: u32 = 7;

/// Whether room `room` is an arena: one room in seven whose middle is level,
/// open ground for the rune. The entrance and the rooms around it are
/// ordinary, so that nobody meets a run before the game itself, and so is a
/// boss room.
pub fn arena(seed: u32, room: (i32, i32)) -> bool {
    arena_by_lot(seed, SALT_ARENA, room)
        && boss_room(seed, hood_of(room)) != room
        && rune_is_clear(seed, room)
}

/// Rooms this near the entrance (in rooms, either way) are never arenas.
pub const ARENA_FREE: u32 = 2;

fn arena_by_lot(seed: u32, salt: u32, room: (i32, i32)) -> bool {
    room.0.unsigned_abs().max(room.1.unsigned_abs()) > ARENA_FREE
        && grid::mix(seed, salt, room.0, room.1).is_multiple_of(ARENA_ONE_IN)
}

fn rune_is_clear(seed: u32, room: (i32, i32)) -> bool {
    // A player's width beyond the rune, as the room keeps around its doors.
    let reach = RUNE_RADIUS + 0.8;
    let away = |x: f32, y: f32, r: f32| (x - RUNE.0).hypot(y - RUNE.1) > r + reach;
    room_obstacles(seed, room)
        .1
        .iter()
        .all(|o| away(o.x, o.y, o.r))
        && ramp_and_platform_circles(seed, room)
            .iter()
            .all(|&(x, y, r)| away(x, y, r))
        && room_holes(seed, room).iter().all(|h| {
            RUNE.0 + reach < h.x0
                || RUNE.0 - reach > h.x1
                || RUNE.1 + reach < h.y0
                || RUNE.1 - reach > h.y1
        })
}

/// The mob slots wave `wave` (from 1) wakes, out of the room's `slots`, at
/// `depth`. More with each wave and each level, spread around the room.
pub fn wave_slots(seed: u32, room: (i32, i32), depth: u8, wave: u8, slots: usize) -> Vec<usize> {
    let count = (2 + usize::from(wave) + usize::from(depth)).min(slots);
    if count == 0 {
        return Vec::new();
    }
    let turn = grid::mix(seed, SALT_WAVE + u32::from(wave), room.0, room.1) as usize % slots;
    (0..count)
        .map(|i| (turn + i * slots / count) % slots)
        .collect()
}

/// The item (an index into [`vesper::ITEMS`]) that wave `wave` of run
/// `serial` drops. Items of a higher rank are rarer.
pub fn drop_item(seed: u32, room: (i32, i32), serial: u32, wave: u8) -> u8 {
    let weight = |item: usize| u32::from(vesper::MAX_RANK + 1 - vesper::item_rank(item));
    let total: u32 = (0..vesper::ITEMS.len()).map(weight).sum();
    let roll = grid::hash32(
        grid::mix(seed, SALT_DROP, room.0, room.1)
            ^ serial.wrapping_mul(0x9e37_79b9)
            ^ u32::from(wave),
    ) % total;
    let mut below = 0;
    for item in 0..vesper::ITEMS.len() {
        below += weight(item);
        if roll < below {
            return item as u8;
        }
    }
    0
}

/// Where a run stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    /// Nobody has started a run.
    #[default]
    Idle = 0,
    /// A wave is announced.
    Telegraph = 1,
    /// Its mobs are in the room.
    Active = 2,
    /// Between two waves.
    Breather = 3,
    /// The last wave fell.
    Victory = 4,
    /// No fighter was left.
    Wipe = 5,
}

impl Phase {
    /// The phase with this discriminant.
    pub fn from_index(index: u8) -> Option<Self> {
        Some(match index {
            0 => Self::Idle,
            1 => Self::Telegraph,
            2 => Self::Active,
            3 => Self::Breather,
            4 => Self::Victory,
            5 => Self::Wipe,
            _ => return None,
        })
    }
}

/// What the room sees in one tick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen {
    /// Wave mobs alive.
    pub alive: u8,
    /// Players alive in the room.
    pub fighters: u8,
    /// A player has stood on the rune long enough, or asked from where it
    /// stands, this tick.
    pub stepped: bool,
}

/// What the room does about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    /// Announce where this wave will appear.
    Announce(u8),
    /// Wake this wave's mobs.
    Spawn(u8),
    /// This wave fell: drop its loot. The run is over when the phase is
    /// [`Phase::Victory`].
    Cleared(u8),
    /// Send the mobs away. The run is over.
    Wipe,
}

/// The director of one room's runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Run {
    /// Where the run stands.
    pub phase: Phase,
    /// The current wave, from 1; 0 before the first run.
    pub wave: u8,
    /// Ticks left of a telegraph or a breather.
    pub timer: u16,
    /// Victories in a row: how much harder the next run is.
    pub depth: u8,
    /// Runs started in this room, ever: names what a run drops.
    pub serial: u32,
}

impl Run {
    /// A run is going on (from its first telegraph to its end).
    pub fn running(self) -> bool {
        matches!(
            self.phase,
            Phase::Telegraph | Phase::Active | Phase::Breather
        )
    }

    /// Advance one tick.
    pub fn step(&mut self, seen: Seen) -> Option<Cue> {
        match self.phase {
            Phase::Idle | Phase::Victory | Phase::Wipe => {
                if !seen.stepped {
                    return None;
                }
                // Deeper after a victory, from the top after a wipe.
                self.depth = match self.phase {
                    Phase::Victory => (self.depth + 1).min(MAX_DEPTH),
                    Phase::Wipe => 0,
                    _ => self.depth,
                };
                self.serial = self.serial.wrapping_add(1);
                self.announce(1)
            }
            _ if seen.fighters == 0 => {
                self.phase = Phase::Wipe;
                self.timer = 0;
                Some(Cue::Wipe)
            }
            Phase::Telegraph => {
                self.timer = self.timer.saturating_sub(1);
                (self.timer == 0).then(|| {
                    self.phase = Phase::Active;
                    Cue::Spawn(self.wave)
                })
            }
            Phase::Active => (seen.alive == 0).then(|| {
                if self.wave >= WAVES {
                    self.phase = Phase::Victory;
                } else {
                    self.phase = Phase::Breather;
                    self.timer = BREATHER_TICKS;
                }
                Cue::Cleared(self.wave)
            }),
            Phase::Breather => {
                self.timer = self.timer.saturating_sub(1);
                if self.timer == 0 || seen.stepped {
                    self.announce(self.wave + 1)
                } else {
                    None
                }
            }
        }
    }

    fn announce(&mut self, wave: u8) -> Option<Cue> {
        self.phase = Phase::Telegraph;
        self.wave = wave;
        self.timer = TELEGRAPH_TICKS;
        Some(Cue::Announce(wave))
    }

    /// Index into [`PHASES`] for a page.
    pub fn code(self) -> u8 {
        self.phase as u8 + 1
    }

    /// Quarter seconds left of a telegraph or a breather, rounded up.
    pub fn quarters(self) -> u8 {
        self.timer.div_ceil(8).min(u16::from(u8::MAX)) as u8
    }
}

/// What a page calls each phase, by [`Run::code`]. Zero is a room that is
/// not an arena.
pub const PHASES: [&str; 7] = [
    "none",
    "idle",
    "telegraph",
    "active",
    "breather",
    "victory",
    "wipe",
];

#[cfg(test)]
mod tests {
    use super::super::{pit_room, PitRoomContext, DEFAULT_SEED};
    use super::*;

    fn seen(alive: u8, fighters: u8, stepped: bool) -> Seen {
        Seen {
            alive,
            fighters,
            stepped,
        }
    }

    /// Step with nothing happening until a cue comes, at most `limit` ticks.
    fn wait(run: &mut Run, alive: u8, limit: u16) -> (u16, Option<Cue>) {
        for tick in 1..=limit {
            if let Some(cue) = run.step(seen(alive, 1, false)) {
                return (tick, Some(cue));
            }
        }
        (limit, None)
    }

    #[test]
    fn a_run_goes_through_three_waves_to_victory_and_then_deeper() {
        let mut run = Run::default();
        assert_eq!(run.step(seen(0, 1, false)), None, "nothing until the rune");
        assert_eq!(run.step(seen(0, 1, true)), Some(Cue::Announce(1)));
        assert_eq!((run.serial, run.depth, run.phase), (1, 0, Phase::Telegraph));
        for wave in 1..=WAVES {
            assert_eq!(
                wait(&mut run, 0, TELEGRAPH_TICKS),
                (TELEGRAPH_TICKS, Some(Cue::Spawn(wave)))
            );
            // A second step onto the rune during a wave does nothing.
            assert_eq!(run.step(seen(3, 1, true)), None);
            assert_eq!(wait(&mut run, 3, 500), (500, None), "mobs still stand");
            assert_eq!(run.step(seen(0, 1, false)), Some(Cue::Cleared(wave)));
            if wave < WAVES {
                assert_eq!(run.phase, Phase::Breather);
                assert_eq!(
                    wait(&mut run, 0, BREATHER_TICKS),
                    (BREATHER_TICKS, Some(Cue::Announce(wave + 1)))
                );
            }
        }
        assert_eq!(run.phase, Phase::Victory);
        assert!(!run.running());
        assert_eq!(run.step(seen(0, 1, true)), Some(Cue::Announce(1)));
        assert_eq!((run.serial, run.depth), (2, 1));
    }

    #[test]
    fn the_rune_ends_a_breather_early() {
        let mut run = Run::default();
        run.step(seen(0, 1, true));
        wait(&mut run, 0, TELEGRAPH_TICKS);
        assert_eq!(run.step(seen(0, 1, false)), Some(Cue::Cleared(1)));
        assert_eq!(run.step(seen(0, 1, false)), None);
        assert_eq!(run.step(seen(0, 1, true)), Some(Cue::Announce(2)));
    }

    #[test]
    fn a_run_without_fighters_is_a_wipe_and_starts_from_the_top() {
        for at in [Phase::Telegraph, Phase::Active, Phase::Breather] {
            let mut run = Run {
                phase: at,
                wave: 2,
                timer: 9,
                depth: 4,
                serial: 7,
            };
            assert_eq!(run.step(seen(2, 0, false)), Some(Cue::Wipe), "{at:?}");
            assert_eq!(run.phase, Phase::Wipe);
            assert_eq!(run.step(seen(0, 0, false)), None);
            assert_eq!(run.step(seen(0, 1, true)), Some(Cue::Announce(1)));
            assert_eq!((run.depth, run.serial), (0, 8));
        }
    }

    #[test]
    fn a_page_reads_the_phase_by_name_and_the_wait_in_quarter_seconds() {
        let mut run = Run::default();
        assert_eq!(PHASES[usize::from(run.code())], "idle");
        run.step(seen(0, 1, true));
        assert_eq!(PHASES[usize::from(run.code())], "telegraph");
        assert_eq!(run.quarters(), (TELEGRAPH_TICKS.div_ceil(8)) as u8);
        // One tick left still shows as a quarter second.
        run.timer = 1;
        assert_eq!(run.quarters(), 1);
        run.phase = Phase::Wipe;
        assert_eq!(PHASES[usize::from(run.code())], "wipe");
    }

    #[test]
    fn waves_grow_and_wake_distinct_slots_of_the_room() {
        for slots in 6..=12 {
            let mut last = 0;
            for wave in 1..=WAVES {
                let woken = wave_slots(DEFAULT_SEED, (3, -2), 0, wave, slots);
                assert!(woken.len() > last && woken.len() <= slots);
                last = woken.len();
                let mut unique = woken.clone();
                unique.sort_unstable();
                unique.dedup();
                assert_eq!(unique.len(), woken.len(), "{slots} slots, wave {wave}");
                assert!(woken.iter().all(|&s| s < slots));
            }
            // However deep, never more than the room holds.
            assert_eq!(
                wave_slots(DEFAULT_SEED, (3, -2), MAX_DEPTH, WAVES, slots).len(),
                slots
            );
        }
        assert!(wave_slots(DEFAULT_SEED, (3, -2), 0, 1, 0).is_empty());
    }

    /// Rooms the atlas, the guides and other tests start in or walk through.
    /// They were chosen for what the seed puts there, which is not a run.
    const CURATED: [(i32, i32); 50] = [
        (-11, -12),
        (-12, 18),
        (-14, -18),
        (-15, -18),
        (-16, -18),
        (-16, 16),
        (-16, 29),
        (-18, 10),
        (-22, 15),
        (-3, -1),
        (-3, 1),
        (-4, 1),
        (-6, 0),
        (-7, -4),
        (-7, -5),
        (-8, -4),
        (-88, -94),
        (-9, -11),
        (-9, -12),
        (-9, -14),
        (-9, -16),
        (0, 3),
        (10, -17),
        (10, -7),
        (2, -10),
        (2, -7),
        (22, -15),
        (22, -16),
        (23, -6),
        (24, -6),
        (25, -6),
        (26, -6),
        (3, -1),
        (3, 0),
        (3, 3),
        (3, 4),
        (4, -17),
        (4, 0),
        (4, 20),
        (4, 21),
        (4, 22),
        (6, -3),
        (6, -8),
        (6, 10),
        (6, 8),
        (6, 9),
        (7, 3),
        (-1, -3),
        (1, -3),
        (3, 1),
    ];

    #[test]
    #[ignore = "prints salts that keep the curated rooms: run by hand to choose SALT_ARENA"]
    fn choose_a_salt() {
        let (mut kept, mut shown) = (0, 0);
        for salt in 910..40_000 {
            if !CURATED
                .iter()
                .all(|&at| !arena_by_lot(DEFAULT_SEED, salt, at))
            {
                continue;
            }
            kept += 1;
            let near: Vec<(i32, i32)> = (-3..=3)
                .flat_map(|x| (-3..=3).map(move |y| (x, y)))
                .filter(|&at| {
                    arena_by_lot(DEFAULT_SEED, salt, at) && rune_is_clear(DEFAULT_SEED, at)
                })
                .collect();
            if !near.is_empty() && shown < 12 {
                shown += 1;
                println!("salt {salt}: {near:?}");
            }
        }
        println!("{kept} salts keep the curated rooms");
    }

    #[test]
    fn arenas_are_common_enough_to_find_and_leave_the_curated_rooms_alone() {
        let mut found = 0;
        let mut near = Vec::new();
        for x in -12..=12 {
            for y in -12..=12 {
                if !arena(DEFAULT_SEED, (x, y)) {
                    continue;
                }
                found += 1;
                let layout = pit_room(&PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                });
                assert!(!layout.boss && x.abs().max(y.abs()) > 2);
                assert!(layout.mobs.len() >= 6, "an arena has slots to wake");
                // The rune is not under an obstacle or over a trench.
                assert!(layout
                    .obstacles
                    .iter()
                    .all(|o| { (o.x - RUNE.0).hypot(o.y - RUNE.1) > o.r + RUNE_RADIUS }));
                assert!(layout.holes.iter().all(|h| !h.contains(RUNE.0, RUNE.1)));
                if x.abs().max(y.abs()) == 3 {
                    near.push((x, y));
                }
            }
        }
        assert!((25..=120).contains(&found), "{found} arenas in 625 rooms");
        // The nearest are three rooms from the entrance. The guides name one.
        assert!(near.contains(&NEAREST), "{near:?}");
        for at in CURATED {
            assert!(
                !arena(DEFAULT_SEED, at),
                "pit.{}.{} became an arena",
                at.0,
                at.1
            );
        }
    }

    #[test]
    fn every_item_drops_and_the_rare_ones_less_often() {
        let mut count = [0u32; 16];
        for serial in 0..4000 {
            let item = drop_item(DEFAULT_SEED, (1, 2), serial, 1 + (serial % 3) as u8);
            assert_eq!(
                item,
                drop_item(DEFAULT_SEED, (1, 2), serial, 1 + (serial % 3) as u8)
            );
            count[usize::from(item)] += 1;
        }
        let items = vesper::ITEMS.len();
        assert!(count[..items].iter().all(|&n| n > 0));
        assert_eq!(count[items..].iter().sum::<u32>(), 0);
        let (common, epic) = (0..items).fold((0, 0), |(c, e), i| match vesper::item_rank(i) {
            1 => (c + count[i], e),
            5 => (c, e + count[i]),
            _ => (c, e),
        });
        assert!(common > epic, "{common} common against {epic} epic");
    }
}
