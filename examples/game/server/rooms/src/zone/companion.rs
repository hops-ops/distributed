//! A bird assists its owner for the five seconds after an accepted attack.
//! Only the room chooses a victim. A launch locks the specific life of a
//! mob and checks it again at contact, before ordinary damage settlement.
use super::*;

const HAWK: u8 = 1;
const OWL: u8 = 2;
const STRIKE: u8 = 1;
const STOOP: u8 = 2;
const MEND: u8 = 3;
const SPECIAL: u16 = 30 * 12;
const TRAIT_LEVEL: u32 = 2;
const FLIGHT: u8 = 30;
const CONTACT: u8 = 15;
const MANUAL_PRIORITY: u16 = 6;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, GameRecord)]
pub(super) struct Bond {
    pub kind: u8,
    pub cooldown: u16,
    recovery: u8,
    stamp: u64,
}

impl Bond {
    pub fn validated(mut self) -> Self {
        if self.kind > OWL {
            self.kind = 0;
        }
        self.cooldown = self.cooldown.min(SPECIAL);
        self.recovery = self.recovery.min(75);
        self
    }
}

// A target never travels to another room. Both timers do, even on recall.
#[derive(GameRecord)]
pub(super) struct Handoff {
    pub actor: VehicleHandoff,
    pub bond: Bond,
}

// Guest slots can be reused within a flight. Their local generation
// stays at zero, so identify the particular loan from a neighbour.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Life {
    Local(u32),
    Visitor(u8, u64),
}

impl Life {
    fn of(m: &Mob) -> Self {
        m.visit.as_ref().map_or(Self::Local(m.generation), |v| {
            Self::Visitor(v.side, v.held.transfer())
        })
    }
}

#[derive(Default)]
pub(super) struct Companion {
    pub bond: Bond,
    action: u8,
    ticks: u8,
    point: [i8; 3],
    requested: bool,
    dirty: bool,
    target: Option<(usize, Life)>,
}

impl Companion {
    pub fn load(&mut self, kind: u8, stamp: u64, ready_ms: u64, now: u64) {
        if stamp > self.bond.stamp && !self.dirty && kind <= OWL {
            self.land();
            self.bond.kind = kind;
            self.bond.stamp = stamp;
        }
        let left = ready_ms
            .saturating_sub(now)
            .min(u64::from(SPECIAL) * 1000 / 30);
        self.bond.cooldown = self.bond.cooldown.max((left * 30).div_ceil(1000) as u16);
    }

    fn save(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let now = ctx.unix_ms();
        self.bond.stamp = now.max(self.bond.stamp.saturating_add(1));
        let change = mobpit_crawler::SaveCompanionInput {
            kind: self.bond.kind,
            stamp: self.bond.stamp,
            ready_ms: if self.bond.cooldown == 0 {
                0
            } else {
                now.saturating_add(u64::from(self.bond.cooldown) * 1000 / 30)
            },
        };
        if let Ok(fact) = ctx.fact(&change) {
            let _ = ctx.queue_fact_for(id, fact);
        }
    }

    pub fn flight(&self) -> u32 {
        let [x, y, z] = self.point;
        u32::from_le_bytes([(self.action << 5) | self.ticks, x as u8, y as u8, z as u8])
    }

    pub fn order(&mut self, order: u16) {
        match order {
            0..=2 if order as u8 != self.bond.kind => {
                self.bond.kind = order as u8;
                self.dirty = true;
                self.land();
                self.requested = false;
            }
            3 if self.bond.kind != 0 => self.requested = true,
            _ => {}
        }
    }

    fn land(&mut self) {
        self.target = None;
        self.ticks = 0;
        self.action = 0;
        self.point = [0; 3];
    }
}

fn reachable(s: MoveState, m: &Mob, ground: &Colliders) -> Option<([i8; 3], f32)> {
    if m.state == MobState::Dead || m.away.is_some() || !m.within_melee_height(s.z) {
        return None;
    }
    let z = m.support.z + mob_height(m.tier) * 0.68 - s.z;
    let (x, y) = (m.x - s.x, m.y - s.y);
    let distance = x.hypot(y);
    if distance > 8. {
        return None;
    }
    let length = distance.hypot(z - 1.45);
    if length > 0.01 {
        let ray = Ray::new([s.x, s.y, s.z + 1.45], [x, y, z - 1.45], length).mask(LASER_MASK);
        if ground.raycast(&ray).is_some() {
            return None;
        }
    }
    Some(([x, y, z].map(|v| (v * 10.).round() as i8), distance))
}

fn step(p: &mut Player, mobs: &[Mob], ground: &Colliders, elapsed: u16) -> Option<(usize, i32)> {
    let bird = &mut p.pet;
    let request = std::mem::take(&mut bird.requested);
    let bond = &mut bird.bond;
    bond.cooldown = bond.cooldown.saturating_sub(elapsed);
    bond.recovery = bond.recovery.saturating_sub(elapsed.min(255) as u8);
    if bond.kind == 0 || p.dead_until.is_some() || p.leaving || p.state.drive != 0 {
        bird.land();
        return None;
    }
    let bonus = p.level.saturating_sub(1).min(12) as i32;
    let special = request && bond.cooldown == 0;
    // The ability button can still show ready when an automatic strike
    // starts in the room. For the first 200 ms, a valid cast replaces it.
    // Count skipped ticks too. Never queue a late cast or refund a hit.
    if special
        && bird.action == STRIKE
        && u16::from(FLIGHT - bird.ticks).saturating_add(elapsed) <= MANUAL_PRIORITY
        && (bond.kind != OWL || p.hp < PLAYER_HP)
    {
        bird.land();
    }
    let bond = &mut bird.bond;
    if bird.ticks > 0 {
        let before = bird.ticks;
        bird.ticks = before.saturating_sub(elapsed.min(255) as u8);
        if before > CONTACT {
            if bird.action == MEND {
                if bird.ticks <= CONTACT {
                    p.hp = (p.hp + 18 + 2 * bonus).min(PLAYER_HP);
                }
            } else if let Some((i, life)) = bird.target {
                let contact = mobs
                    .get(i)
                    .filter(|m| Life::of(m) == life)
                    .and_then(|m| reachable(p.state, m, ground));
                if let Some((point, _)) = contact {
                    bird.point = point;
                    if bird.ticks <= CONTACT {
                        let damage = match (bird.action, bond.kind) {
                            (STOOP, _) => 22 + 2 * bonus,
                            (_, HAWK) => 6 + bonus,
                            _ => 4 + bonus,
                        };
                        if bird.ticks == 0 {
                            bird.land();
                        }
                        return Some((i, damage));
                    }
                } else {
                    bird.land();
                    return None;
                }
            }
        }
        if bird.ticks == 0 {
            bird.land();
        }
        return None;
    }
    if special && bond.kind == OWL {
        if p.hp >= PLAYER_HP {
            return None;
        }
        bird.action = MEND;
    } else {
        if !special && (bond.recovery != 0 || p.approach.alert == 0) {
            return None;
        }
        let (i, (point, _)) = mobs
            .iter()
            .enumerate()
            .filter_map(|(i, m)| reachable(p.state, m, ground).map(|hit| (i, hit)))
            .min_by(|(_, a), (_, b)| a.1.total_cmp(&b.1))?;
        bird.point = point;
        bird.target = Some((i, Life::of(&mobs[i])));
        bird.action = if special { STOOP } else { STRIKE };
        if special {
            p.approach.provoke();
        }
    }
    if special {
        bond.cooldown = SPECIAL;
        bird.dirty = true;
    }
    bond.recovery = if bond.kind == HAWK { 60 } else { 75 };
    bird.ticks = FLIGHT;
    None
}

impl MobPit {
    pub(super) fn step_companions(&mut self, ctx: &mut Ctx<'_, Self>) {
        let elapsed = u16::try_from(ctx.dropped_ticks().saturating_add(1)).unwrap_or(u16::MAX);
        let mut hits = Vec::new();
        for (&id, p) in &mut self.players {
            if let Some((i, damage)) = step(p, &self.mobs, self.movement.ground(), elapsed) {
                hits.push((id, i, damage, p.pet.bond.kind, p.level));
            }
            p.pet.save(ctx, id);
        }
        for (id, i, mut damage, kind, level) in hits {
            let mob = &mut self.mobs[i];
            if mob.state == MobState::Dead {
                continue;
            }
            // Resolve against the state at contact, before this tick's slam.
            if level >= TRAIT_LEVEL {
                if kind == HAWK && mob.hp <= pack_hp(mob.tier, mob.difficulty, &self.pack) / 3 {
                    damage += 5;
                } else if kind == OWL && mob.tier != BOSS_TIER && mob.state == MobState::Windup {
                    mob.state = MobState::Recover;
                    mob.timer = RECOVER_TICKS;
                }
            }
            self.hurt_mob(ctx, Killer::Here(id), i, damage);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::{
        codec::to_bytes, ClientId, HostConfig, ManualClock, Role, TicketClaims, ZoneHost,
    };
    use std::sync::Arc;

    struct Hunt {
        clock: ManualClock,
        room: ZoneHost<MobPit>,
        client: ClientId,
        player: PlayerId,
    }

    fn order(shot: u16) -> PitInput {
        PitInput {
            buttons: PitInput::BED_TWO | PitInput::NO_COMP | PitInput::DIVE | PitInput::EXPLORE,
            shot,
            ..Default::default()
        }
    }

    impl Hunt {
        fn new(level: u32) -> Self {
            let clock = ManualClock::new();
            let zone = "pit.0.0";
            let mut room = ZoneHost::<MobPit>::new(
                zone,
                HostConfig::default(),
                Arc::new(clock.clone()),
                RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap(),
            );
            let claims = TicketClaims::new("keeper", zone, u64::MAX, "hunt", Role::Player);
            let client = room.join(&claims, 0, "").unwrap().client;
            let player = *room.zone().players.keys().next().unwrap();
            let (x, y) = room.zone().player_position(player).unwrap();
            let pit = room.zone_mut();
            pit.players.get_mut(&player).unwrap().level = level;
            pit.place_mob(1, x + 1.2, y);
            for m in pit.mobs.iter_mut().skip(1) {
                m.state = MobState::Dead;
                m.respawn_at = u64::MAX;
            }
            let victim = &mut pit.mobs[0];
            victim.state = MobState::Recover;
            victim.timer = 200;
            victim.hp = 60;
            Self {
                clock,
                room,
                client,
                player,
            }
        }

        fn tick(&mut self, input: PitInput) -> PlayerView {
            let seq = self.room.tick() as u32 + 1;
            self.room
                .push_input(self.client, seq, seq, &input.to_payload());
            self.clock.advance(Duration::from_micros(33_334));
            self.room.advance();
            self.room.drain_outbound();
            self.room.zone().player_view(self.player).unwrap()
        }

        fn wait(&mut self, ticks: u8) {
            for _ in 0..ticks {
                self.tick(PitInput {
                    buttons: PitInput::EXPLORE,
                    ..Default::default()
                });
            }
        }
    }

    #[test]
    fn no_target_through_walls_or_between_storeys() {
        let h = Hunt::new(1);
        let pit = h.room.zone();
        let mut at = pit.players[&h.player].state;
        let m = &pit.mobs[0];
        let clear = Colliders::new();
        assert!(reachable(at, m, &clear).is_some());
        let wall = distributed_game::collide::Collider::aabb(
            [at.x + 0.4, at.y - 0.5],
            [at.x + 0.6, at.y + 0.5],
            at.z + 3.,
        );
        assert!(reachable(at, m, &Colliders::new().with(wall)).is_none());
        at.z += 5.;
        assert!(reachable(at, m, &clear).is_none());
    }

    #[test]
    fn quiet_until_provoked_then_a_single_level_scaled_strike() {
        for (kind, level, damage) in [(1, 1, 6), (2, 1, 4), (1, 5, 10), (2, 99, 16)] {
            let mut h = Hunt::new(level);
            h.room.zone_mut().mobs[0].tier = 2;
            let view = h.tick(order(kind));
            assert_eq!(view.pet, kind as u8);
            h.wait(40);
            assert_eq!(h.room.zone().mobs[0].hp, 60);
            h.tick(PitInput {
                buttons: PitInput::ATTACK,
                ..Default::default()
            });
            let after_melee = h.room.zone().mobs[0].hp;
            h.wait(FLIGHT);
            assert_eq!(h.room.zone().mobs[0].hp, after_melee - damage);
        }
    }

    #[test]
    fn second_level_unlocks_finishing_damage_or_a_windup_interrupt() {
        for (kind, level, tier, hp, interrupts) in [
            (1, 1, 2, 14, false),
            (1, 2, 2, 8, false),
            (2, 1, 2, 16, false),
            (2, 2, 2, 15, true),
            (2, 2, BOSS_TIER, 15, false),
        ] {
            let mut h = Hunt::new(level);
            h.tick(order(kind));
            let pit = h.room.zone_mut();
            pit.players.get_mut(&h.player).unwrap().approach.provoke();
            let m = &mut pit.mobs[0];
            m.hp = 20;
            m.tier = tier;
            m.state = MobState::Windup;
            m.timer = WINDUP_TICKS;
            h.wait(CONTACT + 1);
            let m = &h.room.zone().mobs[0];
            assert_eq!(m.hp, hp);
            assert_eq!(m.state == MobState::Recover, interrupts);
        }
    }

    #[test]
    fn stoop_rechecks_the_life_at_contact_and_scores_once() {
        for invalid in ["", "replaced", "escaped", "recalled", "dead"] {
            let mut h = Hunt::new(3);
            h.tick(order(1));
            h.room.zone_mut().mobs[0].hp = 26;
            let view = h.tick(order(3));
            assert_eq!(view.pet_cd, 12);
            assert_eq!(view.pet_flight as u8, STOOP << 5 | FLIGHT);
            h.wait(CONTACT - 2);
            assert_eq!(h.room.zone().mobs[0].hp, 26);
            match invalid {
                "replaced" => h.room.zone_mut().mobs[0].generation += 1,
                "escaped" => h.room.zone_mut().mobs[0].x += 12.,
                "recalled" => {
                    h.tick(order(0));
                }
                "dead" => {
                    h.room
                        .zone_mut()
                        .players
                        .get_mut(&h.player)
                        .unwrap()
                        .dead_until = Some(100)
                }
                _ => {}
            }
            h.wait(5);
            assert_eq!(
                h.room.zone().stats().kills,
                u32::from(invalid.is_empty()),
                "{invalid}"
            );
        }
    }

    #[test]
    fn a_manual_cast_can_beat_a_just_launched_assist_but_never_hits_twice() {
        for (kind, age, hp, action, damage, healing) in [
            (OWL, 1, 60, MEND, 0, 18),
            (HAWK, 6, 60, STOOP, 22, 0),
            (OWL, 1, 100, STRIKE, 4, 0),
            (OWL, 9, 60, STRIKE, 4, 0),
            (HAWK, 18, 60, STRIKE, 6, 0),
        ] {
            let mut h = Hunt::new(1);
            h.tick(order(kind.into()));
            let room = h.room.zone_mut();
            room.set_player_hp(h.player, hp);
            room.players.get_mut(&h.player).unwrap().approach.provoke();
            h.wait(age);
            assert_eq!(h.room.zone().players[&h.player].pet.action, STRIKE);
            let cast = h.tick(order(3));
            assert_eq!(
                cast.pet_flight as u8 >> 5,
                action,
                "bird {kind}, tick {age}"
            );
            assert_eq!(cast.pet_cd > 0, action != STRIKE);
            h.wait(CONTACT - 1);
            let player = h.room.zone_mut().players.get_mut(&h.player).unwrap();
            // Isolate the ability from passive regeneration on the impact tick.
            player.regen = 0;
            let before = player.hp;
            h.wait(1);
            assert_eq!(h.room.zone().players[&h.player].hp, before + healing);
            h.wait(FLIGHT - CONTACT);
            let room = h.room.zone();
            assert_eq!(room.mobs[0].hp, 60 - damage);
            assert_eq!(room.players[&h.player].pet.action, 0);
        }
    }

    #[test]
    fn mend_never_overheals_or_resets_on_switch_or_recall() {
        let mut h = Hunt::new(4);
        h.tick(order(2));
        assert_eq!(h.tick(order(3)).pet_cd, 0);
        h.room.zone_mut().set_player_hp(h.player, 83);
        assert_eq!(h.tick(order(3)).pet_cd, 12);
        h.wait(CONTACT);
        assert_eq!(h.room.zone().players[&h.player].hp, PLAYER_HP);
        h.tick(order(0));
        h.tick(order(1));
        assert_eq!(h.tick(order(3)).pet_flight, 0);
        let p = &h.room.zone().players[&h.player];
        let bond = p.pet.bond;
        assert!(bond.cooldown > 0);
        let ticket = Handoff {
            actor: VehicleHandoff {
                fight: MeleeHandoff {
                    seam: SeamHandoff {
                        player: PlayerHandoff {
                            doorway: Doorway {
                                state: p.state.into(),
                                credits: InputCredits::new(4).snapshot(h.player),
                            },
                            combat: PlayerCombat::carried(p),
                            approach: p.approach,
                        },
                        fractures: vec![],
                    },
                    melee: p.melee,
                },
                wardrobe: None,
                condition: Default::default(),
                dents: 0,
            },
            bond,
        };
        assert_eq!(transfer::unpack(&to_bytes(&ticket)).3, bond);
        assert_eq!(
            transfer::unpack(&to_bytes(&ticket.actor.fight)).3,
            Bond::default()
        );
    }
}
