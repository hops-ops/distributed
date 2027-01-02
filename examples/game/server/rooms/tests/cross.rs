//! Play across room boundaries on the reference host: two rooms next door
//! and a pump carrying their zone messages (what the celld objects do with
//! `POST /{zone}/__zone`). A laser shot through a doorway kills a mob in
//! the next room for the shooter; a mob follows a player across and is
//! never live in two rooms, even when the messages stop.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use distributed_game::collide::layer;
use distributed_game::protocol::ServerMessage;
use distributed_game::{
    ClientId, FactOutcome, FactQueue, FactReceipt, FactSettlement, GameEvent, GameInput,
    HandoffRequest, HostConfig, ManualClock, Outbound, PlayerId, Role, TicketClaims, Viewer, Zone,
    ZoneHost,
};
use game_sim::mobpit::encounter::{Phase, NEAREST, RUNE_TICKS, TELEGRAPH_TICKS};
use game_sim::mobpit::{room_ground, room_zone};
use mobpit_rooms::{MobPit, PitEvent, PitInput, RoomConfig, DEFAULT_SEED, EYE_HEIGHT};

/// A celld activation's boot epoch: microseconds since 1970 (past 2^53
/// once shifted).
const BOOT: u64 = 1_793_000_000_000_000;

fn host(zone: &str, clock: &ManualClock) -> ZoneHost<MobPit> {
    host_at(zone, clock, BOOT)
}

/// A room activation booted at `boot_epoch` (a restart boots a later one).
fn host_at(zone: &str, clock: &ManualClock, boot_epoch: u64) -> ZoneHost<MobPit> {
    let (facts, _script) = FactQueue::scripted(64);
    let issued: Arc<Mutex<Option<HandoffRequest>>> = Arc::default();
    ZoneHost::<MobPit>::new(
        zone,
        HostConfig {
            boot_epoch,
            ..HostConfig::default()
        },
        Arc::new(clock.clone()),
        RoomConfig::for_zone(zone, DEFAULT_SEED).expect("room"),
    )
    .with_facts(facts.with_journal())
    .with_transfer_issuer(move |request| {
        *issued.lock().expect("issued") = Some(request.clone());
        Some(format!("transfer:{}", request.target_zone))
    })
}

fn join(host: &mut ZoneHost<MobPit>, who: &str) -> (ClientId, PlayerId) {
    let claims = TicketClaims::new(who, host.zone_id(), u64::MAX, who, Role::Player).with_name(who);
    let joined = host.join(&claims, 0, "").expect("join");
    let Viewer::Player(player) = joined.viewer else {
        panic!("player")
    };
    (joined.client, player)
}

/// One tick of both rooms on one clock.
fn tick(a: &mut ZoneHost<MobPit>, b: &mut ZoneHost<MobPit>, clock: &ManualClock) -> Vec<PitEvent> {
    clock.advance(Duration::from_micros(33_334));
    a.advance();
    b.advance();
    a.drain_outbound();
    events(&b.drain_outbound())
}

/// Carry zone messages between the two rooms; returns how many.
fn pump(a: &mut ZoneHost<MobPit>, b: &mut ZoneHost<MobPit>) -> usize {
    let mut n = 0;
    for envelope in a.take_zone_messages() {
        if envelope.to == b.zone_id() {
            let _ = b.deliver_zone(envelope);
            n += 1;
        }
    }
    for envelope in b.take_zone_messages() {
        if envelope.to == a.zone_id() {
            let _ = a.deliver_zone(envelope);
            n += 1;
        }
    }
    n
}

fn events(out: &[Outbound]) -> Vec<PitEvent> {
    out.iter()
        .filter_map(|o| match o {
            Outbound::Frame { frame, .. } => ServerMessage::decode(frame, &()).ok(),
            _ => None,
        })
        .filter_map(|m| match m {
            ServerMessage::Event {
                type_id, payload, ..
            } => PitEvent::decode_event(type_id, &payload).ok().flatten(),
            _ => None,
        })
        .collect()
}

fn alive(room: &ZoneHost<MobPit>, id: u32) -> bool {
    room.zone()
        .mob_positions()
        .into_iter()
        .any(|m| m.0 == id && m.3)
}

/// Guest slots (visitors) alive in `room`, beyond its own `own` mobs.
fn visitors(room: &ZoneHost<MobPit>, own: usize) -> usize {
    room.zone()
        .mob_positions()
        .into_iter()
        .filter(|m| m.0 as usize > own && m.3)
        .count()
}

#[test]
fn a_laser_through_a_doorway_kills_a_mob_next_door_for_the_shooter() {
    let clock = ManualClock::new();
    let mut a = host("pit.0.0", &clock);
    let (facts, script) = FactQueue::scripted(64);
    let mut b = host("pit.1.0", &clock).with_facts(facts.with_journal());
    let (client, ana) = join(&mut a, "ana");
    // Someone in the room next door (it ticks; in the game, the shooter's
    // page keeps it awake from beside the doorway).
    join(&mut b, "bo");
    // A dog on Ana's side should earn the bond, even though the player
    // and animal cannot be looked up in the room that records the kill.
    a.push_input(
        client,
        1,
        0,
        &PitInput {
            buttons: PitInput::BED_TWO | PitInput::NO_COMP | PitInput::DIVE,
            shot: 4,
            ..PitInput::default()
        }
        .to_payload(),
    );
    for _ in 0..3 {
        tick(&mut a, &mut b, &clock);
    }
    // Ana by the east doorway; a mob of pit.1.0 across it, on the axis.
    a.zone_mut().place_player(ana, 17.0, 0.0);
    let (id, _, _, _) = b
        .zone()
        .mob_positions()
        .into_iter()
        .find(|m| m.3)
        .expect("a mob");
    let tier = b
        .zone()
        .mob_tiers()
        .into_iter()
        .find(|t| t.0 == id)
        .expect("tier")
        .1;
    b.zone_mut().place_mob(id, -16.0, 0.0);
    let ground = room_ground(DEFAULT_SEED, (1, 0))
        .ground_at([-16.0, 0.0], layer::ALL)
        .map_or(0.0, |g| g.height);
    let half = match tier {
        3 => 1.0,
        2 => 0.75,
        _ => 0.45,
    };
    // From x = 17 here to x = 40 − 16 = 24 in this room's frame.
    let dist = (40.0 - 16.0) - 17.0;
    let pitch = ((ground + half - EYE_HEIGHT) / dist).atan();
    let mut beams = 0;
    let mut killed_by = None;
    for n in 1..=20u16 {
        a.push_input(
            client,
            u32::from(n) + 1,
            a.tick() as u32,
            &PitInput {
                buttons: PitInput::FIRE | PitInput::NO_COMP,
                yaw: 0.0,
                pitch,
                shot: n,
                ..PitInput::default()
            }
            .to_payload(),
        );
        for _ in 0..14 {
            for e in tick(&mut a, &mut b, &clock) {
                match e {
                    PitEvent::Beam { by, hit, .. } => {
                        assert_eq!(by, "ana");
                        beams += usize::from(hit == Some(id));
                    }
                    PitEvent::Kill {
                        mob, killer_name, ..
                    } if mob == id => {
                        killed_by = Some(killer_name);
                    }
                    _ => {}
                }
            }
            pump(&mut a, &mut b);
            b.zone_mut().place_mob(id, -16.0, 0.0);
        }
        if killed_by.is_some() {
            break;
        }
    }
    assert!(beams >= 1, "the beam came through and hit");
    assert_eq!(killed_by.as_deref(), Some("ana"));
    // The kill fact: in pit.1.0, on behalf of ana (her verified principal,
    // carried by the zone message), keyed by the mob's own room.
    let facts = b.take_emitted_facts();
    let kill = facts
        .iter()
        .find(|f| f.principal() == Some("ana"))
        .expect("a kill fact for ana");
    assert!(kill.key().contains("pit.1.0"), "{}", kill.key());
    assert_eq!(kill.input()["companion"], game_sim::mobpit::companion::DOG);

    // The receipt comes back to Ana, including her dog's private XP.
    // No further kill or reconnect in pit.0.0 should be needed.
    let award = mobpit_crawler::Crawler::default()
        .record_kill("ana", serde_json::from_value(kill.input().clone()).unwrap())
        .unwrap();
    script.push(
        b.tick(),
        FactSettlement {
            command: kill.command().into(),
            key: kill.key().into(),
            outcome: FactOutcome::Committed(FactReceipt {
                payload: serde_json::to_value(&award).unwrap(),
                replayed: false,
            }),
        },
    );
    let mut seen = Vec::new();
    for _ in 0..4 {
        // tick returns events on the second endpoint.
        seen.extend(tick(&mut b, &mut a, &clock));
        pump(&mut a, &mut b);
    }
    assert!(seen.iter().any(|e| matches!(e, PitEvent::Profile(p)
        if p.xp == award.total_xp && p.source == "settled")));
    assert!(seen
        .iter()
        .any(|e| matches!(e, PitEvent::Training { xp, earned: true, .. }
        if xp == &[0, 0, award.xp as u8, 0, 0])));
    assert!(seen
        .iter()
        .any(|e| matches!(e, PitEvent::Saved { ok: true, key, x, .. }
        if key == kill.key() && (*x - 24.).abs() < 0.5)));
    assert_eq!(a.zone().stats().pending, 0);
    assert_eq!(b.zone().stats().pending, 0);
}

#[test]
fn a_rocket_flies_into_the_next_room_and_bursts_there_for_its_shooter() {
    use game_sim::mobpit::arms::loadouts::LAUNCHER;
    let clock = ManualClock::new();
    let mut a = host("pit.0.0", &clock);
    let mut b = host("pit.1.0", &clock);
    let (client, ana) = join(&mut a, "ana");
    let (_, bo) = join(&mut b, "bo");
    tick(&mut a, &mut b, &clock);
    a.zone_mut().place_player(ana, 8., 0.);
    b.zone_mut().place_player(bo, 10., 15.);
    let (id, ..) = b.zone().mob_positions().into_iter().find(|m| m.3).unwrap();
    let (mut burst, mut killer) = (Vec::new(), None);
    for n in 1..=60 {
        for (other, ..) in b.zone().mob_positions() {
            let (x, y) = if other == id { (-18., 0.) } else { (10., -15.) };
            b.zone_mut().place_mob(other, x, y);
        }
        let ground = room_ground(DEFAULT_SEED, (1, 0)).ground_at([-18., 0.], layer::ALL);
        let eye = a.zone().player_state(ana).unwrap().0.z + EYE_HEIGHT;
        let rise = ground.map_or(0., |g| g.height) + 0.5 - eye;
        let (trigger, shot) = if n == 30 { (PitInput::FIRE, 1) } else { (0, 0) };
        let input = PitInput {
            buttons: PitInput::AIM | (u16::from(LAUNCHER) * PitInput::SEED_ONE) | trigger,
            shot: 3 << 12 | shot,
            pitch: (rise / 14.).atan(),
            ..PitInput::default()
        };
        a.push_input(client, n, a.tick() as u32, &input.to_payload());
        for event in tick(&mut a, &mut b, &clock) {
            match event {
                PitEvent::Blast { x, size, .. } => burst.push((n, x, size)),
                PitEvent::Kill {
                    mob, killer_name, ..
                } if mob == id => killer = Some(killer_name),
                _ => {}
            }
        }
        pump(&mut a, &mut b);
    }
    // 14 m away, at 3 m a tick, and perhaps a tick for the message.
    let [(when, x, size)] = burst[..] else {
        panic!("one burst next door: {burst:?}");
    };
    assert!((34..37).contains(&when), "after {} ticks at {x}", when - 30);
    assert!((-19.5..-17.).contains(&x) && size > 1.5, "{x} {size}");
    assert_eq!(killer.as_deref(), Some("ana"));
}

#[test]
fn each_room_shows_its_own_part_of_a_shot() {
    let clock = ManualClock::new();
    let mut a = host("pit.0.0", &clock);
    let mut b = host("pit.1.0", &clock);
    let (client, ana) = join(&mut a, "ana");
    join(&mut a, "cy");
    join(&mut b, "bo");
    for _ in 0..3 {
        tick(&mut a, &mut b, &clock);
    }
    a.zone_mut().place_player(ana, 17.0, 0.0);
    let seq = a.tick() as u32;
    let shoot = PitInput {
        buttons: PitInput::FIRE | PitInput::NO_COMP,
        shot: 1,
        ..PitInput::default()
    };
    a.push_input(client, 1, seq, &shoot.to_payload());
    let (mut here, mut beyond) = (Vec::new(), Vec::new());
    for _ in 0..20 {
        clock.advance(Duration::from_micros(33_334));
        a.advance();
        b.advance();
        here.extend(events(&a.drain_outbound()));
        beyond.extend(events(&b.drain_outbound()));
        pump(&mut a, &mut b);
    }
    let ends = |seen: Vec<PitEvent>| {
        let mut beams = seen.into_iter().filter_map(|e| match e {
            PitEvent::Beam {
                x,
                y,
                z,
                path,
                end_x,
                end_y,
                end_z,
                ..
            } => Some(([x, y, z], path.len(), [end_x, end_y, end_z])),
            _ => None,
        });
        let first = beams.next().expect("a beam");
        assert!(beams.next().is_none(), "one shot, one beam in each room");
        first
    };
    // It leaves this room by the doorway where it comes into the next one.
    let (_, met, left) = ends(here);
    let (came, ..) = ends(beyond);
    assert_eq!((met, left[0]), (0, 20.0));
    assert_eq!(came, [left[0] - 40.0, left[1], left[2]]);
}

/// A grunt of `a` (pit.0.0) chases ana east through the doorway into `b`
/// (pit.1.0): returns its id, `b`'s own mob count and ana in `b`.
fn follow_across(
    a: &mut ZoneHost<MobPit>,
    b: &mut ZoneHost<MobPit>,
    clock: &ManualClock,
) -> (u32, usize, PlayerId) {
    let own_b = b.zone().mob_positions().len();
    let (client, ana) = join(a, "ana");
    for _ in 0..3 {
        tick(a, b, clock);
    }
    // A grunt (tier 1) by the east doorway, ana just ahead of it.
    let (id, _) = a
        .zone()
        .mob_tiers()
        .into_iter()
        .find(|t| t.1 == 1)
        .expect("a grunt");
    a.zone_mut().place_mob(id, 15.0, 0.5);
    a.zone_mut().place_player(ana, 18.5, 0.0);
    for _ in 0..5 {
        tick(a, b, clock);
    }
    // Ana walks east through the doorway; her client would rejoin next door.
    let mut in_b = None;
    for seq in 1..=200u32 {
        if a.zone().player_position(ana).is_some() {
            a.push_input(
                client,
                seq,
                a.tick() as u32,
                &PitInput {
                    mx: 127,
                    ..PitInput::default()
                }
                .to_payload(),
            );
        } else if in_b.is_none() {
            let (_, bo) = join(b, "ana");
            b.zone_mut().place_player(bo, -15.0, 0.0);
            in_b = Some(bo);
        }
        tick(a, b, clock);
        pump(a, b);
        let (home, away) = (alive(a, id), visitors(b, own_b));
        assert!(!(home && away > 0), "tick {seq}: in both rooms");
        if away > 0 {
            break;
        }
    }
    assert_eq!(visitors(b, own_b), 1, "the grunt followed ana into pit.1.0");
    assert!(!alive(a, id), "away from pit.0.0");
    (id, own_b, in_b.expect("ana in pit.1.0"))
}

#[test]
fn a_chaser_out_of_reach_loses_the_departed_player_while_the_room_stays_live() {
    let clock = ManualClock::new();
    let mut a = host("pit.0.0", &clock);
    let mut b = host("pit.1.0", &clock);
    let (client, ana) = join(&mut a, "ana");
    let (_, bo) = join(&mut a, "bo");
    let (id, _) = a.zone().mob_tiers().into_iter().find(|t| t.1 == 1).unwrap();
    let chaser_x = |a: &ZoneHost<MobPit>| {
        a.zone()
            .mob_positions()
            .into_iter()
            .find(|m| m.0 == id)
            .unwrap()
            .1
    };
    a.zone_mut().place_player(bo, -15., 0.);
    a.zone_mut().place_player(ana, 11., 0.);
    a.zone_mut().place_mob(id, 6., 0.);
    for _ in 0..5 {
        tick(&mut a, &mut b, &clock);
    }
    assert!(chaser_x(&a) > 6., "the grunt is pursuing Ana");
    // Ana gets to the gate with the grunt too far behind to follow.
    // Its target ID survives the handoff until the next chase decision.
    a.zone_mut().place_player(ana, 19., 0.);
    for seq in 1..=30 {
        if a.zone().player_position(ana).is_some() {
            a.push_input(
                client,
                seq,
                a.tick() as u32,
                &PitInput {
                    mx: 127,
                    ..PitInput::default()
                }
                .to_payload(),
            );
        }
        tick(&mut a, &mut b, &clock);
        pump(&mut a, &mut b);
    }
    assert!(a.zone().player_position(ana).is_none());
    assert!(a.zone().player_position(bo).is_some());
    assert!(alive(&a, id) && chaser_x(&a) < 9., "the grunt stayed home");
}

#[test]
fn a_chasing_mob_follows_through_a_doorway_and_is_never_in_two_rooms() {
    let clock = ManualClock::new();
    let mut a = host("pit.0.0", &clock);
    let mut b = host("pit.1.0", &clock);
    let (id, own_b, _) = follow_across(&mut a, &mut b, &clock);
    // The lease holds while both rooms talk.
    for _ in 0..200 {
        tick(&mut a, &mut b, &clock);
        pump(&mut a, &mut b);
        assert!(
            !(alive(&a, id) && visitors(&b, own_b) > 0),
            "never in two rooms"
        );
    }
    assert_eq!(
        visitors(&b, own_b),
        1,
        "still visiting while the lease holds"
    );
    // The messages stop (pit.1.0 crashed, or the network): the visitor
    // lapses first, then the grunt is back home; never both, never gone for
    // good.
    let mut back = None;
    for t in 0..400u32 {
        tick(&mut a, &mut b, &clock);
        a.take_zone_messages();
        b.take_zone_messages();
        assert!(
            !(alive(&a, id) && visitors(&b, own_b) > 0),
            "tick {t}: in both rooms"
        );
        if alive(&a, id) {
            back = Some(t);
            break;
        }
    }
    let t = back.expect("home again after the grace");
    eprintln!("messages stopped: home again after {t} ticks");
    assert!((180..=310).contains(&t), "back after {t} ticks");
}

/// A wave belongs to its arena. The same walk that takes a grunt of an
/// ordinary room next door ([`follow_across`]) leaves a wave's grunt behind,
/// where it turns on whoever still stands there.
#[test]
fn a_wave_mob_does_not_follow_a_fighter_out_of_its_arena() {
    let clock = ManualClock::new();
    let mut a = host(&room_zone(NEAREST), &clock);
    let mut b = host(&room_zone((NEAREST.0 + 1, NEAREST.1)), &clock);
    let own_b = b.zone().mob_positions().len();
    let (client, ana) = join(&mut a, "ana");
    let (_, bob) = join(&mut a, "bob");
    for _ in 0..3 {
        tick(&mut a, &mut b, &clock);
    }
    // Bob stands on the rune until the first wave is in the room, and
    // stays in the arena, unharmed, for the rest of the test.
    let stay = |a: &mut ZoneHost<MobPit>, x: f32| {
        a.zone_mut().place_player(bob, x, 0.0);
        a.zone_mut().set_player_hp(bob, 100);
    };
    a.zone_mut().place_player(ana, 18.5, 0.0);
    for _ in 0..RUNE_TICKS + TELEGRAPH_TICKS + 1 {
        stay(&mut a, 0.0);
        tick(&mut a, &mut b, &clock);
    }
    let run = a.zone().run().expect("an arena");
    assert_eq!((run.0, run.1), (Phase::Active as u8, 1));
    // One of the wave by the east doorway, ana just ahead of it.
    let (id, ..) = *a
        .zone()
        .mob_positions()
        .iter()
        .find(|m| m.3)
        .expect("a wave mob");
    a.zone_mut().place_mob(id, 15.0, 0.5);
    for _ in 0..5 {
        stay(&mut a, -15.0);
        tick(&mut a, &mut b, &clock);
    }
    // Ana walks east through the doorway; her client would rejoin next door.
    let mut in_b = None;
    for seq in 1..=400u32 {
        if a.zone().player_position(ana).is_some() {
            a.push_input(
                client,
                seq,
                a.tick() as u32,
                &PitInput {
                    mx: 127,
                    ..PitInput::default()
                }
                .to_payload(),
            );
        } else if in_b.is_none() {
            let (_, bo) = join(&mut b, "ana");
            b.zone_mut().place_player(bo, -15.0, 0.0);
            in_b = Some(bo);
        }
        stay(&mut a, -15.0);
        tick(&mut a, &mut b, &clock);
        pump(&mut a, &mut b);
        assert_eq!(visitors(&b, own_b), 0, "tick {seq}: a wave mob next door");
        assert!(
            alive(&a, id),
            "tick {seq}: the wave mob is still in its arena"
        );
    }
    assert!(in_b.is_some(), "ana went through the doorway");
    let run = a.zone().run().expect("an arena");
    assert_eq!((run.0, run.1), (Phase::Active as u8, 1), "the wave goes on");
}

#[test]
fn the_home_room_restarts_while_its_mob_is_away_and_keeps_the_lease() {
    let clock = ManualClock::new();
    let mut a = host("pit.0.0", &clock);
    let mut b = host("pit.1.0", &clock);
    let (id, own_b, _) = follow_across(&mut a, &mut b, &clock);
    for _ in 0..10 {
        tick(&mut a, &mut b, &clock);
        pump(&mut a, &mut b);
    }
    // pit.0.0 saves and stops (evicted, or its node went down); messages
    // for it are lost while it is gone. A new activation restores it.
    let snapshot = a.hibernate_state().expect("a snapshot");
    drop(a);
    for _ in 0..20 {
        clock.advance(Duration::from_micros(33_334));
        b.advance();
        b.drain_outbound();
        b.take_zone_messages();
    }
    let mut a = host_at("pit.0.0", &clock, BOOT + 1);
    a.restore(&snapshot, "");
    assert!(!alive(&a, id), "still away after the restart");
    // The visitor's next beat finds the restored lease and renews it.
    for t in 0..300u32 {
        tick(&mut a, &mut b, &clock);
        pump(&mut a, &mut b);
        assert!(
            !(alive(&a, id) && visitors(&b, own_b) > 0),
            "tick {t}: in both rooms"
        );
    }
    assert_eq!(visitors(&b, own_b), 1, "the lease survived the restart");
    assert!(!alive(&a, id));
}

#[test]
fn a_mob_keeps_chasing_while_messages_are_held_back_for_five_seconds() {
    let clock = ManualClock::new();
    let mut a = host("pit.0.0", &clock);
    let mut b = host("pit.1.0", &clock);
    let (id, own_b, _) = follow_across(&mut a, &mut b, &clock);
    let mut held = Vec::new();
    for t in 0..300u32 {
        tick(&mut a, &mut b, &clock);
        held.extend(a.take_zone_messages());
        held.extend(b.take_zone_messages());
        if t >= 150 {
            for message in held.drain(..) {
                let to = if message.to == "pit.0.0" {
                    &mut a
                } else {
                    &mut b
                };
                let _ = to.deliver_zone(message);
            }
        }
        assert_eq!(visitors(&b, own_b), 1, "tick {t}: still next door");
        assert!(!alive(&a, id), "tick {t}: in both rooms");
    }
}

#[test]
fn the_room_holding_a_visitor_restarts_and_the_mob_goes_home() {
    let clock = ManualClock::new();
    let mut a = host("pit.0.0", &clock);
    let mut b = host("pit.1.0", &clock);
    let (id, own_b, _) = follow_across(&mut a, &mut b, &clock);
    for _ in 0..10 {
        tick(&mut a, &mut b, &clock);
        pump(&mut a, &mut b);
    }
    // pit.1.0 restarts from its snapshot: visitors are not saved there.
    let snapshot = b.hibernate_state().expect("a snapshot");
    drop(b);
    let mut b = host_at("pit.1.0", &clock, BOOT + 1);
    b.restore(&snapshot, "");
    assert_eq!(visitors(&b, own_b), 0, "a restarted room holds no visitor");
    // No more beats: the grunt is home after the grace, and only there.
    let mut back = None;
    for t in 0..400u32 {
        tick(&mut a, &mut b, &clock);
        pump(&mut a, &mut b);
        assert!(
            !(alive(&a, id) && visitors(&b, own_b) > 0),
            "tick {t}: in both rooms"
        );
        if alive(&a, id) {
            back = Some(t);
            break;
        }
    }
    let t = back.expect("home again after the grace");
    assert!(t <= 310, "back after {t} ticks");
    for _ in 0..100 {
        tick(&mut a, &mut b, &clock);
        pump(&mut a, &mut b);
    }
    assert_eq!(visitors(&b, own_b), 0, "and never back in pit.1.0");
}

#[test]
fn the_largest_crossing_id_survives_the_message_codec() {
    use distributed_game::GameEvent;
    use mobpit_rooms::PitMessage;
    // A celld activation's boot epoch is microseconds since 1970.
    let transfer = (1u64 << 53) - 1;
    let beat = PitMessage::MobBeat { transfer };
    let back = PitMessage::decode_event(beat.event_id(), &beat.to_payload())
        .expect("decode")
        .expect("a message");
    assert!(
        matches!(back, PitMessage::MobBeat { transfer: t } if t == transfer),
        "{back:?}"
    );
}

#[test]
fn a_mob_shot_from_next_door_comes_after_the_shooter() {
    let clock = ManualClock::new();
    let mut a = host("pit.0.0", &clock);
    let mut b = host("pit.1.0", &clock);
    let own_a = a.zone().mob_positions().len();
    let (client, ana) = join(&mut a, "ana");
    let (_, bo) = join(&mut b, "bo");
    for _ in 0..3 {
        tick(&mut a, &mut b, &clock);
    }
    // Bo far off in pit.1.0's east (the mob is not busy with him); ana by
    // the east doorway of pit.0.0, a grunt across it.
    b.zone_mut().place_player(bo, 17.0, 15.0);
    a.zone_mut().place_player(ana, 17.0, 0.0);
    let (id, _) = b
        .zone()
        .mob_tiers()
        .into_iter()
        .find(|t| t.1 == 1)
        .expect("a grunt");
    b.zone_mut().place_mob(id, -16.0, 0.0);
    let ground = room_ground(DEFAULT_SEED, (1, 0))
        .ground_at([-16.0, 0.0], layer::ALL)
        .map_or(0.0, |g| g.height);
    let dist = (40.0 - 16.0) - 17.0;
    let pitch = ((ground + 0.45 - EYE_HEIGHT) / dist).atan();
    // Shoot until one beam hits (a grunt takes three).
    let mut hit = false;
    for n in 1..=20u16 {
        a.push_input(
            client,
            u32::from(n),
            a.tick() as u32,
            &PitInput {
                buttons: PitInput::FIRE | PitInput::NO_COMP,
                yaw: 0.0,
                pitch,
                shot: n,
                ..PitInput::default()
            }
            .to_payload(),
        );
        for _ in 0..14 {
            for e in tick(&mut a, &mut b, &clock) {
                if let PitEvent::Beam { hit: Some(h), .. } = e {
                    hit |= h == id;
                }
            }
            pump(&mut a, &mut b);
            if !hit {
                b.zone_mut().place_mob(id, -16.0, 0.0);
            }
        }
        if hit {
            break;
        }
    }
    assert!(hit, "a beam hit the grunt");
    assert!(alive(&b, id), "one hit does not kill a grunt");
    // It comes through the doorway after ana, and closes in on her.
    let mut closest = f32::MAX;
    let mut arrived = None;
    for t in 0..300u32 {
        tick(&mut a, &mut b, &clock);
        pump(&mut a, &mut b);
        assert!(
            !(alive(&b, id) && visitors(&a, own_a) > 0),
            "tick {t}: in both rooms"
        );
        let (ax, ay) = a.zone().player_position(ana).expect("ana");
        for m in a.zone().mob_positions() {
            if m.0 as usize > own_a && m.3 {
                arrived.get_or_insert(t);
                closest = closest.min(((m.1 - ax).powi(2) + (m.2 - ay).powi(2)).sqrt());
            }
        }
    }
    let t = arrived.expect("the grunt came into pit.0.0");
    eprintln!("shot grunt came through after {t} ticks; closest {closest:.2} m");
    assert!(closest < 2.0, "it reached ana: {closest} m");
}

/// What keeps a room ticking with nobody there, as its info says.
fn pending(room: &ZoneHost<MobPit>) -> Option<String> {
    room.zone().pending_work().map(|w| w.to_string())
}

/// Tick both rooms until neither has a crossing in flight (`None` within
/// `max` ticks); the mob is never live in both meanwhile.
fn until_settled(
    a: &mut ZoneHost<MobPit>,
    b: &mut ZoneHost<MobPit>,
    clock: &ManualClock,
    (id, own_b): (u32, usize),
    max: u32,
    mut each: impl FnMut(&mut ZoneHost<MobPit>),
) -> (Option<u32>, usize) {
    let mut died = 0;
    for t in 0..max {
        each(b);
        died += tick(a, b, clock)
            .iter()
            .filter(|e| matches!(e, PitEvent::Died { .. }))
            .count();
        pump(a, b);
        assert!(
            !(alive(a, id) && visitors(b, own_b) > 0),
            "tick {t}: in both rooms"
        );
        if pending(a).is_none() && pending(b).is_none() {
            return (Some(t), died);
        }
    }
    (None, died)
}

#[test]
fn a_visitor_that_cannot_reach_the_player_who_stays_goes_home() {
    let clock = ManualClock::new();
    let mut a = host("pit.0.0", &clock);
    let mut b = host("pit.1.0", &clock);
    let (id, own_b, ana) = follow_across(&mut a, &mut b, &clock);
    // Ana stays next door, within the grunt's leash but where it cannot
    // get to her (it stalls against an obstacle of pit.1.0).
    b.zone_mut().place_player(ana, -10.0, -12.0);
    for _ in 0..60 {
        tick(&mut a, &mut b, &clock);
        pump(&mut a, &mut b);
    }
    // Both rooms say what keeps them ticking: pit.0.0 has nobody.
    let home = pending(&a).expect("pit.0.0 waits for its grunt");
    assert!(
        home.contains(&format!("mob {id} away in pit.1.0")),
        "{home}"
    );
    let next = pending(&b).expect("pit.1.0 holds a visitor");
    assert!(
        next.contains("visits from pit.0.0 chasing ana (Chase, target ana"),
        "{next}"
    );
    // The visit ends all the same: the grunt is home, and pit.0.0 may sleep.
    let (settled, _) = until_settled(&mut a, &mut b, &clock, (id, own_b), 700, |_| {});
    let t = settled.unwrap_or_else(|| {
        panic!(
            "still in flight: pit.0.0 {:?}, pit.1.0 {:?}",
            pending(&a),
            pending(&b)
        )
    });
    eprintln!("visit over {t} ticks after the stall");
    assert!(alive(&a, id), "the grunt is home");
    assert_eq!(visitors(&b, own_b), 0);
    assert!(
        b.zone().player_position(ana).is_some(),
        "ana is still next door"
    );
}

#[test]
fn a_visitor_whose_player_dies_next_door_and_respawns_in_reach_goes_home() {
    let clock = ManualClock::new();
    let mut a = host("pit.0.0", &clock);
    let mut b = host("pit.1.0", &clock);
    let (id, own_b, ana) = follow_across(&mut a, &mut b, &clock);
    // Ana and Bo stand still in the grunt's reach next door, one blow from
    // death whenever alive (after a respawn too, mid-room, inside its
    // leash). A dead target is lost, and a visitor looks only for the
    // player it came after, and only at first: her death ends the chase,
    // a respawn does not bring it back, Bo is not its business.
    let (_, bo) = join(&mut b, "bo");
    b.zone_mut().place_player(ana, -15.0, 0.0);
    b.zone_mut().place_player(bo, -15.0, 1.5);
    let (settled, died) = until_settled(&mut a, &mut b, &clock, (id, own_b), 700, |b| {
        b.zone_mut().set_player_hp(ana, 1);
        b.zone_mut().set_player_hp(bo, 1);
    });
    let t = settled.unwrap_or_else(|| {
        panic!(
            "still in flight after {died} deaths: pit.0.0 {:?}, pit.1.0 {:?}",
            pending(&a),
            pending(&b)
        )
    });
    eprintln!("visit over after {t} ticks, {died} deaths next door");
    assert!(died >= 1, "the grunt killed ana");
    assert!(alive(&a, id), "the grunt is home");
    assert_eq!(visitors(&b, own_b), 0);
}
