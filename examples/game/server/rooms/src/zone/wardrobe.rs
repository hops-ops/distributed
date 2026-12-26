//! Apply changes only after the player's own Crawler commits them.
//! A signed door ticket carries the last confirmed choices and, if needed,
//! a pending compare-and-swap. Either room may deliver it exactly once.
use super::{
    rooms::living, Ctx, FactOutcome, FactSettlement, GameRecord, MobPit, MoveState, PitEvent,
    PlayerId,
};
use game_sim::mobpit::Fitting;
use game_sim::vesper::{self, Kit};
use mobpit_crawler::{owned, wardrobe_rank, CharacterReceipt, SaveCharacterInput};

#[derive(Clone, Copy, GameRecord)]
pub(super) struct Character {
    pub look: u32,
    pub gear: u32,
    pub physique: u32,
    pub revision: u32,
    pub kills: u32,
    /// Items picked up, a mask over `vesper::ITEMS`.
    pub loot: u16,
}

#[derive(GameRecord)]
pub(super) struct Ticket {
    current: Character,
    pending: bool,
    look: u32,
    gear: u32,
    physique: u32,
}

// The first equipment release carried two 16-bit kits and no physique.
// Keep its wire layout separate so a doorway can finish during an upgrade.
#[derive(GameRecord)]
struct LegacyCharacter {
    look: u32,
    gear: u16,
    revision: u32,
    kills: u32,
}

#[derive(GameRecord)]
pub(super) struct LegacyTicket {
    current: LegacyCharacter,
    pending: bool,
    look: u32,
    gear: u16,
}

impl From<LegacyTicket> for Ticket {
    fn from(old: LegacyTicket) -> Self {
        Self {
            current: Character {
                look: old.current.look,
                gear: old.current.gear.into(),
                physique: 0,
                revision: old.current.revision,
                kills: old.current.kills,
                loot: 0,
            },
            pending: old.pending,
            look: old.look,
            gear: old.gear.into(),
            physique: 0,
        }
    }
}

// The fitted character immediately preceding equipment pickups had two
// full-width outfits with physique words, but no loot mask.
#[derive(GameRecord)]
pub(super) struct FittedTicket {
    look: u32,
    gear: u32,
    physique: u32,
    revision: u32,
    kills: u32,
    pending: bool,
    next_look: u32,
    next_gear: u32,
    next_physique: u32,
}

impl From<FittedTicket> for Ticket {
    fn from(fit: FittedTicket) -> Self {
        Self {
            current: Character {
                look: fit.look,
                gear: fit.gear,
                physique: fit.physique,
                revision: fit.revision,
                kills: fit.kills,
                loot: 0,
            },
            pending: fit.pending,
            look: fit.next_look,
            gear: fit.next_gear,
            physique: fit.next_physique,
        }
    }
}

struct Request {
    key: String,
    look: u32,
    gear: u32,
    physique: u32,
}

pub(super) struct Wardrobe {
    pub current: Character,
    ready: bool,
    pending: Option<Request>,
    next_edit: u64,
    fitting: Draft,
}

// A dropped or reordered half must never publish a partial character.
// The tag matches halves, it grants no authority. A fitting takes two
// input ticks and a lost message is retried as a pair by the creator.
#[derive(Default)]
struct Draft(Option<(u64, u32, u32)>);

impl Draft {
    fn receive(&mut self, tick: u64, part: Fitting, current: u32) -> Option<(u32, u32, u32)> {
        match part {
            Fitting::Begin { look, gear } => {
                self.0 = Some((tick, look, gear));
                None
            }
            Fitting::Finish { tag, physique } => {
                let (at, look, gear) = self.0.take()?;
                (tick.saturating_sub(at) < 45 && tag == (look.rotate_left(13) ^ gear))
                    .then_some((look, gear, physique))
            }
            Fitting::Clothes { look, gear } => {
                self.0 = None;
                Some((look, gear, current))
            }
        }
    }
}

impl Wardrobe {
    pub fn new(name: &str) -> Self {
        Self {
            current: Character {
                look: vesper::starter(name),
                gear: vesper::EVERYDAY,
                physique: 0,
                revision: 0,
                kills: 0,
                loot: 0,
            },
            ready: false,
            pending: None,
            next_edit: 0,
            fitting: Draft::default(),
        }
    }

    pub fn kit(&self) -> Kit {
        Kit(self.current.gear)
    }

    pub fn movement(&self, state: &mut MoveState) {
        if self.kit().flight() {
            state.travel |= living::LIFT;
        } else {
            state.travel &= !(living::LIFT | living::FLYING);
        }
    }

    pub fn ticket(&self) -> Option<Ticket> {
        self.ready.then(|| Ticket {
            current: self.current,
            pending: self.pending.is_some(),
            look: self.pending.as_ref().map_or(0, |r| r.look),
            gear: self.pending.as_ref().map_or(0, |r| r.gear),
            physique: self.pending.as_ref().map_or(0, |r| r.physique),
        })
    }

    pub fn arrive(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, ticket: Ticket) {
        self.load(ctx, id, ticket.current);
        if ticket.pending {
            self.request(ctx, id, ticket.look, ticket.gear, ticket.physique);
        }
    }

    fn merge(&mut self, next: Character) {
        // Kills and loot only ever grow, whatever the revision says.
        self.current.kills = self.current.kills.max(next.kills);
        self.current.loot |= next.loot;
        if next.revision > self.current.revision
            && vesper::allowed(next.look, next.gear, owned(next.kills, next.loot))
        {
            self.current = Character {
                kills: self.current.kills,
                loot: self.current.loot,
                ..next
            };
        }
    }

    pub fn load(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, next: Character) {
        self.merge(next);
        self.ready = true;
        self.send(ctx, id, "current");
    }

    pub fn earned(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, kills: u32) {
        let last = wardrobe_rank(self.current.kills);
        self.current.kills = self.current.kills.max(kills);
        if self.ready && last < wardrobe_rank(self.current.kills) {
            self.send(ctx, id, "earned");
        }
    }

    /// The Crawler owns what was picked up: it can be worn from now on.
    pub fn looted(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, loot: u16, kills: u32) {
        self.current.loot |= loot;
        self.current.kills = self.current.kills.max(kills);
        self.send(ctx, id, "looted");
    }

    pub fn send(&self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, status: &str) {
        if self.ready || status == "failed" {
            let Character {
                look,
                gear,
                physique,
                revision,
                kills,
                loot,
            } = self.current;
            ctx.send(
                id,
                &PitEvent::Wardrobe {
                    look,
                    gear,
                    physique,
                    revision,
                    rank: wardrobe_rank(kills),
                    status: status.into(),
                    owned: owned(kills, loot),
                },
            );
        }
    }

    pub fn fit(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, part: Fitting) {
        if let Some((look, gear, physique)) =
            self.fitting
                .receive(ctx.tick(), part, self.current.physique)
        {
            self.request(ctx, id, look, gear, physique);
        }
    }

    fn request(
        &mut self,
        ctx: &mut Ctx<'_, MobPit>,
        id: PlayerId,
        look: u32,
        gear: u32,
        physique: u32,
    ) {
        if !self.ready {
            return self.send(ctx, id, "failed");
        }
        if ctx.tick() < self.next_edit || self.pending.is_some() {
            return self.send(ctx, id, "busy");
        }
        self.next_edit = ctx.tick().saturating_add(6);
        if !vesper::allowed(look, gear, owned(self.current.kills, self.current.loot)) {
            return self.send(ctx, id, "locked");
        }
        let Character { revision, .. } = self.current;
        if revision > 0
            && self.current.gear == gear
            && self.current.look == look
            && self.current.physique == physique
        {
            return self.send(ctx, id, "saved");
        }
        match ctx.emit(
            id,
            SaveCharacterInput {
                revision,
                look,
                gear,
                physique,
            },
        ) {
            Ok(key) => {
                self.pending = Some(Request {
                    key,
                    look,
                    gear,
                    physique,
                })
            }
            Err(_) => self.send(ctx, id, "failed"),
        }
    }
}

impl MobPit {
    pub(super) fn settle_character(&mut self, ctx: &mut Ctx<'_, Self>, settlement: FactSettlement) {
        // At most one in flight per player. A departure drops the pending
        // slot. The cell remains authoritative for the next join.
        let Some((id, player)) = self.players.iter_mut().find(|(_, p)| {
            p.wardrobe
                .pending
                .as_ref()
                .is_some_and(|r| r.key == settlement.key)
        }) else {
            return;
        };
        let wardrobe = &mut player.wardrobe;
        let Some(request) = wardrobe.pending.take() else {
            return;
        };
        let receipt = match settlement.outcome {
            FactOutcome::Committed(r) => r.payload_as::<CharacterReceipt>().ok(),
            _ => None,
        };
        let Some(saved) = receipt.filter(|r| r.crawler == player.principal && r.revision > 0)
        else {
            return wardrobe.send(ctx, *id, "failed");
        };
        wardrobe.merge(Character {
            look: saved.look,
            gear: saved.gear,
            physique: saved.physique,
            revision: saved.revision,
            kills: saved.kills,
            loot: saved.loot,
        });
        wardrobe.movement(&mut player.state);
        let confirmed = request.look == wardrobe.current.look
            && request.gear == wardrobe.current.gear
            && request.physique == wardrobe.current.physique;
        wardrobe.send(ctx, *id, if confirmed { "saved" } else { "conflict" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_matching_pair_commits_and_v1_preserves_shape() {
        let mut draft = Draft::default();
        let look = 0x81234567_u32;
        let gear = 0xe7d0ac07;
        let start = Fitting::Begin { look, gear };
        let tag = look.rotate_left(13) ^ gear;
        let physique = 0x9843257f;
        let end = Fitting::Finish { tag, physique };
        assert_eq!(draft.receive(1, end, 0), None);
        assert_eq!(draft.receive(2, start, 0), None);
        assert_eq!(
            draft.receive(
                3,
                Fitting::Finish {
                    tag: tag + 1,
                    physique
                },
                0
            ),
            None
        );
        assert_eq!(draft.receive(4, end, 0), None);
        assert_eq!(draft.receive(5, start, 0), None);
        assert_eq!(draft.receive(50, end, 0), None);
        assert_eq!(draft.receive(51, start, 0), None);
        assert_eq!(draft.receive(52, end, 0), Some((look, gear, physique)));
        assert_eq!(draft.receive(53, end, 0), None);
        assert_eq!(
            draft.receive(54, Fitting::Clothes { look, gear }, physique),
            Some((look, gear, physique))
        );
    }

    #[test]
    fn old_reads_and_forged_slots_cannot_change_powers() {
        let mut w = Wardrobe::new("Lyra");
        let mut state = MoveState {
            travel: living::FLYING | living::LIFT | living::USING,
            ..Default::default()
        };
        let first = Character {
            look: 3,
            gear: 1,
            physique: 0,
            kills: 0,
            revision: 1,
            loot: 0,
        };
        w.merge(first);
        w.movement(&mut state);
        assert_eq!(state.travel, living::USING);
        w.merge(Character {
            kills: 3,
            revision: 2,
            ..first
        });
        w.merge(Character { gear: 0, ..first });
        w.movement(&mut state);
        assert_eq!(state.travel, living::LIFT | living::USING);
        assert_eq!(w.current.kills, 3);
        w.merge(Character {
            kills: 3,
            gear: 0,
            revision: 3,
            ..first
        });
        w.movement(&mut state);
        assert_eq!(state.travel, living::USING);
    }
}
