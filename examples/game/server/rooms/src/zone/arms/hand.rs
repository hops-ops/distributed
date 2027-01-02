//! A player's inventory, timers and pose travel across a doorway together.
//! All countdowns are in thirds of a millisecond. One 30 Hz room tick is
//! exactly 100 units, so firing the 92 ms automatic never drifts to 100 ms.
use super::{Ballistics, Command, GameRecord, Loadout};
use game_sim::mobpit::arms::{
    grenades::POUCH,
    loadouts::{store, LASER, MAGAZINES, STOCK},
    CROUCH, SEQUENCE, SLIDE, SPRINT,
};

// Allow the same one-tick rounding on the first interval and every
// subsequent one. A player cannot accumulate a burst while idle.
const READY_MARGIN: i16 = -99;
const POUCH_SIZE: u8 = POUCH.stock + POUCH.smoke;

#[derive(Clone, Copy, Debug, GameRecord, PartialEq)]
pub(crate) struct Hands {
    slot: u8,
    parts: u8,
    /// A byte for each that carries rounds (`store`).
    magazines: u64,
    reserves: u64,
    ready: u16,
    due: i16,
    reload: u16,
    last: u16,
    flash: u8,
    heat: u16,
    vent: u16,
    cooling: u16,
    pose: u32,
    // Lower four bits are the peer finish, next two the requested pouch.
    kit: u8,
    pub grenades: u8,
    pub smoke: u8,
}

impl Default for Hands {
    fn default() -> Self {
        Self {
            slot: 0,
            parts: 0,
            magazines: packed(MAGAZINES),
            reserves: packed(STOCK),
            ready: 0,
            due: READY_MARGIN,
            reload: 0,
            last: 0,
            flash: 0,
            heat: 0,
            vent: 0,
            cooling: 0,
            pose: 0,
            kit: 0,
            grenades: POUCH.stock,
            smoke: POUCH.smoke,
        }
    }
}

fn packed(rounds: [u8; MAGAZINES.len()]) -> u64 {
    let mut bytes = [0; 8];
    bytes[..rounds.len()].copy_from_slice(&rounds);
    u64::from_le_bytes(bytes)
}

fn duration(ms: u64) -> u16 {
    (3 * ms).min(u64::from(u16::MAX)) as u16
}

impl Hands {
    fn gun(self) -> Option<Ballistics> {
        Ballistics::with(self.slot, self.parts)
    }

    pub fn checked(self) -> Self {
        if self.slot != 0 && self.gun().is_none() {
            return Self::default();
        }
        let mut state = self;
        state.smoke = self.smoke.min(POUCH_SIZE - 1);
        state.grenades = self.grenades.min(POUCH_SIZE - state.smoke);
        state.heat = self.heat.min(3000);
        state.last &= SEQUENCE;
        for slot in 0..16 {
            let Some(i) = store(slot) else { continue };
            let (mag, reserve) = self.counts(slot);
            let capacity = Ballistics::with(slot, 64).map_or(MAGAZINES[i], |b| b.magazine);
            let total = STOCK[i] + MAGAZINES[i];
            let m = mag.min(capacity);
            state.set(slot, m, reserve.min(total - m));
        }
        state
    }

    fn counts(self, slot: u8) -> (u8, u8) {
        let Some(i) = store(slot) else {
            return (0, 0);
        };
        (
            self.magazines.to_le_bytes()[i],
            self.reserves.to_le_bytes()[i],
        )
    }

    fn set(&mut self, slot: u8, mag: u8, reserve: u8) {
        let Some(i) = store(slot) else { return };
        let mut m = self.magazines.to_le_bytes();
        let mut r = self.reserves.to_le_bytes();
        m[i] = mag;
        r[i] = reserve;
        self.magazines = u64::from_le_bytes(m);
        self.reserves = u64::from_le_bytes(r);
    }

    /// A new page starts numbering its shots from one, even when taking
    /// over a body still in the room. All cooldowns belong to the body.
    pub fn new_session(&mut self) {
        self.last = 0;
    }

    pub fn advance(&mut self, ticks: u8) {
        let time = u16::from(ticks) * 100;
        self.ready = self.ready.saturating_sub(time);
        self.flash = self.flash.saturating_sub(ticks);
        self.due = self.due.saturating_sub(time as i16).max(READY_MARGIN);
        if self.vent > 0 {
            self.vent = self.vent.saturating_sub(time);
            self.heat = (u32::from(self.vent) * 3000 / 5100) as u16;
        } else if self.cooling > 0 {
            self.cooling = self.cooling.saturating_sub(time);
        } else {
            self.heat = self.heat.saturating_sub(34 * u16::from(ticks));
        }
        if self.reload == 0 {
            return;
        }
        self.reload = self.reload.saturating_sub(time);
        if self.reload == 0 {
            if let Some(gun) = self.gun() {
                let (mag, reserve) = self.counts(self.slot);
                let n = reserve
                    .min(gun.magazine.saturating_sub(mag))
                    .min(if self.slot == 5 { 1 } else { u8::MAX });
                self.set(self.slot, mag + n, reserve - n);
                if self.slot == 5 && reserve > n && mag + n < gun.magazine {
                    self.reload = duration(560 * gun.reload_ms / 437);
                }
            }
        }
    }

    /// Cosmetic changes remain independent of a match's grenade split.
    pub fn finish(&mut self, word: u16) {
        self.kit = (self.kit & 0x30) | ((word >> 4) & 15) as u8;
    }

    /// An untouched pouch can be repacked at the bench. Once a charge
    /// has been spent, save the preference until the next real refill.
    pub fn configure(&mut self, word: u16) {
        self.kit = ((word & SEQUENCE) >> 4) as u8;
        if self.smoke + self.grenades == POUCH_SIZE {
            self.pack();
        }
    }

    fn pack(&mut self) {
        self.smoke = match self.kit >> 4 {
            1 => 0,
            2 => 2,
            _ => POUCH.smoke,
        };
        self.grenades = POUCH_SIZE - self.smoke;
    }

    /// A locker visit or a round start. Preserve the drawn weapon and
    /// its cadence. A refill must never double as a trigger reset.
    pub fn refill(&mut self) {
        let stock = Self::default();
        self.magazines = stock.magazines;
        self.reserves = stock.reserves;
        self.reload = 0;
        self.pack();
        self.heat = 0;
        self.vent = 0;
        self.fill(self.slot, self.parts);
    }

    fn fill(&mut self, slot: u8, parts: u8) {
        if let Some(g) = Ballistics::with(slot, parts).filter(|g| g.magazine > 0) {
            let (mag, reserve) = self.counts(slot);
            let total = mag + reserve;
            let full = g.magazine.min(total);
            self.set(slot, full, total - full);
        }
    }

    /// The primary is drawn at the mark. Seat both fitted magazines out
    /// of their own reserves so an extended magazine creates no rounds.
    pub fn prepare(&mut self, kit: Loadout) {
        let cmd = Command {
            slot: kit.primary,
            parts: kit.parts[0],
            ..Command::default()
        };
        let Some(gun) = Ballistics::with(cmd.slot, cmd.parts) else {
            return;
        };
        self.hold(cmd, 0., gun);
        self.kit = (self.kit & 15)
            | match kit.smoke {
                0 => 1 << 4,
                2 => 2 << 4,
                _ => 0,
            };
        self.refill();
        self.fill(kit.sidearm, kit.parts[1]);
    }

    pub fn stow(&mut self) {
        if self.slot == 0 {
            return;
        }
        self.ready = self.gun().map_or(0, |g| duration(g.put_away_ms));
        self.slot = 0;
        self.parts = 0;
        self.pose = 0;
        self.reload = 0;
        self.flash = 0;
    }

    pub fn hold(&mut self, cmd: Command, pitch: f32, gun: Ballistics) {
        if (self.slot, self.parts) != (cmd.slot, cmd.parts) {
            let swap = self.gun().map_or(0, |g| g.put_away_ms) + gun.draw_ms;
            // The same allowance as Meridian for a draw observed over the network.
            self.ready = self
                .ready
                .max(duration(swap.saturating_sub((swap / 5).max(110))));
            self.slot = cmd.slot;
            self.parts = cmd.parts;
            self.reload = 0;
            self.flash = 0;
            if gun.magazine > 0 {
                let (mag, reserve) = self.counts(self.slot);
                let extra = mag.saturating_sub(gun.magazine);
                self.set(self.slot, mag - extra, reserve.saturating_add(extra));
            }
        }
        if !cmd.reload {
            self.reload = 0;
        } else if self.ready == 0 && self.reload == 0 && gun.magazine > 0 {
            let (mag, reserve) = self.counts(self.slot);
            if mag < gun.magazine && reserve > 0 {
                let seat = if cmd.slot == 5 {
                    340 + gun.reload_ms
                } else {
                    gun.reload_ms
                };
                self.reload = duration(seat);
            }
        }
        let elevation = ((pitch.clamp(-1.5, 1.5) + 1.5) * 85.).round() as u32;
        self.pose = u32::from(cmd.slot)
            | u32::from(cmd.parts) << 4
            | u32::from(cmd.ads) << 12
            | u32::from(if cmd.stance == SLIDE {
                CROUCH
            } else {
                cmd.stance
            }) << 13
            | u32::from(cmd.stance == SLIDE) << 31
            | ((cmd.lean + 3) as u32) << 15
            | elevation << 18;
    }

    /// A validated shot consumes exactly one cartridge or one pulse of heat.
    pub fn trigger(&mut self, cmd: Command, gun: Ballistics) -> bool {
        let delta = cmd.word.wrapping_sub(self.last) & SEQUENCE;
        if cmd.word == 0
            || (self.last != 0 && !(1..512).contains(&delta))
            || self.ready > 0
            || self.due > 0
            || self.reload > 0
            || cmd.reload
            || cmd.stance == SPRINT
            || self.slot != cmd.slot
            || self.parts != cmd.parts
        {
            return false;
        }
        if cmd.slot == LASER {
            if self.vent > 0 {
                return false;
            }
            self.heat += (gun.heat * 3000.).round() as u16;
            self.cooling = 1350;
            if self.heat >= 3000 {
                self.heat = 3000;
                self.vent = 5100;
            }
        } else {
            let (mag, reserve) = self.counts(cmd.slot);
            if mag == 0 {
                return false;
            }
            self.set(cmd.slot, mag - 1, reserve);
        }
        self.last = cmd.word;
        self.flash = 3;
        self.due += duration(gun.interval_ms) as i16;
        true
    }

    /// A holstered player never allocates a weapon payload.
    pub fn weapon(self) -> Vec<u8> {
        let pose = self.visible();
        if pose == 0 {
            return Vec::new();
        }
        let mut bytes = Vec::with_capacity(8);
        bytes.extend_from_slice(&pose.to_le_bytes());
        bytes.extend_from_slice(&self.ammo().to_le_bytes());
        bytes
    }

    pub fn visible(self) -> u32 {
        if self.slot == 0 {
            return 0;
        }
        self.pose
            | u32::from(self.flash) << 26
            | u32::from(self.reload > 0) << 28
            | u32::from(self.vent > 0) << 29
            | u32::from(self.ready > 0) << 30
    }

    pub fn ammo(self) -> u32 {
        let (mag, reserve) = self.counts(self.slot);
        u32::from(mag)
            | u32::from(reserve) << 8
            | (u32::from(self.heat) * 255 / 3000) << 16
            | u32::from(self.grenades) << 24
            | u32::from(self.smoke) << 26
            | u32::from((self.kit & 15) % 12) << 28
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn equip(h: &mut Hands, slot: u8, parts: u8) -> (Command, Ballistics) {
        let c = Command {
            slot,
            parts,
            word: 1,
            ..Default::default()
        };
        let g = Ballistics::with(slot, parts).unwrap();
        h.hold(c, 0., g);
        assert!(!h.trigger(c, g));
        h.advance(30);
        (c, g)
    }

    #[test]
    fn the_pose_and_magazine_arrive_together_and_clear_on_stow() {
        let mut hands = Hands::default();
        assert!(hands.weapon().is_empty());
        let (cmd, gun) = equip(&mut hands, 2, 0);
        assert!(hands.trigger(cmd, gun));
        let bytes = hands.weapon();
        assert_eq!(&bytes[..4], &hands.visible().to_le_bytes());
        assert_eq!(&bytes[4..], &hands.ammo().to_le_bytes());
        hands.stow();
        assert!(hands.weapon().is_empty());
    }

    #[test]
    fn a_fresh_page_can_fire_from_one_without_resetting_cadence_or_inventory() {
        for slot in [4, LASER] {
            let mut hands = Hands::default();
            let (first, gun) = equip(&mut hands, slot, 0);
            assert!(hands.trigger(Command { word: 42, ..first }, gun));
            let mut uninterrupted = hands;
            hands.new_session();
            assert_eq!(hands.ammo(), uninterrupted.ammo());
            assert!(!hands.trigger(first, gun));
            let next = Command { word: 43, ..first };
            for _ in 0..30 {
                uninterrupted.advance(1);
                hands.advance(1);
                let ready = uninterrupted.trigger(next, gun);
                assert_eq!(hands.trigger(first, gun), ready);
                assert_eq!(hands.ammo(), uninterrupted.ammo());
                if ready {
                    break;
                }
            }
            assert_eq!(hands.last, 1);
            hands.advance(30);
            assert!(!hands.trigger(first, gun), "replayed first shot");
        }
    }

    #[test]
    fn a_round_draws_the_validated_pair_with_full_fitted_magazines() {
        let mut h = Hands::default();
        let _ = equip(&mut h, 5, 0);
        let k = Loadout::read(Command {
            slot: 4,
            parts: 64,
            delay_ms: 64,
            word: 11 | (2 << 6),
            ..Command::default()
        })
        .unwrap();
        h.prepare(k);
        h.finish(0x33);
        assert_eq!(h.visible() & 15, 4);
        assert_eq!(h.ammo() >> 28, 3);
        assert_eq!((h.grenades, h.smoke), (1, 2));
        for slot in [4, 2] {
            let (m, r) = h.counts(slot);
            let i = usize::from(slot - 2);
            assert_eq!(m, Ballistics::with(slot, 64).unwrap().magazine);
            assert_eq!(m + r, MAGAZINES[i] + STOCK[i]);
        }
    }

    #[test]
    fn pouch_preference_survives_a_doorway_without_replacing_spent_charges() {
        for (code, smoke) in [(0, 1), (1, 0), (2, 2), (3, 1)] {
            let mut h = Hands::default();
            h.configure((code << 8) | (11 << 4) | 12);
            assert_eq!((h.grenades, h.smoke), (3 - smoke, smoke));
            assert_eq!(h.ammo() >> 28, 11);
            assert_eq!((h.ammo() >> 26) & 3, u32::from(smoke));
            h.grenades -= 1;
            h.configure(2 << 8);
            let bytes = distributed_game::codec::to_bytes(&h);
            h = distributed_game::codec::from_bytes::<Hands>(&bytes)
                .unwrap()
                .checked();
            assert_eq!((h.grenades, h.smoke), (2 - smoke, smoke));
            h.refill();
            assert_eq!((h.grenades, h.smoke), (1, 2));
            h.smoke = u8::MAX;
            h.grenades = u8::MAX;
            h = h.checked();
            assert_eq!((h.grenades, h.smoke), (1, 2));
        }
    }

    #[test]
    fn automatic_cadence_serials_and_inventory_survive_a_doorway() {
        let mut h = Hands::default();
        let (mut c, g) = equip(&mut h, 4, 0);
        c.word = 1020;
        let mut shots = 0;
        for t in 0..60 {
            if t == 20 {
                let bytes = distributed_game::codec::to_bytes(&h);
                h = distributed_game::codec::from_bytes::<Hands>(&bytes)
                    .unwrap()
                    .checked();
            }
            if h.trigger(c, g) {
                shots += 1;
                assert!(!h.trigger(c, g));
                c.word = c.word % 1023 + 1;
            }
            h.advance(1);
        }
        assert_eq!(shots, 22);
        assert_eq!(h.counts(4), (8, 90));
        h.advance(5);
        assert!(!h.trigger(
            Command {
                word: c.word - 1,
                ..c
            },
            g
        ));
        h.hold(Command { reload: true, ..c }, 0., g);
        h.advance(42);
        assert_eq!(h.counts(4), (8, 90));
        h.advance(2);
        assert_eq!(h.counts(4), (30, 68));
    }

    #[test]
    fn draining_batched_commands_keeps_every_due_round_and_no_extra_ones() {
        for batch in [1, 2, 4, 12, 30] {
            let mut h = Hands::default();
            let (mut c, g) = equip(&mut h, 4, 0);
            let mut shots = 0;
            for commands in (0..30).collect::<Vec<u32>>().chunks(batch) {
                for &frame in commands {
                    h.advance(1);
                    // The client draws one shot for each elapsed 92 ms.
                    if frame * 100 >= shots * 276 {
                        c.word += 1;
                        assert!(h.trigger(c, g), "frame {frame}, batch {batch}");
                        assert!(!h.trigger(
                            Command {
                                word: c.word + 1,
                                ..c
                            },
                            g
                        ));
                        shots += 1;
                    }
                }
            }
            assert_eq!(shots, 11);
            assert_eq!(h.counts(4), (19, 90));
        }
    }

    #[test]
    fn a_shell_at_a_time_and_no_free_rounds_from_swapping_parts() {
        let mut h = Hands::default();
        let (c, g) = equip(&mut h, 5, 64);
        assert_eq!(h.counts(5), (6, 24));
        h.hold(Command { reload: true, ..c }, 0., g);
        h.advance(27);
        assert_eq!(h.counts(5), (7, 23));
        h.hold(c, 0., g);
        h.advance(30);
        assert_eq!(h.counts(5), (7, 23));
        equip(&mut h, 5, 0);
        assert_eq!(h.counts(5), (6, 24));
    }

    #[test]
    fn cooling_follows_the_lance_even_while_stowed() {
        let mut h = Hands::default();
        let (mut c, g) = equip(&mut h, LASER, 0);
        for i in 1..=5 {
            c.word = i;
            assert!(h.trigger(c, g));
            h.advance(12);
        }
        h.stow();
        h.hold(c, 0., g);
        c.word = 6;
        h.advance(12);
        assert!(!h.trigger(c, g));
        h.advance(27);
        assert!(h.trigger(c, g));
    }
}
