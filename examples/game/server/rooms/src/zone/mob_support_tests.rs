use super::*;
use distributed_game::{HostConfig, ManualClock, Role, TicketClaims, ZoneEnvelope, ZoneHost};
use std::sync::Arc;

const START_MS: u64 = 1_798_011_322_000;

fn host(clock: &ManualClock) -> ZoneHost<MobPit> {
    ZoneHost::new(
        "pit.6.8",
        HostConfig::default(),
        Arc::new(clock.clone()),
        RoomConfig::for_zone("pit.6.8", rooms::DEFAULT_SEED).unwrap(),
    )
}

fn assert_supported(mob: &Mob, zone: &MobPit) {
    let expected = zone.landscape.mob_support(
        zone.movement.ground(),
        [mob.x, mob.y],
        mob_height(mob.tier),
        &mut None,
    );
    assert_eq!(mob.support, expected);
    assert_eq!(mob.support.travel, rooms::living::SWIM);
    let view = mob.view().unwrap();
    assert_eq!(view.z, expected.z);
    assert_eq!(view.travel, expected.travel);
}

#[test]
fn marine_creatures_rehydrate_and_rewind_at_their_actual_waterline() {
    // The northward route out of this flooded room has a real deep bed.
    let clock = ManualClock::new().with_unix_origin_ms(START_MS);
    let mut room = host(&clock);
    room.zone_mut().place_mob(1, 0., 18.6);
    let mob = &room.zone().mobs[0];
    assert_supported(mob, room.zone());
    let z = mob.support.z;
    assert!(mob.within_melee_height(z));
    assert!(!mob.within_melee_height(z - 2.));
    assert!(!mob.within_melee_height(z + mob_height(mob.tier) + 1.));
    assert!(mob.within_slam_height(z));
    assert!(!mob.within_slam_height(z + mob_height(mob.tier) + 1.));

    let snapshot = room.hibernate_state().unwrap();
    // Only horizontal position and combat state are part of the saved mob
    // record. Older snapshots therefore need no new habitat fields.
    let saved: serde_json::Value = serde_json::from_slice(&snapshot).unwrap();
    assert!(saved["mobs"][0].get("support").is_none());
    assert!(saved["mobs"][0].get("z").is_none());
    let mut restored = host(&clock);
    restored.restore(&snapshot, "");
    assert_supported(&restored.zone().mobs[0], restored.zone());
    let claims = TicketClaims::new("viewer", "pit.6.8", u64::MAX, "viewer", Role::Player);
    restored.join(&claims, 0, "").unwrap();
    clock.advance(Duration::from_micros(33_334));
    restored.advance();
    let mob = &restored.zone().mobs[0];
    assert_supported(mob, restored.zone());
    let body = restored
        .rewind()
        .latest()
        .unwrap()
        .get(mob.id.get())
        .unwrap();
    assert_eq!(
        body.pos,
        [mob.x, mob.y, mob.support.z + mob_height(mob.tier) * 0.5]
    );
}

#[test]
fn a_guest_is_supported_before_its_first_destination_tick() {
    let clock = ManualClock::new().with_unix_origin_ms(START_MS);
    let mut room = host(&clock);
    let message = PitMessage::MobArrive {
        transfer: 17,
        home_id: 1,
        generation: 1,
        tier: 2,
        hp: 60,
        x: 0.,
        y: 18.6,
        chase: "traveller".into(),
    };
    room.deliver_zone(ZoneEnvelope {
        id: "pit.6.9/1/1".into(),
        from: "pit.6.9".into(),
        to: "pit.6.8".into(),
        principal: None,
        type_id: message.event_id(),
        payload: message.to_payload(),
    })
    .unwrap();
    let guest = room.zone().mobs.iter().find(|m| m.guest).unwrap();
    assert!(guest.visit.is_some());
    assert_supported(guest, room.zone());
    assert!(guest.x.abs() <= movement::HALF - tier_stats(guest.tier).3);
    assert!(guest.y.abs() <= movement::HALF - tier_stats(guest.tier).3);
}

#[test]
fn creatures_keep_current_support_over_live_thirty_hertz_steps() {
    use std::time::Instant;
    for zone in ["pit.6.8", "pit.-9.-16"] {
        let clock = ManualClock::new().with_unix_origin_ms(START_MS);
        let mut room = ZoneHost::<MobPit>::new(
            zone,
            HostConfig::default(),
            Arc::new(clock.clone()),
            RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap(),
        );
        // Respawn a creature at its real flooded home, then let it mingle
        // with the other wanderers while the player sends 30 Hz commands.
        if zone == "pit.6.8" {
            room.zone_mut().place_mob(1, 0., 18.6);
            let mob = &mut room.zone_mut().mobs[0];
            mob.state = MobState::Dead;
            mob.respawn_at = 0;
        }
        let claims = TicketClaims::new("viewer", zone, u64::MAX, "viewer", Role::Player);
        let client = room.join(&claims, 0, "").unwrap().client;
        let mut timings = Vec::with_capacity(300);
        for seq in 1..=300 {
            let t = seq as f32 / 45.;
            let input = PitInput {
                mx: (t.cos() * 80.) as i8,
                my: (t.sin() * 80.) as i8,
                ..PitInput::default()
            };
            room.push_input(client, seq, seq, &input.to_payload());
            clock.advance(Duration::from_micros(33_334));
            let begin = Instant::now();
            room.advance();
            timings.push(begin.elapsed());
            room.drain_outbound();
            if seq == 1 && zone == "pit.6.8" {
                assert_supported(&room.zone().mobs[0], room.zone());
            }
            if seq % 30 == 0 {
                let frame = room.rewind().latest().unwrap();
                for m in room
                    .zone()
                    .mobs
                    .iter()
                    .filter(|m| m.state != MobState::Dead)
                {
                    let expected = room.zone().landscape.mob_support(
                        room.zone().movement.ground(),
                        [m.x, m.y],
                        mob_height(m.tier),
                        &mut None,
                    );
                    assert_eq!(m.support, expected);
                    assert_eq!(
                        frame.get(m.id.get()).unwrap().pos[2],
                        m.support.z + mob_height(m.tier) * 0.5
                    );
                    let limit = movement::HALF - tier_stats(m.tier).3;
                    assert!(m.x.abs() <= limit && m.y.abs() <= limit);
                }
            }
        }
        timings.sort_unstable();
        eprintln!(
            "{zone} 300 native advances: p50 {:.3}ms, p95 {:.3}ms, p99 {:.3}ms",
            timings[150].as_secs_f64() * 1000.,
            timings[285].as_secs_f64() * 1000.,
            timings[297].as_secs_f64() * 1000.
        );
    }
}
