//! Repeatable Mob Pit replication measurement. From examples/game/server run
//! `cargo run -p mobpit_rooms --example observer_traffic --release`.
//! Two moving players per room watch the other active neighbors in a 3×3
//! square. Compare whole-room spectators with the browser's moving focus.
//! Counts encoded Delta frames on a manual clock. No networking or saves.
use std::sync::Arc;
use std::time::Duration;

use distributed_game::authoring::GameInput;
use distributed_game::{
    ClientId, FactQueue, HostConfig, ManualClock, PlayerId, Role, TicketClaims, Viewer, ZoneHost,
};
use game_sim::mobpit::ROOM_SIZE;
use mobpit_rooms::{MobPit, PitInput, RoomConfig, DEFAULT_SEED};

#[derive(Default, Debug, PartialEq)]
struct Traffic {
    frames: usize,
    bytes: usize,
    updates: usize,
}

struct Watch {
    player: usize,
    room: usize,
    client: ClientId,
    last: Option<(f32, f32)>,
}

type Player = (usize, ClientId, PlayerId);

fn measure(focused: bool) -> Traffic {
    let clock = ManualClock::new();
    let mut rooms: Vec<_> = (0..9)
        .map(|i| {
            let zone = format!("pit.{}.{}", 697 + i % 3, 428 + i / 3);
            let config = RoomConfig::for_zone(&zone, DEFAULT_SEED).expect("room");
            let (facts, _script) = FactQueue::scripted(64);
            ZoneHost::<MobPit>::new(
                &zone,
                HostConfig::default(),
                Arc::new(clock.clone()),
                config,
            )
            .with_facts(facts)
        })
        .collect();
    let mut players: Vec<Player> = Vec::new();
    let mut watches = Vec::new();
    for room in 0..rooms.len() {
        for n in 0..2 {
            let who = format!("p{room}-{n}");
            let claims =
                TicketClaims::new(&who, rooms[room].zone_id(), u64::MAX, &who, Role::Player)
                    .with_name(&who);
            let joined = rooms[room].join(&claims, 0, "").unwrap();
            let Viewer::Player(id) = joined.viewer else {
                unreachable!()
            };
            let player = players.len();
            players.push((room, joined.client, id));
            for (other, host) in rooms.iter_mut().enumerate() {
                if room == other
                    || (other % 3).abs_diff(room % 3) > 1
                    || (other / 3).abs_diff(room / 3) > 1
                {
                    continue;
                }
                let ticket =
                    TicketClaims::new(&who, host.zone_id(), u64::MAX, &who, Role::Observer);
                let client = host.join(&ticket, 0, "").unwrap().client;
                watches.push(Watch {
                    player,
                    room: other,
                    client,
                    last: None,
                });
            }
        }
    }
    assert_eq!(watches.len(), 80);
    let mut authority = Traffic::default();
    let mut observers = Traffic::default();
    for seq in 1..=35 * 30 {
        // GameConnection sends Focus at most every 200 ms after a 25 cm move.
        if focused && seq % 6 == 1 {
            for watch in &mut watches {
                let (room, _, id) = players[watch.player];
                let (x, y) = rooms[room].zone().player_position(id).unwrap();
                let x = x + (room % 3) as f32 * ROOM_SIZE - (watch.room % 3) as f32 * ROOM_SIZE;
                let y = y + (room / 3) as f32 * ROOM_SIZE - (watch.room / 3) as f32 * ROOM_SIZE;
                if watch.last.is_none_or(|(a, b)| (a - x).hypot(b - y) >= 0.25) {
                    rooms[watch.room].observer_focus(watch.client, x, y);
                    watch.last = Some((x, y));
                }
            }
        }
        for (n, &(room, client, _)) in players.iter().enumerate() {
            let angle = ((seq as usize + n * 7) % 120) as f32 * std::f32::consts::PI / 60.;
            let input = PitInput {
                mx: (75. * angle.cos()).round() as i8,
                my: (75. * angle.sin()).round() as i8,
                buttons: PitInput::EXPLORE,
                ..Default::default()
            };
            rooms[room].push_input(client, seq, seq, &input.to_payload());
        }
        clock.advance(Duration::from_micros(33_334));
        for host in &mut rooms {
            for frame in host.advance().frames {
                let totals = match host.viewer_of(frame.client).unwrap() {
                    Viewer::Player(_) => &mut authority,
                    Viewer::Observer(_) => &mut observers,
                };
                totals.frames += 1;
                totals.bytes += frame.bytes;
                totals.updates += frame.stats.updates;
            }
            host.drain_outbound();
        }
    }
    println!("focused={focused} players {authority:?} observers {observers:?}");
    authority
}

fn main() {
    assert_eq!(measure(false), measure(true));
}
