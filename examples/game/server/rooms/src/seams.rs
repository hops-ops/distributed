//! Durable seam disturbances. Each destination survey has a finite number
//! of overlapping plates and ingress lanes, independent of world size.
use distributed_game::{FactCommand, GameRecord};
use game_sim::mobpit::{earth, living, parse_room, PitRoomContext, DOORWAYS, MAX_ROOM};
use serde::{Deserialize, Serialize};

pub const KIND: &str = "room-ecology";
pub const COMMAND: &str = "room_ecology.disturb";
pub use living::CRACK_SECONDS;
pub const EMBER_LIMIT: u8 = 2;
pub const EMBER_FLIGHT: u32 = 12;
/// A cold room can reconstruct a scar from an older arrival until regrowth.
pub const EMBER_MEMORY: u32 = 240;
const GRID: usize = distributed_game_world::ecology::woodland::GRID;
const N: usize = living::ICE_RES;
const INNER: usize = N * N;
pub(crate) const PLATES: usize = (N + 2) * (N + 2);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, GameRecord)]
pub struct Plate {
    pub x: i32,
    pub y: i32,
    pub cell: u8,
}

impl Plate {
    pub(crate) fn at(owner: PitRoomContext, local: [f32; 2]) -> Self {
        Self {
            x: owner.x,
            y: owner.y,
            cell: living::ice_cell(local) as u8,
        }
    }

    /// Interior indices deliberately don't change. Two complete outside
    /// rows (including corners), then the west and east columns follow.
    pub(crate) fn slot(self, room: (i32, i32)) -> Option<usize> {
        let cell = usize::from(self.cell);
        if cell >= INNER || self.x.unsigned_abs().max(self.y.unsigned_abs()) > MAX_ROOM as u32 {
            return None;
        }
        let n = N as i32;
        let i = (self.x - room.0) * n + (cell % N) as i32;
        let j = (self.y - room.1) * n + (cell / N) as i32;
        if !(-1..=n).contains(&i) || !(-1..=n).contains(&j) {
            return None;
        }
        Some(if j == -1 || j == n {
            INNER + usize::from(j == n) * (N + 2) + (i + 1) as usize
        } else if i == -1 || i == n {
            INNER + 2 * (N + 2) + usize::from(i == n) * N + j as usize
        } else {
            cell
        })
    }
}

fn is_seam(plate: Plate, room: (i32, i32)) -> bool {
    (-1..=1).any(|dx| {
        (-1..=1).any(|dy| (dx != 0 || dy != 0) && plate.slot((room.0 + dx, room.1 + dy)).is_some())
    })
}

/// One edge site's release at the source room's survey tick.
#[derive(Clone, Copy, Debug, PartialEq, GameRecord)]
pub struct FireContactSample {
    pub generation: u16,
    pub age: f32,
    pub release: u16,
    pub elevation: f32,
}

/// A complete contact face, with samples ordered by set bits in the mask.
/// Signed room ownership comes from the authenticated zone envelope.
#[derive(Clone, Debug, PartialEq, GameRecord)]
pub struct FireContact {
    pub tick: u64,
    pub revision: u16,
    pub mask: u64,
    pub samples: Vec<FireContactSample>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, GameRecord)]
pub struct Fracture {
    pub plate: Plate,
    pub until: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, GameRecord)]
pub struct Ember {
    pub x: i32,
    pub y: i32,
    pub lane: u8,
    pub hops: u8,
    pub sent: u32,
}

impl Ember {
    pub fn ingress(self, room: (i32, i32)) -> Option<(u8, u8)> {
        let (dx, dy) = (self.x.checked_sub(room.0)?, self.y.checked_sub(room.1)?);
        if dx.unsigned_abs().saturating_add(dy.unsigned_abs()) != 1
            || usize::from(self.lane) >= GRID
            || self.hops >= EMBER_LIMIT
        {
            return None;
        }
        let edge = match (dx, dy) {
            (-1, 0) => 0,
            (1, 0) => 1,
            (0, -1) => 2,
            (0, 1) => 3,
            _ => return None,
        };
        Some((edge, self.lane))
    }
}

/// A whole doorway, including both sides of the wall line and the
/// player's handoff margin. Coordinates name the sending authority.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, GameRecord)]
pub struct PassageSoil {
    pub x: i32,
    pub y: i32,
    pub seed: u32,
    pub depths: Vec<u8>,
}

impl PassageSoil {
    pub fn step(&self, room: (i32, i32)) -> Option<(i32, i32)> {
        let dx = self.x.checked_sub(room.0)?;
        let dy = self.y.checked_sub(room.1)?;
        (dx.unsigned_abs().saturating_add(dy.unsigned_abs()) == 1
            && self.x.unsigned_abs().max(self.y.unsigned_abs()) <= MAX_ROOM as u32
            && earth::valid_strip(&self.depths))
        .then_some((dx, dy))
    }
}

/// The damage to the walls of stones that a room has on one of its sides, for the room
/// there. Coordinates name the sending authority.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, GameRecord)]
pub struct WallNews {
    pub x: i32,
    pub y: i32,
    pub seed: u32,
    /// How many voxels are gone. That only grows, so it tells which news are newer.
    pub gone: u32,
    /// The stones that are not whole.
    pub damage: Vec<u8>,
}

impl WallNews {
    /// On which side of a room the sender is, as an index of [`DOORWAYS`].
    pub fn side(&self, room: (i32, i32)) -> Option<usize> {
        let step = (self.x.checked_sub(room.0)?, self.y.checked_sub(room.1)?);
        DOORWAYS.iter().position(|&(_, to)| to == step)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Disturbance {
    Ice { fracture: Fracture },
    Fire { ember: Ember },
    Earth { soil: PassageSoil },
    Wall { wall: WallNews },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeamInput {
    pub destination: String,
    pub disturbance: Disturbance,
}

impl FactCommand for SeamInput {
    const COMMAND: &'static str = COMMAND;
}

impl SeamInput {
    #[cfg(all(feature = "celld", target_arch = "wasm32"))]
    pub(crate) fn same_key(&self, other: &Self) -> bool {
        self.destination == other.destination
            && match (&self.disturbance, &other.disturbance) {
                (Disturbance::Ice { fracture: a }, Disturbance::Ice { fracture: b }) => {
                    a.plate == b.plate
                }
                (Disturbance::Fire { ember: a }, Disturbance::Fire { ember: b }) => {
                    (a.x, a.y, a.lane) == (b.x, b.y, b.lane)
                }
                // Every later send contains the full current strip.
                (Disturbance::Earth { .. }, Disturbance::Earth { .. })
                | (Disturbance::Wall { .. }, Disturbance::Wall { .. }) => true,
                _ => false,
            }
    }

    /// Authorize against the source from the trusted fact stamp. The
    /// caller cannot send to a distant zone or extend the event's life.
    pub fn valid(&self, from: &str, destination: &str, emitted: u32, now: u32) -> bool {
        let Some(source) = parse_room(from) else {
            return false;
        };
        let Some(dest) = parse_room(destination) else {
            return false;
        };
        if self.destination != destination || emitted > now.saturating_add(2) {
            return false;
        }
        match self.disturbance {
            Disturbance::Earth { ref soil } => {
                (soil.x, soil.y) == source && soil.step(dest).is_some()
            }
            Disturbance::Wall { ref wall } => {
                (wall.x, wall.y) == source && wall.side(dest).is_some()
            }
            Disturbance::Ice { fracture: f } => {
                f.plate.slot(source).is_some()
                    && f.plate.slot(dest).is_some()
                    && (source != dest || is_seam(f.plate, source))
                    && f.until > emitted
                    && f.until <= emitted.saturating_add(CRACK_SECONDS)
            }
            Disturbance::Fire { ember: e } => {
                (e.x, e.y) == source
                    && e.ingress(dest).is_some()
                    && e.sent <= emitted
                    && emitted - e.sent <= EMBER_MEMORY
            }
        }
    }
}

/// Bounded materialized state, written as one row, without an event log.
/// Ice is max-by-physical-plate, fire max-by-ingress-lane. A duplicate
/// or older delivery cannot reignite a consumed ember or extend a thaw.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeamView {
    pub version: u64,
    pub fractures: Vec<Fracture>,
    pub embers: Vec<Ember>,
    /// One permanent strip per adjacent room. Older cells have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub soil: Vec<PassageSoil>,
    /// The same for walls of stones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub walls: Vec<WallNews>,
}

impl SeamView {
    pub fn prune(&mut self, now: u32) {
        self.fractures.retain(|f| f.until > now);
        self.embers
            .retain(|e| e.sent.saturating_add(EMBER_MEMORY) > now);
    }

    /// Call only for inputs authorized by `SeamInput::valid`.
    /// Returns whether the materialized state changed.
    pub fn apply(&mut self, event: Disturbance, now: u32) -> bool {
        let old = (self.fractures.len(), self.embers.len());
        self.prune(now);
        let changed = match event {
            Disturbance::Earth { soil } => {
                if let Some(current) = self
                    .soil
                    .iter_mut()
                    .find(|s| (s.x, s.y) == (soil.x, soil.y))
                {
                    if current.seed == soil.seed {
                        earth::merge_strip(&mut current.depths, &soil.depths)
                    } else {
                        *current = soil;
                        true
                    }
                } else {
                    self.soil.push(soil);
                    true
                }
            }
            Disturbance::Wall { wall } => {
                let mut known = self.walls.iter_mut();
                match known.find(|w| (w.x, w.y) == (wall.x, wall.y)) {
                    Some(old) if old.seed == wall.seed && old.gone >= wall.gone => false,
                    Some(old) => {
                        *old = wall;
                        true
                    }
                    None => {
                        self.walls.push(wall);
                        true
                    }
                }
            }
            Disturbance::Ice { fracture } if fracture.until > now => {
                if let Some(current) = self
                    .fractures
                    .iter_mut()
                    .find(|f| f.plate == fracture.plate)
                {
                    if current.until < fracture.until {
                        *current = fracture;
                        true
                    } else {
                        false
                    }
                } else {
                    self.fractures.push(fracture);
                    true
                }
            }
            Disturbance::Fire { ember } if ember.sent.saturating_add(EMBER_MEMORY) > now => {
                if let Some(current) = self
                    .embers
                    .iter_mut()
                    .find(|e| (e.x, e.y, e.lane) == (ember.x, ember.y, ember.lane))
                {
                    if current.sent < ember.sent {
                        *current = ember;
                        true
                    } else {
                        false
                    }
                } else {
                    self.embers.push(ember);
                    true
                }
            }
            _ => false,
        };
        if changed || old != (self.fractures.len(), self.embers.len()) {
            self.version += 1;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn soil_survives_expiry_and_a_delayed_report_cannot_fill_a_cut() {
        use game_sim::mobpit::{RoomMovement, DEFAULT_SEED};
        let mut room = RoomMovement::new(PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        });
        let read = |room: &RoomMovement| SeamInput {
            destination: "pit.1.0".into(),
            disturbance: Disturbance::Earth {
                soil: PassageSoil {
                    x: 0,
                    y: 0,
                    seed: DEFAULT_SEED,
                    depths: room.cuts().passage((1, 0)).unwrap(),
                },
            },
        };
        let [earlier, current] = [17., 19.5].map(|x| {
            let z = room.terrain().surface(x, 0.).unwrap().0;
            assert!(room.excavate([x, 0., z]));
            let input = read(&room);
            assert!(input.valid("pit.0.0", "pit.1.0", 300, 300));
            assert!(!input.valid("pit.1.0", "pit.1.0", 300, 300));
            let distant = SeamInput {
                destination: "pit.1.1".into(),
                ..input.clone()
            };
            assert!(!distant.valid("pit.0.0", "pit.1.1", 300, 300));
            input.disturbance
        });
        let mut view: SeamView =
            serde_json::from_str(r#"{"version":0,"embers":[],"fractures":[]}"#).unwrap();
        assert_ne!(earlier, current);
        assert!(view.apply(current, 300));
        view.prune(10_000);
        assert!(!view.apply(earlier, 10_000));
        assert_eq!(view.version, 1);
        assert_eq!(view.soil[0].depths, room.cuts().passage((1, 0)).unwrap());
        let restored: SeamView =
            serde_json::from_slice(&serde_json::to_vec(&view).unwrap()).unwrap();
        assert_eq!(restored, view);
    }

    #[test]
    fn trusted_seams_expire_and_merge_monotonically() {
        let dest = "pit.-14.-18";
        let src = "pit.-15.-18";
        let f = Fracture {
            plate: Plate {
                x: -14,
                y: -18,
                cell: 0,
            },
            until: 144,
        };
        let input = SeamInput {
            destination: dest.into(),
            disturbance: Disturbance::Ice { fracture: f },
        };
        assert!(input.valid(src, dest, 100, 100));
        assert!(!input.valid("pit.-16.-18", dest, 100, 100));
        assert!(!input.valid(src, dest, 99, 100));
        let mut view = SeamView::default();
        assert!(view.apply(input.disturbance.clone(), 100));
        assert!(!view.apply(input.disturbance.clone(), 101));
        let e = Ember {
            x: -15,
            y: -18,
            lane: 2,
            hops: 1,
            sent: 100,
        };
        let fire = SeamInput {
            destination: dest.into(),
            disturbance: Disturbance::Fire { ember: e },
        };
        assert!(fire.valid(src, dest, 100, 110));
        assert!(view.apply(fire.disturbance.clone(), 110));
        assert!(!view.apply(fire.disturbance, 111));
        view.prune(144);
        assert!(view.fractures.is_empty());
        assert_eq!(view.embers, vec![e]);
        view.prune(340);
        assert!(view.embers.is_empty());
    }
}
