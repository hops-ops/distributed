//! A companion keeps its own progress even when recalled. Only the room
//! identifies which animal was present. The Crawler computes the award.
use distributed_game::GameRecord;
use serde::{Deserialize, Serialize};

pub const MASTERY: u8 = 200;
pub const BOND_FLOORS: [u8; 5] = [0, 10, 40, 100, MASTERY];
pub const FANG: u8 = 1;
pub const STAR: u8 = 2;

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    GameRecord,
    distributed::command::CommandOutput,
)]
pub struct Training {
    pub xp: u8,
    pub charm: u8,
    /// Logical time of this animal's last equipment change. Independent
    /// of other animals, the player's outfit, calls and ability use.
    pub stamp: u64,
}

impl Training {
    pub fn rank(self) -> u8 {
        BOND_FLOORS.partition_point(|floor| *floor <= self.xp) as u8
    }

    pub fn can_equip(self, charm: u8) -> bool {
        self.xp >= BOND_FLOORS[1] && matches!(charm, 0 | FANG | STAR)
    }

    pub(crate) fn after_kill(self, xp: u32) -> u8 {
        (u32::from(self.xp) + xp).min(u32::from(MASTERY)) as u8
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    GameRecord,
    distributed::command::CommandOutput,
)]
pub struct Bonds {
    pub hawk: Training,
    pub owl: Training,
    pub dog: Training,
    pub cat: Training,
    pub goat: Training,
}

impl Bonds {
    pub fn animals(&self) -> [Training; 5] {
        [self.hawk, self.owl, self.dog, self.cat, self.goat]
    }

    pub fn get(&self, species: u8) -> Training {
        match species {
            1 => self.hawk,
            2 => self.owl,
            3 => self.dog,
            4 => self.cat,
            5 => self.goat,
            _ => Training::default(),
        }
    }

    pub fn get_mut(&mut self, species: u8) -> Option<&mut Training> {
        match species {
            1 => Some(&mut self.hawk),
            2 => Some(&mut self.owl),
            3 => Some(&mut self.dog),
            4 => Some(&mut self.cat),
            5 => Some(&mut self.goat),
            _ => None,
        }
    }

    /// Cold reads, signed doorway tickets and kill receipts can overlap.
    /// XP only increases. A late award cannot undo newer equipment.
    pub fn merge(&mut self, incoming: Self) {
        for (species, other) in (1..).zip(incoming.animals()) {
            let here = self.get_mut(species).unwrap();
            here.xp = here.xp.max(other.xp.min(MASTERY));
            if other.stamp > here.stamp && other.can_equip(other.charm) {
                here.charm = other.charm;
                here.stamp = other.stamp;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Crawler, EquipCharmInput, KillReceipt, MobKilledArgs, RecordKillInput, MOB_KILLED_EVENT,
    };

    fn credit(c: &mut Crawler, companion: u8, tier: u8) -> KillReceipt {
        c.record_kill(
            "p",
            RecordKillInput {
                mob: format!("pit.0.0/m{}", c.kills + 1),
                tier,
                name: "Ana".into(),
                companion: Some(companion),
            },
        )
        .unwrap()
    }

    #[test]
    fn only_the_pet_present_at_the_kill_trains_and_the_public_kill_stays_intact() {
        let mut c = Crawler::default();
        // A delayed save may still name a different pet.
        c.save_companion(
            "p",
            crate::SaveCompanionInput {
                kind: 4,
                stamp: 30,
                ready_ms: 0,
            },
        )
        .unwrap();
        for (species, tier) in [
            (3, 1),
            (5, 2),
            (1, 3),
            (2, 4),
            (2, 1),
            (0, 3),
            (255, 1),
            (3, 3),
        ] {
            let before = c.version();
            let kill = credit(&mut c, species, tier);
            assert_eq!(kill.bonds, c.bonds);
            assert_eq!(kill.sequence, c.version());
            let record = c.entity.events().last().unwrap();
            assert_eq!(record.event_name, MOB_KILLED_EVENT);
            let args: MobKilledArgs = record.decode().unwrap();
            assert_eq!(args, ("p".into(), "Ana".into(), kill.mob, tier, kill.xp));
            assert_eq!(
                c.version() - before,
                if matches!(species, 0 | 255) || (species == 2 && tier == 1) {
                    1
                } else {
                    2
                }
            );
        }
        assert_eq!(c.bonds.animals().map(|a| a.xp), [60, 200, 70, 0, 25]);
        assert_eq!((c.xp, c.kills), (435, 8));
        assert_eq!(c.entity.pending_domain_events().len(), 8);
        assert_eq!(
            distributed::hydrate::<Crawler>(c.entity.clone())
                .unwrap()
                .snapshot(),
            c.snapshot()
        );
    }

    #[test]
    fn old_facts_and_receipts_still_decode_without_training_and_legacy_kills_replay() {
        let input = serde_json::from_str::<RecordKillInput>(
            r#"{"mob":"pit.2.3/m1","name":"Kai","tier":2}"#,
        )
        .unwrap();
        let mut c = Crawler::default();
        let mut saved = serde_json::to_value(c.record_kill("p", input).unwrap()).unwrap();
        assert_eq!(c.version(), 1);
        saved.as_object_mut().unwrap().remove("bonds");
        let receipt: KillReceipt = serde_json::from_value(saved).unwrap();
        assert_eq!(receipt.bonds, Bonds::default());
        let old = distributed::hydrate::<Crawler>(c.entity.clone()).unwrap();
        assert_eq!((old.xp, old.bonds), (25, Bonds::default()));
    }

    #[test]
    fn locks_rank_boundaries_and_reordered_equipment_are_per_animal() {
        let mut c = Crawler::default();
        let request = |species, charm, stamp| EquipCharmInput {
            species,
            charm,
            stamp,
        };
        for (species, charm, stamp) in [(0, STAR, 1), (6, FANG, 2), (1, STAR, 30), (5, 0, 3)] {
            assert!(c.equip_charm("p", request(species, charm, stamp)).is_err());
        }
        assert_eq!(c.version(), 0);
        let early = credit(&mut c, 3, 1).bonds;
        for (species, charm, stamp) in [(3, FANG, 0), (3, 3, 1), (3, 255, 1), (4, STAR, 5)] {
            assert!(c.equip_charm("p", request(species, charm, stamp)).is_err());
        }
        c.equip_charm("p", request(3, FANG, 33)).unwrap();
        credit(&mut c, 4, 2);
        c.equip_charm("p", request(4, STAR, 2)).unwrap();
        let choices = c.bonds;
        c.equip_charm("p", request(3, 0, 35)).unwrap();
        let saved = c.version();
        for stamp in [33, 34, 35] {
            let receipt = c.equip_charm("p", request(3, STAR, stamp)).unwrap();
            assert_eq!((receipt.training.charm, receipt.training.stamp), (0, 35));
        }
        assert_eq!(c.version(), saved);
        let cap = credit(&mut c, 3, 4).bonds;
        let mut joined = Bonds::default();
        for msg in [choices, early, cap, early, choices] {
            joined.merge(msg);
        }
        assert_eq!(joined, cap);
        assert_eq!(
            (joined.cat.charm, joined.dog.charm, joined.dog.xp),
            (STAR, 0, MASTERY)
        );
        assert_eq!(
            distributed::hydrate::<Crawler>(c.entity.clone())
                .unwrap()
                .snapshot(),
            c.snapshot()
        );
        for (xp, rank) in [
            (0, 1),
            (9, 1),
            (10, 2),
            (39, 2),
            (40, 3),
            (99, 3),
            (100, 4),
            (199, 4),
            (200, 5),
            (255, 5),
        ] {
            assert_eq!(
                Training {
                    xp,
                    ..Default::default()
                }
                .rank(),
                rank
            );
        }
    }
}
