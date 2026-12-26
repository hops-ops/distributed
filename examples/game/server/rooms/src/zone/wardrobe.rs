//! Apply changes only after the player's own Crawler commits them.
//! A signed door ticket carries the last confirmed choices and, if needed,
//! a pending compare-and-swap. Either room may deliver it exactly once.
use super::{
    rooms::living, Ctx, FactOutcome, FactSettlement, GameRecord, MobPit, MoveState, PitEvent,
    PlayerId,
};
use game_sim::vesper::{self, Kit};
use mobpit_crawler::{owned, wardrobe_rank, CharacterReceipt, SaveCharacterInput};

#[derive(Clone, Copy, GameRecord)]
pub(super) struct Character {
    pub look: u32,
    pub gear: u16,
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
    gear: u16,
}

struct Request {
    key: String,
    look: u32,
    gear: u16,
}

pub(super) struct Wardrobe {
    pub current: Character,
    ready: bool,
    pending: Option<Request>,
    next_edit: u64,
}

impl Wardrobe {
    pub fn new(name: &str) -> Self {
        Self {
            current: Character {
                look: vesper::starter(name),
                gear: vesper::EVERYDAY,
                revision: 0,
                kills: 0,
                loot: 0,
            },
            ready: false,
            pending: None,
            next_edit: 0,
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
        })
    }

    pub fn arrive(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, ticket: Ticket) {
        self.load(ctx, id, ticket.current);
        if ticket.pending {
            self.request(ctx, id, ticket.look, ticket.gear);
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
                revision,
                kills,
                loot,
            } = self.current;
            ctx.send(
                id,
                &PitEvent::Wardrobe {
                    look,
                    gear,
                    revision,
                    rank: wardrobe_rank(kills),
                    status: status.into(),
                    owned: owned(kills, loot),
                },
            );
        }
    }

    pub fn request(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, look: u32, gear: u16) {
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
        if revision > 0 && self.current.gear == gear && self.current.look == look {
            return self.send(ctx, id, "saved");
        }
        match ctx.emit(
            id,
            SaveCharacterInput {
                revision,
                look,
                gear,
            },
        ) {
            Ok(key) => self.pending = Some(Request { key, look, gear }),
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
            revision: saved.revision,
            kills: saved.kills,
            loot: saved.loot,
        });
        wardrobe.movement(&mut player.state);
        let confirmed =
            request.look == wardrobe.current.look && request.gear == wardrobe.current.gear;
        wardrobe.send(ctx, *id, if confirmed { "saved" } else { "conflict" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
