//! The room zone on the reference host (`ZoneHost`, manual clock): what a
//! celld room object runs, without celld.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use distributed_game::protocol::ServerMessage;
use distributed_game::{
    ClientId, FactQueue, GameEvent, HandoffRequest, HostConfig, ManualClock, Outbound, Role,
    TicketClaims, Transfer, Viewer, Zone, ZoneHost,
};
use mobpit_rooms::{encode_bot_input, MobPit, PitEvent, PitInput, RoomConfig, DEFAULT_SEED};

type Issued = Arc<Mutex<Option<HandoffRequest>>>;

fn host(zone: &str, clock: &ManualClock) -> ZoneHost<MobPit> {
    host_issuing(zone, clock, Issued::default())
}

fn host_issuing(zone: &str, clock: &ManualClock, issued: Issued) -> ZoneHost<MobPit> {
    let (facts, _script) = FactQueue::scripted(64);
    ZoneHost::<MobPit>::new(
        zone,
        HostConfig {
            boot_epoch: 7,
            ..HostConfig::default()
        },
        Arc::new(clock.clone()),
        RoomConfig::for_zone(zone, DEFAULT_SEED).expect("room"),
    )
    .with_facts(facts)
    .with_transfer_issuer(move |request| {
        *issued.lock().expect("issued") = Some(request.clone());
        Some(format!("transfer:{}", request.target_zone))
    })
}

fn join(host: &mut ZoneHost<MobPit>, who: &str) -> (ClientId, distributed_game::PlayerId) {
    let claims = TicketClaims::new(who, host.zone_id(), u64::MAX, who, Role::Player).with_name(who);
    let joined = host.join(&claims, 0, "").expect("join");
    let Viewer::Player(player) = joined.viewer else {
        panic!("player")
    };
    (joined.client, player)
}

fn tick(host: &mut ZoneHost<MobPit>, clock: &ManualClock) -> Vec<Outbound> {
    clock.advance(Duration::from_micros(33_334));
    host.advance();
    host.drain_outbound()
}

fn messages(out: &[Outbound]) -> Vec<ServerMessage> {
    out.iter()
        .filter_map(|o| match o {
            Outbound::Frame { frame, .. } => ServerMessage::decode(frame, &()).ok(),
            _ => None,
        })
        .collect()
}

fn hellos(out: &[Outbound]) -> Vec<PitEvent> {
    messages(out)
        .into_iter()
        .filter_map(|m| match m {
            ServerMessage::Event {
                type_id, payload, ..
            } => PitEvent::decode_event(type_id, &payload).ok().flatten(),
            _ => None,
        })
        .filter(|e| matches!(e, PitEvent::Hello { .. }))
        .collect()
}

#[test]
fn a_portal_hands_the_player_to_the_same_place_on_another_map() {
    use game_sim::mobpit::{portal::portal, room_zone, temple, DEFAULT_SEED};
    let clock = ManualClock::new();
    let above = (3, 0);
    let ring = portal(DEFAULT_SEED, above).expect("a portal near the entrance");
    let issued = Issued::default();
    let mut room = host_issuing(&room_zone(above), &clock, issued.clone());
    let (client, player) = join(&mut room, "ana");
    room.zone_mut().place_player(player, ring.x, ring.y - 1.5);
    let north = distributed_game::GameInput::to_payload(&PitInput {
        my: 127,
        ..PitInput::default()
    });
    let target = (1..60u32).find_map(|seq| {
        room.push_input(client, seq, seq, &north);
        messages(&tick(&mut room, &clock))
            .into_iter()
            .find_map(|m| match m {
                ServerMessage::Handoff { target_zone, .. } => Some(target_zone),
                _ => None,
            })
    });
    let below = room_zone(ring.to);
    assert_eq!(target.as_deref(), Some(below.as_str()));

    let request = issued.lock().expect("issued").take().expect("a request");
    let transfer = Transfer {
        claims: TicketClaims::new("ana", &below, u64::MAX, "t2", Role::Player).with_name("ana"),
        source_zone: room_zone(above),
        issuer: "test".into(),
        generation: 0,
        carried: request.carried,
        departed_at_ms: request.departed_at_ms,
    };
    let mut next = host(&below, &clock);
    let joined = next.join_transfer(&transfer, 0, "").expect("transfer join");
    let Viewer::Player(arrived) = joined.viewer else {
        panic!("player")
    };
    let (x, y) = next.zone().player_position(arrived).expect("arrived");
    assert!((x - ring.x).abs() < 0.1 && (0. ..0.5).contains(&(y - ring.y)));
    assert_eq!(temple::ground(x, y), temple::FLOOR);
}

#[test]
fn a_room_greets_with_its_coordinates_and_hands_off_through_doorways() {
    let clock = ManualClock::new();
    let issued = Issued::default();
    let mut room = host_issuing("pit.0.0", &clock, issued.clone());
    let (client, player) = join(&mut room, "ana");
    let out = tick(&mut room, &clock);
    let hello = hellos(&out);
    assert!(matches!(
        hello.first(),
        Some(PitEvent::Hello {
            room_x: 0,
            room_y: 0,
            restored: false,
            ..
        })
    ));
    // Walk to the east doorway (beside the pillar on its axis) and push
    // through it, no attack, until the room hands the player over.
    let mut target = None;
    let mut last = (0.0, 0.0);
    for seq in 1..600u32 {
        let me = room.zone().player_position(player).expect("in the room");
        last = me;
        let (dx, dy) = (21.0 - me.0, 2.0 - me.1);
        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
        let east = PitInput {
            mx: (dx / len * 127.0) as i8,
            my: (dy / len * 127.0) as i8,
            buttons: 0,
            ..PitInput::default()
        };
        room.push_input(
            client,
            seq,
            seq,
            &distributed_game::GameInput::to_payload(&east),
        );
        let out = tick(&mut room, &clock);
        target = messages(&out).into_iter().find_map(|m| match m {
            ServerMessage::Handoff {
                target_zone,
                transfer_ticket,
                ..
            } => Some((target_zone, transfer_ticket)),
            _ => None,
        });
        if target.is_some() {
            break;
        }
    }
    let (target, ticket) = target.expect("walked through the east doorway");
    assert_eq!(target, "pit.1.0");
    assert_eq!(ticket, "transfer:pit.1.0");
    assert!(room.zone().player_position(player).is_none(), "left");
    // Through the passage, past the wall line (x = 20) by the hysteresis.
    assert!(last.0 > 19.5 && last.1.abs() < 2.5, "{last:?}");

    // The neighbour admits the player at the same world point: room 1's
    // local x is 40 m less (one step further at most).
    let request = issued
        .lock()
        .expect("issued")
        .take()
        .expect("handoff request");
    // A cold destination takes 400 ms to wake. Only replayed commands may
    // move the player over that interval.
    clock.advance(Duration::from_millis(400));
    let mut next = host("pit.1.0", &clock);
    let claims = TicketClaims::new("ana", "pit.1.0", u64::MAX, "t2", Role::Player).with_name("ana");
    let transfer = Transfer {
        claims,
        source_zone: "pit.0.0".into(),
        issuer: "test".into(),
        generation: 0,
        carried: request.carried,
        departed_at_ms: request.departed_at_ms,
    };
    let joined = next.join_transfer(&transfer, 0, "").expect("transfer join");
    let Viewer::Player(arrived) = joined.viewer else {
        panic!("player")
    };
    let at = next.zone().player_position(arrived).expect("arrived");
    let world_before = (last.0, last.1);
    let world_after = (40.0 + at.0, at.1);
    let moved = ((world_after.0 - world_before.0).powi(2)
        + (world_after.1 - world_before.1).powi(2))
    .sqrt();
    assert!(
        moved < 0.5,
        "same world point: {world_before:?} → {world_after:?}"
    );
    assert!(at.0 < -19.0, "just inside the west wall of pit.1.0: {at:?}");

    // Twelve command frames accumulated at 30 Hz. Catch up over two
    // advances, respecting the per-player cap even on the first one.
    let east = distributed_game::GameInput::to_payload(&PitInput {
        mx: 127,
        ..PitInput::default()
    });
    for seq in 1..=12 {
        next.push_input(joined.client, seq, seq, &east);
    }
    let first = acked(&tick(&mut next, &clock), joined.client, 0);
    assert_eq!(first, 8, "bounded replay after a cold crossing");
    assert_eq!(acked(&tick(&mut next, &clock), joined.client, first), 12);
    assert!(next.zone().player_position(arrived).unwrap().0 > at.0 + 1.5);
}

#[test]
fn a_cut_crosses_with_the_player_even_if_the_neighbour_was_asleep() {
    crossing("pit.0.0", "pit.1.0", false);
    crossing("pit.4.0", "pit.5.0", true);
}

fn crossing(source: &str, destination: &str, tunnel: bool) {
    use distributed_game::{GameInput, Project};
    use game_sim::mobpit::earth::Excavation;
    use mobpit_rooms::{PitMessage, PitView};

    let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
    let issued = Issued::default();
    let mut west = host_issuing(source, &clock, issued.clone());
    let (client, player) = join(&mut west, "digger");
    west.zone_mut()
        .place_player(player, if tunnel { 9. } else { 14.7 }, 0.);
    let east = encode_bot_input([1., 0.]);
    let charge = PitInput {
        buttons: PitInput::FIRE | PitInput::BED_TWO | if tunnel { PitInput::BED_ONE } else { 0 },
        ..Default::default()
    };
    west.push_input(client, 1, 1, &charge.to_payload());
    tick(&mut west, &clock);
    let mut seq = 2;
    if tunnel {
        // Reach the end of the entrance under motor control so the
        // second bore starts below the road instead of on its roof.
        while west.zone().player_position(player).unwrap().0 < 14.8 && seq < 90 {
            west.push_input(client, seq, seq, &east);
            tick(&mut west, &clock);
            seq += 1;
        }
        let (at, _) = west.zone().player_state(player).unwrap();
        assert!(
            at.x >= 14.8 && at.z < -1.6,
            "could not enter the tunnel {at:?}"
        );
        west.push_input(client, seq, seq, &charge.to_payload());
        tick(&mut west, &clock);
        seq += 1;
    }
    let read = |room: &ZoneHost<MobPit>| {
        let view = Project::<PitView>::view(room.zone()).unwrap();
        Excavation::unpack(&view.earth).unwrap()
    };
    let west_bed = read(&west);
    let expected = west_bed.passage((1, 0)).expect("shared cut");
    assert!(west_bed.vertex_depth(20., 0.) >= 0.6);
    let notice = west
        .take_zone_messages()
        .into_iter()
        .find(|p| {
            p.to == destination
                && matches!(
                    PitMessage::decode_event(p.type_id, &p.payload),
                    Ok(Some(PitMessage::Passage(_)))
                )
        })
        .expect("live neighbour notification");
    let mut live = host(destination, &clock);
    live.deliver_zone(notice.clone()).unwrap();
    assert_eq!(read(&live).passage((-1, 0)).as_ref(), Some(&expected));

    for seq in seq..seq + 110 {
        west.push_input(client, seq, seq, &east);
        tick(&mut west, &clock);
        if issued.lock().unwrap().is_some() {
            break;
        }
    }
    let request = issued
        .lock()
        .unwrap()
        .take()
        .expect("walk through the crater");
    let mut cold = host(destination, &clock);
    assert!(read(&cold).is_empty());
    let transfer = Transfer {
        claims: TicketClaims::new("digger", destination, u64::MAX, "t2", Role::Player),
        source_zone: source.into(),
        issuer: "test".into(),
        generation: 0,
        carried: request.carried,
        departed_at_ms: request.departed_at_ms,
    };
    let joined = cold.join_transfer(&transfer, 0, "").unwrap();
    let Viewer::Player(arrived) = joined.viewer else {
        panic!("player")
    };
    let (state, _) = cold.zone().player_state(arrived).unwrap();
    assert!(
        state.x < -18. && state.z < -0.1,
        "must not respawn or rise: {state:?}"
    );
    assert_eq!(read(&cold), read(&live));
    cold.deliver_zone(notice).unwrap();
    assert_eq!(read(&cold), read(&live));
    let saved = cold.hibernate_state().unwrap();
    let mut restored = host(destination, &clock);
    restored.restore(&saved, "");
    assert_eq!(read(&restored), read(&live));
    if tunnel {
        assert!(
            read(&cold).has_gallery() && state.z < -2.,
            "emerged at {state:?}"
        );
        cold.push_input(joined.client, 1, 1, &charge.to_payload());
        tick(&mut cold, &clock);
        for seq in 2..88 {
            cold.push_input(joined.client, seq, seq, &east);
            tick(&mut cold, &clock);
            if cold.zone().player_position(arrived).unwrap().0 > -14.8 {
                break;
            }
        }
        let (now, _) = cold.zone().player_state(arrived).unwrap();
        assert!(
            now.x > -15. && now.z < -2.,
            "could not extend into the next room {now:?}"
        );
        let newer = read(&cold);
        assert_ne!(newer, read(&live));
        // The extension also changes the mouth back in the first room.
        let update = cold
            .take_zone_messages()
            .into_iter()
            .find(|msg| {
                msg.to == source
                    && matches!(
                        PitMessage::decode_event(msg.type_id, &msg.payload),
                        Ok(Some(PitMessage::Passage(_)))
                    )
            })
            .expect("return passage");
        west.deliver_zone(update).unwrap();
        assert_eq!(read(&west).passage((1, 0)), newer.passage((-1, 0)));
    }
}

#[test]
fn tickets_from_previous_workers_still_carry_motion() {
    #[derive(distributed_game::GameRecord)]
    struct PreviousDoorway {
        state: game_sim::mobpit::PitState,
        credits: distributed_game::InputCreditState,
    }

    let state = game_sim::mobpit::PitState {
        x: -19.4,
        y: 1.7,
        vx: 5.0,
        ..Default::default()
    };
    let credits = distributed_game::InputCredits::new(4).snapshot(distributed_game::PlayerId(1));
    for carried in [
        distributed_game::codec::to_bytes(&state),
        distributed_game::codec::to_bytes(&PreviousDoorway { state, credits }),
    ] {
        let clock = ManualClock::new();
        let mut room = host("pit.1.0", &clock);
        let transfer = Transfer {
            claims: TicketClaims::new("ana", "pit.1.0", u64::MAX, "t2", Role::Player),
            source_zone: "pit.0.0".into(),
            issuer: "test".into(),
            generation: 0,
            carried,
            departed_at_ms: 0,
        };
        let joined = room.join_transfer(&transfer, 0, "").expect("legacy ticket");
        let Viewer::Player(player) = joined.viewer else {
            panic!("player")
        };
        let (at, hp) = room.zone().player_state(player).unwrap();
        assert_eq!(at, game_sim::mobpit::canonicalize(state));
        assert_eq!(hp, mobpit_rooms::PLAYER_HP, "legacy tickets had no HP");
    }
}

#[test]
fn a_delayed_skiff_arrives_with_the_receiving_rooms_current_before_any_input() {
    use game_sim::mobpit::{living, PitRoomContext, PitState};

    let clock = ManualClock::new().with_unix_origin_ms(27_500);
    let mut room = host("pit.6.9", &clock);
    let ctx = PitRoomContext {
        seed: DEFAULT_SEED,
        x: 6,
        y: 9,
    };
    let carried = PitState {
        y: -19.35,
        z: -0.72,
        vy: 4.5,
        travel: living::BOAT,
        // A pre-admission sample of the same channel, several seconds old.
        ambient: living::WaterContact::at(
            &ctx,
            living::water_field(&ctx, 23.),
            23.,
            [0., -19.35],
            false,
        )
        .encode(),
        ..Default::default()
    };
    let transfer = Transfer {
        claims: TicketClaims::new("mariner", "pit.6.9", u64::MAX, "skiff", Role::Player),
        source_zone: "pit.6.8".into(),
        issuer: "test".into(),
        generation: 0,
        carried: distributed_game::codec::to_bytes(&carried),
        departed_at_ms: 23_000,
    };
    let joined = room
        .join_transfer(&transfer, 0, "")
        .expect("arrive by skiff");
    let Viewer::Player(id) = joined.viewer else {
        panic!("player")
    };
    let (at, _) = room.zone().player_state(id).unwrap();
    let current = living::WaterContact::at(
        &ctx,
        living::water_field(&ctx, 27.5),
        27.5,
        [at.x, at.y],
        false,
    )
    .encode();
    assert_ne!(current, carried.ambient, "fixture has changing current");
    assert_eq!(
        at,
        game_sim::mobpit::canonicalize(PitState {
            ambient: current,
            ..carried
        })
    );
}

#[test]
fn a_companion_keeps_its_side_when_the_owner_crosses_a_room_boundary() {
    use game_sim::mobpit::{
        companion::{GroundPose, CAT, DOG, GOAT},
        ROOM_SIZE,
    };

    for (source, target, kind, dir, initial) in [
        ("pit.0.0", "pit.1.0", DOG, [1., 0.], -1.),
        ("pit.0.0", "pit.1.0", CAT, [1., 0.], 1.),
        ("pit.-1.-2", "pit.0.-2", GOAT, [1., 0.], -1.),
        ("pit.6.8", "pit.6.9", CAT, [0., 1.], -1.),
        ("pit.1.0", "pit.0.0", GOAT, [-1., 0.], 1.),
        ("pit.0.0", "pit.0.-1", DOG, [0., -1.], 1.),
    ] {
        let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
        let issued = Issued::default();
        let mut room = host_issuing(source, &clock, issued.clone());
        let (client, player) = join(&mut room, "ana");
        for (id, ..) in room.zone().mob_positions() {
            room.zone_mut().place_mob(id, -15., -15.);
        }
        room.zone_mut()
            .place_player(player, dir[0] * 17.7, dir[1] * 17.7);
        // Call the animal while facing either way. Turning to leave
        // keeps it on the nearer side.
        let mut seq = 0;
        walk(
            &mut room,
            &clock,
            client,
            &mut seq,
            dir.map(|a| initial * a),
            1,
        );
        let call = u16::from(kind) + 1;
        for shot in std::iter::once(call).chain((kind == DOG).then_some(3)) {
            seq += 1;
            let order = PitInput {
                buttons: PitInput::BED_TWO | PitInput::NO_COMP | PitInput::DIVE,
                shot,
                ..Default::default()
            };
            room.push_input(
                client,
                seq,
                seq,
                &distributed_game::GameInput::to_payload(&order),
            );
            tick(&mut room, &clock);
        }
        let (mut previous, request) = loop {
            let view = room.zone().player_view(player).unwrap();
            walk(&mut room, &clock, client, &mut seq, dir, 1);
            if let Some(request) = issued.lock().unwrap().take() {
                break (view, request);
            }
            assert!(seq < 100, "no doorway crossing in {source}");
        };
        assert_eq!(request.target_zone, target);
        let mut next = host(target, &clock);
        let transfer = Transfer {
            claims: TicketClaims::new("ana", target, u64::MAX, "t2", Role::Player),
            source_zone: source.into(),
            issuer: "test".into(),
            generation: 0,
            carried: request.carried,
            departed_at_ms: request.departed_at_ms,
        };
        let joined = next.join_transfer(&transfer, 0, "").expect("transfer join");
        let Viewer::Player(arrived) = joined.viewer else {
            panic!("player")
        };
        previous.x -= dir[0] * ROOM_SIZE;
        previous.y -= dir[1] * ROOM_SIZE;
        let mut seq = 0;
        // Include the view on arrival, before the receiving room's
        // first tick. Each step should cover one tick at the reported
        // pace, within the resolution of the two packed positions.
        for _ in 0..3 {
            let view = next.zone().player_view(arrived).unwrap();
            let from = GroundPose::unpack(previous.pet_status, previous.pet_offset);
            let pose = GroundPose::unpack(view.pet_status, view.pet_offset);
            let dx = view.x + pose.offset[0] - (previous.x + from.offset[0]);
            let dy = view.y + pose.offset[1] - (previous.y + from.offset[1]);
            let dz = view.z + pose.offset[2] - (previous.z + from.offset[2]);
            let (sin, cos) = pose.yaw.sin_cos();
            let side = dir[0] * pose.offset[1] - dir[1] * pose.offset[0];
            assert_eq!(view.pet, kind);
            assert_eq!(pose.guard > 0, kind == DOG);
            assert_eq!(pose.swimming, source == "pit.6.8");
            assert!(side * initial < -0.8, "{source} {pose:?}");
            assert!(dz.abs() < 0.12);
            let error = (dx - cos * pose.speed / 30.).hypot(dy - sin * pose.speed / 30.);
            assert!(pose.speed > 2. && error < 0.03, "{source} {error} {pose:?}");
            previous = view;
            walk(&mut next, &clock, joined.client, &mut seq, dir, 1);
        }
    }
}

#[test]
fn a_doorway_roundtrip_preserves_combat_state_on_wet_and_dry_ground() {
    use distributed_game::ZoneInbound;
    use mobpit_rooms::PitMessage;

    // Begin one input frame from the eastward handoff line. Both cases use
    // an actual authority-issued payload and a real receiving ZoneHost.
    for (source, target, submerged) in [
        ("pit.0.0", "pit.1.0", false),
        ("pit.-1.-2", "pit.0.-2", true),
    ] {
        let clock = ManualClock::new();
        let outbound = Issued::default();
        let mut room = host_issuing(source, &clock, outbound.clone());
        let (client, player) = join(&mut room, "ana");
        let look = game_sim::vesper::starter("Lyra");
        let gear = game_sim::vesper::BASE.set(game_sim::vesper::EVERYDAY, 1);
        room.deliver(ZoneInbound::Message(PitMessage::Loaded {
            principal: "ana".into(),
            xp: 400,
            level: 4,
            kills: 10,
            revision: 3,
            look,
            gear,
            physique: 0xf0f87878,
            companion: 0,
            companion_stamp: 0,
            companion_ready_ms: 0,
            bonds: Default::default(),
            wear_version: 1,
            marked_ms: 1,
            marks: 0x0321,
            // The saved T-shirt has a right tear, the jeans a left one.
            cloth: 0x0100_0020,
            armor: 0,
            loot: 0,
            pieces: Default::default(),
        }));
        // Keep the room's mobs out of this movement/combat-clock scenario.
        for (id, ..) in room.zone().mob_positions() {
            room.zone_mut().place_mob(id, -15.0, -15.0);
        }
        room.zone_mut().set_player_hp(player, 42);
        for _ in 0..13 {
            tick(&mut room, &clock);
        }
        assert_eq!(room.zone().player_state(player).unwrap().1, 42);
        room.zone_mut().place_player(player, 20.49, 0.0);
        let departure = room.zone().player_state(player).unwrap().0;
        let waterline = game_sim::mobpit::pit_world().water_level;
        assert_eq!(departure.z < waterline, submerged, "{source} doorway");
        let yaw = 1.25;
        let strike = PitInput {
            mx: 127,
            buttons: PitInput::ATTACK | PitInput::FIRE | PitInput::AIM,
            yaw,
            pitch: 1.4,
            shot: 1,
            ..PitInput::default()
        };
        room.push_input(
            client,
            1,
            room.tick() as u32,
            &distributed_game::GameInput::to_payload(&strike),
        );
        let out = tick(&mut room, &clock);
        assert!(events(&out)
            .iter()
            .any(|e| matches!(e, PitEvent::Shot { shot: 1, .. })));
        assert!(room.zone().player_state(player).is_none(), "left {source}");
        let request = outbound.lock().unwrap().take().expect("eastward handoff");
        assert_eq!(request.target_zone, target);

        // Time in transit is allowed for input replay. It does not replace
        // the player's combat state with a newly spawned one.
        clock.advance(Duration::from_millis(400));
        let returning = Issued::default();
        let mut next = host_issuing(target, &clock, returning.clone());
        for (id, ..) in next.zone().mob_positions() {
            next.zone_mut().place_mob(id, 15.0, 15.0);
        }
        let transfer = Transfer {
            claims: TicketClaims::new("ana", target, u64::MAX, "t2", Role::Player),
            source_zone: source.into(),
            issuer: "test".into(),
            generation: 0,
            carried: request.carried,
            departed_at_ms: request.departed_at_ms,
        };
        let joined = next.join_transfer(&transfer, 0, "").expect("transfer join");
        let Viewer::Player(arrived) = joined.viewer else {
            panic!("player")
        };
        let view = next.zone().player_view(arrived).unwrap();
        assert_eq!(view.hp, 42, "damage survives departure");
        assert_eq!(
            (view.look, view.gear, view.physique),
            (look, gear, 0xf0f87878)
        );
        assert_eq!(view.wear & 0x33, 0x12);
        assert_ne!(view.travel & game_sim::mobpit::living::LIFT, 0);
        assert_eq!(view.level, 4);
        assert!(
            (view.face - yaw).abs() < 0.001,
            "facing survives departure: {view:?}"
        );
        assert_eq!((view.swing, view.shot(), view.combo()), (6, 6, 1));
        assert!(view.x < -19.0 && (view.z < waterline) == submerged && view.air == 0);

        // Attack and fire immediately while reversing back to the original
        // room. Neither cooldown may restart, and the next regen tick is
        // the fifteenth since entering the original room.
        let reverse = PitInput {
            mx: -127,
            shot: 2,
            ..strike
        };
        next.push_input(
            joined.client,
            1,
            next.tick() as u32,
            &distributed_game::GameInput::to_payload(&reverse),
        );
        let out = tick(&mut next, &clock);
        assert!(!events(&out)
            .iter()
            .any(|e| matches!(e, PitEvent::Shot { shot: 2, .. })));
        let view = next.zone().player_view(arrived).unwrap();
        assert_eq!(
            (view.swing, view.shot(), view.combo()),
            (5, 5, 1),
            "animations count down, not restart"
        );
        assert_eq!(view.hp, 43, "regen phase survived the handoff");

        for seq in 2..=14 {
            let input = PitInput {
                mx: -127,
                buttons: PitInput::AIM,
                yaw,
                ..Default::default()
            };
            next.push_input(
                joined.client,
                seq,
                next.tick() as u32,
                &distributed_game::GameInput::to_payload(&input),
            );
            tick(&mut next, &clock);
            if returning.lock().unwrap().is_some() {
                break;
            }
        }
        let request = returning
            .lock()
            .unwrap()
            .take()
            .expect("walked back across the doorway");
        assert_eq!(request.target_zone, source);
        assert!(next.zone().player_state(arrived).is_none());
        let transfer = Transfer {
            claims: TicketClaims::new("ana", source, u64::MAX, "t3", Role::Player),
            source_zone: target.into(),
            issuer: "test".into(),
            generation: 0,
            carried: request.carried,
            departed_at_ms: request.departed_at_ms,
        };
        let joined = room
            .join_transfer(&transfer, 0, "")
            .expect("roundtrip join");
        let Viewer::Player(returned) = joined.viewer else {
            panic!("player")
        };
        let view = room.zone().player_view(returned).unwrap();
        assert_eq!(
            view.hp, 43,
            "returning does not heal to full or restore stale HP"
        );
        assert_eq!(view.level, 4);
        assert!((view.face - yaw).abs() < 0.001);
        assert_eq!(
            (view.look, view.gear, view.physique),
            (look, gear, 0xf0f87878)
        );
        assert_eq!(view.wear & 0x33, 0x12);
        assert_ne!(view.travel & game_sim::mobpit::living::LIFT, 0);
        assert!(view.x > 19.0 && (view.z < waterline) == submerged && view.air == 0);
    }
}

#[test]
fn kills_emit_facts_and_hibernation_keeps_the_mobs() {
    let clock = ManualClock::new();
    let mut room = host("pit.2.1", &clock);
    let (client, player) = join(&mut room, "bo");
    let mobs = room.zone().stats().mobs_alive;
    // Chase and swing until something dies.
    let mut seq = 0;
    while room.zone().stats().kills == 0 && seq < 3000 {
        seq += 1;
        let me = room.zone().player_position(player).unwrap_or((0.0, 0.0));
        let nearest = room
            .zone()
            .mob_positions()
            .into_iter()
            .filter(|m| m.3)
            .min_by(|a, b| {
                let d = |m: &(u32, f32, f32, bool)| (m.1 - me.0).powi(2) + (m.2 - me.1).powi(2);
                d(a).total_cmp(&d(b))
            })
            .map(|m| (m.1, m.2))
            .unwrap_or((0.0, 0.0));
        let (dx, dy) = (nearest.0 - me.0, nearest.1 - me.1);
        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
        room.push_input(client, seq, seq, &encode_bot_input([dx / len, dy / len]));
        tick(&mut room, &clock);
    }
    let stats = room.zone().stats();
    assert!(stats.kills >= 1, "a mob died");
    assert!(stats.pending >= 1, "its fact is in flight");
    assert_eq!(stats.mobs_alive, mobs - stats.kills as usize);

    // Sleep, wake: the dead stay dead, the count survives.
    let snapshot = room.hibernate_state().expect("snapshot");
    let mut woke = host("pit.2.1", &clock);
    woke.restore(&snapshot, "");
    let restored = woke.zone().stats();
    assert!(restored.restored);
    assert_eq!(restored.kills, stats.kills);
    assert_eq!(restored.mobs_alive, stats.mobs_alive);
    join(&mut woke, "bo");
    let out = tick(&mut woke, &clock);
    assert!(matches!(
        hellos(&out).first(),
        Some(PitEvent::Hello { restored: true, room_kills, .. }) if *room_kills == stats.kills
    ));
}

/// Walk `player` (client `client`) with `dir` for `frames` ticks.
fn walk(
    room: &mut ZoneHost<MobPit>,
    clock: &ManualClock,
    client: ClientId,
    seq: &mut u32,
    dir: [f32; 2],
    frames: u32,
) {
    for _ in 0..frames {
        *seq += 1;
        let input = PitInput {
            mx: (dir[0] * 127.0) as i8,
            my: (dir[1] * 127.0) as i8,
            buttons: 0,
            ..PitInput::default()
        };
        room.push_input(
            client,
            *seq,
            *seq,
            &distributed_game::GameInput::to_payload(&input),
        );
        tick(room, clock);
    }
}

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt() < 0.05
}

#[test]
fn a_reload_takes_over_the_same_body() {
    // A page reload: a fresh ticket while the old connection still holds
    // the slot (or is inside its reconnect grace).
    let clock = ManualClock::new();
    let mut room = host("pit.0.0", &clock);
    let (client, player) = join(&mut room, "ana");
    tick(&mut room, &clock);
    let mut seq = 0;
    walk(&mut room, &clock, client, &mut seq, [1.0, 0.0], 20);
    let before = room.zone().player_position(player).expect("in the room");
    room.disconnect(client, false);
    tick(&mut room, &clock);
    let (_, again) = join(&mut room, "ana");
    assert_eq!(again, player, "same slot");
    let out = tick(&mut room, &clock);
    let after = room
        .zone()
        .player_position(player)
        .expect("still in the room");
    assert!(near(before, after), "same body: {before:?} → {after:?}");
    assert!(
        matches!(hellos(&out).first(), Some(PitEvent::Hello { entity, .. }) if *entity == 1000 + player.0),
        "the new client session is greeted with its own entity"
    );
    assert_eq!(room.zone().stats().players, 1);
}

// Draw, fire and repeat that serial for several ticks as if the input
// were retransmitted. There should be exactly one launch.
fn single_shot(
    room: &mut ZoneHost<MobPit>,
    clock: &ManualClock,
    client: ClientId,
    slot: u8,
    serial: u16,
    yaw: f32,
) -> PitEvent {
    let mut launch = None;
    for seq in 1..=35 {
        let trigger = if seq >= 30 { PitInput::FIRE } else { 0 };
        let input = PitInput {
            buttons: PitInput::AIM | (u16::from(slot) * PitInput::SEED_ONE) | trigger,
            shot: (3 << 12) | if trigger != 0 { serial } else { 0 },
            yaw,
            ..Default::default()
        };
        room.push_input(
            client,
            seq,
            room.tick() as u32,
            &distributed_game::GameInput::to_payload(&input),
        );
        for event in events(&tick(room, clock)) {
            if let PitEvent::Gunfire { shot, step: 0, .. } = event {
                assert_eq!(shot, serial);
                assert!(launch.replace(event).is_none(), "duplicate launch");
            }
        }
    }
    launch.expect("the room accepted the shot")
}

#[test]
fn a_fresh_ticket_for_the_same_body_can_fire_with_the_new_pages_shot_numbers() {
    let clock = ManualClock::new();
    let mut room = host("pit.-29325.-49066", &clock);
    let mut slot = None;
    for shot in [42, 1] {
        let (client, player) = join(&mut room, "ana");
        assert_eq!(*slot.get_or_insert(player), player);
        tick(&mut room, &clock);
        single_shot(&mut room, &clock, client, 4, shot, 0.);
        room.disconnect(client, false);
        tick(&mut room, &clock);
    }
}

#[test]
fn the_lance_banks_from_the_yard_plate_but_stops_at_a_steel_container() {
    use game_sim::mobpit::arms::loadouts::LASER;
    for (x, y, yaw, mirror) in [
        (-3., 12.5, 1.765_f32.atan2(3.), true),
        (-15., 0., 0., false),
    ] {
        let clock = ManualClock::new();
        let mut room = host("pit.-29324.-49066", &clock);
        let (client, player) = join(&mut room, "ana");
        tick(&mut room, &clock);
        room.zone_mut().place_player(player, x, y);
        let PitEvent::Gunfire { hits, .. } = single_shot(&mut room, &clock, client, LASER, 1, yaw)
        else {
            unreachable!();
        };
        assert_eq!(hits[0].material, 1, "expected metal: {hits:?}");
        if mirror {
            assert_eq!(hits[0].kind, 3, "the plate should reflect: {hits:?}");
            assert!(hits[0].x.abs() < 0.02);
            assert!(hits[1].x > hits[0].x && hits[1].y < hits[0].y, "{hits:?}");
        } else {
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].kind, 1);
        }
    }
}

#[test]
fn a_content_reload_repeats_the_player_greeting_on_token_resume() {
    let clock = ManualClock::new();
    let mut room = host("pit.0.0", &clock);
    let (_, player) = join(&mut room, "bo");
    room.set_content_version("frostfall");
    room.reload_player(player);
    // A gate can close the socket after Welcome but before the client
    // receives the Hello event that identifies its avatar.
    let token = messages(&room.drain_outbound())
        .into_iter()
        .find_map(|message| match message {
            ServerMessage::Welcome(welcome) => Some(welcome.reconnect_token),
            _ => None,
        })
        .expect("reconnect token");

    let resumed = room.reconnect_with_version(&token, 0, "frostfall").unwrap();
    assert_eq!(resumed.viewer, Viewer::Player(player));
    let out = tick(&mut room, &clock);
    assert!(matches!(
        hellos(&out).as_slice(),
        [PitEvent::Hello { entity, .. }] if *entity == 1000 + player.0
    ));
}

#[test]
fn a_player_who_left_comes_back_where_it_stood() {
    let clock = ManualClock::new();
    let mut room = host("pit.0.0", &clock);
    let (client, player) = join(&mut room, "ana");
    tick(&mut room, &clock);
    let mut seq = 0;
    walk(&mut room, &clock, client, &mut seq, [0.0, 1.0], 25);
    let before = room.zone().player_position(player).expect("in the room");
    // Gone for good (closed the tab): the slot ends.
    room.disconnect(client, true);
    tick(&mut room, &clock);
    assert!(room.zone().player_position(player).is_none(), "slot gone");
    let (_, back) = join(&mut room, "ana");
    tick(&mut room, &clock);
    let at = room.zone().player_position(back).expect("back");
    assert!(near(before, at), "where it stood: {before:?} → {at:?}");
    // Someone else still starts at a spawn point.
    let (_, other) = join(&mut room, "bo");
    tick(&mut room, &clock);
    let theirs = room.zone().player_position(other).expect("bo");
    assert!(!near(before, theirs));
}

#[test]
fn positions_survive_hibernation_and_a_crash_snapshot() {
    let clock = ManualClock::new();
    let mut room = host("pit.1.0", &clock);
    let (ana, ana_player) = join(&mut room, "ana");
    let (bo, bo_player) = join(&mut room, "bo");
    tick(&mut room, &clock);
    let mut seq = 0;
    walk(&mut room, &clock, ana, &mut seq, [-1.0, 0.5], 20);
    let mut seq_bo = 0;
    walk(&mut room, &clock, bo, &mut seq_bo, [0.3, -1.0], 20);
    let ana_at = room.zone().player_position(ana_player).expect("ana");
    let bo_at = room.zone().player_position(bo_player).expect("bo");
    // Ana left before the room slept; Bo was still connected when the
    // last periodic snapshot was written (the node then crashed).
    room.disconnect(ana, true);
    tick(&mut room, &clock);
    let snapshot = room.hibernate_state().expect("snapshot");
    let mut woke = host("pit.1.0", &clock);
    woke.restore(&snapshot, "");
    let (_, ana_back) = join(&mut woke, "ana");
    let (_, bo_back) = join(&mut woke, "bo");
    tick(&mut woke, &clock);
    let ana_now = woke.zone().player_position(ana_back).expect("ana back");
    let bo_now = woke.zone().player_position(bo_back).expect("bo back");
    assert!(near(ana_at, ana_now), "ana: {ana_at:?} → {ana_now:?}");
    assert!(near(bo_at, bo_now), "bo: {bo_at:?} → {bo_now:?}");
    // A snapshot written before parking existed still restores.
    let mut old = host("pit.1.0", &clock);
    old.restore(br#"{"kills":3,"mobs":[]}"#, "");
    assert_eq!(old.zone().stats().kills, 3);
}

/// Every event of `out` (decoded).
fn events(out: &[Outbound]) -> Vec<PitEvent> {
    messages(out)
        .into_iter()
        .filter_map(|m| match m {
            ServerMessage::Event {
                type_id, payload, ..
            } => PitEvent::decode_event(type_id, &payload).ok().flatten(),
            _ => None,
        })
        .collect()
}

/// The first picture of a room can take longer than thin ice bears somebody who stands still.
#[test]
fn thin_ice_waits_for_who_comes_in_and_cracks_below_who_lingers() {
    let clock = ManualClock::new();
    let mut room = host("pit.-9.-16", &clock);
    let (client, player) = join(&mut room, "ana");
    room.zone_mut().place_player(player, 4.5, 4.5);
    let mut seq = 0;
    let mut cracks = |room: &mut ZoneHost<MobPit>, my: i8, ticks: u32| {
        let input = distributed_game::GameInput::to_payload(&PitInput {
            my,
            buttons: PitInput::EXPLORE,
            ..PitInput::default()
        });
        (0..ticks).any(|_| {
            seq += 1;
            room.push_input(client, seq, seq, &input);
            events(&tick(room, &clock))
                .iter()
                .any(|e| matches!(e, PitEvent::Activity { message } if message == "Ice fractured"))
        })
    };
    assert!(!cracks(&mut room, 0, 20 * 30), "it is still loading");
    assert!(!cracks(&mut room, -127, 12), "a few steps");
    assert!(cracks(&mut room, 0, 10 * 30), "it lingers");
}

#[test]
fn a_boss_falls_to_a_party_its_hood_hears_and_it_stays_down() {
    use distributed_game::ZoneInbound;
    use game_sim::mobpit::{boss_room, room_zone, BOSS_TIER};
    use mobpit_rooms::{PitMessage, WorldTiers};

    let clock = ManualClock::new();
    let zone = room_zone(boss_room(DEFAULT_SEED, (0, 0)));
    let (facts, _script) = FactQueue::scripted(256);
    let mut room = ZoneHost::<MobPit>::new(
        &zone,
        HostConfig::default(),
        Arc::new(clock.clone()),
        RoomConfig::for_zone(&zone, DEFAULT_SEED).expect("room"),
    )
    .with_facts(facts.with_journal());
    let party: Vec<_> = ["ana", "bob", "cy", "di"]
        .iter()
        .map(|who| join(&mut room, who))
        .collect();
    let boss = |room: &ZoneHost<MobPit>| *room.zone().mob_positions().last().expect("mobs");
    let mut emitted = Vec::new();
    let mut seen = Vec::new();
    for seq in 1..3000u32 {
        let (_, bx, by, alive) = boss(&room);
        if !alive {
            break;
        }
        for (client, player) in &party {
            let Some(me) = room.zone().player_position(*player) else {
                continue;
            };
            let (dx, dy) = (bx - me.0, by - me.1);
            let d = (dx * dx + dy * dy).sqrt().max(1e-3);
            let near = d < 2.6;
            let k = if near { 40.0 } else { 127.0 } / d;
            let input = PitInput {
                mx: (dx * k).round().clamp(-127.0, 127.0) as i8,
                my: (dy * k).round().clamp(-127.0, 127.0) as i8,
                buttons: if near { PitInput::ATTACK } else { 0 },
                ..PitInput::default()
            };
            room.push_input(
                *client,
                seq,
                seq,
                &distributed_game::GameInput::to_payload(&input),
            );
        }
        let out = tick(&mut room, &clock);
        seen.extend(events(&out));
        emitted.extend(room.take_emitted_facts());
    }
    assert!(!boss(&room).3, "the party felled the boss");
    for _ in 0..3 {
        seen.extend(events(&tick(&mut room, &clock)));
        emitted.extend(room.take_emitted_facts());
    }
    let reports: Vec<_> = emitted
        .iter()
        .filter(|f| f.command() == mobpit_tiers::BOSS_DEFEATED)
        .collect();
    assert_eq!(reports.len(), 1, "one report of the fall");
    assert_eq!(reports[0].input()["hood"], "0.0");
    assert_eq!(reports[0].input()["room"], zone.as_str());
    let kills: Vec<_> = emitted
        .iter()
        .filter(|f| f.command() == mobpit_crawler::RECORD_KILL && f.input()["tier"] == BOSS_TIER)
        .collect();
    assert_eq!(
        kills.len(),
        1,
        "the slayer is credited (XP decided by the cell)"
    );
    assert!(seen
        .iter()
        .any(|e| matches!(e, PitEvent::BossDown { hood_tier: 1, .. })));
    // The hood has not heard yet (tier 0): the room keeps what it knows.
    room.deliver(ZoneInbound::Message(PitMessage::World(
        WorldTiers::default(),
    )));
    let out = tick(&mut room, &clock);
    assert!(!events(&out)
        .iter()
        .any(|e| matches!(e, PitEvent::World(w) if w.hood_tier == 0 || !w.boss_down)));
    // Long past its local respawn: still down while the hood says so.
    for _ in 0..(30 * 95) {
        tick(&mut room, &clock);
    }
    let down = WorldTiers {
        hood_tier: 1,
        boss_down: true,
        ..WorldTiers::default()
    };
    room.deliver(ZoneInbound::Message(PitMessage::World(down.clone())));
    tick(&mut room, &clock);
    tick(&mut room, &clock);
    assert!(!boss(&room).3, "down while its hood says so");
    // The hood brings it back.
    room.deliver(ZoneInbound::Message(PitMessage::World(WorldTiers {
        boss_down: false,
        ..down
    })));
    tick(&mut room, &clock);
    tick(&mut room, &clock);
    assert!(boss(&room).3, "back when its hood says so");
}

/// Walk `player` toward the nearest living mob until one winds up a slam
/// next to it; then, with `jump`, take off so the slam lands mid-air.
/// Returns the player's HP before and after the slam.
fn face_a_slam(jump: bool) -> (i32, i32) {
    let clock = ManualClock::new();
    let mut room = host("pit.0.0", &clock);
    let (client, player) = join(&mut room, "ana");
    let mut seq = 0u32;
    let mut send = |room: &mut ZoneHost<MobPit>, input: PitInput| {
        seq += 1;
        room.push_input(
            client,
            seq,
            seq,
            &distributed_game::GameInput::to_payload(&input),
        );
    };
    for _ in 0..900 {
        let (me, hp) = room.zone().player_state(player).expect("in the room");
        if let Some(&(_, _, _, left)) = room.zone().mob_windups().first() {
            if left <= 12 {
                let before = hp;
                send(
                    &mut room,
                    PitInput {
                        buttons: if jump { PitInput::JUMP } else { 0 },
                        ..PitInput::default()
                    },
                );
                // One command frame per tick, as clients send them (the
                // step, gravity included, runs per input).
                for _ in 0..20 {
                    tick(&mut room, &clock);
                    send(&mut room, PitInput::default());
                }
                let (_, after) = room.zone().player_state(player).expect("in the room");
                return (before, after);
            }
            send(&mut room, PitInput::default());
        } else {
            let target = room
                .zone()
                .mob_positions()
                .into_iter()
                .filter(|m| m.3)
                .min_by(|a, b| {
                    let d = |m: &(u32, f32, f32, bool)| (m.1 - me.x).powi(2) + (m.2 - me.y).powi(2);
                    d(a).total_cmp(&d(b))
                })
                .expect("a mob");
            let (dx, dy) = (target.1 - me.x, target.2 - me.y);
            let d = (dx * dx + dy * dy).sqrt().max(1e-3);
            let k = if d < 1.6 { 0.0 } else { 127.0 / d };
            send(
                &mut room,
                PitInput {
                    mx: (dx * k) as i8,
                    my: (dy * k) as i8,
                    buttons: 0,
                    ..PitInput::default()
                },
            );
        }
        tick(&mut room, &clock);
    }
    panic!("no slam");
}

#[test]
fn a_jump_clears_a_mobs_slam() {
    let (before, after) = face_a_slam(false);
    assert!(
        after < before,
        "standing in the ring hurts: {before} → {after}"
    );
    let (before, after) = face_a_slam(true);
    assert!(
        after >= before,
        "jumping over it does not: {before} → {after}"
    );
}

#[test]
fn a_laser_hits_the_mob_it_was_aimed_at_and_bounces_off_obstacles() {
    let clock = ManualClock::new();
    // A crystal stands in its middle, where nobody ever builds.
    let at = (-1, -4);
    let mut room = host(&format!("pit.{}.{}", at.0, at.1), &clock);
    let radius = 1.5;
    // What a level shot meets of the room itself, as the page works it out.
    let walls = |x: f32, y: f32, z: f32, yaw: f32| {
        game_sim::mobpit::laser_path(&game_sim::mobpit::LaserShot {
            seed: DEFAULT_SEED,
            room_x: at.0,
            room_y: at.1,
            x,
            y,
            z: z + mobpit_rooms::HIP_HEIGHT,
            dx: yaw.cos(),
            dy: yaw.sin(),
            dz: 0.0,
        })
    };
    let (client, player) = join(&mut room, "ana");
    for _ in 0..3 {
        tick(&mut room, &clock);
    }
    let me = room.zone().player_state(player).expect("in").0;
    // The nearest living mob with nothing in between.
    let (id, mx, my, _) = room
        .zone()
        .mob_positions()
        .into_iter()
        .filter(|m| {
            let wall = walls(me.x, me.y, me.z, (m.2 - me.y).atan2(m.1 - me.x));
            let far = |x: f32, y: f32| (x - me.x).hypot(y - me.y);
            m.3 && wall.first().is_none_or(|w| far(w.x, w.y) > far(m.1, m.2))
        })
        .min_by(|a, b| {
            let d = |m: &(u32, f32, f32, bool)| (m.1 - me.x).powi(2) + (m.2 - me.y).powi(2);
            d(a).total_cmp(&d(b))
        })
        .expect("a mob");
    let yaw = (my - me.y).atan2(mx - me.x);
    let d = ((mx - me.x).powi(2) + (my - me.y).powi(2)).sqrt();
    // Aim at the mob's middle from the eye.
    let pitch = ((0.45 - mobpit_rooms::EYE_HEIGHT) / d).atan();
    let shot = |n: u16, flags: u16| PitInput {
        buttons: PitInput::FIRE | flags,
        yaw,
        pitch,
        shot: n,
        delay_ms: 100,
        ..PitInput::default()
    };
    let mut verdicts = Vec::new();
    for (seq, flags) in [(1u32, 0u16), (2, PitInput::NO_COMP)] {
        room.push_input(
            client,
            seq,
            room.tick() as u32,
            &distributed_game::GameInput::to_payload(&shot(seq as u16, flags)),
        );
        for _ in 0..14 {
            let out = tick(&mut room, &clock);
            verdicts.extend(events(&out).into_iter().filter_map(|e| match e {
                PitEvent::Shot {
                    shot,
                    hit,
                    compensated,
                    age_ms,
                    ..
                } => Some((shot, hit, compensated, age_ms)),
                _ => None,
            }));
        }
    }
    assert_eq!(verdicts.len(), 2, "{verdicts:?}");
    assert_eq!(verdicts[0].1, Some(id), "compensated: hit {verdicts:?}");
    assert!(
        verdicts[0].2 && verdicts[0].3 > 50.0,
        "rewound ~100 ms: {verdicts:?}"
    );
    assert!(
        !verdicts[1].2 && verdicts[1].3 == 0.0,
        "uncompensated: no rewind"
    );
    // Straight into the crystal: it bounces straight back off its surface, the
    // normal facing the shooter.
    let fire = |room: &mut ZoneHost<MobPit>, seq: u32, n: u16, yaw: f32| {
        room.push_input(
            client,
            seq,
            room.tick() as u32,
            &distributed_game::GameInput::to_payload(&PitInput {
                buttons: PitInput::FIRE | PitInput::NO_COMP,
                yaw,
                pitch: 0.0,
                shot: n,
                ..PitInput::default()
            }),
        );
        let mut verdict = None;
        for _ in 0..14 {
            let out = tick(room, &clock);
            for e in events(&out) {
                if let PitEvent::Shot {
                    shot, hit, path, ..
                } = e
                {
                    if shot == n {
                        verdict = Some((hit, path));
                    }
                }
            }
        }
        verdict.expect("verdict")
    };
    let to_centre = (0.0 - me.y).atan2(0.0 - me.x);
    let (_, path) = fire(&mut room, 3, 9, to_centre);
    let first = path.first().expect("met the crystal");
    let off = first.x.hypot(first.y);
    assert!(
        (off - radius).abs() < 0.2,
        "met the crystal: {off} {path:?}"
    );
    let back = [me.x - first.x, me.y - first.y];
    let len = (back[0] * back[0] + back[1] * back[1]).sqrt();
    assert!(
        (first.nx * back[0] + first.ny * back[1]) / len > 0.99,
        "the normal faces the shooter: {first:?}"
    );
    // A bank shot: off the crystal into a mob it could not see straight
    // on.
    let me = room.zone().player_state(player).expect("in").0;
    let mobs: Vec<(u32, f32, f32)> = room
        .zone()
        .mob_positions()
        .into_iter()
        .filter(|m| m.3)
        .map(|m| (m.0, m.1, m.2))
        .collect();
    let near = |ax: f32, ay: f32, bx: f32, by: f32, (_, mx, my): (u32, f32, f32)| {
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((mx - ax) * dx + (my - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        ((ax + t * dx - mx).powi(2) + (ay + t * dy - my).powi(2)).sqrt()
    };
    let bank = (-400..=400)
        .map(|i| to_centre + i as f32 * 0.001)
        .find_map(|yaw| {
            let path = walls(me.x, me.y, me.z, yaw);
            let (p0, p1) = (path.first()?, path.get(1)?);
            let on_crystal = (p0.x.hypot(p0.y) - radius).abs() < 0.2;
            // Clear on the way in, dead on the way out.
            let target = mobs
                .iter()
                .copied()
                .find(|&m| near(p0.x, p0.y, p1.x, p1.y, m) < 0.15)?;
            let clear_in = mobs.iter().all(|&m| near(me.x, me.y, p0.x, p0.y, m) > 1.5);
            (on_crystal && clear_in).then_some((yaw, target.0))
        });
    let (yaw, target) = bank.expect("an aim that banks off the crystal into a mob");
    let (hit, path) = fire(&mut room, 4, 10, yaw);
    assert_eq!(hit, Some(target), "bank shot: {path:?}");
    assert_eq!(path.len(), 2, "crystal, then the mob: {path:?}");
}

#[test]
fn a_shot_is_seen_by_everyone_else_in_the_room() {
    let clock = ManualClock::new();
    let mut room = host("pit.0.0", &clock);
    let (ana, _) = join(&mut room, "ana");
    let (_bob, _) = join(&mut room, "bob");
    tick(&mut room, &clock);
    let shot = PitInput {
        buttons: PitInput::FIRE | PitInput::NO_COMP,
        shot: 7,
        ..PitInput::default()
    };
    let shot = distributed_game::GameInput::to_payload(&shot);
    room.push_input(ana, 1, room.tick() as u32, &shot);
    let out: Vec<_> = (0..14).flat_map(|_| tick(&mut room, &clock)).collect();
    let (to_ana, to_bob): (Vec<_>, Vec<_>) = out
        .into_iter()
        .partition(|o| matches!(o, Outbound::Frame { client, .. } if *client == ana));
    let beams = |out: &[Outbound]| {
        let seen = events(out).into_iter();
        seen.filter(|e| matches!(e, PitEvent::Beam { .. }))
            .collect::<Vec<_>>()
    };
    // Her own page has drawn it already.
    assert!(beams(&to_ana).is_empty());
    let verdict = events(&to_ana).into_iter().find_map(|e| match e {
        PitEvent::Shot { path, x, y, z, .. } => Some((path, [x, y, z])),
        _ => None,
    });
    let (met, end) = verdict.expect("a verdict");
    let [PitEvent::Beam {
        by,
        path,
        end_x,
        end_y,
        end_z,
        ..
    }] = &beams(&to_bob)[..]
    else {
        panic!("one beam: {to_bob:?}")
    };
    assert_eq!((by.as_str(), path), ("ana", &met));
    assert_eq!([*end_x, *end_y, *end_z], end);
}

/// The page draws the shot before the room says what it met.
#[test]
fn a_laser_ends_in_wool_as_the_page_drew_it() {
    use distributed_game::collide::{Ray, Target};
    use game_sim::mobpit::{LaserShot, PitRoomContext, RoomMovement, LASER_MASK, LAYER_SOFT};
    let context = PitRoomContext {
        seed: DEFAULT_SEED,
        x: 1,
        y: 1,
    };
    let mut movement = RoomMovement::new(context);
    movement.tell(&Default::default());
    let solids = movement.colliders();
    let shop = movement.ruin().expect("a shop");
    let clock = ManualClock::new();
    let mut room = host("pit.1.1", &clock);
    let (client, player) = join(&mut room, "ana");
    let mut seq = 0;
    let mut input = |room: &mut ZoneHost<MobPit>, input: &PitInput| {
        seq += 1;
        let input = distributed_game::GameInput::to_payload(input);
        room.push_input(client, seq, room.tick() as u32, &input);
    };
    // Somewhere beside something soft, with nothing in between.
    let (shot, fire) = shop
        .built()
        .pieces
        .iter()
        .filter(|p| p.seat(shop).gives_way())
        .find_map(|p| {
            let [x, y, _] = p.center(shop);
            room.zone_mut().place_player(player, x - 1., y);
            // They step up to the floor.
            for _ in 0..3 {
                input(&mut room, &PitInput::default());
                tick(&mut room, &clock);
            }
            let me = room.zone().player_state(player).expect("in").0;
            let from = [me.x, me.y, me.z + mobpit_rooms::EYE_HEIGHT];
            (0..200).find_map(|i| {
                let fire = PitInput {
                    buttons: PitInput::FIRE | PitInput::AIM | PitInput::NO_COMP,
                    yaw: (i % 20 - 10) as f32 * 0.05,
                    pitch: (i / 20) as f32 * -0.1,
                    shot: 1,
                    ..PitInput::default()
                };
                let dir = fire.aim_dir();
                let hit = solids.raycast(&Ray::new(from, dir, 4.).mask(LASER_MASK))?;
                let Target::Static(i) = hit.target else {
                    return None;
                };
                let shot = LaserShot {
                    seed: context.seed,
                    room_x: context.x,
                    room_y: context.y,
                    x: from[0],
                    y: from[1],
                    z: from[2],
                    dx: dir[0],
                    dy: dir[1],
                    dz: dir[2],
                };
                (solids.get(i)?.layers == LAYER_SOFT).then_some((shot, fire))
            })
        })
        .expect("something soft to shoot at");
    let drawn = game_sim::mobpit::laser_path(&shot);
    input(&mut room, &fire);
    let path = (0..14)
        .find_map(|_| {
            events(&tick(&mut room, &clock))
                .into_iter()
                .find_map(|e| match e {
                    PitEvent::Shot { path, .. } => Some(path),
                    _ => None,
                })
        })
        .expect("verdict");
    assert_eq!((drawn.len(), path.len()), (1, 1), "{drawn:?} {path:?}");
}

#[test]
fn a_stall_counts_towards_the_bow_cooldown() {
    let clock = ManualClock::new();
    let mut room = host("pit.0.0", &clock);
    let (client, _) = join(&mut room, "ana");
    tick(&mut room, &clock);
    let shot = |n: u16| {
        distributed_game::GameInput::to_payload(&PitInput {
            buttons: PitInput::FIRE | PitInput::NO_COMP,
            shot: n,
            ..PitInput::default()
        })
    };
    let verdicts = |out: &[Outbound]| {
        events(out)
            .into_iter()
            .filter_map(|e| match e {
                PitEvent::Shot { shot, .. } => Some(shot),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    room.push_input(client, 1, room.tick() as u32, &shot(1));
    let mut seen = verdicts(&tick(&mut room, &clock));
    assert_eq!(seen, [1], "the first shot");
    // The room stalls for a second (more than a cooldown) right after it:
    // the host runs its catch-up cap and drops the other ticks. The next
    // shot, sent during the stall, is a whole cooldown after the first.
    room.push_input(client, 2, room.tick() as u32, &shot(2));
    clock.advance(Duration::from_secs(1));
    let report = room.advance();
    assert!(
        report.dropped_ticks > mobpit_rooms::FIRE_COOLDOWN.into(),
        "dropped {}",
        report.dropped_ticks
    );
    seen.extend(verdicts(&room.drain_outbound()));
    for _ in 0..3 {
        seen.extend(verdicts(&tick(&mut room, &clock)));
    }
    assert_eq!(seen, [1, 2], "the shot after the stall is answered");
}

/// Walk `player` towards `(tx, ty)` (room-local) until the room hands it
/// off or `frames` pass; returns the handoff target and the events seen.
fn walk_to(
    room: &mut ZoneHost<MobPit>,
    clock: &ManualClock,
    client: ClientId,
    player: distributed_game::PlayerId,
    seq: &mut u32,
    (tx, ty): (f32, f32),
    frames: u32,
) -> (Option<String>, Vec<PitEvent>) {
    let mut seen = Vec::new();
    for _ in 0..frames {
        let Some(me) = room.zone().player_position(player) else {
            break;
        };
        let (dx, dy) = (tx - me.0, ty - me.1);
        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
        *seq += 1;
        let input = PitInput {
            mx: (dx / len * 127.0) as i8,
            my: (dy / len * 127.0) as i8,
            ..PitInput::default()
        };
        room.push_input(
            client,
            *seq,
            *seq,
            &distributed_game::GameInput::to_payload(&input),
        );
        let out = tick(room, clock);
        seen.extend(events(&out));
        if let Some(target) = messages(&out).into_iter().find_map(|m| match m {
            ServerMessage::Handoff { target_zone, .. } => Some(target_zone),
            _ => None,
        }) {
            return (Some(target), seen);
        }
    }
    (None, seen)
}

#[test]
fn a_content_update_switches_the_pack_stamps_facts_and_holds_old_clients() {
    use distributed_game::StalePolicy;

    let clock = ManualClock::new();
    let (facts, _script) = FactQueue::scripted(256);
    let mut room = ZoneHost::<MobPit>::new(
        "pit.1.0",
        HostConfig {
            stale_policy: StalePolicy::SafeRoom { roam: false },
            lifecycle_facts: true,
            ..HostConfig::default()
        },
        Arc::new(clock.clone()),
        RoomConfig::for_zone("pit.1.0", DEFAULT_SEED).expect("room"),
    )
    .with_facts(facts.with_journal())
    .with_transfer_issuer(|request| Some(format!("transfer:{}", request.target_zone)));
    let (old, old_player) = join(&mut room, "old");
    let (new, new_player) = join(&mut room, "new");
    tick(&mut room, &clock);

    // The live update: the room runs frostfall from here on.
    room.set_content_version("frostfall");
    assert_eq!(room.zone().pack().name, "Frostfall");
    // The patched client says so; the old one does not.
    assert!(room.content_patched(new, "frostfall"));
    assert!(
        !room.content_patched(new, "emberfall"),
        "never ahead of the room"
    );

    // The old client may not leave through the east doorway (pit.2.0)…
    let mut seq = 0;
    let (target, seen) = walk_to(
        &mut room,
        &clock,
        old,
        old_player,
        &mut seq,
        (24.0, 1.7),
        400,
    );
    assert_eq!(target, None, "held in the room");
    assert!(
        seen.iter().any(|e| matches!(e, PitEvent::Stale { gate, version } if gate == "pit.0.0" && version == "frostfall")),
        "told to head to the entrance"
    );
    // …but through the west one, into the entrance (the gate).
    let (target, _) = walk_to(
        &mut room,
        &clock,
        old,
        old_player,
        &mut seq,
        (-24.0, 1.7),
        600,
    );
    assert_eq!(target.as_deref(), Some("pit.0.0"));
    // The patched client goes east.
    let mut seq = 0;
    let (target, _) = walk_to(
        &mut room,
        &clock,
        new,
        new_player,
        &mut seq,
        (24.0, 1.7),
        600,
    );
    assert_eq!(target.as_deref(), Some("pit.2.0"));

    // Facts after the update carry its version.
    let emitted = room.take_emitted_facts();
    assert!(!emitted.is_empty(), "lifecycle facts were emitted");
    let after: Vec<_> = emitted
        .iter()
        .filter(|f| f.stamp().content_version == "frostfall")
        .collect();
    assert!(
        !after.is_empty(),
        "facts after the update are stamped frostfall: {:?}",
        emitted
            .iter()
            .map(|f| (f.command(), f.stamp().content_version.clone()))
            .collect::<Vec<_>>()
    );
}

/// Highest input sequence the room acked to `client` in `out` (read from
/// the Delta header: the body needs the client's entity map).
fn acked(out: &[Outbound], client: ClientId, last: u32) -> u32 {
    out.iter()
        .filter_map(|o| match o {
            Outbound::Frame { client: c, frame } if *c == client => {
                let mut r = distributed_game::protocol::Reader::new(frame);
                if r.u8().ok()? != 0x81 {
                    return None;
                }
                let _server_tick = r.varuint().ok()?;
                r.varuint().ok()
            }
            _ => None,
        })
        .fold(last, u32::max)
}

/// Three ticks without input: the next patch carries the latest ack.
fn settle(room: &mut ZoneHost<MobPit>, clock: &ManualClock, client: ClientId, ack: u32) -> u32 {
    (0..3).fold(ack, |ack, _| acked(&tick(room, clock), client, ack))
}

#[test]
fn inputs_sent_through_a_stall_drain_but_a_fast_client_is_still_paced() {
    let clock = ManualClock::new();
    let mut room = host("pit.0.0", &clock);
    let (client, _) = join(&mut room, "ana");
    let idle = PitInput::default();
    let payload = distributed_game::GameInput::to_payload(&idle);
    let mut seq = 0;
    let mut ack = 0;
    for _ in 0..10 {
        seq += 1;
        room.push_input(client, seq, seq, &payload);
        ack = acked(&tick(&mut room, &clock), client, ack);
    }
    ack = settle(&mut room, &clock, client, ack);
    assert_eq!(ack, seq, "in step before the stall");

    // The room stalls for a second while the client keeps sending at 30 Hz:
    // the host runs its catch-up cap and drops the other ticks. Half the
    // stall's inputs were queued before the catch-up tick, half land after
    // it (still in the socket when the room woke up).
    for _ in 0..15 {
        seq += 1;
        room.push_input(client, seq, seq, &payload);
    }
    clock.advance(Duration::from_secs(1));
    let report = room.advance();
    assert!(
        report.dropped_ticks > 20,
        "dropped {}",
        report.dropped_ticks
    );
    let before_stall = ack;
    ack = acked(&room.drain_outbound(), client, ack);
    assert_eq!(
        ack - before_stall,
        8,
        "one budget across all catch-up ticks"
    );
    for _ in 0..15 {
        seq += 1;
        room.push_input(client, seq, seq, &payload);
    }
    for _ in 0..5 {
        seq += 1;
        room.push_input(client, seq, seq, &payload);
        ack = acked(&tick(&mut room, &clock), client, ack);
    }
    ack = settle(&mut room, &clock, client, ack);
    assert_eq!(ack, seq, "the stall's inputs did not stay queued");

    // A client sending two inputs a tick is still held to one a tick once
    // the banked ticks are used: never ahead of wall-clock time.
    let mut mid = 0;
    for t in 0..30 {
        for _ in 0..2 {
            seq += 1;
            room.push_input(client, seq, seq, &payload);
        }
        ack = acked(&tick(&mut room, &clock), client, ack);
        if t == 9 {
            mid = ack;
        }
    }
    assert!(ack - mid <= 21, "paced: {} inputs in 20 ticks", ack - mid);
    let wall_ticks = (distributed_game::Clock::now(&clock).as_micros() / 33_334) as u32;
    assert!(
        ack <= wall_ticks + 4,
        "{ack} inputs in {wall_ticks} ticks of wall time"
    );
}

/// Mob positions an observer's mirror holds (kind 2 = mob).
fn mob_positions(mirror: &distributed_game::ClientMirror) -> Vec<(f32, f32)> {
    use distributed_game::FieldValue;
    mirror
        .entities
        .values()
        .filter(|e| e.kind == 2)
        .filter_map(|e| match (&e.fields[0], &e.fields[1]) {
            (FieldValue::F(x), FieldValue::F(y)) => Some((*x, *y)),
            _ => None,
        })
        .collect()
}

fn observe(
    room: &mut ZoneHost<MobPit>,
    clock: &ManualClock,
    client: ClientId,
    mirror: &mut distributed_game::ClientMirror,
) {
    for _ in 0..6 {
        for o in tick(room, clock) {
            if let Outbound::Frame { client: c, frame } = o {
                if c == client {
                    mirror.apply(&frame).expect("frame");
                }
            }
        }
    }
}

#[test]
fn distant_watches_keep_their_baseline_and_resume_at_full_rate_at_the_door() {
    let clock = ManualClock::new();
    let mut room = host("pit.0.0", &clock);
    let (player, _) = join(&mut room, "walker");
    let claims = TicketClaims::new("ana", room.zone_id(), u64::MAX, "ana-w", Role::Observer);
    let watcher = room.join(&claims, 0, "").expect("observe").client;
    let mut mirror = distributed_game::ClientMirror::new();
    let mut seq = 0;
    // 20 Hz for a player or a nearby watch, then 10 and 5 Hz. A corner
    // just outside both side bands is far by its diagonal distance.
    for (x, y, expected) in [
        (-40., 0., 5),
        (-35., 0., 10),
        (-34., 34., 5),
        (-25., 0., 20),
    ] {
        room.observer_focus(watcher, x, y);
        let mut counts = (0, 0);
        for i in 0..20 {
            seq += 1;
            room.push_input(player, seq, seq, &encode_bot_input([-0.3, 0.]));
            clock.advance(Duration::from_millis(50));
            let patch = room.advance();
            counts.0 += patch.frames.iter().filter(|f| f.client == player).count();
            let sent = patch.frames.iter().any(|f| f.client == watcher);
            if i == 0 && (seq == 1 || expected == 20) {
                assert!(sent, "first snapshot and first near patch are immediate");
            }
            counts.1 += usize::from(sent);
            for out in room.drain_outbound() {
                if let Outbound::Frame { client, frame } = out {
                    if client == watcher {
                        mirror.apply(&frame).expect("valid observer baseline");
                    }
                }
            }
        }
        assert_eq!(counts, (20, expected), "focus {x},{y}");
    }
    assert!(!mob_positions(&mirror).is_empty());
}

#[test]
fn a_player_next_door_sees_this_room_from_where_it_stands() {
    let clock = ManualClock::new();
    let mut room = host("pit.0.0", &clock);
    let claims = TicketClaims::new("ana", room.zone_id(), u64::MAX, "ana-w", Role::Observer);
    let watcher = room.join(&claims, 0, "").expect("observe").client;
    let mut mirror = distributed_game::ClientMirror::new();
    observe(&mut room, &clock, watcher, &mut mirror);
    // The room says where it sits in the world (Welcome), so the client
    // focuses it from the player's position by itself.
    let welcome = mirror.welcome.as_ref().expect("welcome");
    assert_eq!(
        welcome.origin,
        Some(distributed_game::Origin::new(0.0, 0.0))
    );
    let mut east = host("pit.2.-1", &clock);
    let claims_east = TicketClaims::new("ana", east.zone_id(), u64::MAX, "ana-e", Role::Observer);
    let joined = east.join(&claims_east, 0, "").expect("observe").client;
    let mut east_mirror = distributed_game::ClientMirror::new();
    observe(&mut east, &clock, joined, &mut east_mirror);
    let size = f64::from(game_sim::mobpit::ROOM_SIZE);
    assert_eq!(
        east_mirror.welcome.as_ref().and_then(|w| w.origin),
        Some(distributed_game::Origin::new(2.0 * size, -size))
    );
    let whole = mob_positions(&mirror);
    assert!(
        whole.iter().any(|&(x, _)| x > 5.0),
        "before Focus a watcher sees the whole room: {whole:?}"
    );

    // Ana stands in the west room, 5 m from the shared wall: (-25, 0) here.
    // The default `on_observer_focus` gives her the room's `view_radius`.
    let focus = (-25.0_f32, 0.0_f32);
    room.observer_focus(watcher, focus.0, focus.1);
    observe(&mut room, &clock, watcher, &mut mirror);
    let seen = mob_positions(&mirror);
    // Her own view radius (24 m, leaving at +10 %), as in her own room.
    let leave = mobpit_rooms::VIEW_RADIUS * 1.1;
    for &(x, y) in &seen {
        assert!(
            (x - focus.0).hypot(y - focus.1) <= leave,
            "mob at ({x}, {y}) is beyond her view: {seen:?}"
        );
    }
    let near = whole
        .iter()
        .filter(|&&(x, y)| (x - focus.0).hypot(y - focus.1) < mobpit_rooms::VIEW_RADIUS - 2.0)
        .count();
    assert!(seen.len() >= near.min(1), "mobs near the wall stay visible");
    assert!(seen.len() < whole.len(), "far mobs are no longer sent");
}

#[test]
fn room_chunk_grid_names_the_streaming_neighbourhood() {
    let grid = mobpit_rooms::room_grid();
    for (x, expected) in [(-20.01, -1), (-20., 0), (-1., 0), (19.99, 0), (20., 1)] {
        assert_eq!(grid.chunk_at(x, x).unwrap().x, expected);
        assert_eq!(grid.chunk_at(x, x).unwrap().y, expected);
    }
    let corner = mobpit_rooms::streaming_rooms("pit.1000000.-1000000", 1);
    assert_eq!(corner.len(), 4);
    assert!(corner.contains(&"pit.999999.-999999".to_string()));
    let rooms = mobpit_rooms::streaming_rooms("pit.0.0", 1);
    assert!(rooms.contains(&"pit.0.0".to_string()));
    assert!(rooms.contains(&"pit.1.0".to_string()));
    assert!(rooms.contains(&"pit.-1.-1".to_string()));
    assert_eq!(rooms.len(), 9);
    assert_eq!(
        mobpit_rooms::room_grid()
            .zone_id(distributed_game::world::chunk_grid::ChunkCoord::new(2, -1)),
        "pit.2.-1"
    );
}

#[test]
fn a_player_crosses_a_room_boundary_during_a_content_update() {
    let clock = ManualClock::new();
    let issued = Issued::default();
    let mut room = host_issuing("pit.0.0", &clock, issued.clone());
    let (client, player) = join(&mut room, "ana");
    tick(&mut room, &clock);
    room.set_content_version("frostfall");
    assert!(room.content_patched(client, "frostfall"));
    tick(&mut room, &clock);

    let mut handed = false;
    for seq in 1..600u32 {
        let Some(me) = room.zone().player_position(player) else {
            break;
        };
        let (dx, dy) = (21.0 - me.0, 2.0 - me.1);
        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
        let east = PitInput {
            mx: (dx / len * 127.0) as i8,
            my: (dy / len * 127.0) as i8,
            buttons: 0,
            ..PitInput::default()
        };
        room.push_input(
            client,
            seq,
            seq,
            &distributed_game::GameInput::to_payload(&east),
        );
        let out = tick(&mut room, &clock);
        if messages(&out)
            .into_iter()
            .any(|message| matches!(message, ServerMessage::Handoff { .. }))
        {
            handed = true;
            break;
        }
    }
    assert!(handed, "crossed while frostfall was live");
    let request = issued.lock().expect("issued").take().expect("handoff");
    let mut next = host("pit.1.0", &clock);
    next.set_content_version("frostfall");
    let claims = TicketClaims::new("ana", "pit.1.0", u64::MAX, "t2", Role::Player).with_name("ana");
    let transfer = Transfer {
        claims,
        source_zone: "pit.0.0".into(),
        issuer: "test".into(),
        generation: 0,
        carried: request.carried,
        departed_at_ms: request.departed_at_ms,
    };
    next.join_transfer(&transfer, 0, "frostfall")
        .expect("transfer join on the new pack");
}

/// How much of the wall changed, and how many things came out of it.
fn ruin(room: &ZoneHost<MobPit>) -> (usize, usize) {
    let saved: serde_json::Value =
        serde_json::from_slice(&room.zone().hibernate().expect("a snapshot")).unwrap();
    let ruin = &saved["ruin"];
    (
        ruin["standing"].as_str().unwrap().len(),
        ruin["loose"].as_array().unwrap().len(),
    )
}

/// The kinds of the parts of a building and of what came out of it.
const RUIN: u16 = 11;
const LOOSE: u16 = 6;

/// What a client knows of the room's building.
fn seen(
    mirror: &distributed_game::ClientMirror,
) -> std::collections::BTreeMap<u32, Vec<distributed_game::schema::FieldValue>> {
    let of_it = mirror.entities.iter();
    let of_it = of_it.filter(|(_, e)| [RUIN, LOOSE].contains(&e.kind));
    of_it.map(|(&id, e)| (id, e.fields.clone())).collect()
}

#[test]
fn a_winter_blast_breaks_the_wall_and_a_second_cut_floods_the_dry_hollow() {
    use distributed_game::{GameInput, Project};
    use mobpit_rooms::PitView;

    // This slope stays above groundwater, even where the cut is below
    // river level. A dry hollow cannot fracture an ice plate.
    let zone = "pit.3.9";
    let clock = ManualClock::new().with_unix_origin_ms(1_798_012_134_000);
    let mut room = host(zone, &clock);
    let (client, player) = join(&mut room, "mason");
    room.zone_mut().place_player(player, 4.5, 4.5);
    let view = |r: &ZoneHost<MobPit>| Project::<PitView>::view(r.zone()).unwrap();
    let before = view(&room);
    assert!(before.earth.is_empty() && before.ruin == 0);
    // The room finds out which of its stones touch.
    for _ in 0..30 {
        tick(&mut room, &clock);
    }
    let charge = PitInput {
        buttons: PitInput::FIRE | PitInput::BED_TWO,
        // Aim at the end stone (6.44, 8.94) from the rise south of it.
        yaw: (8.94f32 - 4.5).atan2(6.44 - 4.5),
        ..PitInput::default()
    };
    room.push_input(client, 1, 1, &charge.to_payload());
    tick(&mut room, &clock);
    let hit = view(&room);
    assert!(!hit.earth.is_empty() && hit.ruin > 0);
    assert_eq!(hit.cracks_lo | hit.cracks_hi, 0);

    // Open the bank to the east. Even the north end of the first cut,
    // well beyond the second blast radius, should fill with open water.
    for _ in 0..mobpit_rooms::FIRE_COOLDOWN {
        tick(&mut room, &clock);
    }
    let east = PitInput { yaw: 0., ..charge };
    room.push_input(client, 2, 2, &east.to_payload());
    tick(&mut room, &clock);
    let breach = view(&room);
    assert_ne!(breach.earth, hit.earth);
    let far_end = game_sim::mobpit::living::ice_cell([5., 11.]);
    let cracks = |v: &PitView| u64::from(v.cracks_lo) | (u64::from(v.cracks_hi) << 32);
    assert_eq!(
        cracks(&breach) & (1 << far_end),
        0,
        "water has not reached the far plate"
    );
    // Sample once a second as the channel fills. This plateau sits
    // several metres from the breach and takes about a minute to thaw.
    let mut flooded = breach.clone();
    for _ in 0..90 {
        for _ in 0..30 {
            tick(&mut room, &clock);
        }
        flooded = view(&room);
        if cracks(&flooded) & (1 << far_end) != 0 {
            break;
        }
    }
    assert_ne!(flooded.pools, breach.pools);
    assert_ne!(cracks(&flooded) & (1 << far_end), 0);

    let mut woke = host(zone, &clock);
    woke.restore(&room.hibernate_state().unwrap(), "");
    let after = view(&woke);
    assert_eq!(after.ruin, flooded.ruin);
    assert_eq!(after.earth, flooded.earth);
    assert_eq!(after.pools, flooded.pools);
    assert_eq!(cracks(&after), cracks(&flooded));
}

#[test]
fn everyone_sees_the_same_broken_wall() {
    let zone = "pit.1.-1";
    let clock = ManualClock::new();
    let mut room = host(zone, &clock);
    let mason = join(&mut room, "mason");
    let context = game_sim::mobpit::PitRoomContext {
        seed: DEFAULT_SEED,
        x: 1,
        y: -1,
    };
    let sites = game_sim::mobpit::RoomMovement::new(context).sites();
    let [[x, y], _] = sites.ruin.expect("a wall").area();
    room.zone_mut().place_player(mason.1, x + 6., y - 0.6);
    let mut mirrors = vec![(mason.0, distributed_game::ClientMirror::new())];
    let watch = |room: &mut ZoneHost<MobPit>, mirrors: &mut Vec<(ClientId, _)>, ticks| {
        for _ in 0..ticks {
            for out in tick(room, &clock) {
                let Outbound::Frame { client, frame } = out else {
                    continue;
                };
                let known = mirrors.iter_mut().find(|(id, _)| *id == client);
                let known: Option<&mut (_, distributed_game::ClientMirror)> = known;
                if let Some((_, mirror)) = known {
                    mirror.apply(&frame).expect("a frame");
                }
            }
        }
    };
    watch(&mut room, &mut mirrors, 5);
    let whole = seen(&mirrors[0].1);
    assert!(whole.is_empty(), "nothing broken and nothing loose");
    for seq in 1..400 {
        // In first person a swing goes where the player looks.
        let input = PitInput {
            yaw: std::f32::consts::FRAC_PI_2 + 0.5 * (seq as f32 / 40.).sin(),
            pitch: -0.3,
            buttons: PitInput::ATTACK | PitInput::AIM,
            ..PitInput::default()
        };
        let input = distributed_game::GameInput::to_payload(&input);
        room.push_input(mason.0, seq, seq, &input);
        room.zone_mut().set_player_hp(mason.1, 100);
        watch(&mut room, &mut mirrors, 1);
    }
    watch(&mut room, &mut mirrors, 300);

    let late = join(&mut room, "late").0;
    let claims = TicketClaims::new("next door", zone, u64::MAX, "next door", Role::Observer);
    let observer = room.join(&claims, 0, "").expect("observe").client;
    for client in [late, observer] {
        mirrors.push((client, distributed_game::ClientMirror::new()));
    }
    watch(&mut room, &mut mirrors, 30);
    let first = seen(&mirrors[0].1);
    let loose = mirrors[0].1.entities.values().filter(|e| e.kind == LOOSE);
    assert_eq!(loose.count(), ruin(&room).1, "all that is loose");
    assert!(first.len() > 3 && first != whole);
    assert_eq!(first, seen(&mirrors[1].1), "who comes late");
    assert_eq!(first, seen(&mirrors[2].1), "who looks in from next door");
}

/// Each join takes a number, and players are known by theirs.
#[test]
fn a_stone_is_seen_however_many_came_before() {
    let clock = ManualClock::new();
    let mut room = host("pit.1.-1", &clock);
    let context = game_sim::mobpit::PitRoomContext {
        seed: DEFAULT_SEED,
        x: 1,
        y: -1,
    };
    let sites = game_sim::mobpit::RoomMovement::new(context).sites();
    let [[x, y], _] = sites.ruin.expect("a wall").area();
    for _ in 0..995 {
        join(&mut room, "guest");
    }
    let mason = join(&mut room, "mason");
    for i in 0..20 {
        join(&mut room, &format!("guest {i}"));
    }
    room.zone_mut().place_player(mason.1, x + 6., y - 0.6);
    let mut mirror = distributed_game::ClientMirror::new();
    for seq in 1..400 {
        let input = PitInput {
            yaw: std::f32::consts::FRAC_PI_2,
            pitch: -0.3,
            buttons: PitInput::ATTACK | PitInput::AIM,
            ..PitInput::default()
        };
        let input = distributed_game::GameInput::to_payload(&input);
        room.push_input(mason.0, seq, seq, &input);
        room.zone_mut().set_player_hp(mason.1, 100);
        for out in tick(&mut room, &clock) {
            match out {
                Outbound::Frame { client, frame } if client == mason.0 => {
                    mirror.apply(&frame).expect("a frame");
                }
                _ => {}
            }
        }
    }
    observe(&mut room, &clock, mason.0, &mut mirror);
    let loose = ruin(&room).1;
    assert!(loose > 3, "{loose}");
    let seen = mirror.entities.values().filter(|e| e.kind == LOOSE);
    assert_eq!(seen.count(), loose);
}

/// The hex of all parts of the building that a client knows.
fn told(mirror: &distributed_game::ClientMirror) -> String {
    use distributed_game::schema::FieldValue;
    let parts = mirror.entities.values().filter(|e| e.kind == RUIN);
    let bytes = parts.flat_map(|e| match &e.fields[..] {
        [FieldValue::Bytes(damage)] => damage.clone(),
        other => panic!("{other:?}"),
    });
    bytes.map(|b| format!("{b:02x}")).collect()
}

/// All of its damage would go to everybody, twenty times a second.
#[test]
fn a_shot_at_a_broken_castle_tells_only_what_it_broke() {
    use distributed_game::collide::{Ray, Target};
    use distributed_game::ClientMirror;
    use distributed_game_world::masonry::wire;
    use game_sim::mobpit::{LASER_MASK, LAYER_PIECE};
    let zone = "pit.-2.2";
    let clock = ManualClock::new();
    let context = game_sim::mobpit::PitRoomContext {
        seed: DEFAULT_SEED,
        x: -2,
        y: 2,
    };
    let mut movement = game_sim::mobpit::RoomMovement::new(context);
    movement.tell(&Default::default());
    let castle = movement.ruin().expect("a castle");
    // A bit is off each of its stones.
    let mut standing = castle.built().pieces;
    for piece in standing.iter_mut().filter(|p| p.cells.count() > 9) {
        let first = piece.cells.iter().next().expect("a voxel");
        piece.cells.take(first);
    }
    let damage = wire::pack_damage(castle, &standing).concat();
    let mut room = host(zone, &clock);
    let mut saved: serde_json::Value =
        serde_json::from_slice(&room.hibernate_state().unwrap()).unwrap();
    let hex: String = damage.iter().map(|b| format!("{b:02x}")).collect();
    saved["ruin"]["standing"] = hex.into();
    room.restore(&serde_json::to_vec(&saved).unwrap(), "");

    // How many bytes of parts of it a client gets in so many ticks.
    let watch = |room: &mut ZoneHost<MobPit>, client, mirror: &mut ClientMirror, ticks| {
        let mut bytes = 0;
        for _ in 0..ticks {
            for out in tick(room, &clock) {
                let Outbound::Frame { client: to, frame } = out else {
                    continue;
                };
                if to != client {
                    continue;
                }
                if let ServerMessage::Delta(delta) = mirror.apply(&frame).expect("a frame") {
                    let new = delta.creates.iter().map(|e| e.id);
                    let ids = new.chain(delta.updates.iter().map(|e| e.id));
                    let parts = ids.filter(|id| mirror.entities[id].kind == RUIN);
                    let long = |id| match &mirror.entities[&id].fields[0] {
                        distributed_game::schema::FieldValue::Bytes(damage) => damage.len(),
                        other => panic!("{other:?}"),
                    };
                    bytes += parts.map(long).sum::<usize>();
                }
            }
        }
        bytes
    };
    let (mason, player) = join(&mut room, "mason");
    let mut known = ClientMirror::new();
    let all = watch(&mut room, mason, &mut known, 300);
    assert!(damage.len() > 10_000 && all >= damage.len(), "{all}");

    // Two metres from a stone, with nothing in between.
    let aim = PitInput {
        yaw: std::f32::consts::FRAC_PI_2,
        pitch: -0.2,
        buttons: PitInput::FIRE | PitInput::AIM,
        ..PitInput::default()
    };
    let solids = movement.colliders();
    let clear = castle.built().pieces.iter().any(|p| {
        let [x, y, _] = p.center(castle);
        room.zone_mut().place_player(player, x, y - 2.);
        let me = room.zone().player_state(player).expect("in").0;
        let eye = [me.x, me.y, me.z + mobpit_rooms::EYE_HEIGHT];
        let hit = solids.raycast(&Ray::new(eye, aim.aim_dir(), 3.).mask(LASER_MASK));
        let stone = |i| solids.get(i).is_some_and(|c| c.layers == LAYER_PIECE);
        hit.is_some_and(|h| h.distance > 1. && matches!(h.target, Target::Static(i) if stone(i)))
    });
    assert!(clear, "a stone to shoot at");
    let news = (1..600).find_map(|seq| {
        let input = PitInput {
            shot: seq as u16,
            ..aim
        };
        let input = distributed_game::GameInput::to_payload(&input);
        room.push_input(mason, seq, room.tick() as u32, &input);
        room.zone_mut().set_player_hp(player, 100);
        let news = watch(&mut room, mason, &mut known, 1);
        (news > 0).then_some(news)
    });
    let news = news.expect("something broke");
    println!("{} bytes of damage, {news} for a shot", damage.len());
    assert!(news < damage.len() / 10, "{news} of {}", damage.len());

    // Who comes late or comes back has all of it.
    let (late, _) = join(&mut room, "late");
    let mut theirs = ClientMirror::new();
    watch(&mut room, late, &mut theirs, 300);
    let token = known.welcome.as_ref().unwrap().reconnect_token.clone();
    room.disconnect(mason, false);
    let back = room.reconnect(&token, 0).expect("back").client;
    watch(&mut room, back, &mut known, 300);
    let now: serde_json::Value = serde_json::from_slice(&room.hibernate_state().unwrap()).unwrap();
    for mirror in [&theirs, &known] {
        assert_eq!(told(mirror), now["ruin"]["standing"].as_str().unwrap());
    }
}

/// The restored room has the same ruin, the way leads through it in both
/// directions, and nothing heals. It is not checked that a way is open for every
/// walk: whoever walks through shoves loose stones, and those may jam in the gap.
/// Of ways at 21 places of this wall that had just been walked in both directions,
/// 8 were open in both again in the live room, and 20 of 42 in restored copies.
#[test]
fn a_player_hews_a_way_through_a_wall_and_it_stays_open() {
    let zone = "pit.1.-1";
    let context = game_sim::mobpit::PitRoomContext {
        seed: DEFAULT_SEED,
        x: 1,
        y: -1,
    };
    let movement = game_sim::mobpit::RoomMovement::new(context);
    let wall = movement.sites().ruin.expect("a wall");
    let [[x, y], _] = wall.area();
    let (this_side, that_side) = (y - 1., y + 1.6);
    let clock = ManualClock::new();

    // Walk at the wall and jump, for so many ticks at most. Says how many it
    // took to be on the other side.
    let cross =
        |room: &mut ZoneHost<MobPit>, me: (ClientId, _), seq: &mut u32, on: bool, buttons| {
            (0..3000)
                .take(if buttons == 0 { 150 } else { 3000 })
                .find(|step| {
                    *seq += 1;
                    let jump = if *step % 20 < 10 { PitInput::JUMP } else { 0 };
                    let input = PitInput {
                        my: if on { 127 } else { -127 },
                        yaw: std::f32::consts::FRAC_PI_2 * if on { 1. } else { -1. },
                        buttons: buttons | jump,
                        ..PitInput::default()
                    };
                    let input = distributed_game::GameInput::to_payload(&input);
                    room.push_input(me.0, *seq, *seq, &input);
                    room.zone_mut().set_player_hp(me.1, 100);
                    tick(room, &clock);
                    let at = room.zone().player_position(me.1).unwrap().1;
                    if on {
                        at > that_side
                    } else {
                        at < this_side
                    }
                })
        };

    let mut room = host(zone, &clock);
    let mason = join(&mut room, "mason");
    room.zone_mut().place_player(mason.1, x + 6., this_side);
    assert_eq!(ruin(&room), (0, 0));
    let mut seq = 0;
    assert_eq!(cross(&mut room, mason, &mut seq, true, 0), None, "no wall");
    // What fell may fill the gap again, so it takes some work from both sides.
    let mut on = true;
    let clear = (1..12).find_map(|_| {
        let hewn = cross(&mut room, mason, &mut seq, on, PitInput::ATTACK);
        assert!(hewn.is_some(), "{:?}", ruin(&room));
        for _ in 0..300 {
            tick(&mut room, &clock);
        }
        // A room that wakes up from this one has the same wall, and the way is
        // open both ways in it.
        let saved = room.hibernate_state().expect("snapshot");
        let mut woke = host(zone, &clock);
        woke.restore(&saved, "");
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        let restored: serde_json::Value =
            serde_json::from_slice(&woke.hibernate_state().unwrap()).unwrap();
        assert_eq!(restored["ruin"], saved["ruin"], "it changed on restore");
        let before = ruin(&woke);
        let other = join(&mut woke, "mason");
        let mut seq = 0;
        for to in [!on, on] {
            let from = if to { this_side } else { that_side };
            woke.zone_mut().place_player(other.1, x + 6., from);
            if cross(&mut woke, other, &mut seq, to, 0).is_none() {
                on = to;
                room.zone_mut().place_player(mason.1, x + 6., from);
                return None;
            }
        }
        Some((saved, before, woke))
    });
    let (saved, before, woke) = clear.unwrap_or_else(|| panic!("{:?}", ruin(&room)));
    assert!(before.0 > 0 && before.1 > 3);
    // A cracked stone may still break in two when it is pushed aside.
    let after = ruin(&woke);
    // Removing the last fragment of a brick shortens its damage record.
    // Compare the cells themselves so a smaller packet cannot mask a repair.
    let standing = |snapshot: &serde_json::Value| {
        let encoded = snapshot["ruin"]["standing"].as_str().unwrap();
        let bytes: Vec<_> = (0..encoded.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&encoded[i..i + 2], 16).unwrap())
            .collect();
        distributed_game_world::masonry::wire::unpack_damage(movement.ruin().unwrap(), &bytes)
            .into_iter()
            .flat_map(|p| p.cells.iter().map(move |i| (p.seat, i)))
            .collect::<std::collections::BTreeSet<_>>()
    };
    let walked = serde_json::from_slice(&woke.hibernate_state().unwrap()).unwrap();
    assert!(
        standing(&walked).is_subset(&standing(&saved)),
        "nothing heals"
    );
    assert!(after.1 >= before.1, "{before:?} {after:?}");
}

/// A wall bay is an obstacle until the server accepts enough strikes.
/// Test the market (also has piece physics) and an ordinary shopping street.
#[test]
fn city_breaches_open_for_players_and_survive_hibernation() {
    use game_sim::mobpit::city::{self, Trade};
    for (x, y) in [(20, -60), (21, -60)] {
        let zone = format!("pit.{x}.{y}");
        let clock = ManualClock::new();
        let mut room = host(&zone, &clock);
        let lots = city::buildings(DEFAULT_SEED, (x, y));
        let b = lots
            .iter()
            .find(|b| b.trade == Trade::Hall)
            .unwrap_or(&lots[0]);
        let offset = -city::DOOR - 0.87;
        let [u, v] = b.point(offset, -b.depth - 1.2);
        let [tx, ty] = b.point(offset, -b.depth - 0.2);
        let drive = |room: &mut ZoneHost<MobPit>, me: (ClientId, _), seq: &mut u32, buttons| {
            (0..145).any(|_| {
                *seq += 1;
                let input = PitInput {
                    mx: ((tx - u) * 127.).round() as i8,
                    my: ((ty - v) * 127.).round() as i8,
                    yaw: (ty - v).atan2(tx - u),
                    buttons,
                    ..Default::default()
                };
                room.push_input(
                    me.0,
                    *seq,
                    *seq,
                    &distributed_game::GameInput::to_payload(&input),
                );
                room.zone_mut().set_player_hp(me.1, 100);
                tick(room, &clock);
                let (px, py) = room.zone().player_position(me.1).unwrap();
                b.local(px, py)[1] > -b.depth + 0.72
            })
        };
        let me = join(&mut room, "builder");
        room.zone_mut().place_player(me.1, u, v);
        let mut seq = 0;
        assert!(!drive(&mut room, me, &mut seq, 0));
        assert!(
            drive(&mut room, me, &mut seq, PitInput::ATTACK),
            "{zone} {b:?}"
        );
        let snapshot = room.hibernate_state().unwrap();
        let json: serde_json::Value = serde_json::from_slice(&snapshot).unwrap();
        assert!(json["city_damage"]
            .as_array()
            .is_some_and(|a| !a.is_empty()));
        let mut restored = host(&zone, &clock);
        restored.restore(&snapshot, "");
        let me = join(&mut restored, "visitor");
        restored.zone_mut().place_player(me.1, u, v);
        assert!(drive(&mut restored, me, &mut 0, 0));
    }
}

#[test]
fn a_car_changes_blocks_once_then_becomes_another_players_ride_after_sleep() {
    use distributed_game::GameInput;
    use game_sim::mobpit::{
        street::{Drive, Kind, Parking, Seat},
        PitRoomContext,
    };

    let clock = ManualClock::new();
    let issued = Issued::default();
    let mut market = host_issuing("pit.20.-60", &clock, issued.clone());
    let driver = join(&mut market, "driver");
    let visitor = join(&mut market, "visitor");
    let use_key = PitInput::INTERACT;
    let command = |my, buttons| {
        PitInput {
            my,
            buttons: buttons | PitInput::EXPLORE,
            ..Default::default()
        }
        .to_payload()
    };
    for (client, id) in [driver, visitor] {
        market.zone_mut().place_player(id, 0.6, 8.73);
        market.push_input(client, 1, 1, &command(0, use_key));
    }
    tick(&mut market, &clock);
    let drivers: Vec<_> = [driver, visitor]
        .into_iter()
        .filter(|&(_, id)| {
            let p = market.zone().player_view(id).unwrap();
            p.drive != 0 && Seat::of(p.travel) == Seat::DRIVER
        })
        .collect();
    assert_eq!(
        drivers.len(),
        1,
        "two simultaneous interactions have one driver"
    );
    let (client, id) = drivers[0];
    let car = Drive(market.zone().player_view(id).unwrap().drive);
    assert_eq!(car.kind(), Some(Kind::Car));
    // The second rider gets a passenger seat. Leaving it must neither
    // park the car nor take the wheel away from the first rider.
    let other = if id == driver.1 { visitor } else { driver };
    let passenger = market.zone().player_view(other.1).unwrap();
    assert_eq!(Drive(passenger.drive).id(), car.id());
    assert!(Seat::of(passenger.travel).passenger());
    market.disconnect(other.0, true);
    for seq in 2..140 {
        market.push_input(client, seq, seq, &command(127, 0));
        tick(&mut market, &clock);
        if issued.lock().unwrap().is_some() {
            break;
        }
    }
    let request = issued
        .lock()
        .unwrap()
        .take()
        .expect("crossed the north seam");
    assert_eq!(request.target_zone, "pit.20.-59");
    let parked = |room: &ZoneHost<MobPit>, y| {
        let data: serde_json::Value =
            serde_json::from_slice(&room.hibernate_state().unwrap()).unwrap();
        let bytes: Vec<u8> = serde_json::from_value(data["parking"].clone()).unwrap();
        Parking::read(
            &PitRoomContext {
                seed: DEFAULT_SEED,
                x: 20,
                y,
            },
            &bytes,
        )
        .0
        .into_iter()
        .find(|v| v.drive.id() == car.id())
    };
    assert!(
        parked(&market, -60).is_none(),
        "the car did not respawn in its first bay"
    );
    let mut north = host("pit.20.-59", &clock);
    let who = if id == driver.1 { "driver" } else { "visitor" };
    let joined = north
        .join_transfer(
            &Transfer {
                claims: TicketClaims::new(who, "pit.20.-59", u64::MAX, "north", Role::Player),
                source_zone: "pit.20.-60".into(),
                issuer: "test".into(),
                generation: 0,
                carried: request.carried,
                departed_at_ms: request.departed_at_ms,
            },
            0,
            "",
        )
        .unwrap();
    let Viewer::Player(id) = joined.viewer else {
        panic!("driver")
    };
    let view = north.zone().player_view(id).unwrap();
    assert_eq!(Drive(view.drive).id(), car.id());
    assert!(view.vy > 8. && view.y < -18.);
    // A crash during the journey parks that vehicle in the receiving block.
    assert!(parked(&north, -59).is_some());
    for seq in 1..=65 {
        north.push_input(
            joined.client,
            seq,
            seq,
            &command(0, if seq == 65 { use_key } else { PitInput::ATTACK }),
        );
        tick(&mut north, &clock);
    }
    // F starts a dismount. The driver retains the car until both feet
    // have cleared the doorway.
    let opening = north.zone().player_view(id).unwrap();
    assert_eq!(Drive(opening.drive).id(), car.id());
    assert_ne!(opening.dash, 0);
    for seq in 66..=130 {
        north.push_input(joined.client, seq, seq, &command(0, 0));
        tick(&mut north, &clock);
        if north.zone().player_view(id).unwrap().drive == 0 {
            break;
        }
    }
    let walk = north.zone().player_view(id).unwrap();
    assert_eq!((walk.drive, walk.swing), (0, 0));
    let stopped = parked(&north, -59).expect("stopped at destination");
    assert!(stopped.y > -18. && stopped.y < -6.);
    let mut restored = host("pit.20.-59", &clock);
    restored.restore(&north.hibernate_state().unwrap(), "");
    let (client, guest) = join(&mut restored, "guest");
    restored.zone_mut().place_player(guest, walk.x, walk.y);
    restored.push_input(client, 1, 1, &command(0, use_key));
    tick(&mut restored, &clock);
    let view = restored.zone().player_view(guest).unwrap();
    assert_eq!(Drive(view.drive).id(), car.id());
    assert!((view.y - stopped.y).abs() < 0.01);
}
