//! A run in an arena room on the reference host: start at the rune, three
//! waves, what they drop, who owns it, and what a wipe and a sleep leave.

use std::sync::Arc;
use std::time::Duration;

use distributed_game::protocol::ServerMessage;
use distributed_game::{
    ClientId, Fact, FactOutcome, FactQueue, FactReceipt, FactSettlement, GameEvent, GameInput,
    HostConfig, ManualClock, Outbound, PlayerId, Role, SettlementScript, TicketClaims, Viewer,
    ZoneHost, ZoneInbound,
};
use game_sim::mobpit::encounter::{Phase, NEAREST, RUNE_TICKS, TELEGRAPH_TICKS, WAVES};
use game_sim::mobpit::room_zone;
use game_sim::vesper;
use mobpit_crawler::{LootReceipt, LOOT_ITEM, SAVE_CHARACTER};
use mobpit_rooms::{
    encode_bot_input, MobPit, PitEvent, PitInput, PitMessage, RoomConfig, WorldTiers, DEFAULT_SEED,
};

type Room = ZoneHost<MobPit>;

fn arena(clock: &ManualClock) -> (Room, SettlementScript) {
    let zone = room_zone(NEAREST);
    let (facts, script) = FactQueue::scripted(256);
    let room = Room::new(
        &zone,
        HostConfig::default(),
        Arc::new(clock.clone()),
        RoomConfig::for_zone(&zone, DEFAULT_SEED).expect("room"),
    )
    .with_facts(facts.with_journal());
    (room, script)
}

fn join(room: &mut Room, who: &str) -> (ClientId, PlayerId) {
    let claims = TicketClaims::new(who, room.zone_id(), u64::MAX, who, Role::Player).with_name(who);
    let joined = room.join(&claims, 0, "").expect("join");
    let Viewer::Player(player) = joined.viewer else {
        panic!("player")
    };
    (joined.client, player)
}

fn tick(room: &mut Room, clock: &ManualClock) -> Vec<PitEvent> {
    clock.advance(Duration::from_micros(33_334));
    room.advance();
    room.drain_outbound()
        .iter()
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

fn phase(room: &Room) -> (Phase, u8, u8) {
    let (phase, wave, alive) = room.zone().run().expect("an arena");
    (Phase::from_index(phase).expect("phase"), wave, alive)
}

/// Step off the rune, back on, and stand there: what starts or readies a
/// run. Returns on the tick the room takes it.
fn step_on_the_rune(room: &mut Room, clock: &ManualClock, player: PlayerId) -> Vec<PitEvent> {
    room.zone_mut().place_player(player, 6.0, 0.0);
    let mut seen = tick(room, clock);
    for _ in 0..RUNE_TICKS {
        room.zone_mut().place_player(player, 0.0, 0.0);
        seen.extend(tick(room, clock));
    }
    seen
}

/// Fight whatever stands until the phase changes: walk at the nearest mob
/// and swing, with no gear, no guard and no dodge. That is enough to win.
fn fight(
    room: &mut Room,
    clock: &ManualClock,
    (client, player): (ClientId, PlayerId),
    seq: &mut u32,
) -> Vec<PitEvent> {
    let during = phase(room).0;
    let mut seen = Vec::new();
    for _ in 0..6000 {
        if phase(room).0 != during {
            return seen;
        }
        let me = room.zone().player_position(player).expect("player");
        let d = |m: &(u32, f32, f32, bool)| (m.1 - me.0).hypot(m.2 - me.1);
        let dir = room
            .zone()
            .mob_positions()
            .into_iter()
            .filter(|m| m.3)
            .min_by(|a, b| d(a).total_cmp(&d(b)))
            .map_or([0.0, 0.0], |m| {
                let len = d(&m).max(1e-3);
                [(m.1 - me.0) / len, (m.2 - me.1) / len]
            });
        *seq += 1;
        room.push_input(client, *seq, *seq, &encode_bot_input(dir));
        seen.extend(tick(room, clock));
    }
    panic!("still {:?} after 6000 ticks", phase(room));
}

/// Play a whole run to victory. Returns what the player was told.
fn win(
    room: &mut Room,
    clock: &ManualClock,
    who: (ClientId, PlayerId),
    seq: &mut u32,
) -> Vec<PitEvent> {
    let mut seen = step_on_the_rune(room, clock, who.1);
    for wave in 1..=WAVES {
        assert_eq!(phase(room), (Phase::Telegraph, wave, 0));
        for _ in 0..TELEGRAPH_TICKS {
            seen.extend(tick(room, clock));
        }
        assert_eq!(phase(room).0, Phase::Active, "wave {wave} is in");
        seen.extend(fight(room, clock, who, seq));
        if wave < WAVES {
            assert_eq!(phase(room), (Phase::Breather, wave, 0));
            // Ready early instead of waiting the breather out.
            seen.extend(step_on_the_rune(room, clock, who.1));
        }
    }
    assert_eq!(phase(room), (Phase::Victory, WAVES, 0));
    seen
}

/// The oldest drop, and a place from where one reaches it but no other.
fn next_drop(room: &Room) -> ([f32; 2], u8) {
    let drops = room.zone().drops();
    let (&(x, y, item, _), others) = drops.split_first().expect("a drop on the floor");
    let beside = (0..16).map(|i| {
        let (s, c) = (std::f32::consts::TAU * i as f32 / 16.0).sin_cos();
        [x + 0.9 * c, y + 0.9 * s]
    });
    let near = |p: [f32; 2]| {
        let far = others.iter().map(|o| (o.0 - p[0]).hypot(o.1 - p[1]));
        far.fold(f32::MAX, f32::min)
    };
    let at = beside.max_by(|a, b| near(*a).total_cmp(&near(*b)));
    (at.expect("a place"), item)
}

fn loot_facts(room: &mut Room) -> Vec<Fact> {
    room.take_emitted_facts()
        .into_iter()
        .filter(|f| f.command() == LOOT_ITEM)
        .collect()
}

#[test]
fn a_run_is_three_growing_waves_then_victory_with_a_drop_from_each() {
    let clock = ManualClock::new();
    let (mut room, _script) = arena(&clock);
    let who = join(&mut room, "ana");
    let slots = room.zone().mob_positions().len();
    assert!(slots >= 6);

    // An arena is quiet until someone asks: its mobs are not there, and
    // nothing brings them back on its own.
    for _ in 0..200 {
        tick(&mut room, &clock);
    }
    assert_eq!(phase(&room), (Phase::Idle, 0, 0));
    assert_eq!(room.zone().stats().mobs_alive, 0);

    // Arriving on the rune is not asking.
    let (_, late) = join(&mut room, "bob");
    room.zone_mut().place_player(late, 0.0, 0.0);
    tick(&mut room, &clock);
    tick(&mut room, &clock);
    assert_eq!(phase(&room).0, Phase::Idle);
    room.zone_mut().place_player(late, 15.0, 15.0);

    let mut seq = 0;
    let mut sizes = Vec::new();
    let mut seen = step_on_the_rune(&mut room, &clock, who.1);
    for wave in 1..=WAVES {
        assert_eq!(phase(&room), (Phase::Telegraph, wave, 0));
        for _ in 0..TELEGRAPH_TICKS {
            seen.extend(tick(&mut room, &clock));
        }
        let (now, _, alive) = phase(&room);
        assert_eq!(now, Phase::Active);
        sizes.push(alive);
        seen.extend(fight(&mut room, &clock, who, &mut seq));
        if wave < WAVES {
            assert_eq!(phase(&room), (Phase::Breather, wave, 0));
            assert_eq!(room.zone().stats().mobs_alive, 0, "the fallen stay down");
            seen.extend(step_on_the_rune(&mut room, &clock, who.1));
        }
    }
    assert_eq!(sizes, [3, 4, 5], "each wave is bigger");
    assert_eq!(phase(&room), (Phase::Victory, WAVES, 0));

    // One drop a wave, each a few steps from where its wave's last mob
    // fell. The fighter may have walked over one on the way to the next.
    for (x, y, ..) in room.zone().drops() {
        assert!(x.abs().max(y.abs()) <= 17.5, "inside the walls: {x}, {y}");
    }
    let picked = seen
        .iter()
        .filter(|e| matches!(e, PitEvent::Loot { status, .. } if status == "picked"))
        .count();
    assert_eq!(picked + room.zone().drops().len(), usize::from(WAVES));
    assert_eq!(loot_facts(&mut room).len(), picked);

    // The summary goes to everyone who stood in the run, once each: the
    // one who fought and the one who watched.
    let mut cards: Vec<_> = seen
        .iter()
        .filter_map(|e| match e {
            PitEvent::Run {
                outcome,
                waves,
                depth,
                kills,
                damage,
                loot,
            } => Some((*outcome, *waves, *depth, *kills, *damage > 0, *loot)),
            _ => None,
        })
        .collect();
    cards.sort();
    assert_eq!(
        cards,
        [
            (1, WAVES, 0, 0, false, 0),
            (1, WAVES, 0, 12, true, picked as u8)
        ]
    );
    assert_eq!(room.zone().stats().kills, 12);

    // Nothing comes back until the next run, which is one deeper.
    for _ in 0..300 {
        tick(&mut room, &clock);
    }
    assert_eq!(room.zone().stats().mobs_alive, 0);
    step_on_the_rune(&mut room, &clock, who.1);
    assert_eq!(phase(&room), (Phase::Telegraph, 1, 0));
    for _ in 0..TELEGRAPH_TICKS {
        tick(&mut room, &clock);
    }
    assert_eq!(
        phase(&room),
        (Phase::Active, 1, 4),
        "one more than last time"
    );
}

fn load_ana(room: &mut Room, gear: u32, kills: u32) {
    room.deliver(ZoneInbound::Message(PitMessage::Loaded {
        principal: "ana".into(),
        xp: 0,
        level: 1,
        kills,
        revision: 1,
        look: vesper::starter("ana"),
        gear,
        physique: 0,
        companion: 0,
        companion_stamp: 0,
        companion_ready_ms: 0,
        bonds: Default::default(),
        wear_version: 0,
        marked_ms: 0,
        marks: 0,
        cloth: 0,
        armor: 0,
        pieces: Default::default(),
        loot: 0,
    }));
}

#[test]
fn a_drop_is_owned_once_its_crawler_says_so_and_can_then_be_worn() {
    let clock = ManualClock::new();
    let (mut room, script) = arena(&clock);
    let who = join(&mut room, "ana");
    load_ana(&mut room, vesper::EVERYDAY, 0);
    let mut seq = 0;
    win(&mut room, &clock, who, &mut seq);
    room.take_emitted_facts();
    let ([x, y], item) = next_drop(&room);
    let wear = |gear: u32| PitInput {
        buttons: PitInput::BED_TWO | PitInput::NO_COMP,
        mx: (gear & 0x7f) as i8,
        my: (gear >> 7) as i8,
        shot: vesper::starter("ana") as u16,
        delay_ms: (vesper::starter("ana") >> 16) as u16,
        ..PitInput::default()
    };
    let worn = vesper::wearing(vesper::EVERYDAY, usize::from(item));
    let rank = vesper::item_rank(usize::from(item));

    // Not owned yet: the wardrobe refuses it (unless rank zero gives it).
    seq += 1;
    room.push_input(who.0, seq, seq, &wear(worn).to_payload());
    let refused = tick(&mut room, &clock);
    assert_eq!(rank, 1, "the first drops are the common ones");
    assert!(refused
        .iter()
        .any(|e| matches!(e, PitEvent::Wardrobe { status, .. } if status == "locked")));
    for _ in 0..8 {
        tick(&mut room, &clock);
    }

    // Walk over it: gone from the floor, and a fact for the Crawler.
    let before = room.zone().drops().len();
    room.zone_mut().place_player(who.1, x, y);
    let mut seen = Vec::new();
    for _ in 0..20 {
        seen.extend(tick(&mut room, &clock));
    }
    assert_eq!(room.zone().drops().len(), before - 1);
    assert!(seen.iter().any(
        |e| matches!(e, PitEvent::Loot { item: i, status, .. } if *i == item && status == "picked")
    ));
    let facts = loot_facts(&mut room);
    assert_eq!(facts.len(), 1, "one fact for one drop");
    assert_eq!(facts[0].input()["item"], item);
    assert_eq!(facts[0].principal(), Some("ana"));

    // The Crawler answers: owned, and the wardrobe says what may be worn.
    script.push(
        0,
        FactSettlement {
            key: facts[0].key().into(),
            command: LOOT_ITEM.into(),
            outcome: FactOutcome::Committed(FactReceipt {
                payload: serde_json::to_value(LootReceipt {
                    crawler: "ana".into(),
                    item,
                    new: true,
                    loot: 1 << item,
                    kills: 12,
                })
                .unwrap(),
                replayed: false,
            }),
        },
    );
    let seen = tick(&mut room, &clock);
    assert!(seen.iter().any(
        |e| matches!(e, PitEvent::Loot { item: i, status, .. } if *i == item && status == "owned")
    ));
    assert!(seen.iter().any(|e| matches!(
        e,
        PitEvent::Wardrobe { status, owned, .. } if status == "looted" && owned >> item & 1 == 1
    )));

    // Quick Equip is the ordinary wardrobe request, now accepted.
    for _ in 0..8 {
        tick(&mut room, &clock);
    }
    seq += 1;
    room.push_input(who.0, seq, seq, &wear(worn).to_payload());
    tick(&mut room, &clock);
    let saves: Vec<_> = room
        .take_emitted_facts()
        .into_iter()
        .filter(|f| f.command() == SAVE_CHARACTER)
        .collect();
    assert_eq!(saves.len(), 1);
    assert_eq!(saves[0].input()["gear"], worn);

    // The next drop is a fact of its own. Its Crawler says the item was the
    // player's already: kept, not owned a second time.
    let ([x, y], next) = next_drop(&room);
    room.zone_mut().place_player(who.1, x, y);
    for _ in 0..20 {
        tick(&mut room, &clock);
    }
    let more = loot_facts(&mut room);
    assert_eq!(more.len(), 1);
    assert_ne!(
        more[0].key(),
        facts[0].key(),
        "each drop names its own fact"
    );
    script.push(
        0,
        FactSettlement {
            key: more[0].key().into(),
            command: LOOT_ITEM.into(),
            outcome: FactOutcome::Committed(FactReceipt {
                payload: serde_json::to_value(LootReceipt {
                    crawler: "ana".into(),
                    item: next,
                    new: false,
                    loot: 1 << item | 1 << next,
                    kills: 12,
                })
                .unwrap(),
                replayed: true,
            }),
        },
    );
    let seen = tick(&mut room, &clock);
    assert!(seen.iter().any(
        |e| matches!(e, PitEvent::Loot { item: i, status, .. } if *i == next && status == "kept")
    ));
}

#[test]
fn a_run_whose_fighters_fall_is_a_wipe_and_starts_from_wave_one() {
    let clock = ManualClock::new();
    let (mut room, _script) = arena(&clock);
    let who = join(&mut room, "ana");
    tick(&mut room, &clock);
    step_on_the_rune(&mut room, &clock, who.1);
    for _ in 0..TELEGRAPH_TICKS {
        tick(&mut room, &clock);
    }
    assert_eq!(phase(&room), (Phase::Active, 1, 3));

    // Stand still at one hit point: the wave crosses the room for it.
    let mut seen = Vec::new();
    for _ in 0..1500 {
        if phase(&room).0 != Phase::Active {
            break;
        }
        room.zone_mut().set_player_hp(who.1, 1);
        seen.extend(tick(&mut room, &clock));
    }
    assert_eq!(phase(&room), (Phase::Wipe, 1, 0), "the wave leaves with it");
    assert!(seen.iter().any(|e| matches!(
        e,
        PitEvent::Run {
            outcome: 2,
            waves: 0,
            kills: 0,
            ..
        }
    )));
    assert!(room.zone().drops().is_empty(), "nothing cleared, no drop");

    // Run again: from the first wave, at the first depth.
    for _ in 0..400 {
        tick(&mut room, &clock);
    }
    assert!(room.zone().player_state(who.1).expect("player").1 > 0);
    step_on_the_rune(&mut room, &clock, who.1);
    assert_eq!(phase(&room), (Phase::Telegraph, 1, 0));
    for _ in 0..TELEGRAPH_TICKS {
        tick(&mut room, &clock);
    }
    assert_eq!(phase(&room), (Phase::Active, 1, 3));

    // Nor does it need the rune: a ready frame asks from anywhere, once the
    // fighter stands again.
    for _ in 0..1500 {
        if phase(&room).0 != Phase::Active {
            break;
        }
        room.zone_mut().set_player_hp(who.1, 1);
        tick(&mut room, &clock);
    }
    assert_eq!(phase(&room).0, Phase::Wipe);
    let ready = PitInput {
        buttons: PitInput::BED_ONE | PitInput::BED_TWO | PitInput::NO_COMP,
        ..PitInput::default()
    }
    .to_payload();
    room.push_input(who.0, 1, 1, &ready);
    tick(&mut room, &clock);
    assert_eq!(phase(&room).0, Phase::Wipe, "the fallen cannot ask");
    for _ in 0..400 {
        tick(&mut room, &clock);
    }
    room.zone_mut().place_player(who.1, 12.0, -12.0);
    room.push_input(who.0, 2, 2, &ready);
    tick(&mut room, &clock);
    assert_eq!(phase(&room), (Phase::Telegraph, 1, 0));

    // Leaving is a wipe too.
    room.disconnect(who.0, true);
    for _ in 0..3 {
        tick(&mut room, &clock);
    }
    assert_eq!(phase(&room), (Phase::Wipe, 1, 0));
}

#[test]
fn a_sleeping_arena_keeps_its_depth_and_what_lies_on_its_floor() {
    let clock = ManualClock::new();
    let (mut room, _script) = arena(&clock);
    let who = join(&mut room, "ana");
    let mut seq = 0;
    win(&mut room, &clock, who, &mut seq);
    room.disconnect(who.0, true);
    for _ in 0..3 {
        tick(&mut room, &clock);
    }
    let floor = room.zone().drops();
    let snapshot = room.hibernate_state().expect("snapshot");

    let (mut woke, _script) = arena(&clock);
    woke.restore(&snapshot, "");
    for _ in 0..200 {
        tick(&mut woke, &clock);
    }
    assert_eq!(phase(&woke), (Phase::Victory, WAVES, 0));
    assert_eq!(woke.zone().stats().mobs_alive, 0);
    let kept: Vec<_> = woke
        .zone()
        .drops()
        .iter()
        .map(|d| (d.0, d.1, d.2))
        .collect();
    assert_eq!(
        kept,
        floor.iter().map(|d| (d.0, d.1, d.2)).collect::<Vec<_>>()
    );

    let again = join(&mut woke, "ana");
    tick(&mut woke, &clock);
    step_on_the_rune(&mut woke, &clock, again.1);
    for _ in 0..TELEGRAPH_TICKS {
        tick(&mut woke, &clock);
    }
    assert_eq!(
        phase(&woke),
        (Phase::Active, 1, 4),
        "the next run is deeper"
    );
}

/// The rune lies in the middle of the fight and of what the fight drops.
/// Crossing it asks for nothing, and neither does standing where one
/// already stood when the wave ended.
#[test]
fn the_rune_wants_a_player_to_step_on_and_stand() {
    let clock = ManualClock::new();
    let (mut room, _script) = arena(&clock);
    let ana = join(&mut room, "ana");
    let bob = join(&mut room, "bob");
    tick(&mut room, &clock);
    room.zone_mut().place_player(ana.1, 9.0, 9.0);

    // Across it: not long enough.
    for _ in 0..RUNE_TICKS - 1 {
        room.zone_mut().place_player(bob.1, 0.0, 0.0);
        tick(&mut room, &clock);
    }
    room.zone_mut().place_player(bob.1, 6.0, 0.0);
    tick(&mut room, &clock);
    assert_eq!(phase(&room), (Phase::Idle, 0, 0));

    // On it and staying: a run. Bob stays there for all of the first wave.
    step_on_the_rune(&mut room, &clock, bob.1);
    assert_eq!(phase(&room), (Phase::Telegraph, 1, 0));
    let stay = |room: &mut Room| {
        room.zone_mut().place_player(bob.1, 0.0, 0.0);
        room.zone_mut().set_player_hp(bob.1, 100);
    };
    for _ in 0..TELEGRAPH_TICKS {
        stay(&mut room);
        tick(&mut room, &clock);
    }
    let mut seq = 0;
    for _ in 0..6000 {
        if phase(&room).0 != Phase::Active {
            break;
        }
        stay(&mut room);
        let me = room.zone().player_position(ana.1).expect("ana");
        let d = |m: &(u32, f32, f32, bool)| (m.1 - me.0).hypot(m.2 - me.1);
        let mobs = room.zone().mob_positions();
        let dir = mobs
            .iter()
            .filter(|m| m.3)
            .min_by(|a, b| d(a).total_cmp(&d(b)))
            .map_or([0.0, 0.0], |m| {
                let len = d(m).max(1e-3);
                [(m.1 - me.0) / len, (m.2 - me.1) / len]
            });
        seq += 1;
        room.push_input(ana.0, seq, seq, &encode_bot_input(dir));
        tick(&mut room, &clock);
    }
    assert_eq!(phase(&room), (Phase::Breather, 1, 0));

    // Still standing there does not ready the next wave.
    for _ in 0..3 * RUNE_TICKS {
        stay(&mut room);
        tick(&mut room, &clock);
    }
    assert_eq!(phase(&room), (Phase::Breather, 1, 0));
    // Off and on again does.
    step_on_the_rune(&mut room, &clock, bob.1);
    assert_eq!(phase(&room), (Phase::Telegraph, 2, 0));
}

/// A borough's invasion brings the fallen of an ordinary room back after a
/// second. An arena's mobs are its waves: they stay down, at rest and after
/// a wave, so the wave still ends.
#[test]
fn an_invasion_does_not_bring_a_wave_back() {
    let clock = ManualClock::new();
    let (mut room, _script) = arena(&clock);
    let who = join(&mut room, "ana");
    tick(&mut room, &clock);
    room.deliver(ZoneInbound::Message(PitMessage::World(WorldTiers {
        event: "invasion".into(),
        event_until_ms: u64::MAX,
        ..WorldTiers::default()
    })));
    for _ in 0..60 {
        tick(&mut room, &clock);
    }
    assert_eq!(room.zone().stats().mobs_alive, 0, "nothing wakes at rest");

    let mut seq = 0;
    step_on_the_rune(&mut room, &clock, who.1);
    for _ in 0..TELEGRAPH_TICKS {
        tick(&mut room, &clock);
    }
    assert_eq!(phase(&room), (Phase::Active, 1, 3));
    fight(&mut room, &clock, who, &mut seq);
    assert_eq!(phase(&room), (Phase::Breather, 1, 0));
    for _ in 0..60 {
        tick(&mut room, &clock);
    }
    assert_eq!(room.zone().stats().mobs_alive, 0, "the fallen stay down");
    assert_eq!(phase(&room), (Phase::Breather, 1, 0));
}

#[test]
fn a_room_that_is_not_an_arena_has_no_run() {
    let clock = ManualClock::new();
    let (facts, _script) = FactQueue::scripted(16);
    let mut room = Room::new(
        "pit.0.0",
        HostConfig::default(),
        Arc::new(clock.clone()),
        RoomConfig::for_zone("pit.0.0", DEFAULT_SEED).expect("room"),
    )
    .with_facts(facts);
    let (_, player) = join(&mut room, "ana");
    let mobs = room.zone().stats().mobs_alive;
    assert!(mobs > 0);
    step_on_the_rune(&mut room, &clock, player);
    assert_eq!(room.zone().run(), None);
    assert_eq!(room.zone().stats().mobs_alive, mobs);
    assert!(room.zone().drops().is_empty());
}

mod wrestling {
    use super::*;
    use game_sim::mobpit::{
        fight::{Playback, COUNTER, LEAVE, LIVE, PRACTICE, SPAR},
        sparring::{Action, Bout, EVADE, GRAB, GUARD, HEAVY, LEFT, LIGHT, UP},
    };
    use mobpit_rooms::FightView;

    fn command(mx: i8, id: u16, keys: u16) -> Vec<u8> {
        frame(mx, id, keys).to_payload()
    }
    fn frame(mx: i8, id: u16, keys: u16) -> PitInput {
        PitInput {
            buttons: PitInput::BED_ONE | PitInput::BED_TWO | PitInput::AIM | PitInput::NO_COMP,
            mx,
            shot: keys,
            delay_ms: id,
            ..Default::default()
        }
    }
    fn decoded(view: &FightView) -> Bout {
        let tape = Playback::decode(&view.playback).unwrap();
        let mut b = tape.base.clone();
        for &mask in tape.inputs() {
            b.step([mask, 0]);
        }
        b
    }
    fn play(
        room: &mut Room,
        clock: &ManualClock,
        who: (ClientId, PlayerId),
        seq: u32,
        code: i8,
        id: u16,
        keys: u16,
    ) -> Vec<PitEvent> {
        room.push_input(who.0, seq, seq, &command(code, id, keys));
        tick(room, clock)
    }

    #[test]
    fn sparring_keeps_world_health_and_progress_and_discards_stale_buttons() {
        let clock = ManualClock::new();
        let (mut room, _) = arena(&clock);
        let who = join(&mut room, "jules");
        let events = play(&mut room, &clock, who, 1, SPAR, 0, GRAB);
        let row = room.zone().fight_view(who.1).unwrap_or_else(|| {
            panic!(
                "refused {events:?} at {:?}",
                room.zone().player_position(who.1)
            )
        });
        assert_eq!(row.rival, 0);
        let mut seen = false;
        for i in 2..=90 {
            play(
                &mut room,
                &clock,
                who,
                i,
                0,
                row.round,
                if i == 6 { UP | HEAVY } else { 0 },
            );
            let b = decoded(&room.zone().fight_view(who.1).unwrap());
            seen |= b.players[0].action == Action::Slam && b.players[1].health < 100;
        }
        assert!(seen);
        assert_eq!(phase(&room).0, Phase::Idle);
        assert_eq!(room.zone().player_state(who.1).unwrap().1, 100);
        assert_eq!(room.zone().stats().kills, 0);
        play(&mut room, &clock, who, 91, PRACTICE, 0, 0);
        let next = room.zone().fight_view(who.1).unwrap();
        assert_ne!(next.round, row.round);
        for i in 92..99 {
            play(&mut room, &clock, who, i, 0, row.round, LIGHT);
        }
        assert_eq!(decoded(&room.zone().fight_view(who.1).unwrap()).tick, 0);
        play(&mut room, &clock, who, 99, LEAVE, next.round, 0);
        assert!(room.zone().fight_view(who.1).is_none());
        let pos = room.zone().player_position(who.1).unwrap();
        for i in 100..112 {
            room.push_input(
                who.0,
                i,
                i,
                &PitInput {
                    my: 127,
                    ..Default::default()
                }
                .to_payload(),
            );
            tick(&mut room, &clock);
        }
        assert_ne!(room.zone().player_position(who.1).unwrap(), pos);
    }

    #[test]
    fn one_owner_claims_a_wave_raider_and_lands_one_real_kill() {
        let clock = ManualClock::new();
        let (mut room, _) = arena(&clock);
        let who = join(&mut room, "kael");
        let other = join(&mut room, "lyra");
        step_on_the_rune(&mut room, &clock, who.1);
        for _ in 0..TELEGRAPH_TICKS {
            tick(&mut room, &clock);
        }
        let mob = room
            .zone()
            .mob_positions()
            .into_iter()
            .find(|m| m.3)
            .unwrap()
            .0;
        room.zone_mut().place_player(who.1, 4.5, -4.5);
        room.zone_mut().place_player(other.1, 4.5, -3.0);
        room.zone_mut().place_mob(mob, 5.58, -4.5);
        let blocked = play(&mut room, &clock, who, 1, LIVE, mob as u16, GRAB);
        assert!(blocked
            .iter()
            .any(|e| matches!(e, PitEvent::FightRefused { reason: 3 })));
        room.zone_mut().place_player(who.1, -0.54, 0.);
        room.zone_mut().place_player(other.1, -0.54, 2.);
        room.zone_mut().place_mob(mob, 0.54, 0.);
        let events = play(&mut room, &clock, who, 2, LIVE, mob as u16, GRAB);
        let row = room.zone().fight_view(who.1).unwrap_or_else(|| {
            panic!(
                "refused {events:?} at {:?}",
                room.zone().player_position(who.1)
            )
        });
        assert_eq!(row.rival, mob);
        room.push_input(other.0, 1, 1, &command(LIVE, mob as u16, HEAVY));
        let mut kills = 0;
        let mut threw = false;
        for i in 3..=240 {
            let keys = if i == 7 {
                UP | HEAVY
            } else if i > 119 && i % 9 == 0 {
                LIGHT
            } else {
                0
            };
            let events = play(&mut room, &clock, who, i, 0, row.round, keys);
            assert!(room.zone().fight_view(other.1).is_none());
            if let Some(v) = room.zone().fight_view(who.1) {
                let b = decoded(&v);
                threw |= b.players[0].action == Action::Slam;
            }
            kills += events.iter().filter(|e|matches!(e,PitEvent::Kill{mob:dead,killer,..} if *dead==mob && *killer==row.owner)).count();
            if kills > 0 {
                break;
            }
        }
        assert!(threw);
        assert_eq!(room.zone().stats().kills, 1);
        // The room emits one kill and broadcasts it to both players.
        assert_eq!(kills, 2);
        assert!(room.zone().fight_view(who.1).unwrap().knockout);
        for _ in 0..31 {
            assert!(!tick(&mut room, &clock)
                .iter()
                .any(|e| matches!(e, PitEvent::Kill { .. })));
        }
        assert!(room.zone().fight_view(who.1).is_none());
    }

    #[test]
    fn only_a_full_live_kit_gets_a_sword_and_a_functional_shield() {
        let sword = vesper::SWORD.set(vesper::EVERYDAY, 1);
        for (gear, armed) in [(sword, false), (vesper::SHIELD.set(sword, 2), true)] {
            let clock = ManualClock::new();
            let (mut room, _) = arena(&clock);
            let who = join(&mut room, "ana");
            load_ana(&mut room, gear, 2);
            step_on_the_rune(&mut room, &clock, who.1);
            for _ in 0..TELEGRAPH_TICKS {
                tick(&mut room, &clock);
            }
            assert_eq!(room.zone().player_view(who.1).unwrap().gear, gear);
            let mob = room
                .zone()
                .mob_positions()
                .into_iter()
                .find(|m| m.3)
                .unwrap()
                .0;
            room.zone_mut().place_player(who.1, -0.72, 0.);
            room.zone_mut().place_mob(mob, 0.72, 0.);
            let input = PitInput {
                my: 1,
                ..frame(LIVE, mob as u16, HEAVY)
            };
            room.push_input(who.0, 1, 1, &input.to_payload());
            let events = tick(&mut room, &clock);
            let first = room.zone().fight_view(who.1);
            if !armed {
                assert!(first.is_none());
                assert!(events
                    .iter()
                    .any(|e| matches!(e, PitEvent::FightRefused { reason: 5 })));
                continue;
            }
            let first = first.unwrap();
            let b = decoded(&first);
            assert!(b.armed);
            assert_eq!(b.players[0].action, Action::Cleave);
            for seq in 2..=18 {
                play(&mut room, &clock, who, seq, 0, first.round, 0);
            }
            let now = decoded(&room.zone().fight_view(who.1).unwrap());
            assert_eq!(now.feedback.action, Action::Cleave);
            assert!(now.hit_stop > 0);
        }
    }

    #[test]
    fn flankers_respect_a_throw_but_an_announced_swing_still_lands() {
        let clock = ManualClock::new();
        let (mut room, _) = arena(&clock);
        let who = join(&mut room, "casey");
        step_on_the_rune(&mut room, &clock, who.1);
        for _ in 0..TELEGRAPH_TICKS {
            tick(&mut room, &clock);
        }
        let live: Vec<_> = room
            .zone()
            .mob_positions()
            .into_iter()
            .filter(|m| m.3)
            .map(|m| m.0)
            .collect();
        room.zone_mut().place_player(who.1, -0.54, 0.);
        room.zone_mut().place_mob(live[0], 0.54, 0.);
        room.zone_mut().place_mob(live[1], -0.54, 1.15);
        room.zone_mut().place_mob(live[2], -0.54, -1.15);

        play(&mut room, &clock, who, 1, LIVE, live[0] as u16, GRAB);
        let first = room.zone().fight_view(who.1).unwrap();
        let mut announced = false;
        let mut hit = false;
        let mut recovered = false;
        for seq in 2..=195 {
            let keys = if seq == 5 { UP | HEAVY } else { 0 };
            play(&mut room, &clock, who, seq, 0, first.round, keys);
            let pose = decoded(&room.zone().fight_view(who.1).unwrap()).players[0].action;
            let swings = room.zone().mob_windups();
            assert!(swings.len() <= 1, "simultaneous flankers at {seq}");
            if !swings.is_empty() && !announced {
                assert_eq!(pose, Action::Reach);
                announced = true;
            }
            if room.zone().player_state(who.1).unwrap().1 < 100 {
                hit = true;
            }
            if hit && matches!(pose, Action::Slam | Action::Rise) {
                assert!(swings.is_empty(), "new flanker at {seq}");
                recovered |= pose == Action::Rise;
            }
            if recovered && !swings.is_empty() {
                return;
            }
        }
        panic!("flank pressure did not resume after recovery ({announced}, {hit}, {recovered})");
    }

    #[test]
    fn grip_choice_survives_a_long_live_approach() {
        // The stick can lead the button by several frames. Back selects
        // a reap or whip, while an explicit defensive action cancels.
        for (direction, press, expected) in [
            (UP, HEAVY, Action::Slam),
            (LEFT, HEAVY, Action::Reap),
            (LEFT, GRAB, Action::Whip),
            (0, EVADE, Action::Slip),
            (0, GUARD, Action::Cover),
        ] {
            let clock = ManualClock::new();
            let (mut room, _) = arena(&clock);
            let who = join(&mut room, "casey");
            step_on_the_rune(&mut room, &clock, who.1);
            for _ in 0..TELEGRAPH_TICKS {
                tick(&mut room, &clock);
            }
            let mob = room
                .zone()
                .mob_positions()
                .into_iter()
                .find(|m| m.3)
                .unwrap()
                .0;
            room.zone_mut().place_player(who.1, -2.4, 0.);
            room.zone_mut().place_mob(mob, 2.4, 0.);
            play(&mut room, &clock, who, 1, LIVE, mob as u16, GRAB);
            let first = room.zone().fight_view(who.1).unwrap();
            assert!(first.approaching_grip);
            let mut reached = false;
            for seq in 2..=64 {
                let input = match seq {
                    22..=25 | 27..=29 => direction,
                    26 => direction | press,
                    _ => 0,
                };
                play(&mut room, &clock, who, seq, 0, first.round, input);
                let v = room.zone().fight_view(who.1).unwrap();
                if seq == 25 {
                    assert!(v.approaching_grip, "lost approach before {expected:?}");
                }
                if decoded(&v).players[0].action == expected {
                    assert!(!v.approaching_grip);
                    reached = true;
                    break;
                }
            }
            assert!(reached, "expected {expected:?} after approach");
        }
    }

    #[test]
    fn counter_waits_for_an_acknowledged_round_and_grab_needs_a_fresh_press() {
        let clock = ManualClock::new();
        let (mut room, _) = arena(&clock);
        let who = join(&mut room, "lee");
        play(&mut room, &clock, who, 1, COUNTER, 0, 0);
        let first = room.zone().fight_view(who.1).unwrap();
        for _ in 0..17 {
            tick(&mut room, &clock);
        }
        assert_eq!(decoded(&room.zone().fight_view(who.1).unwrap()).tick, 0);
        play(&mut room, &clock, who, 2, 0, first.round, 0);
        assert_eq!(decoded(&room.zone().fight_view(who.1).unwrap()).tick, 1);

        play(&mut room, &clock, who, 3, PRACTICE, 0, GRAB);
        let second = room.zone().fight_view(who.1).unwrap();
        for i in 4..35 {
            play(&mut room, &clock, who, i, 0, second.round, GRAB);
        }
        assert_eq!(
            decoded(&room.zone().fight_view(who.1).unwrap()).players[0].action,
            Action::Clinch
        );
        play(&mut room, &clock, who, 35, 0, second.round, 0);
        play(&mut room, &clock, who, 36, 0, second.round, GRAB);
        assert_eq!(
            decoded(&room.zone().fight_view(who.1).unwrap()).players[0].action,
            Action::Whip
        );
    }

    #[test]
    fn no_remote_claim_or_infinite_guard_after_losing_input() {
        let clock = ManualClock::new();
        let (mut room, _) = arena(&clock);
        let who = join(&mut room, "ana");
        play(&mut room, &clock, who, 1, LIVE, 1, GRAB);
        assert!(room.zone().fight_view(who.1).is_none());
        play(&mut room, &clock, who, 2, PRACTICE, 0, 0);
        assert!(room.zone().fight_view(who.1).is_some());
        for _ in 0..48 {
            tick(&mut room, &clock);
        }
        assert!(room.zone().fight_view(who.1).is_none());
        play(&mut room, &clock, who, 3, PRACTICE, 0, 0);
        assert!(room.zone().fight_view(who.1).is_some());
        room.disconnect(who.0, true);
        tick(&mut room, &clock);
        assert!(room.zone().fight_view(who.1).is_none());
    }
}
