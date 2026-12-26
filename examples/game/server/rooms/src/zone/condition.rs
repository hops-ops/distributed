//! Room-owned cosmetic condition. A signed handoff carries a logical
//! revision and any unsaved work. Wall time ages bruises, never orders writes.
use super::{Ctx, FactOutcome, FactSettlement, GameRecord, MobPit, PlayerId};
use game_sim::vesper::{condition::*, Kit};
use mobpit_crawler::{ConditionReceipt, SaveConditionInput};

const HEAL_MS: u64 = 30_000;

#[derive(Clone, Copy, Default, GameRecord)]
pub(super) struct Record {
    pub wear_version: u32,
    pub marked_ms: u64,
    pub marks: u32,
    pub cloth: u32,
    pub armor: u32,
    pub pieces: super::WearBank,
}

impl Record {
    fn body(self, now: u64) -> Body {
        let mut b = Body(self.marks & DRY_MASK);
        let steps = (now.saturating_sub(self.marked_ms) / HEAL_MS).min(15) as u32;
        b.heal(steps);
        b.put(SOOT, b.get(SOOT).saturating_sub(steps));
        b
    }
    fn items(self) -> Closet {
        Closet {
            cloth: self.cloth,
            armor: self.armor,
            pieces: self.pieces.into(),
        }
    }
    fn absorb(&mut self, old: Self) {
        let mut items = self.items();
        items.retain_damage(old.items());
        self.armor = items.armor;
        self.pieces = items.pieces.into();
        self.cloth = items.cloth;
    }
}

#[derive(Default, GameRecord)]
pub(super) struct Ticket {
    saved: Record,
    wet: u8,
    sweat: u8,
    dirty: bool,
}

#[derive(Default)]
pub(super) struct Condition {
    saved: Record,
    now: u64,
    wet: u8,
    sweat: u8,
    loaded: bool,
    dirty: bool,
    pending: Option<String>,
    retry: u64,
}

impl Condition {
    pub fn ticket(&self) -> Ticket {
        Ticket {
            saved: self.saved,
            wet: self.wet,
            sweat: self.sweat,
            dirty: self.dirty || self.pending.is_some(),
        }
    }
    pub fn arrive(&mut self, t: Ticket, now: u64) {
        self.now = now;
        self.saved = t.saved;
        self.wet = t.wet;
        self.sweat = t.sweat;
        self.loaded = true;
        self.dirty = t.dirty;
    }

    pub fn load(&mut self, mut next: Record, now: u64) {
        self.now = now;
        if !self.loaded && self.dirty {
            // The first hit may precede the asynchronous join read. Keep
            // both observations and rebase onto the committed version.
            let mut body = next.body(now);
            for channel in 0..=SOOT {
                body.peak(channel, self.saved.body(now).get(channel));
            }
            self.saved.marks = body.0;
            self.saved.marked_ms = now;
            self.saved.cloth |= next.cloth;
            self.saved.armor |= next.armor;
            let mut words = self.saved.items().pieces;
            for (word, incoming) in words.iter_mut().zip(next.items().pieces) {
                *word |= incoming;
            }
            self.saved.pieces = words.into();
            self.saved.wear_version = next.wear_version.saturating_add(1);
        } else if next.wear_version >= self.saved.wear_version {
            next.absorb(self.saved);
            self.saved = next;
        } else {
            self.saved.absorb(next);
        }
        self.loaded = true;
    }

    pub fn body(&self) -> u32 {
        let mut b = self.saved.body(self.now);
        b.put(WATER, (self.wet / 16).into());
        b.put(SWEAT, (self.sweat / 16).into());
        b.0
    }
    pub fn visible(&self, kit: Kit) -> u32 {
        self.saved.items().project(kit)
    }

    fn change(&mut self, now: u64, edit: impl FnOnce(&mut Body, &mut Closet)) {
        self.now = now;
        let mut body = self.saved.body(now);
        let mut items = self.saved.items();
        let old = (body, items);
        edit(&mut body, &mut items);
        if (body, items) == old {
            return;
        }
        self.saved = Record {
            wear_version: self.saved.wear_version.saturating_add(1),
            marked_ms: now,
            marks: body.0,
            cloth: items.cloth,
            armor: items.armor,
            pieces: items.pieces.into(),
        };
        self.dirty = true;
    }

    pub fn strike(&mut self, now: u64, kit: Kit, sector: usize, damage: i32) {
        self.change(now, |body, items| {
            let side = if sector.is_multiple_of(2) {
                LEFT
            } else {
                RIGHT
            };
            if damage <= 0 {
                items.mark(kit, &[HANDS], side);
                return;
            }
            body.peak(
                sector,
                (damage as u32 + 4).min(15).max(body.get(sector) + 2),
            );
            body.peak(SOIL, 4);
            items.mark(kit, &[TOP, HARNESS, BRACERS], side);
            if sector >= 2 {
                items.mark(kit, &[COWL, BELT], side);
            }
            if damage >= 7 {
                items.mark(kit, &[BOTTOM], side);
            }
        });
    }

    pub fn roll(&mut self, now: u64, kit: Kit) {
        self.change(now, |body, items| {
            body.peak(SOIL, 11);
            items.mark(kit, &[TOP, BOTTOM, SHOES, BRACERS], MUD);
        });
    }

    pub fn scorch(&mut self, now: u64, kit: Kit) {
        self.change(now, |body, items| {
            body.peak(SOOT, 13);
            items.mark(
                kit,
                &[TOP, BOTTOM, SHOES, COWL, BELT, HARNESS, BRACERS],
                CHAR,
            );
        });
    }

    pub fn revive(&mut self, now: u64) {
        self.sweat = 0;
        self.change(now, |body, _| {
            body.heal(15);
            body.put(SOOT, 0);
        });
    }

    /// Half-second room samples keep exertion and rainfall off the event
    /// stream. Only getting clean can change the persistent state here.
    pub fn climate(&mut self, now: u64, kit: Kit, water: bool, rain: f32, active: bool) {
        self.wet = if water {
            255
        } else if rain > 0.05 {
            self.wet.saturating_add((rain * 31.).ceil() as u8)
        } else {
            self.wet.saturating_sub(4)
        };
        self.sweat = if water {
            0
        } else if active {
            self.sweat.saturating_add(11)
        } else {
            self.sweat.saturating_sub(4)
        };
        if water || (rain > 0.37 && self.wet >= 225) {
            self.change(now, |body, items| {
                body.put(SOIL, 0);
                body.put(SOOT, 0);
                items.wash(kit);
            });
        }
    }

    pub fn flush(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId) {
        self.now = ctx.unix_ms();
        if !self.loaded || !self.dirty || self.pending.is_some() || self.retry > ctx.tick() {
            return;
        }
        let Record {
            wear_version,
            marked_ms,
            marks,
            cloth,
            armor,
            pieces,
        } = self.saved;
        let pieces: [u32; 4] = pieces.into();
        match ctx.emit(
            id,
            SaveConditionInput {
                wear_version,
                marked_ms,
                marks,
                cloth,
                armor,
                pieces_0: pieces[0],
                pieces_1: pieces[1],
                pieces_2: pieces[2],
                pieces_3: pieces[3],
            },
        ) {
            Ok(key) => {
                self.pending = Some(key);
                self.dirty = false;
            }
            Err(_) => self.retry = ctx.tick().saturating_add(30),
        }
    }
}

impl MobPit {
    pub(super) fn settle_condition(&mut self, ctx: &mut Ctx<'_, Self>, settlement: FactSettlement) {
        let Some(player) = self
            .players
            .values_mut()
            .find(|p| p.condition.pending.as_deref() == Some(&settlement.key))
        else {
            return;
        };
        let condition = &mut player.condition;
        condition.pending = None;
        let receipt = match settlement.outcome {
            FactOutcome::Committed(r) => r.payload_as::<ConditionReceipt>().ok(),
            _ => None,
        };
        if let Some(r) = receipt.filter(|r| r.crawler == player.principal) {
            condition.load(
                Record {
                    wear_version: r.wear_version,
                    marked_ms: r.marked_ms,
                    marks: r.marks,
                    cloth: r.cloth,
                    armor: r.armor,
                    pieces: [r.pieces_0, r.pieces_1, r.pieces_2, r.pieces_3].into(),
                },
                ctx.unix_ms(),
            );
        } else {
            condition.dirty = true;
            condition.retry = ctx.tick().saturating_add(30);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::vesper::EVERYDAY;
    #[test]
    fn wetness_and_exertion_avoid_writes_and_a_soak_cleans_only_visible_pieces() {
        let mut c = Condition::default();
        let day = Kit(EVERYDAY);
        c.load(Record::default(), 20);
        for _ in 0..25 {
            c.climate(210, day, false, 0.1, true);
        }
        assert!(!c.dirty);
        assert!(Body(c.body()).get(SWEAT) > 10);
        c.strike(2020, day, 1, 10);
        c.roll(2050, day);
        c.scorch(2200, day);
        let marks = c.saved;
        let before = c.visible(day);
        assert_eq!(before & 15, RIGHT | CHAR | MUD);
        c.climate(2400, day, true, 0., true);
        assert_eq!(Body(c.body()).get(WATER), 15);
        assert_eq!(Body(c.body()).get(SWEAT), 0);
        assert_eq!(Body(c.body()).get(SOIL), 0);
        assert_eq!(Body(c.body()).get(SOOT), 0);
        assert_eq!(c.visible(day) & 15, RIGHT | CHAR);
        c.pending = Some("in flight".into());
        let mut after = Condition::default();
        after.arrive(c.ticket(), 2400 + HEAL_MS);
        after.load(marks, 2400 + HEAL_MS);
        assert!(after.dirty);
        assert_eq!(Body(after.body()).get(1), 13);
        assert_eq!(after.visible(day) & 15, RIGHT | CHAR);
        for _ in 0..70 {
            after.climate(2600 + HEAL_MS, day, false, 0., false);
        }
        assert_eq!(Body(after.body()).get(WATER), 0);
        after.revive(2700 + HEAL_MS);
        assert_eq!(after.body(), 0);
        assert_ne!(after.visible(day), 0);
    }

    #[test]
    fn stale_join_and_repeated_contacts_cannot_roll_back_newer_changes() {
        let day = Kit(EVERYDAY);
        let mut c = Condition::default();
        c.strike(16, day, 1, 9);
        let loaded = Record {
            wear_version: 20,
            marked_ms: 15,
            marks: 8,
            cloth: 0x10,
            armor: 0,
            pieces: Default::default(),
        };
        c.load(loaded, 18);
        assert_eq!(c.saved.wear_version, 21);
        assert_eq!(c.visible(day) & 15, LEFT | RIGHT);
        assert_eq!(c.body() & 0xff, 0xd8);
        let mut later = Condition::default();
        later.load(c.saved, HEAL_MS * 18);
        assert_eq!(later.body() & 0xffff, 0);
        assert_eq!(later.visible(day), c.visible(day));
        c.scorch(55, day);
        let version = c.saved.wear_version;
        c.scorch(80, day);
        assert_eq!(c.saved.wear_version, version);
        c.revive(99);
        c.load(loaded, 100);
        assert_eq!(c.body() & 0xffff, 0);
    }
}
