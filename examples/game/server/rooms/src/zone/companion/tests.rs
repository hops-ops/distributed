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
fn an_idle_greeting_is_visible_for_one_visit_and_never_restarts_from_duplicates() {
    for call in [1, 2, 4, 5, 6] {
        let kind = selection(call).unwrap();
        let mut h = Hunt::new(2);
        let before = h.tick(order(call));
        let other = if kind == CAT { DOG } else { CAT };
        assert_eq!(
            greeting(h.tick(order(0x300 | u16::from(other))).pet_status),
            0
        );
        let touch = order(0x300 | u16::from(kind));
        let first = h.tick(touch);
        assert_eq!(greeting(first.pet_status), GREETING, "{kind} {first:?}");
        h.wait(31);
        let during = h.tick(order(0x300 | u16::from(kind)));
        assert_eq!(greeting(during.pet_status), GREETING - 8);
        assert_eq!(during.pet, before.pet);
        assert_eq!(during.pet_status >> 8 & 255, 0);
        if kind >= DOG {
            let range = |v: &PlayerView| {
                let [x, y, _] = GroundPose::unpack(v.pet_status, v.pet_offset).offset;
                x.hypot(y)
            };
            assert!((0.48..0.94).contains(&range(&during)));
            assert!(range(&during) < range(&before) - 0.24);
        }
        h.wait(86);
        let last = h.tick(PitInput::default());
        assert_eq!(last.pet_status as u8, 0);
        assert_eq!(h.room.zone().mobs[0].hp, 60);
        if kind >= DOG {
            // Step back out to heel without spinning away from a second
            // invitation. The room should accept it even mid-step.
            let mut end = last;
            for _ in 0..11 {
                let pose = GroundPose::unpack(end.pet_status, end.pet_offset);
                assert!(pose.yaw.cos() > 0.94, "turned away at heel {kind} {pose:?}");
                end = h.tick(PitInput::default());
            }
            assert_eq!(greeting(h.tick(touch).pet_status), GREETING);
        }
    }
}

#[test]
fn a_refused_greeting_is_brief_and_never_replays_or_blocks_a_new_order() {
    for call in [1, 4, 5, 6] {
        let mut h = Hunt::new(2);
        let kind = selection(call).unwrap();
        h.tick(order(call));
        // Still on alert with nobody left to fight.
        let pit = h.room.zone_mut();
        pit.mobs[0].state = MobState::Dead;
        pit.mobs[0].respawn_at = u64::MAX;
        pit.players.get_mut(&h.player).unwrap().approach.alert = 10;
        let ask = order(0x300 | u16::from(kind));
        let declined = h.tick(ask);
        assert_eq!(declined.pet_status as u8, GREETING_BLOCKED);
        assert_eq!(greeting(declined.pet_status), 0);
        h.wait(15);
        if kind == DOG {
            assert_eq!(h.tick(order(3)).pet_status as u8 >> 5, GUARD);
        } else {
            if kind == CAT {
                h.wait(16);
                assert_eq!(h.tick(PitInput::default()).pet_status as u8, 0);
            }
            assert_eq!(
                greeting(h.tick(order(0x300 | u16::from(kind))).pet_status),
                GREETING
            );
        }
    }
}

#[test]
fn casting_moving_and_recalling_interrupt_a_greeting_on_the_same_tick() {
    for next in [
        order(3),
        PitInput {
            mx: 127,
            ..Default::default()
        },
        order(0),
        PitInput {
            buttons: PitInput::ATTACK,
            ..Default::default()
        },
    ] {
        let mut h = Hunt::new(1);
        h.tick(order(4));
        let call = h.tick(order(0x300 | u16::from(DOG)));
        assert_eq!(greeting(call.pet_status), GREETING);
        h.wait(34);
        let expected = match next.companion() {
            Some(3) => GUARD,
            _ if next.buttons & PitInput::ATTACK != 0 => STRIKE,
            _ => 0,
        };
        let v = h.tick(next);
        assert_eq!(greeting(v.pet_status), 0);
        assert_eq!(v.pet_status as u8 >> 5, expected);
        if expected != 0 {
            assert_eq!(v.pet_status & 31, u32::from(FLIGHT));
            let busy = h.tick(order(0x300 | u16::from(DOG)));
            assert_eq!(busy.pet_status as u8 >> 5, expected);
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
    for (kind, level, damage) in [
        (1, 1, 6),
        (2, 1, 4),
        (1, 5, 10),
        (2, 99, 16),
        (4, 1, 6),
        (5, 1, 5),
        (6, 1, 7),
        (4, 9, 14),
        (6, 99, 19),
    ] {
        let mut h = Hunt::new(level);
        h.room.zone_mut().mobs[0].tier = 2;
        let view = h.tick(order(kind));
        assert_eq!(view.pet, selection(kind).unwrap());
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
        assert_eq!(view.pet_status >> 8 & 15, 12);
        assert_eq!(view.pet_status as u8, STOOP << 5 | FLIGHT);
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
            cast.pet_status as u8 >> 5,
            action,
            "bird {kind}, tick {age}"
        );
        assert_eq!(cast.pet_status >> 8 & 15 > 0, action != STRIKE);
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
    assert_eq!(h.tick(order(3)).pet_status >> 8 & 15, 0);
    h.room.zone_mut().set_player_hp(h.player, 83);
    assert_eq!(h.tick(order(3)).pet_status >> 8 & 15, 12);
    h.wait(CONTACT);
    assert_eq!(h.room.zone().players[&h.player].hp, PLAYER_HP);
    h.tick(order(0));
    h.tick(order(1));
    assert_eq!(h.tick(order(3)).pet_status as u8, 0);
    let p = &h.room.zone().players[&h.player];
    let bond = p.pet.bond;
    assert!(bond.cooldown > 0);
    // Include the inventory mask and a pending fitting in the same handoff.
    let outfit_bytes = [3, 22, 40, 7, 4, 3, 1, 5, 9, 80];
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
            wardrobe: Some(distributed_game::codec::from_bytes(&outfit_bytes).unwrap()),
            condition: Default::default(),
            dents: 0,
        },
        bond,
    };
    let transfer::Arrival {
        transfer: arrival,
        outfit,
        condition,
        bond: carried,
        ..
    } = transfer::unpack(&to_bytes(&ticket));
    assert_eq!(carried, bond);
    assert_eq!(arrival.0, Some(p.state));
    assert_eq!(to_bytes(&outfit.unwrap()), outfit_bytes);
    assert!(condition.is_some());
    assert_eq!(
        transfer::unpack(&to_bytes(&ticket.actor.fight)).bond,
        Bond::default()
    );
    let old = BirdHandoff {
        actor: ticket.actor,
        kind: OWL,
        cooldown: 190,
        recovery: 35,
        stamp: 601,
    };
    assert_eq!(
        transfer::unpack(&to_bytes(&old)).bond,
        Bond {
            roster: OWL,
            cooldown: 190,
            recovery: 35,
            stamp: 601,
            guard: 0
        }
    );
}

#[test]
fn dog_guards_against_slams_then_loses_protection_on_recall_or_timeout() {
    for (after, recall, protected) in [
        (0, false, true),
        (118, false, true),
        (119, false, false),
        (0, true, false),
    ] {
        let mut h = Hunt::new(1);
        h.tick(order(4));
        let view = h.tick(order(3));
        assert_eq!(view.pet_status as u8 >> 5, GUARD);
        assert_eq!(
            GroundPose::unpack(view.pet_status, view.pet_offset).guard,
            4
        );
        h.wait(after);
        if recall {
            h.tick(order(0));
            h.tick(order(4));
        }
        let pit = h.room.zone_mut();
        pit.mobs[0].tier = 2;
        pit.mobs[0].state = MobState::Windup;
        pit.mobs[0].timer = 1;
        let p = pit.players.get_mut(&h.player).unwrap();
        p.approach.provoke();
        p.regen = 1;
        let view = h.tick(order(3));
        assert_eq!(
            view.hp,
            if protected { 92 } else { 84 },
            "after {after} recall {recall}"
        );
        assert!(view.pet_status >> 8 & 15 > 0);
    }
}

#[test]
fn a_veteran_dog_heals_only_on_a_confirmed_bite() {
    for (level, escape, health) in [(1, false, 80), (2, false, 83), (2, true, 80)] {
        let mut h = Hunt::new(level);
        h.tick(order(4));
        h.room
            .zone_mut()
            .players
            .get_mut(&h.player)
            .unwrap()
            .approach
            .provoke();
        h.wait(CONTACT);
        let pit = h.room.zone_mut();
        if escape {
            pit.mobs[0].generation += 1;
        }
        let p = pit.players.get_mut(&h.player).unwrap();
        p.hp = 80;
        p.regen = 1;
        h.wait(1);
        assert_eq!(h.room.zone().players[&h.player].hp, health);
    }
}

#[test]
fn pounce_reaches_the_actual_victim_and_veteran_cats_ambush_healthy_targets() {
    for (level, hp, expected) in [(1, 60, 34), (2, 60, 26), (2, 30, 2)] {
        let mut h = Hunt::new(level);
        let pit = h.room.zone_mut();
        let (x, y) = pit.player_position(h.player).unwrap();
        pit.place_mob(1, x + 5., y);
        pit.mobs[0].tier = 2;
        pit.mobs[0].hp = hp;
        h.tick(order(5));
        let view = h.tick(order(3));
        assert_eq!(view.pet_status as u8 >> 5, POUNCE);
        h.wait(CONTACT - 1);
        assert_eq!(h.room.zone().mobs[0].hp, hp);
        let impact = h.tick(order(5));
        let pose = GroundPose::unpack(impact.pet_status, impact.pet_offset);
        let gap = (5. - pose.offset[0]).hypot(pose.offset[1]) - tier_stats(2).3;
        assert!((gap - strike_reach(CAT)).abs() < 0.01, "{pose:?}");
        assert_eq!(h.room.zone().mobs[0].hp, expected);
        h.wait(FLIGHT + 5);
        let view = h.room.zone().player_view(h.player).unwrap();
        let [x, y, _] = GroundPose::unpack(view.pet_status, view.pet_offset).offset;
        assert!(x.hypot(y) < 1.35);
        assert_eq!(h.room.zone().mobs[0].hp, expected);
    }
}

#[test]
fn jaw_paw_and_brow_meet_the_target_surface_on_approach_and_when_crowded() {
    let mut hunt = Hunt::new(1);
    let pit = hunt.room.zone_mut();
    let owner = pit.players[&hunt.player].state;
    let solids = Colliders::new();
    let field = Field {
        movement: &pit.movement,
        landscape: &pit.landscape,
        solids: &solids,
    };
    let m = &mut pit.mobs[0];
    for kind in [DOG, CAT, GOAT] {
        for (tier, distance) in [(1, 3.), (2, 0.6), (1, 0.)] {
            let mut pet = Trail::start(&field, owner, 0., kind);
            let [x, y, _] = pet.pose(owner, 0).offset;
            m.x = owner.x + x + distance;
            m.y = owner.y + y;
            m.tier = tier;
            assert!(pet.rush(&field, m, CONTACT + 1, 1));
            assert_eq!(pet.pose(owner, 0).speed, 0.);
            let [x, y, _] = pet.pose(owner, 0).offset;
            let gap = (owner.x + x - m.x).hypot(owner.y + y - m.y) - tier_stats(tier).3;
            assert!(
                (gap - strike_reach(kind)).abs() < 0.001,
                "{kind} {tier} {gap}"
            );
        }
    }
}

#[test]
fn stepping_back_from_an_enemy_stops_at_a_wall_without_canceling_a_valid_hit() {
    use distributed_game::collide::Collider;
    let mut hunt = Hunt::new(1);
    let pit = hunt.room.zone_mut();
    let owner = pit.players[&hunt.player].state;
    let open = Colliders::new();
    let field = Field {
        movement: &pit.movement,
        landscape: &pit.landscape,
        solids: &open,
    };
    let mut pet = Trail::start(&field, owner, 0., DOG);
    let [x, y, _] = pet.pose(owner, 0).offset;
    let wall = owner.x + x - 0.54;
    let mut solids = Colliders::new();
    solids.push_with_base(Collider::aabb([wall - 0.1, 0.], [wall, 9.], 3.), -2.);
    let blocked = Field {
        solids: &solids,
        ..field
    };
    let m = &mut pit.mobs[0];
    m.x = owner.x + x + 0.46;
    m.y = owner.y + y;
    assert!(pet.can_reach(&blocked, m));
    assert!(pet.rush(&blocked, m, CONTACT + 1, 1));
    let after = pet.pose(owner, 0).offset[0];
    assert!(
        after < x && owner.x + after >= wall + 0.26,
        "{x} -> {after}"
    );
}

#[test]
fn charge_staggers_ordinary_enemies_and_the_shock_hits_only_nearby_lives() {
    for (level, tier) in [(1, 2), (2, 2), (2, BOSS_TIER)] {
        let mut h = Hunt::new(level);
        let pit = h.room.zone_mut();
        let (x, y) = pit.player_position(h.player).unwrap();
        for (i, dy) in [(0, 0.), (1, 1.8), (2, 3.3)] {
            pit.place_mob(i as u32 + 1, x + 3., y + dy);
            let m = &mut pit.mobs[i];
            m.tier = if i == 0 { tier } else { 1 };
            m.state = if i == 0 {
                MobState::Windup
            } else {
                MobState::Recover
            };
            m.timer = if i == 0 { WINDUP_TICKS } else { 150 };
            m.hp = 60;
        }
        h.tick(order(6));
        assert_eq!(h.tick(order(3)).pet_status as u8 >> 5, CHARGE);
        h.wait(CONTACT);
        let mobs = &h.room.zone().mobs;
        assert_eq!(mobs[0].hp, if level == 1 { 42 } else { 40 });
        assert_eq!(mobs[0].state == MobState::Recover, tier != BOSS_TIER);
        assert_eq!(mobs[1].hp, if level == 1 { 60 } else { 52 });
        assert_eq!(mobs[2].hp, 60);
    }
}

#[test]
fn a_wall_between_pet_and_target_stops_a_charge_and_the_splash() {
    use distributed_game::collide::Collider;
    let mut h = Hunt::new(2);
    let room = h.room.zone_mut();
    let (x, y) = room.player_position(h.player).unwrap();
    let p = &room.players[&h.player];
    let solids =
        Colliders::new().with(Collider::aabb([x - 0.7, y - 0.69], [x + 1.8, y - 0.51], 3.));
    let field = Field {
        movement: &room.movement,
        landscape: &room.landscape,
        solids: &solids,
    };
    let open = Colliders::new();
    let pet = Trail::start(
        &Field {
            solids: &open,
            ..field
        },
        p.state,
        0.,
        GOAT,
    );
    assert!(reachable(p.state, &room.mobs[0], &solids).is_some());
    assert!(!pet.can_reach(&field, &room.mobs[0]));
    let secondary = &mut room.mobs[1];
    secondary.x = x + 1.2;
    secondary.y = y - 1.4;
    secondary.state = MobState::Idle;
    secondary.support = Default::default();
    assert!(shock(&room.mobs[0], &room.mobs[1], &open));
    assert!(!shock(&room.mobs[0], &room.mobs[1], &solids));
}

#[test]
fn a_follower_steps_out_of_the_owners_feet_and_does_not_cut_through_a_turn() {
    use distributed_game::collide::Collider;
    let h = Hunt::new(1);
    let room = h.room.zone();
    let mut hall = Colliders::new();
    // The rolling floor dips below zero, low enough for a cat to slip
    // underneath a wall built at sea level.
    for y in [3.60, 5.08] {
        hall.push_with_base(Collider::aabb([1., y], [8., y + 0.32], 3.), -2.);
    }
    let empty = Colliders::new();
    let field = Field {
        movement: &room.movement,
        landscape: &room.landscape,
        solids: &empty,
    };
    let passage = Field {
        solids: &hall,
        ..field
    };
    for kind in [DOG, CAT, GOAT] {
        let mut owner = MoveState {
            x: 4.5,
            y: 4.5,
            ..Default::default()
        };
        // Both flanks are blocked. A clear spot behind the owner is preferable
        // to planting all four feet inside the player's boots.
        let mut waiting = Trail::start(&field, owner, 0., kind);
        let outside = waiting.pose(owner, 0);
        // A clear flank at the start does not let a hand or animal pass
        // through a newly closed door.
        assert!(!waiting.greet(&passage, owner, 0., kind, 1));
        assert_eq!(waiting.pose(owner, 0).offset, outside.offset);
        let mut pet = Trail::arrive(&passage, owner, 0., kind, Some(outside));
        // The old flank is across the wall. Choose a reachable position
        // before sending the first frame, even if the old room was open.
        let [x, y, _] = pet.pose(owner, 0).offset;
        assert!(x < -0.8 && y.abs() < 0.1);
        assert!(!pet.greet(&passage, owner, 0., kind, 1));
        for _ in 0..25 {
            pet.follow(&passage, owner, 0., 1);
        }
        let [dx, dy, _] = pet.pose(owner, 0).offset;
        assert!(
            dx < -0.8 && dy.abs() < 0.1,
            "pet {kind} in passage: {dx}, {dy}"
        );
        // The owner backs onto the animal. It should make room again.
        owner.x += dx;
        for _ in 0..30 {
            pet.follow(&passage, owner, 0., 1);
        }
        assert!(pet.pose(owner, 0).offset[0] < -0.8);
        // Turning in place swaps the local notion of left and right.
        // Take the closer side instead of running through the player.
        let mut pet = Trail::start(&field, owner, 0., kind);
        for _ in 0..30 {
            pet.follow(&field, owner, std::f32::consts::PI, 1);
            let [dx, dy, _] = pet.pose(owner, 0).offset;
            assert!(dx.hypot(dy) > 0.78, "pet {kind} cut across the owner");
        }
    }
}

#[test]
fn an_animal_at_heel_leaves_room_for_the_muzzle_at_a_wall() {
    use distributed_game::collide::Collider;
    let hunt = Hunt::new(1);
    let room = hunt.room.zone();
    let open = Colliders::new();
    let field = Field {
        movement: &room.movement,
        landscape: &room.landscape,
        solids: &open,
    };
    let owner = MoveState {
        x: 4.5,
        y: 4.5,
        ..Default::default()
    };
    for kind in [DOG, CAT, GOAT] {
        let mut pet = Trail::start(&field, owner, 0., kind);
        let [x, y, _] = pet.pose(owner, 0).offset;
        let wall = owner.x + x + strike_reach(kind) * 0.81;
        let at = owner.y + y;
        // The wall is well clear of the owner's path and the pet's
        // shoulders. Only the muzzle would intersect it at rest.
        let slab = Collider::aabb([wall, at - 0.14], [wall + 0.07, at + 0.14], 3.);
        let mut solids = Colliders::new();
        solids.push_with_base(slab, -2.);
        let blocked = Field {
            solids: &solids,
            ..field
        };
        let initial = Trail::start(&blocked, owner, 0., kind).pose(owner, 0);
        assert!(owner.x + initial.offset[0] + strike_reach(kind) < wall);
        assert!((initial.offset[1] - y).abs() < 0.001);
        let arrived =
            Trail::arrive(&blocked, owner, 0., kind, Some(pet.pose(owner, 0))).pose(owner, 0);
        assert_eq!(arrived.offset, initial.offset);
        for (scene, goal) in [(&blocked, initial.offset[0]), (&field, x)] {
            for _ in 0..50 {
                pet.follow(scene, owner, 0., 1);
                let pose = pet.pose(owner, 0);
                assert!((pose.offset[1] - y).abs() < 0.001);
                assert!(pose.yaw.abs() < 0.001);
            }
            let end = pet.pose(owner, 0);
            assert!((end.offset[0] - goal).abs() < 0.017);
            assert_eq!(end.speed, 0.);
        }
    }
}

#[test]
fn a_follower_turns_before_accelerating_and_faces_forward_again_at_heel() {
    let h = Hunt::new(1);
    let room = h.room.zone();
    let solids = Colliders::new();
    let field = Field {
        movement: &room.movement,
        landscape: &room.landscape,
        solids: &solids,
    };
    let start = MoveState {
        x: 6.6,
        y: 4.5,
        ..Default::default()
    };
    let owner = MoveState { x: 4.5, ..start };
    let angle = |d: f32| d.sin().atan2(d.cos()).abs();
    for kind in [DOG, CAT, GOAT] {
        for elapsed in [1, 2, 4] {
            let dt = f32::from(elapsed) * movement::DT;
            let mut pet = Trail::start(&field, start, 0., kind);
            let home = pet.pose(start, 0).offset;
            let mut last = pet.pose(owner, 0);
            for _ in 0..(60 / elapsed) {
                pet.follow(&field, owner, 0., elapsed);
                let next = pet.pose(owner, 0);
                let turn = angle(next.yaw - last.yaw);
                assert!(
                    turn <= 9. * dt + 0.0001,
                    "pet {kind} spun {turn} rad in {dt} s"
                );
                let travel =
                    (next.offset[0] - last.offset[0]).hypot(next.offset[1] - last.offset[1]);
                if travel > 0.001 {
                    assert!(next.yaw.cos() < -0.32, "pet {kind} ran backwards");
                }
                assert!(next.speed <= last.speed + 33. * dt + 0.0001);
                last = next;
            }
            assert!((last.offset[0] - home[0]).abs() < 0.017);
            assert!(angle(last.yaw) < 0.001 && last.speed == 0.);
        }
    }
}

#[test]
fn one_step_at_heel_does_not_spin_the_pet_around() {
    let h = Hunt::new(1);
    let room = h.room.zone();
    let solids = Colliders::new();
    let field = Field {
        movement: &room.movement,
        landscape: &room.landscape,
        solids: &solids,
    };
    let start = MoveState {
        x: 4.5,
        y: 4.5,
        ..Default::default()
    };
    for kind in [DOG, CAT, GOAT] {
        for (x, y) in [(-0.21, 0.), (0., 0.29), (0., -0.27)] {
            let owner = MoveState {
                x: start.x + x,
                y: start.y + y,
                ..start
            };
            let mut pet = Trail::start(&field, start, 0., kind);
            let home = pet.pose(start, 0).offset;
            for _ in 0..20 {
                pet.follow(&field, owner, 0., 1);
                assert_eq!(pet.pose(owner, 0).yaw, 0.);
            }
            let at = pet.pose(owner, 0);
            assert!((home[0] - at.offset[0]).hypot(home[1] - at.offset[1]) < 0.017);
            assert_eq!(at.speed, 0.);
        }
    }
}

#[test]
fn a_fast_owner_rounds_a_wall_and_the_pet_uses_the_gap() {
    use distributed_game::collide::Collider;
    let h = Hunt::new(1);
    let room = h.room.zone();
    let solids = Colliders::new().with(Collider::aabb([5.8, 0.], [6.2, 5.5], 4.));
    let field = Field {
        movement: &room.movement,
        landscape: &room.landscape,
        solids: &solids,
    };
    for kind in [DOG, CAT, GOAT] {
        let mut state = MoveState {
            x: 4.5,
            y: 4.5,
            ..Default::default()
        };
        let mut trail = Trail::start(&field, state, 0., kind);
        let mut prev = trail.pose(state, 0).offset;
        prev[0] += state.x;
        prev[1] += state.y;
        let mut crossed = false;
        for i in 1..=90 {
            state.x = 4.5 + ((i as f32 - 9.) * 0.23).clamp(0., 3.7);
            state.y = 4.5 + 0.23 * (i as f32).min(9.) - ((i as f32 - 25.) * 0.23).clamp(0., 2.07);
            assert!(trail.remember(&field, state, 0., kind));
            trail.follow(&field, state, 0., 1);
            let [dx, dy, _] = trail.pose(state, 0).offset;
            let (x, y) = (state.x + dx, state.y + dy);
            assert!((x - prev[0]).hypot(y - prev[1]) < 0.36);
            assert!(!solids.overlaps([x, y], 0.15, [0., 0.5], rooms::LAYER_SOLID));
            if x >= 6. && prev[0] < 6. {
                crossed = true;
                assert!(y > 5.5);
            }
            prev = [x, y, 0.];
        }
        assert!(crossed && prev[0] > 7.5, "pet {kind} stopped at {prev:?}");
    }
}

#[test]
fn a_stationary_dog_uses_the_new_floor_when_another_player_digs_under_its_paws() {
    let mut h = Hunt::new(1);
    let claims = TicketClaims::new("miner", "pit.0.0", u64::MAX, "dig", Role::Player);
    let miner = h.room.join(&claims, 0, "").unwrap();
    let distributed_game::Viewer::Player(id) = miner.viewer else {
        panic!("miner was not admitted as a player");
    };
    // The dog stands over the charge target. No change of position can
    // invalidate its cached ground sample during this tick.
    let pit = h.room.zone_mut();
    pit.place_player(id, 7., -5.);
    pit.place_player(h.player, 7.36, 1.21);
    pit.players.get_mut(&h.player).unwrap().face = 0.;
    let at = |view: PlayerView| {
        let [dx, dy, dz] = GroundPose::unpack(view.pet_status, view.pet_offset).offset;
        ([view.x + dx, view.y + dy], view.z + dz)
    };
    let (paws, before) = at(h.tick(order(4)));
    let charge = PitInput {
        buttons: PitInput::FIRE | PitInput::BED_TWO,
        yaw: std::f32::consts::FRAC_PI_2,
        ..Default::default()
    };
    h.room.push_input(miner.client, 1, 1, &charge.to_payload());
    let (now, after) = at(h.tick(PitInput {
        buttons: PitInput::EXPLORE,
        ..Default::default()
    }));
    assert_eq!(now, paws);
    let pit = h.room.zone();
    let expected = pit
        .landscape
        .mob_support(pit.movement.ground(), paws, 0.88, &mut None);
    assert!(expected.z < before - 0.2, "missed the dog at {paws:?}");
    assert!(
        (after - expected.z).abs() <= 0.011,
        "feet at {after}, new support at {}",
        expected.z
    );
}

#[test]
fn each_companion_paddles_at_its_own_waterline_while_the_owner_dives() {
    let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
    let zone = "pit.6.8";
    let room = ZoneHost::<MobPit>::new(
        zone,
        HostConfig::default(),
        Arc::new(clock),
        RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap(),
    );
    let pit = room.zone();
    let solids = pit.movement.colliders();
    let field = Field {
        movement: &pit.movement,
        landscape: &pit.landscape,
        solids: &solids,
    };
    let owner = MoveState {
        x: 0.,
        y: 18.6,
        z: -1.5,
        travel: rooms::living::DIVE,
        ..Default::default()
    };
    for (kind, height) in [(DOG, 0.88), (CAT, 0.44), (GOAT, 0.99)] {
        let mut trail = Trail::start(&field, owner, 0., kind);
        for _ in 0..5 {
            trail.follow(&field, owner, 0., 1);
        }
        let pose = trail.pose(owner, 0);
        let [dx, dy, dz] = pose.offset;
        let expected = pit.landscape.mob_support(
            pit.movement.ground(),
            [owner.x + dx, owner.y + dy],
            height,
            &mut None,
        );
        assert!(pose.swimming, "kind {kind}, {pose:?}");
        assert!((owner.z + dz - expected.z).abs() < 0.001);
        let mut deeper = owner;
        deeper.z -= 1.;
        assert!((deeper.z + trail.pose(deeper, 0).offset[2] - expected.z).abs() < 0.001);
    }
}

#[test]
fn failed_offensive_orders_report_a_miss_without_spending_the_ability() {
    for (order_id, action) in [(1, STOOP), (5, POUNCE), (6, CHARGE)] {
        let mut h = Hunt::new(1);
        h.tick(order(order_id));
        let victim = &mut h.room.zone_mut().mobs[0];
        victim.state = MobState::Dead;
        victim.respawn_at = u64::MAX;
        let attempt = h.tick(order(3));
        assert_ne!(attempt.pet_status & NO_TARGET, 0);
        assert_eq!(attempt.pet_status & 0x7fff, 0);
        h.wait(36);
        assert_eq!(
            h.room.zone().player_view(h.player).unwrap().pet_status & NO_TARGET,
            0
        );
        h.tick(order(3));
        let victim = &mut h.room.zone_mut().mobs[0];
        victim.state = MobState::Recover;
        victim.timer = 200;
        victim.hp = 60;
        let hit = h.tick(order(3));
        assert_eq!(hit.pet_status & NO_TARGET, 0);
        assert_eq!(hit.pet_status as u8 >> 5, action);
        assert_eq!(hit.pet_status >> 8 & 15, 12);
    }
}

#[test]
fn a_coat_is_specific_to_the_active_pet_and_cannot_restart_guard() {
    let mut h = Hunt::new(1);
    h.tick(order(4));
    let start = h.tick(order(3));
    for (elapsed, (request, expected)) in [
        (0x113, 19), // pale dog
        (0x10c, 19), // stale cat order
        (0x11b, 19), // unknown dog coat
        (0x113, 19), // duplicate
        (0x20b, 19), // locked charm
        (0x10b, 11), // black dog
    ]
    .into_iter()
    .enumerate()
    {
        let view = h.tick(order(request));
        assert_eq!(view.pet, expected);
        assert_eq!(
            view.pet_status as u8,
            start.pet_status as u8 - (elapsed as u8 + 1)
        );
        let pet = &h.room.zone().players[&h.player].pet;
        assert_eq!(pet.bond.guard, PROTECTION - (elapsed as u8 + 1));
        assert_eq!(pet.bond.cooldown, SPECIAL - (elapsed as u16 + 1));
    }
    assert_eq!(h.tick(order(5)).pet, CAT);
    assert_eq!(h.tick(order(0x114)).pet, CAT + 16);
    assert_eq!(h.tick(order(0)).pet, 0);
    assert_eq!(h.tick(order(0x10b)).pet, 0);
    assert_eq!(h.tick(order(4)).pet, DOG + 8);
    assert_eq!(h.tick(order(5)).pet, CAT + 16);
    let player = &h.room.zone().players[&h.player];
    let mut restored = Companion::default();
    restored.load(player.pet.bond.roster, 12, 0, 0);
    assert_eq!(restored.bond.visible(), CAT + 16);
    restored.order(4);
    assert_eq!(restored.bond.visible(), DOG + 8);
    restored.order(0x103);
    assert_eq!(restored.bond.visible(), DOG);
}

#[test]
fn changing_coat_mid_pounce_keeps_contact_and_attack_damage() {
    let mut h = Hunt::new(1);
    h.tick(order(5));
    h.tick(order(3));
    h.wait(6);
    let at = h.tick(order(0x10c));
    assert_eq!(at.pet, CAT + 8);
    assert_eq!(at.pet_status as u8 >> 5, POUNCE);
    h.wait(CONTACT - 7);
    assert_eq!(h.room.zone().mobs[0].hp, 60 - 26);
}

fn equip(hunt: &mut Hunt, species: u8, charm: u8, xp: u8) {
    let p = hunt.room.zone_mut().players.get_mut(&hunt.player).unwrap();
    *p.pet.training.ticket.bonds.get_mut(species).unwrap() = mobpit_crawler::training::Training {
        xp,
        charm,
        stamp: 1,
    };
}

#[test]
fn fang_boosts_each_automatic_attack_and_uses_the_equipment_at_launch() {
    use mobpit_crawler::training::{FANG, STAR};
    for (call, kind, damage, recovery) in [
        (1, HAWK, 6, 60),
        (2, OWL, 4, 75),
        (4, DOG, 6, 60),
        (5, CAT, 5, 48),
        (6, GOAT, 7, 75),
    ] {
        let mut h = Hunt::new(1);
        equip(&mut h, kind, FANG, 200);
        h.room.zone_mut().mobs[0].tier = 2;
        let view = h.tick(order(call));
        assert_eq!(view.pet, kind | FANG << 5 | 128);
        h.room
            .zone_mut()
            .players
            .get_mut(&h.player)
            .unwrap()
            .approach
            .provoke();
        h.wait(1);
        let pet = &h.room.zone().players[&h.player].pet;
        assert_eq!(pet.action, STRIKE);
        assert_eq!(pet.bond.recovery, recovery - 12);
        equip(&mut h, kind, STAR, 200);
        h.wait(CONTACT);
        assert_eq!(h.room.zone().mobs[0].hp, 60 - damage - 2);
        // The next automatic strike uses the new path. Star never
        // shortens the time between automatic hits.
        h.wait(recovery - 12 - CONTACT);
        assert_eq!(h.room.zone().players[&h.player].pet.bond.recovery, recovery);
        h.wait(CONTACT);
        assert_eq!(h.room.zone().mobs[0].hp, 60 - 2 * damage - 2);
    }
}

#[test]
fn star_changes_the_species_power_and_the_shared_cooldown_only_on_cast() {
    use mobpit_crawler::training::{FANG, STAR};
    for (call, kind, damage, recovery) in [
        (1, HAWK, 22, 60),
        (2, OWL, 0, 75),
        (4, DOG, 0, 60),
        (5, CAT, 26, 48),
        (6, GOAT, 18, 75),
    ] {
        let mut h = Hunt::new(1);
        equip(&mut h, kind, STAR, 200);
        h.room.zone_mut().mobs[0].tier = 2;
        h.tick(order(call));
        let p = h.room.zone_mut().players.get_mut(&h.player).unwrap();
        p.hp = 40;
        p.regen = 1;
        let start = h.tick(order(3));
        assert_eq!(start.pet_status >> 8 & 15, 10);
        let pet = &h.room.zone().players[&h.player].pet;
        assert_eq!(pet.bond.recovery, recovery);
        if kind == DOG {
            assert_eq!(
                GroundPose::unpack(start.pet_status, start.pet_offset).guard,
                6
            );
            assert_eq!(pet.bond.validated().guard, 180);
        }
        equip(&mut h, kind, FANG, 200);
        h.wait(CONTACT - 1);
        let p = h.room.zone_mut().players.get_mut(&h.player).unwrap();
        p.hp = 40;
        p.regen = 1;
        h.wait(1);
        let expected = if damage == 0 { 0 } else { damage + 8 };
        assert_eq!(h.room.zone().mobs[0].hp, 60 - expected);
        let p = &h.room.zone().players[&h.player];
        assert_eq!(p.hp, if kind == OWL { 66 } else { 40 });
        assert_eq!(p.pet.bond.cooldown, 300 - u16::from(CONTACT));
        assert_eq!(h.tick(order(0)).pet, 0);
        let called = h.tick(order(if kind == DOG { 2 } else { 4 }));
        assert_eq!(called.pet_status >> 8 & 15, 10);
        assert_eq!(called.pet_status >> 12 & 7, 0);
    }
}

#[test]
fn the_room_only_equips_a_confirmed_unlocked_charm_on_its_intended_pet() {
    use distributed_game::{FactQueue, FactReceipt};
    use mobpit_crawler::{training::STAR, CharmReceipt, EquipCharmInput, EQUIP_CHARM};
    let mut h = Hunt::new(1);
    let (facts, script) = FactQueue::scripted(24);
    h.room = h.room.with_facts(facts.with_journal());
    h.tick(order(4));
    h.tick(order(0x113)); // frost coat
    h.tick(order(0x213)); // locked
    equip(&mut h, DOG, 0, 10);
    h.tick(order(0x214)); // different animal
    h.tick(order(0x21b)); // invalid charm
    assert!(!h
        .room
        .take_emitted_facts()
        .iter()
        .any(|f| f.command() == EQUIP_CHARM));
    let request = h.tick(order(0x213));
    assert_eq!(request.pet, DOG | 16);
    h.tick(order(0x213)); // retry while pending
    let facts = h.room.take_emitted_facts();
    let mut matching = facts.iter().filter(|f| f.command() == EQUIP_CHARM);
    let fact = matching.next().unwrap();
    assert!(matching.next().is_none());
    let input: EquipCharmInput = serde_json::from_value(fact.input().clone()).unwrap();
    assert_eq!((input.species, input.charm), (DOG, STAR));
    // Switch before the cell answers. Receiving a charm cannot summon its owner.
    assert_eq!(h.tick(order(5)).pet, CAT);
    let receipt = CharmReceipt {
        species: DOG,
        training: mobpit_crawler::training::Training {
            xp: 10,
            charm: STAR,
            stamp: input.stamp,
        },
    };
    script.push(
        h.room.tick(),
        FactSettlement {
            key: fact.key().into(),
            command: EQUIP_CHARM.into(),
            outcome: FactOutcome::Committed(FactReceipt {
                payload: serde_json::to_value(receipt).unwrap(),
                replayed: false,
            }),
        },
    );
    h.wait(8);
    assert_eq!(h.room.zone().player_view(h.player).unwrap().pet, CAT);
    let dog = h.tick(order(4));
    assert_eq!(dog.pet, DOG | 16 | STAR << 5);
    let guard = h.tick(order(3));
    assert_eq!(guard.pet_status >> 12 & 7, 5);
    assert_eq!(guard.pet_status >> 8 & 15, 12);
    h.tick(order(0x20b));
    assert!(!h
        .room
        .take_emitted_facts()
        .iter()
        .any(|f| f.command() == EQUIP_CHARM));
}

#[test]
fn a_companion_award_settling_after_departure_finds_its_owner() {
    use distributed_game::{FactQueue, FactReceipt, GameEvent, Transfer};
    use std::sync::Mutex;
    let mut h = Hunt::new(1);
    let (facts, script) = FactQueue::scripted(64);
    let sent = Arc::new(Mutex::new(None));
    let issued = sent.clone();
    h.room = h
        .room
        .with_facts(facts.with_journal())
        .with_transfer_issuer(move |req| {
            *issued.lock().unwrap() = Some(req.clone());
            Some("next".into())
        });
    h.room.zone_mut().mobs[0].hp = 1;
    h.tick(order(1));
    h.tick(order(3));
    h.wait(CONTACT + 3);
    let kill = h
        .room
        .take_emitted_facts()
        .into_iter()
        .find(|f| f.input()["companion"] == HAWK && f.input()["tier"].is_number())
        .expect("a kill queued for Ember");
    let award = mobpit_crawler::Crawler::default()
        .record_kill(
            "keeper",
            serde_json::from_value(kill.input().clone()).unwrap(),
        )
        .unwrap();

    // Walk through with the Crawler command still pending. The snapshot in
    // the ticket predates the award. No later read or kill supplies it.
    h.room.zone_mut().place_player(h.player, 20.49, 0.);
    let next = h.room.tick() as u32 + 1;
    h.room.push_input(
        h.client,
        next,
        next,
        &PitInput {
            mx: 127,
            buttons: PitInput::EXPLORE,
            ..Default::default()
        }
        .to_payload(),
    );
    h.clock.advance(Duration::from_micros(33_334));
    h.room.advance();
    let request = sent.lock().unwrap().take().expect("eastward handoff");
    let zone = request.target_zone;
    let mut dest = ZoneHost::<MobPit>::new(
        &zone,
        HostConfig::default(),
        Arc::new(h.clock.clone()),
        RoomConfig::for_zone(&zone, rooms::DEFAULT_SEED).unwrap(),
    );
    let (facts, _script) = FactQueue::scripted(64);
    dest = dest.with_facts(facts.with_journal());
    let arrival = Transfer {
        claims: TicketClaims::new("keeper", &zone, u64::MAX, "next", Role::Player),
        source_zone: h.room.zone_id().into(),
        issuer: "test".into(),
        generation: 0,
        carried: request.carried,
        departed_at_ms: request.departed_at_ms,
    };
    let Viewer::Player(id) = dest.join_transfer(&arrival, 0, "").unwrap().viewer else {
        panic!("a player");
    };
    let bond = |room: &ZoneHost<MobPit>| room.zone().players[&id].pet.training.ticket.bonds.hawk.xp;
    assert_eq!(bond(&dest), 0);
    // Outlive the short list of departed players used by chasing mobs.
    for _ in 0..158 {
        h.clock.advance(Duration::from_micros(33_334));
        h.room.advance();
        dest.advance();
        h.room.drain_outbound();
        dest.drain_outbound();
    }
    // The idle room no longer ticks at 30 Hz. Deliver on its next poll.
    assert!(h.room.zone().departed.is_empty());
    script.push(
        h.room.tick(),
        FactSettlement {
            key: kill.key().into(),
            command: kill.command().into(),
            outcome: FactOutcome::Committed(FactReceipt {
                replayed: false,
                payload: serde_json::to_value(&award).unwrap(),
            }),
        },
    );
    for _ in 0..4 {
        h.clock.advance(Duration::from_micros(33_334));
        h.room.advance();
        for envelope in h.room.take_zone_messages() {
            if envelope.to != zone {
                continue;
            }
            if let Some(message @ PitMessage::KillSettled(_)) =
                PitMessage::decode_event(envelope.type_id, &envelope.payload).unwrap()
            {
                // The payload alone grants no XP. A service delivery or
                // an envelope with no verified shooter cannot apply it.
                dest.deliver(distributed_game::ZoneInbound::Message(message));
                let mut anonymous = envelope.clone();
                anonymous.id.push_str("/anonymous");
                anonymous.principal = None;
                dest.deliver_zone(anonymous).unwrap();
                dest.advance();
                assert_eq!(bond(&dest), 0);
            }
            dest.deliver_zone(envelope).unwrap();
        }
        dest.advance();
        h.room.drain_outbound();
        dest.drain_outbound();
        if bond(&dest) > 0 {
            break;
        }
    }
    assert_eq!(h.room.zone().stats().pending, 0);
    assert_eq!(bond(&dest), award.xp as u8);
    assert_eq!(dest.zone().players[&id].wardrobe.current.kills, 1);
    assert!(dest
        .take_emitted_facts()
        .iter()
        .all(|f| f.command() != kill.command()));
}
