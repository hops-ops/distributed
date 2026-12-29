//! Per-animal bond XP and the two equipment paths. Combat and the menu
//! use the same table. Only a confirmed choice can change an attack.
use super::*;
use mobpit_crawler::{
    training::{Bonds, Training, BOND_FLOORS, FANG, MASTERY, STAR},
    CharmReceipt, EquipCharmInput,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, GameRecord)]
pub struct BondRank {
    /// Total XP required, capped independently for each species.
    pub xp: u8,
    /// Extra damage for an automatic attack.
    pub fang_damage: u8,
    /// Ticks removed from recovery after an automatic attack.
    pub fang_haste: u8,
    /// Extra signature damage or healing.
    pub star_power: u8,
    /// Additional seconds of Guard, in place of damage.
    pub star_guard: u8,
    /// Seconds removed from the shared cooldown on cast.
    pub star_haste: u8,
}

impl BondRank {
    fn at(xp: u8) -> Self {
        let rank = Training {
            xp,
            ..Default::default()
        }
        .rank();
        let power = rank / 2;
        let haste = (rank - 1) / 2;
        Self {
            xp,
            fang_damage: power,
            fang_haste: haste * 6,
            star_power: power * 4,
            star_guard: power,
            star_haste: haste,
        }
    }
}

pub(super) fn ranks() -> [BondRank; 5] {
    BOND_FLOORS.map(BondRank::at)
}

/// Keep the earlier unarmed, mounted and armed ticket layouts intact.
/// A request in transit is safe to submit again with its original stamp.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, GameRecord)]
pub(super) struct Ticket {
    pub bonds: Bonds,
    pending: Option<EquipCharmInput>,
}

#[derive(GameRecord)]
pub(super) struct Handoff {
    pub actor: ArmedHandoff,
    pub training: Ticket,
}

#[derive(Default)]
pub(super) struct Trainer {
    pub ticket: Ticket,
    key: Option<String>,
    next_edit: u64,
}

impl Trainer {
    pub fn appearance(&self, base: u8) -> u8 {
        let pet = self.ticket.bonds.get(base & 7);
        let master = pet.charm != 0 && pet.xp == MASTERY;
        base | (pet.charm << 5) | (u8::from(master) << 7)
    }

    pub fn benefit(&self, species: u8, special: bool) -> BondRank {
        let pet = self.ticket.bonds.get(species);
        let path = if special { STAR } else { FANG };
        if pet.charm == path {
            BondRank::at(pet.xp)
        } else {
            BondRank::default()
        }
    }

    /// Only this player learns the XP of recalled animals. A remote
    /// player sees the equipped charm via PlayerView.pet.
    pub fn send(&self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, rejected: u8) {
        ctx.send(id, &self.progress(rejected, false));
    }

    fn progress(&self, rejected: u8, earned: bool) -> PitEvent {
        let xp = self.ticket.bonds.animals().map(|pet| pet.xp).to_vec();
        PitEvent::Training {
            xp,
            rejected,
            earned,
        }
    }

    pub fn earned(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, bonds: Bonds) {
        if self.merge(bonds) {
            ctx.send(id, &self.progress(0, true));
        }
    }

    pub fn load(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, bonds: Bonds) {
        if self.merge(bonds) {
            self.send(ctx, id, 0);
        }
    }

    fn merge(&mut self, bonds: Bonds) -> bool {
        let previous = self.ticket.bonds;
        self.ticket.bonds.merge(bonds);
        previous != self.ticket.bonds
    }

    pub fn arrive(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, ticket: Ticket) {
        self.load(ctx, id, ticket.bonds);
        if let Some(input) = ticket.pending {
            self.submit(ctx, id, input);
        }
    }

    pub fn choose(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, species: u8, request: u8) {
        let charm = request >> 3;
        let here = self.ticket.bonds.get(species);
        if request & 7 != species
            || !here.can_equip(charm)
            || here.charm == charm
            || self.key.is_some()
            || ctx.tick() < self.next_edit
        {
            return;
        }
        self.submit(
            ctx,
            id,
            EquipCharmInput {
                species,
                charm,
                stamp: ctx.unix_ms().max(here.stamp.saturating_add(1)),
            },
        );
    }

    fn submit(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, input: EquipCharmInput) {
        self.next_edit = ctx.tick().saturating_add(6);
        match ctx.emit_queued(id, input) {
            Ok(key) => {
                self.key = Some(key);
                self.ticket.pending = Some(input);
            }
            Err(_) => self.send(ctx, id, input.species),
        }
    }
}

impl MobPit {
    pub(super) fn settle_charm(&mut self, ctx: &mut Ctx<'_, Self>, settlement: FactSettlement) {
        let Some((&id, p)) = self
            .players
            .iter_mut()
            .find(|(_, p)| p.pet.training.key.as_ref() == Some(&settlement.key))
        else {
            return;
        };
        let trainer = &mut p.pet.training;
        trainer.key = None;
        let Some(request) = trainer.ticket.pending.take() else {
            return;
        };
        let receipt = match settlement.outcome {
            FactOutcome::Committed(r) => r.payload_as::<CharmReceipt>().ok(),
            _ => None,
        };
        if let Some(receipt) = receipt.filter(|r| r.species == request.species) {
            let mut change = Bonds::default();
            if let Some(pet) = change.get_mut(receipt.species) {
                *pet = receipt.training;
                trainer.ticket.bonds.merge(change);
            }
        }
        let saved = trainer.ticket.bonds.get(request.species);
        if saved.charm != request.charm {
            trainer.send(ctx, id, request.species);
        }
    }
}
