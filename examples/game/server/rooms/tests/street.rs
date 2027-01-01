//! Live Coppercross combat against the ordinary seeded street residents.
use std::{sync::Arc, time::Duration};

use distributed_game::{
    protocol::ServerMessage, ClientId, Clock, GameEvent, GameInput, HostConfig, ManualClock,
    Outbound, PlayerId, Role, TicketClaims, Viewer, ZoneHost,
};
use game_sim::mobpit::{
    fight::Playback,
    sparring::{Action, Bout, GRAB, GUARD, HEAVY, LIGHT, UP},
    street::{
        bays,
        crowd::{population, Traffic, Walk},
    },
    PitRoomContext,
};
use mobpit_rooms::{FightView, MobPit, PitEvent, PitInput, RoomConfig, DEFAULT_SEED};

const CITY: PitRoomContext = PitRoomContext {
    seed: DEFAULT_SEED,
    x: 20,
    y: -60,
};

type Room = ZoneHost<MobPit>;

struct Player {
    client: ClientId,
    id: PlayerId,
    seq: u32,
}

struct Street {
    room: Room,
    clock: ManualClock,
}

impl Street {
    fn new() -> Self {
        let clock = ManualClock::new();
        let zone = "pit.20.-60";
        let room = Room::new(
            zone,
            HostConfig::default(),
            Arc::new(clock.clone()),
            RoomConfig::for_zone(zone, DEFAULT_SEED).unwrap(),
        );
        Self { room, clock }
    }

    fn join(&mut self, name: &str) -> Player {
        let claims = TicketClaims::new(name, self.room.zone_id(), u64::MAX, name, Role::Player)
            .with_name(name);
        let joined = self.room.join(&claims, 0, "").unwrap();
        let Viewer::Player(id) = joined.viewer else {
            panic!("not a player");
        };
        Player {
            client: joined.client,
            id,
            seq: 0,
        }
    }

    fn tick(&mut self) -> Vec<PitEvent> {
        self.clock.advance(Duration::from_micros(33_334));
        self.room.advance();
        self.room
            .drain_outbound()
            .iter()
            .filter_map(|out| match out {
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

    fn send(&mut self, p: &mut Player, input: PitInput) -> Vec<PitEvent> {
        p.seq += 1;
        self.room
            .push_input(p.client, p.seq, p.seq, &input.to_payload());
        self.tick()
    }

    fn attempt(&mut self, p: &mut Player, target: u16, keys: u16) -> Vec<PitEvent> {
        self.send(p, command(0, target, keys, 0.))
    }

    fn play(&mut self, p: &mut Player, action: u16, keys: u16) -> Vec<PitEvent> {
        self.send(p, command(1, action, keys, 0.))
    }

    fn view(&self, target: u16) -> Option<FightView> {
        self.room
            .zone()
            .street_views()
            .into_iter()
            .find(|v| v.rival == target)
    }

    fn require_motion(&self, target: u16, events: &[PitEvent]) -> FightView {
        let view = self
            .view(target)
            .unwrap_or_else(|| panic!("target {target} not engaged: {events:?}"));
        assert_ne!(view.action, 0, "{events:?}");
        view
    }

    fn position(&self, p: &Player) -> [f32; 2] {
        self.room.zone().player_position(p.id).unwrap().into()
    }

    fn place(&mut self, p: &Player, at: [f32; 2]) {
        self.room.zone_mut().place_player(p.id, at[0], at[1]);
    }

    // Use the same seeded walkers and wall time as the room. Prefer the
    // middle of a sidewalk, far from its end or the crosswalk's traffic.
    fn residents(&self) -> Vec<(u16, Walk, [f32; 2])> {
        let traffic: Vec<_> = bays(&CITY)
            .into_iter()
            .map(|v| {
                let [vx, vy] = v.road_velocity();
                Traffic::new(v, vx, vy)
            })
            .collect();
        let seconds = self.clock.unix_ms() as f64 * 0.001;
        let mut residents: Vec<_> = population(&CITY)
            .iter_mut()
            .enumerate()
            .take(8)
            .map(|(slot, person)| {
                let w = person.walk(seconds, &traffic);
                let outward = if w.x.abs() > w.y.abs() {
                    [w.x.signum(), 0.]
                } else {
                    [0., w.y.signum()]
                };
                (slot as u16 + 1, w, outward)
            })
            .collect();
        residents.sort_by(|a, b| {
            let score = |r: &(u16, Walk, [f32; 2])| (r.1.x.abs().max(r.1.y.abs()) - 11.).abs();
            score(a).total_cmp(&score(b))
        });
        residents
    }

    fn neighbour(&mut self, p: &Player) -> (u16, [f32; 2]) {
        let (target, w, outward) = self.residents()[0];
        self.place(p, [w.x + outward[0], w.y + outward[1]]);
        (target, outward)
    }

    fn settle(&mut self, p: &mut Player, target: u16) -> FightView {
        for _ in 0..180 {
            let v = self.view(target).expect("resident still off route");
            if v.action == 0 {
                return v;
            }
            self.play(p, v.action, 0);
        }
        panic!("street action did not return control");
    }
}

fn command(mx: i8, id: u16, keys: u16, yaw: f32) -> PitInput {
    PitInput {
        buttons: PitInput::BED_ONE | PitInput::BED_TWO | PitInput::AIM | PitInput::NO_COMP,
        mx,
        shot: keys,
        delay_ms: id,
        yaw,
        ..Default::default()
    }
}

fn motion(view: &FightView) -> Bout {
    let frame = Playback::decode(&view.playback).expect("replay");
    let mut bout = frame.base.clone();
    for &keys in frame.inputs() {
        bout.step([keys, 0]);
    }
    bout
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn refusal(events: &[PitEvent], reason: u8) -> bool {
    events
        .iter()
        .any(|event| matches!(event, PitEvent::FightRefused { reason: r } if *r == reason))
}

#[test]
fn street_attacks_and_buffered_throws_release_into_normal_movement() {
    let mut street = Street::new();
    let mut p = street.join("walk-up");
    street.tick();
    assert!(street.room.zone().street_views().is_empty());
    let (target, outward) = street.neighbour(&p);

    let events = street.attempt(&mut p, target, LIGHT);
    let jab = street.require_motion(target, &events);
    assert_eq!(motion(&jab).players[0].action, Action::Jab);
    let jab_end = street.settle(&mut p, target);
    assert!(jab_end.hp < 100);
    assert_ne!(jab.owner, 0);
    assert_eq!(jab_end.owner, jab.owner);

    // Start an actual grapple at the current live positions. Send the
    // follow-up before the grip opens, then let the confirmed throw finish.
    let events = street.attempt(&mut p, target, GRAB);
    let grip = street.require_motion(target, &events);
    assert_eq!(motion(&grip).players[0].action, Action::Reach);
    street.play(&mut p, grip.action, 0);
    street.play(&mut p, grip.action, UP | HEAVY);
    let mut slam = false;
    let mut impact = false;
    for _ in 0..180 {
        let v = street.view(target).unwrap();
        if v.action == 0 {
            break;
        }
        let b = motion(&v);
        slam |= b.exchange.is_some_and(|e| e.action == Action::Slam);
        impact |= slam && v.hp < jab_end.hp;
        street.play(&mut p, v.action, 0);
    }
    let end = street.view(target).unwrap();
    assert!(
        slam && impact,
        "slam={slam}, impact={impact}, hp={}",
        end.hp
    );
    assert_eq!(end.action, 0);
    assert_eq!(end.owner, jab.owner);
    assert_eq!(street.room.zone().stats().kills, 0);

    // No leave or focus command: normal movement immediately belongs to
    // the world again, and the injured pedestrian remains a pursuer.
    let before = street.position(&p);
    let resident_before = [end.x, end.y];
    let move_away = PitInput {
        mx: (127. * outward[0]) as i8,
        my: (127. * outward[1]) as i8,
        ..Default::default()
    };
    for _ in 0..42 {
        street.send(&mut p, move_away);
    }
    assert!(distance(street.position(&p), before) > 0.9);
    let following = street.view(target).expect("resident still pursuing");
    assert_eq!(following.owner, jab.owner);
    assert!(distance([following.x, following.y], resident_before) > 0.35);
    assert_eq!(following.hp, end.hp);
}

#[test]
fn street_target_claim_rejects_invalid_and_contested_requests_and_releases_on_disconnect() {
    let mut street = Street::new();
    let mut owner = street.join("owner");
    let mut other = street.join("contender");
    street.tick();
    let (target, _) = street.neighbour(&owner);
    let events = street.attempt(&mut owner, u16::MAX, LIGHT);
    assert!(refusal(&events, 2));
    assert!(street.room.zone().street_views().is_empty());
    let events = street.attempt(&mut owner, target, GUARD);
    assert!(refusal(&events, 1));
    assert!(street.room.zone().street_views().is_empty());

    let events = street.attempt(&mut owner, target, GRAB);
    let first = street.require_motion(target, &events);
    street.place(&other, [first.x, first.y]);
    let events = street.attempt(&mut other, target, LIGHT);
    assert!(refusal(&events, 4), "{events:?}");
    assert_ne!(first.owner, 0);
    assert_eq!(street.view(target).unwrap().owner, first.owner);
    street.play(&mut other, first.action, UP | HEAVY);
    assert_eq!(street.view(target).unwrap().owner, first.owner);

    street.room.disconnect(owner.client, true);
    street.tick();
    if let Some(v) = street.view(target) {
        assert_eq!((v.owner, v.action), (0, 0));
    }
    street.play(&mut other, first.action, UP | HEAVY);
    assert!(street.view(target).is_none_or(|v| v.action == 0));
}

#[test]
fn fresh_street_arrivals_have_separate_spots_on_the_pavement_out_of_the_taxi_lanes() {
    let mut street = Street::new();
    let mut positions = Vec::new();
    for name in ["one", "two", "three", "four", "five", "six"] {
        let player = street.join(name);
        let at = street.position(&player);
        assert!(at[0].abs().min(at[1].abs()) >= 4., "in the road at {at:?}");
        assert!(
            positions.iter().all(|&p| distance(p, at) > 0.8),
            "{at:?} in {positions:?}"
        );
        positions.push(at);
    }
}

#[test]
fn an_obstructed_slam_keeps_the_safe_grip_and_never_plays_a_phantom_throw() {
    for follow_up in [0, LIGHT] {
        let mut street = Street::new();
        let mut player = street.join("grappler");
        let other = street.join("pedestrian-on-foot");
        street.tick();
        let (target, outward) = street.neighbour(&player);
        let events = street.attempt(&mut player, target, GRAB);
        let first = street.require_motion(target, &events);
        let mut blocked = false;
        for _ in 0..40 {
            let v = street.view(target).unwrap();
            let keys = if motion(&v).players[0].action == Action::Clinch {
                // Someone steps up beside the grip after the approach.
                // Neither root overlaps them, but the airborne body would.
                let [x, y] = [(v.x + v.px) * 0.5, (v.y + v.py) * 0.5];
                street.place(&other, [x - 0.80 * outward[1], y + 0.80 * outward[0]]);
                UP | HEAVY
            } else {
                0
            };
            let events = street.play(&mut player, first.action, keys);
            if refusal(&events, 5) {
                blocked = true;
                break;
            }
        }
        assert!(blocked);
        let v = street.view(target).unwrap();
        assert_eq!((v.action, v.hp), (first.action, 100));
        let grip = motion(&v).exchange.unwrap();
        assert_eq!(
            (grip.action, grip.age),
            (Action::Clinch, motion(&v).grip_open())
        );
        // A held heavy cannot start the lift later. A second refusal
        // cannot reset the grip clock or immobilize the pedestrian.
        for keys in [UP | HEAVY, 0, UP | HEAVY, 0] {
            street.play(&mut player, first.action, keys);
        }
        let still = motion(&street.view(target).unwrap()).exchange.unwrap();
        assert_eq!((still.action, still.age), (Action::Clinch, grip.age + 4));
        street.play(&mut player, first.action, follow_up);
        let current = motion(&street.view(target).unwrap());
        let next = if follow_up == LIGHT {
            Action::Knee
        } else {
            Action::Clinch
        };
        assert_eq!(current.exchange.unwrap().action, next);
        let end = street.settle(&mut player, target);
        assert_eq!(end.hp, if follow_up == LIGHT { 87 } else { 100 });
        let from = street.position(&player);
        for _ in 0..8 {
            street.send(
                &mut player,
                PitInput {
                    mx: (127. * outward[0]) as i8,
                    my: (127. * outward[1]) as i8,
                    ..Default::default()
                },
            );
        }
        assert!(distance(street.position(&player), from) > 0.35);
    }
}

#[test]
fn defeating_a_resident_has_no_world_kill_and_they_recover() {
    let mut street = Street::new();
    let mut p = street.join("knockout");
    street.tick();
    let (target, _) = street.neighbour(&p);
    let mut knockout = false;
    let mut hp = 100;
    for _ in 0..12 {
        let events = street.attempt(&mut p, target, HEAVY);
        let attack = street.require_motion(target, &events);
        assert_eq!(motion(&attack).players[0].action, Action::Uppercut);
        for _ in 0..100 {
            let v = street.view(target).unwrap();
            if v.hp == 0 && v.action != 0 {
                knockout = true;
                assert!(Playback::decode(&v.playback).unwrap().knockout.is_some());
            }
            if v.action == 0 {
                assert!(v.hp < hp, "health {} did not decrease from {hp}", v.hp);
                hp = v.hp;
                break;
            }
            street.play(&mut p, v.action, 0);
        }
        if knockout {
            break;
        }
    }
    assert!(knockout);
    assert_eq!(hp, 0);
    let down = street.view(target).unwrap();
    assert_eq!((down.owner, down.action, down.hp), (0, 0, 0));
    assert_eq!(street.room.zone().stats().kills, 0);

    street.place(&p, [down.x, down.y]);
    let events = street.attempt(&mut p, target, LIGHT);
    assert!(refusal(&events, 4));
    for _ in 0..60 {
        street.tick();
    }
    assert_eq!(street.view(target).unwrap().hp, 0);
    for _ in 0..300 {
        street.tick();
        if street.view(target).is_none() {
            break;
        }
    }
    assert!(street
        .view(target)
        .is_none_or(|v| v.owner == 0 && v.action == 0 && v.hp == 100));
}

#[test]
fn a_driver_cannot_begin_a_paired_street_attack() {
    let mut street = Street::new();
    let mut p = street.join("driver");
    street.place(&p, [0.6, 8.73]);
    street.send(
        &mut p,
        PitInput {
            buttons: PitInput::INTERACT | PitInput::EXPLORE,
            ..Default::default()
        },
    );
    let state = street.room.zone().player_state(p.id).unwrap().0;
    assert_ne!(state.drive, 0, "boarded the Coppercross car");
    let events = street.attempt(&mut p, 1, GRAB);
    assert!(refusal(&events, 1), "{events:?}");
    assert!(street.room.zone().street_views().is_empty());
    assert_ne!(street.room.zone().player_state(p.id).unwrap().0.drive, 0);
}

#[test]
fn a_second_resident_can_be_provoked_while_the_first_is_still_hostile() {
    let mut street = Street::new();
    let mut p = street.join("two-pursuers");
    street.tick();
    let residents = street.residents();
    let nearest = |target: u16, w: &Walk| {
        residents
            .iter()
            .filter(|r| r.0 != target)
            .map(|r| distance([w.x, w.y], [r.1.x, r.1.y]))
            .fold(f32::INFINITY, f32::min)
    };
    let &(first, w, outward) = residents
        .iter()
        .min_by(|a, b| nearest(a.0, &a.1).total_cmp(&nearest(b.0, &b.1)))
        .unwrap();
    street.place(&p, [w.x + outward[0], w.y + outward[1]]);
    let events = street.attempt(&mut p, first, LIGHT);
    street.require_motion(first, &events);
    let first_end = street.settle(&mut p, first);
    let (second, w, outward) = street
        .residents()
        .into_iter()
        .filter(|(target, _, _)| *target != first)
        .min_by(|a, b| {
            let dist = |w: &Walk| distance([w.x, w.y], [first_end.x, first_end.y]);
            dist(&a.1).total_cmp(&dist(&b.1))
        })
        .expect("a nearby second pedestrian");
    street.place(&p, [w.x + outward[0], w.y + outward[1]]);
    let events = street.attempt(&mut p, second, LIGHT);
    let attack = street.require_motion(second, &events);
    assert_eq!(attack.owner, first_end.owner);
    assert_eq!(street.view(first).unwrap().hp, first_end.hp);
    street.settle(&mut p, second);

    // There are no fresh attack or focus frames. Two residents retain
    // their own health and hostility, but only one can bind the player's
    // skeleton at a time. An automatic reply proves the independent AI.
    let mut replied = false;
    for _ in 0..100 {
        street.tick();
        let views = street.room.zone().street_views();
        assert_eq!(views.len(), 2);
        assert!(views.iter().all(|v| v.owner == first_end.owner));
        assert!(views.iter().filter(|v| v.action != 0).count() <= 1);
        for v in views.iter().filter(|v| v.action != 0) {
            replied |= motion(v).players[1].action != Action::Ready;
        }
        if replied {
            break;
        }
    }
    assert!(replied, "no hostile reply after losing focus");
}

#[test]
fn holding_the_initial_grab_does_not_count_as_a_second_press() {
    let mut street = Street::new();
    let mut p = street.join("held-grab");
    street.tick();
    let (target, _) = street.neighbour(&p);
    let events = street.attempt(&mut p, target, GRAB);
    let grip = street.require_motion(target, &events);
    for _ in 0..40 {
        street.play(&mut p, grip.action, GRAB);
        let view = street.view(target).expect("held grapple");
        assert_eq!(view.hp, 100);
        if view.action != 0 {
            let bout = motion(&view);
            assert_ne!(
                bout.players[0].action,
                Action::Whip,
                "held grab at tick {}",
                bout.tick
            );
        }
    }
    let view = street.view(target).unwrap();
    assert_eq!(motion(&view).exchange.unwrap().action, Action::Clinch);
}

#[test]
fn releasing_and_pressing_grab_early_buffers_a_deliberate_whip() {
    let mut street = Street::new();
    let mut p = street.join("double-tap");
    street.tick();
    let (target, _) = street.neighbour(&p);
    let events = street.attempt(&mut p, target, GRAB);
    let grip = street.require_motion(target, &events);
    street.play(&mut p, grip.action, 0);
    street.play(&mut p, grip.action, GRAB);
    let early = motion(&street.view(target).unwrap());
    assert_eq!(early.players[0].action, Action::Reach);
    assert!(early.exchange.is_none());
    let mut whipped = false;
    for _ in 0..100 {
        let view = street.view(target).unwrap();
        if view.action == 0 {
            break;
        }
        whipped |= motion(&view)
            .exchange
            .is_some_and(|e| e.action == Action::Whip);
        street.play(&mut p, view.action, 0);
    }
    assert!(whipped, "the buffered second press never produced a whip");
    let end = street.view(target).unwrap();
    assert_eq!((end.action, end.hp), (0, 100));
    assert!(end.running, "the whip must release into the street");
    let from = street.position(&p);
    let retreat = PitInput {
        mx: (-127. * end.face.cos()) as i8,
        my: (-127. * end.face.sin()) as i8,
        ..Default::default()
    };
    let mut plant = false;
    for _ in 0..50 {
        street.send(&mut p, retreat);
        let thrown = street.view(target).unwrap();
        assert_eq!(thrown.action, 0);
        if thrown.stumble > 0 {
            assert!(!thrown.running);
            assert!(distance([thrown.x, thrown.y], [end.x, end.y]) > 0.75);
            plant = true;
        }
    }
    assert!(plant);
    assert!(distance(street.position(&p), from) > 1.0);
}

#[test]
fn the_players_feet_are_free_during_an_incoming_swing_and_a_miss_costs_no_hp() {
    use game_sim::mobpit::sparring::ResultKind;
    for evade in [true, false] {
        let mut street = Street::new();
        let mut p = street.join("sidestep");
        street.tick();
        let (target, outward) = street.neighbour(&p);
        street.attempt(&mut p, target, LIGHT);
        street.settle(&mut p, target);
        for _ in 0..32 {
            if street.view(target).unwrap().mobile {
                break;
            }
            street.tick();
        }
        let incoming = street.view(target).unwrap();
        assert!(incoming.mobile);
        assert_eq!(motion(&incoming).players[1].action, Action::Uppercut);
        let initial = street.position(&p);
        let hp = street.room.zone().player_state(p.id).unwrap().1;
        let step = if evade { 127. } else { 0. };
        let away = PitInput {
            mx: (outward[0] * step) as i8,
            my: (outward[1] * step) as i8,
            ..Default::default()
        };
        let mut result = None;
        for _ in 0..48 {
            street.send(&mut p, away);
            let v = street.view(target).unwrap();
            if v.action == 0 {
                break;
            }
            let b = motion(&v);
            if b.feedback.serial != 0 {
                result = Some(b.feedback.kind);
                assert_eq!(v.mobile, evade);
            }
        }
        let after = street.room.zone().player_state(p.id).unwrap().1;
        if evade {
            assert!(distance(initial, street.position(&p)) > 1.);
            assert_eq!(result, Some(ResultKind::Missed));
            assert_eq!(after, hp);
        } else {
            assert_eq!(result, Some(ResultKind::Landed));
            assert!(after < hp);
        }
    }
}

#[test]
fn a_walker_steps_aside_when_a_player_continues_down_the_sidewalk() {
    let mut street = Street::new();
    let mut p = street.join("passing-on-foot");
    street.tick();
    let (slot, start, [dx, dy]) = street.residents()[0];
    street.place(&p, [start.x + 2.4 * dx, start.y + 2.4 * dy]);
    let mut aside = 0_f32;
    let mut closest = f32::MAX;
    for _ in 0..35 {
        street.send(
            &mut p,
            PitInput {
                mx: (-127. * dx) as i8,
                my: (-127. * dy) as i8,
                ..Default::default()
            },
        );
        if let Some(r) = street.view(slot) {
            assert_eq!((r.hp, r.owner, r.action), (100, 0, 0));
            let [x, y] = street.position(&p);
            aside = aside.max(((r.x - x) * dy - (r.y - y) * dx).abs());
            closest = closest.min(distance([x, y], [r.x, r.y]));
        }
    }
    assert!(aside > 0.75, "walker only made {aside} m of room");
    assert!(closest > 0.54, "bodies crossed at {closest} m");
    let [x, y] = street.position(&p);
    assert!((x - start.x) * dx + (y - start.y) * dy < -1.);
}

#[test]
fn a_pedestrian_yields_to_a_standing_player_without_starting_a_fight() {
    let mut street = Street::new();
    let p = street.join("passing");
    street.tick();
    let (target, w, outward) = street.residents()[0];
    let at = [w.x + outward[0] * 0.58, w.y + outward[1] * 0.58];
    street.place(&p, at);
    for _ in 0..12 {
        street.tick();
    }
    let waiting = street.view(target).expect("waiting for a clear path");
    assert_eq!((waiting.hp, waiting.owner, waiting.action), (100, 0, 0));
    assert_eq!((waiting.vx, waiting.vy), (0., 0.));
    assert!(distance(at, [waiting.x, waiting.y]) >= 0.64);
    street.place(&p, [w.x + outward[0] * 1.5, w.y + outward[1] * 1.5]);
    for _ in 0..12 {
        street.tick();
    }
    assert!(street.view(target).is_none(), "same slot back on its route");
}

#[test]
fn a_press_in_flight_can_interrupt_a_new_windup_on_the_same_target() {
    let mut street = Street::new();
    let mut p = street.join("quick-counter");
    street.tick();
    let (target, _) = street.neighbour(&p);
    street.attempt(&mut p, target, LIGHT);
    let end = street.settle(&mut p, target);
    for _ in 0..32 {
        if street.view(target).unwrap().mobile {
            break;
        }
        street.tick();
    }
    let incoming = street.view(target).unwrap();
    assert!(incoming.mobile);
    // The last displayed snapshot still had no action id. This is
    // an ordinary attack, not a Play message keyed to the new action.
    street.attempt(&mut p, target, LIGHT);
    let reply = street.view(target).unwrap();
    assert_eq!(reply.action, incoming.action);
    assert!(!reply.mobile);
    assert!(matches!(
        motion(&reply).players[0].action,
        Action::Jab | Action::Cross
    ));
    assert!(street.settle(&mut p, target).hp < end.hp);
    assert_eq!(street.room.zone().player_state(p.id).unwrap().1, 100);
}

#[test]
fn both_grip_buttons_take_five_directions_and_steer_the_landing() {
    use game_sim::mobpit::sparring::{DOWN, LEFT, RIGHT};

    for (keys, expected, side) in [
        (LIGHT, Action::Knee, 0.),
        (UP | LIGHT, Action::Hip, 0.),
        (DOWN | LIGHT, Action::Double, 0.),
        (LEFT | LIGHT, Action::Hip, 1.),
        (RIGHT | LIGHT, Action::Hip, -1.),
        (HEAVY, Action::Shoulder, 0.),
        (UP | HEAVY, Action::Slam, 0.),
        (DOWN | HEAVY, Action::Reap, 0.),
        (LEFT | HEAVY, Action::Reap, 1.),
        (RIGHT | HEAVY, Action::Slam, -1.),
    ] {
        let mut street = Street::new();
        let mut p = street.join("side-throw");
        street.tick();
        let (target, _) = street.neighbour(&p);
        let events = street.attempt(&mut p, target, GRAB);
        let first = street.require_motion(target, &events);
        street.play(&mut p, first.action, keys);
        let mut angle = first.yaw;
        let mut found = false;
        for _ in 0..60 {
            let v = street.require_motion(target, &[]);
            let delta = v.yaw - angle;
            assert!(delta.sin().atan2(delta.cos()).abs() < 0.116, "turn jumped");
            angle = v.yaw;
            if let Some(e) = motion(&v).exchange.filter(|e| e.action != Action::Clinch) {
                assert_eq!(e.action, expected, "keys {keys}");
                if e.age >= 12 {
                    let landing = if expected == Action::Hip { -1. } else { 1. };
                    let lateral = (v.yaw - first.yaw).sin() * landing;
                    assert!((side - lateral).abs() < 0.4, "{keys} directed to {lateral}");
                    found = true;
                    break;
                }
            }
            street.play(&mut p, first.action, 0);
        }
        assert!(found, "no {expected:?} for keys {keys}");
    }
}

#[test]
fn a_pedestrian_can_read_a_third_identical_throw_across_separate_grips() {
    use game_sim::mobpit::sparring::ResultKind;
    let mut street = Street::new();
    let mut p = street.join("pattern");
    street.tick();
    let (target, _) = street.neighbour(&p);
    for expected in [ResultKind::Landed, ResultKind::Landed, ResultKind::Reversed] {
        let events = street.attempt(&mut p, target, GRAB);
        let first = street.require_motion(target, &events);
        street.play(&mut p, first.action, UP | HEAVY);
        let mut result = None;
        for _ in 0..135 {
            let v = street.view(target).unwrap();
            if v.action == 0 {
                break;
            }
            let b = motion(&v);
            if b.feedback.action == Action::Slam {
                result = Some(b.feedback.kind);
            }
            street.play(&mut p, v.action, 0);
        }
        assert_eq!(result, Some(expected));
        // The standing thrower is already free. Wait for this specific
        // resident to rise before trying the same grip again.
        for _ in 0..40 {
            if street.view(target).unwrap().knockdown == 0 {
                break;
            }
            street.tick();
        }
        let v = street.view(target).unwrap();
        let [x, y] = street.position(&p);
        let d = distance([x, y], [v.x, v.y]);
        street.place(&p, [v.x + (x - v.x) / d, v.y + (y - v.y) / d]);
    }
}

#[test]
fn a_running_light_strike_passes_on_the_open_side_and_releases_the_runner() {
    for approach in [None, Some(false), Some(true)] {
        running_pass(approach);
    }
}

fn running_pass(approach: Option<bool>) {
    let mut street = Street::new();
    let mut p = street.join("runner");
    street.tick();
    let (slot, start, outward) = street.residents()[0];
    let [dx, dy] = match approach {
        None => outward,
        Some(false) => [start.yaw.cos(), start.yaw.sin()],
        Some(true) => [-start.yaw.cos(), -start.yaw.sin()],
    };
    street.place(&p, [start.x + 3. * dx, start.y + 3. * dy]);
    let forwards = PitInput {
        mx: (-127. * dx) as i8,
        my: (-127. * dy) as i8,
        ..Default::default()
    };
    for _ in 0..30 {
        street.send(&mut p, forwards);
        let (_, w, _) = street
            .residents()
            .into_iter()
            .find(|&(i, _, _)| i == slot)
            .unwrap();
        if distance(street.position(&p), [w.x, w.y]) < 1.47 {
            break;
        }
    }
    let events = street.send(&mut p, command(2, slot, LIGHT, 0.));
    let first = street.require_motion(slot, &events);
    assert_eq!(motion(&first).players[0].action, Action::Clothesline);
    let behind = motion(&first).run.unwrap().from_behind();
    if let Some(expect_rear) = approach {
        assert_eq!(behind, expect_rear);
    }
    let mut pauses = 0;
    let mut last = street.position(&p);
    for _ in 0..28 {
        let view = street.view(slot).unwrap();
        if view.action == 0 {
            break;
        }
        let b = motion(&view);
        if b.hit_stop > 0 {
            pauses += 1;
        }
        assert!(distance([view.x, view.y], [view.px, view.py]) > 0.55);
        assert_eq!(view.hp, if b.players[0].age < 9 { 100 } else { 82 });
        assert_eq!((view.face - view.yaw).cos() > 0.99, behind);
        street.play(&mut p, first.action, UP);
        let next = street.position(&p);
        assert!(distance(last, next) < 0.23);
        last = next;
    }
    assert_eq!(pauses, 3);
    let down = street.view(slot).unwrap();
    assert_eq!(down.action, 0);
    let fall = |v: &FightView| if behind { v.stumble } else { v.knockdown };
    assert!(fall(&down) > 0);
    assert_eq!((down.face - first.yaw).cos() > 0.99, behind);
    assert!((last[0] - down.x) * dx + (last[1] - down.y) * dy < -0.24);
    for _ in 0..18 {
        street.send(&mut p, forwards);
    }
    assert!(distance(last, street.position(&p)) > 1.6);
    let fallen = street.view(slot).unwrap();
    assert!(fall(&fallen) > fall(&down) && fallen.hp == 82);
    for _ in 0..32 {
        street.tick();
    }
    assert_eq!(fall(&street.view(slot).unwrap()), 0);
}

#[test]
fn a_stationary_player_cannot_ask_for_a_running_hit() {
    let mut street = Street::new();
    let mut p = street.join("standing");
    street.tick();
    let (slot, _) = street.neighbour(&p);
    let events = street.send(&mut p, command(2, slot, LIGHT, 0.));
    let first = street.require_motion(slot, &events);
    assert_eq!(motion(&first).players[0].action, Action::Jab);
}

/// Switching targets during an incoming punch must still pass ordinary
/// admission checks. Bad requests cannot be used to escape a real swing.
#[test]
fn switching_during_a_windup_checks_the_new_pedestrian_before_releasing_the_first() {
    let mut street = Street::new();
    let mut p = street.join("switching");
    street.tick();
    let (first, _) = street.neighbour(&p);
    street.attempt(&mut p, first, LIGHT);
    let old = street.settle(&mut p, first);
    for _ in 0..40 {
        if street.view(first).unwrap().mobile {
            break;
        }
        street.tick();
    }
    let reply = street.require_motion(first, &[]);
    assert!(reply.mobile);
    let (second, w, outward) = street
        .residents()
        .into_iter()
        .find(|(i, w, _)| *i != first && distance([w.x, w.y], [old.x, old.y]) > 4.)
        .unwrap();
    assert!(refusal(&street.attempt(&mut p, second, GRAB), 2));
    assert_eq!(street.require_motion(first, &[]).action, reply.action);
    street.place(&p, [w.x + outward[0], w.y + outward[1]]);
    let events = street.attempt(&mut p, second, GRAB);
    let next = street.require_motion(second, &events);
    assert_eq!(motion(&next).players[0].action, Action::Reach);
    let prev = street.view(first).unwrap();
    assert_eq!((prev.action, prev.owner, prev.hp), (0, next.owner, old.hp));
    assert_ne!(next.action, reply.action);
    street.attempt(&mut p, first, GRAB);
    assert_eq!(street.require_motion(second, &[]).action, next.action);
    assert_eq!(street.view(first).unwrap().action, 0);
}

#[test]
fn holding_a_direction_gives_back_the_motor_on_follow_through() {
    use game_sim::mobpit::sparring::{DOWN, MODIFIER};
    for (begin, choice, expected, budget) in [
        (LIGHT, 0, Action::Jab, 3),
        (HEAVY, 0, Action::Uppercut, 6),
        (MODIFIER | LIGHT, 0, Action::BodyShot, 4),
        (MODIFIER | HEAVY, 0, Action::Kick, 7),
        (GRAB, LIGHT, Action::Knee, 5),
        (GRAB, UP | LIGHT, Action::Hip, 6),
        (GRAB, HEAVY, Action::Shoulder, 6),
        (GRAB, UP | HEAVY, Action::Slam, 7),
        (GRAB, DOWN | HEAVY, Action::Reap, 7),
        (GRAB, DOWN | LIGHT, Action::Double, 17),
    ] {
        let mut street = Street::new();
        let mut p = street.join("flow");
        street.tick();
        let (slot, outward) = street.neighbour(&p);
        let events = street.attempt(&mut p, slot, begin);
        let first = street.require_motion(slot, &events);
        street.play(&mut p, first.action, choice);
        for _ in 0..96 {
            if street.require_motion(slot, &[]).hp < 100 {
                break;
            }
            street.play(&mut p, first.action, DOWN);
        }
        let hit = street.require_motion(slot, &[]);
        let b = motion(&hit);
        assert_eq!(b.feedback.action, expected);
        assert!(b.hit_stop > 0 && !b.street_can_move());
        for _ in 0..budget {
            if street.view(slot).unwrap().action == 0 {
                break;
            }
            street.play(&mut p, first.action, DOWN);
        }
        let released = street.view(slot).unwrap();
        assert_eq!(released.action, 0, "{expected:?} still holding the player");
        assert_eq!(released.hp, hit.hp);
        assert_eq!(released.knockdown > 0, expected.ends_grounded());
        assert_eq!(
            released.knockdown > game_sim::mobpit::fight::FALL_STAND_START,
            expected == Action::Double
        );
        let start = street.position(&p);
        for _ in 0..6 {
            street.send(
                &mut p,
                PitInput {
                    mx: (127. * outward[0]) as i8,
                    my: (127. * outward[1]) as i8,
                    ..Default::default()
                },
            );
        }
        assert!(
            distance(start, street.position(&p)) > 0.1,
            "{expected:?} lost movement"
        );
        if expected.ends_grounded() {
            let down = street.view(slot).unwrap();
            assert!(down.knockdown > released.knockdown);
            assert_eq!([down.x, down.y], [released.x, released.y]);
            assert!(refusal(&street.attempt(&mut p, slot, LIGHT), 1));
        }
    }
}

#[test]
fn a_fresh_stick_input_cuts_a_slam_but_a_queued_mount_keeps_the_grip() {
    use game_sim::mobpit::sparring::DOWN;
    for mount in [false, true] {
        let mut street = Street::new();
        let mut p = street.join("mount");
        street.tick();
        let (slot, outward) = street.neighbour(&p);
        street.attempt(&mut p, slot, GRAB);
        let id = street.require_motion(slot, &[]).action;
        street.play(&mut p, id, UP | HEAVY);
        for _ in 0..85 {
            if street.require_motion(slot, &[]).hp < 100 {
                break;
            }
            street.play(&mut p, id, 0);
        }
        let b = motion(&street.require_motion(slot, &[]));
        assert_eq!(b.mount_choice(), Some(false));
        if mount {
            street.play(&mut p, id, GRAB);
        }
        for _ in 0..8 {
            street.play(&mut p, id, 0);
        }
        let before = street.position(&p);
        street.send(
            &mut p,
            PitInput {
                mx: (127. * outward[0]) as i8,
                my: (127. * outward[1]) as i8,
                ..Default::default()
            },
        );
        let v = street.view(slot).unwrap();
        assert_eq!(v.hp, 72);
        if mount {
            assert_eq!(motion(&v).players[0].action, Action::Mount);
            let mut held = false;
            for _ in 0..56 {
                street.play(&mut p, id, 0);
                if motion(&street.require_motion(slot, &[])).players[0].action == Action::Control {
                    held = true;
                    break;
                }
            }
            assert!(held);
            // Backing off during top control frees the player partway
            // through the receiver's get-up. The solo clock continues it.
            for _ in 0..10 {
                street.play(&mut p, id, DOWN);
            }
            assert!(
                street.view(slot).unwrap().knockdown > game_sim::mobpit::fight::FALL_STAND_START
            );
        } else {
            assert_eq!(v.action, 0);
            assert!(v.knockdown > 0);
            assert!(distance(street.position(&p), before) > 0.01);
        }
    }
}

#[test]
fn three_light_taps_during_entry_can_finish_the_chain_or_step_out_after_two() {
    use game_sim::mobpit::sparring::{DOWN, EVADE};

    // Several taps made on the way into range can reach the room during
    // the jab, including its hit-stop. Hold and repeat are different.
    for (taps, held, change, hp) in [
        (&[2, 4][..], false, 0, 71),
        (&[2, 7], false, 0, 71),
        (&[2, 8], false, 0, 71),
        (&[2, 9], false, 0, 71),
        (&[2, 10], false, 0, 71),
        (&[2, 4, 6], false, 0, 71),
        (&[2, 4], false, DOWN, 84),
        (&[2, 4], false, GUARD, 84),
        (&[2, 4], false, EVADE, 84),
        (&[2, 4], false, HEAVY, 68),
        (&[2], false, 0, 84),
        (&[], true, 0, 93),
    ] {
        let mut street = Street::new();
        let mut p = street.join("rapid");
        street.tick();
        let (slot, _) = street.neighbour(&p);
        street.attempt(&mut p, slot, LIGHT);
        for tick in 1..60 {
            let view = street.view(slot).unwrap();
            if view.action == 0 {
                break;
            }
            let me = motion(&view).players[0];
            let keys = if held || taps.contains(&tick) {
                LIGHT
            } else if me.action == Action::Cross && me.age == 2 {
                change
            } else {
                0
            };
            street.play(&mut p, view.action, keys);
        }
        let end = street.view(slot).unwrap();
        assert_eq!(end.action, 0);
        assert_eq!(end.hp, hp, "{taps:?}, held={held}, change={change}");
    }
}

#[test]
fn a_combo_tap_just_after_release_rechecks_the_same_opponent_once() {
    for delay in [1, 5, 7] {
        let mut street = Street::new();
        let mut p = street.join("link");
        street.tick();
        let (slot, _) = street.neighbour(&p);
        street.attempt(&mut p, slot, LIGHT);
        let jab = street.require_motion(slot, &[]);
        let end = street.settle(&mut p, slot);
        assert_eq!(end.hp, 93);
        for _ in 1..delay {
            street.tick();
        }
        street.play(&mut p, jab.action, LIGHT);
        if delay > 6 {
            assert_eq!(street.view(slot).unwrap().action, 0);
            continue;
        }
        let next = street.require_motion(slot, &[]);
        assert_ne!(next.action, jab.action);
        assert_eq!(motion(&next).players[0].action, Action::Cross);
        street.play(&mut p, jab.action, HEAVY);
        assert_eq!(street.settle(&mut p, slot).hp, 84);
    }
}

#[test]
fn an_in_flight_follow_up_belongs_to_one_opening_press() {
    for batched in [false, true] {
        let mut street = Street::new();
        let mut p = street.join("early");
        street.tick();
        let (slot, _) = street.neighbour(&p);
        // Fund two inputs and exercise both legal delivery orders.
        for _ in 0..3 {
            street.tick();
        }
        let opener = ((p.seq + 1) % 65535 + 1) as u16;
        let early = command(3, opener, UP | HEAVY, 0.);
        if batched {
            p.seq += 1;
            street.room.push_input(
                p.client,
                p.seq,
                p.seq,
                &command(0, slot, GRAB, 0.).to_payload(),
            );
        } else {
            street.attempt(&mut p, slot, GRAB);
            // A stale selection from another action must do nothing.
            street.send(&mut p, command(3, opener + 1, LIGHT, 0.));
        }
        street.send(&mut p, early);
        let first = street.require_motion(slot, &[]);
        // A replay of the same sequence cannot choose a different move.
        street.send(&mut p, command(3, opener, LIGHT, 0.));
        for _ in 0..20 {
            street.play(&mut p, first.action, 0);
        }
        assert_eq!(
            motion(&street.require_motion(slot, &[])).players[0].action,
            Action::Slam
        );
        assert_eq!(street.settle(&mut p, slot).hp, 72);
        street.send(&mut p, early);
        assert_eq!(street.view(slot).unwrap().action, 0);
    }
}

#[test]
fn a_refused_opening_and_a_normal_play_both_close_early_selection() {
    let mut street = Street::new();
    let mut p = street.join("refused");
    street.tick();
    let (slot, _) = street.neighbour(&p);
    let wrong = ((p.seq + 1) % 65535 + 1) as u16;
    assert!(refusal(&street.attempt(&mut p, u16::MAX, GRAB), 2));
    street.send(&mut p, command(3, wrong, UP | HEAVY, 0.));
    assert!(street.view(slot).is_none_or(|v| v.action == 0));
    let opener = ((p.seq + 1) % 65535 + 1) as u16;
    street.attempt(&mut p, slot, GRAB);
    let id = street.require_motion(slot, &[]).action;
    street.send(&mut p, command(3, wrong, UP | HEAVY, 0.));
    street.play(&mut p, id, 0);
    street.send(&mut p, command(3, opener, UP | HEAVY, 0.));
    for _ in 0..20 {
        street.play(&mut p, id, 0);
    }
    assert_eq!(
        motion(&street.require_motion(slot, &[])).players[0].action,
        Action::Clinch
    );
}
