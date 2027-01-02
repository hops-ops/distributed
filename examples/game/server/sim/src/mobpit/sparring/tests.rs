use super::*;

fn wait(b: &mut Bout, ticks: u16) {
    for _ in 0..ticks {
        b.step([0; 2]);
    }
}

fn from_grip(lead: usize, key: u16) -> Bout {
    let mut b = Bout::new(Mode::Versus);
    let mut inputs = [0; 2];
    inputs[lead] = GRAB;
    b.step(inputs);
    wait(&mut b, 10 + GRIP_OPEN - 1);
    inputs[lead] = key;
    b.step(inputs);
    b
}

#[test]
fn one_hit_per_punch_and_a_gap_resets_the_chain() {
    let mut b = Bout::new(Mode::Versus);
    let mut hits = Vec::new();
    for _ in 0..49 {
        b.step([LIGHT, 0]);
        if b.feedback.tick == b.tick {
            hits.push((b.feedback.action, b.feedback.points));
        }
    }
    assert_eq!(
        hits,
        [(Action::Jab, 7), (Action::Cross, 9), (Action::Hook, 13)]
    );
    assert_eq!(b.players[1].health, 71);
    b.step([LIGHT, 0]);
    wait(&mut b, 29);
    b.step([LIGHT, 0]);
    assert_eq!(b.players[0].action, Action::Jab);
}

#[test]
fn defenders_can_leave_reach_block_or_time_a_fresh_press() {
    for (start, key, outcome, damage) in [
        (0, RIGHT, ResultKind::Missed, 0),
        (0, GUARD, ResultKind::Blocked, 4),
        (9, GUARD, ResultKind::Blocked, 4),
        (10, GUARD, ResultKind::Parried, 0),
        (14, GUARD, ResultKind::Parried, 0),
        (14, EVADE, ResultKind::Evaded, 0),
    ] {
        let mut b = Bout::new(Mode::Versus);
        for tick in 0..=14 {
            b.step([HEAVY, if tick >= start { key } else { 0 }]);
        }
        assert_eq!(
            (b.feedback.kind, 100 - b.players[1].health),
            (outcome, damage)
        );
    }
}

#[test]
fn a_clinch_can_be_peeled_or_released_and_does_not_repeat_on_hold() {
    for lead in 0..2 {
        let mut b = Bout::new(Mode::Versus);
        let mut keys = [0; 2];
        keys[lead] = GRAB;
        for _ in 0..40 {
            b.step(keys);
        }
        assert_eq!(b.exchange.unwrap().action, Action::Clinch);
        keys[1 - lead] = GRAB;
        b.step(keys);
        assert_eq!(b.feedback.kind, ResultKind::Escaped);
        wait(&mut b, 16);
        assert!(b.exchange.is_none());
        let mut released = from_grip(lead, GRAB);
        wait(&mut released, 16);
        assert!(released.exchange.is_none());
        let mut timeout = from_grip(lead, 0);
        wait(&mut timeout, 106);
        assert!(timeout.exchange.is_none());
    }
}

#[test]
fn techniques_score_once_at_impact_and_release_on_the_correct_side() {
    for lead in 0..2 {
        for (key, action, damage, reverse) in [
            (LIGHT, Action::Knee, 13, false),
            (UP | LIGHT, Action::Hip, 21, true),
            (HEAVY, Action::Shoulder, 24, true),
            (DOWN | HEAVY, Action::Reap, 20, false),
            (UP | HEAVY, Action::Slam, 28, false),
        ] {
            let mut b = from_grip(lead, key);
            let left = b.facing(lead);
            assert_eq!(b.exchange.unwrap().action, action);
            let cue = action.impact().unwrap();
            wait(&mut b, cue - 1);
            assert_eq!(b.players[1 - lead].health, 100);
            b.step([0; 2]);
            assert_eq!(b.players[1 - lead].health, 100 - damage);
            wait(&mut b, action.duration() - cue + 40);
            assert_eq!(b.players[1 - lead].health, 100 - damage);
            assert_eq!(b.facing(lead), if reverse { -left } else { left });
            assert!(b.exchange.is_none());
        }
    }
}

#[test]
fn a_reversal_requires_a_new_edge_and_cannot_be_chained() {
    for first in [2, 3, 9, 10] {
        let mut b = from_grip(0, HEAVY);
        wait(&mut b, first - 1);
        for _ in first..=12 {
            b.step([0, GUARD]);
        }
        let reversed = (3..=9).contains(&first);
        assert_eq!(b.exchange.unwrap().counter, reversed);
        if reversed {
            b.step([GUARD, 0]);
            assert_eq!(b.exchange.unwrap().lead, 1);
            wait(&mut b, 70);
            assert_eq!(b.players[0].health, 80);
            assert_eq!(b.players[1].health, 100);
        }
    }
}

#[test]
fn shot_to_control_and_a_timed_bridge_change_the_owner() {
    for first in [7, 8, 34, 35] {
        let mut b = Bout::new(Mode::Versus);
        b.step([GRAB | DOWN, 0]);
        wait(&mut b, 13 + Action::Double.duration() + first - 1);
        assert_eq!(b.exchange.unwrap().action, Action::Control);
        b.step([0, GRAB]);
        let bridged = (8..=34).contains(&first);
        assert_eq!(
            b.exchange.is_some_and(|x| x.action == Action::Bridge),
            bridged
        );
        wait(&mut b, 108);
        assert!(b.exchange.is_none());
        assert_eq!(b.players[0].health, if bridged { 91 } else { 100 });
        assert_eq!(b.players[1].health, 84);
    }
}

#[test]
fn control_allows_one_follow_up_a_block_or_an_early_release() {
    for lead in 0..2 {
        let mut source = Bout::new(Mode::Versus);
        let pair = |a, b| if lead == 0 { [a, b] } else { [b, a] };
        source.step(pair(DOWN | GRAB, 0));
        wait(
            &mut source,
            13 + Action::Double.duration() + BRIDGE_OPEN - 1,
        );
        assert_eq!(source.exchange.unwrap().action, Action::Control);

        let mut released = source.clone();
        released.step(pair(GRAB, 0));
        assert!(released.exchange.is_none());
        assert!(released.players.iter().all(|p| p.action == Action::Rise));

        let mut reversed = source.clone();
        reversed.step(pair(LIGHT, GRAB));
        assert_eq!(reversed.exchange.unwrap().action, Action::Bridge);
        assert_eq!(reversed.exchange.unwrap().lead, 1 - lead);
        for (cover, kind, damage) in [(0, ResultKind::Landed, 10), (GUARD, ResultKind::Blocked, 2)]
        {
            let mut b = source.clone();
            b.step(pair(LIGHT, 0));
            assert_eq!(b.exchange.unwrap().action, Action::Ground);
            let hit = Action::Ground.impact().unwrap();
            wait(&mut b, hit - 1);
            assert_eq!(b.players[1 - lead].health, 84);
            b.step(pair(0, cover));
            assert_eq!(b.feedback.kind, kind);
            assert_eq!(b.feedback.action, Action::Ground);
            wait(&mut b, 68);
            assert!(b.exchange.is_none());
            assert_eq!(b.players[1 - lead].health, 84 - damage);
            assert!(b.players.iter().all(|p| p.action == Action::Ready));
        }
    }
}

#[test]
fn a_low_light_uses_the_body_reaction_only_after_contact() {
    for (defense, kind, reaction, hp) in [
        (0, ResultKind::Landed, Action::Fold, 89),
        (GUARD, ResultKind::Blocked, Action::Cover, 98),
    ] {
        let mut b = Bout::new(Mode::Versus);
        b.step([DOWN | LIGHT, defense]);
        assert_eq!(b.players[0].action, Action::BodyShot);
        for _ in 0..Action::BodyShot.contact().unwrap() {
            assert_ne!(b.players[1].action, Action::Fold);
            b.step([0, defense]);
        }
        assert_eq!(b.feedback.kind, kind);
        assert_eq!(b.players[1].action, reaction);
        assert_eq!(b.players[1].health, hp);
        wait(&mut b, 20);
        assert!(b.players.iter().all(|p| p.action == Action::Ready));
    }
}

#[test]
fn one_tick_cannot_award_two_grips_or_a_hit_after_interruption() {
    let mut b = Bout::new(Mode::Versus);
    b.step([GRAB, GRAB]);
    wait(&mut b, 10);
    assert_eq!(b.feedback.serial, 1);
    assert_eq!(b.exchange.unwrap().lead, b.feedback.who);
    let mut b = Bout::new(Mode::Versus);
    b.step([GRAB, LIGHT]);
    wait(&mut b, 16);
    assert!(b.exchange.is_none());
    assert_eq!(b.feedback.kind, ResultKind::Landed);
    assert_eq!(b.feedback.who, 1);
}

#[test]
fn a_fresh_guard_sprawls_against_a_shot_in_either_direction() {
    for shooter in 0..2 {
        let defender = 1 - shooter;
        for held in [false, true] {
            let mut b = Bout::new(Mode::Versus);
            for tick in 0..=13 {
                let mut input = [0; 2];
                if tick == 0 {
                    input[shooter] = DOWN | GRAB;
                }
                if held || tick == 10 {
                    input[defender] = GUARD;
                }
                b.step(input);
            }
            let pair = b.exchange.unwrap();
            if held {
                assert_eq!((pair.action, pair.lead), (Action::Double, shooter));
                continue;
            }
            assert_eq!((pair.action, pair.lead), (Action::Sprawl, defender));
            assert_eq!(b.feedback.kind, ResultKind::Reversed);
            let sign = b.facing(defender);
            wait(&mut b, Action::Sprawl.impact().unwrap() - 1);
            assert_eq!(b.players[shooter].health, 100);
            wait(&mut b, 60);
            assert_eq!(b.players[shooter].health, 94);
            assert_eq!(b.players[defender].health, 100);
            assert_eq!(b.facing(defender), sign);
            assert!(b.players.iter().all(|p| p.action == Action::Ready));
            assert!(b.exchange.is_none());
        }
    }
}

#[test]
fn a_decisive_throw_finishes_before_the_round_freezes() {
    let mut b = from_grip(1, UP | HEAVY);
    b.players[0].health = 7;
    wait(&mut b, Action::Slam.impact().unwrap());
    assert!(b.winner.is_none());
    wait(&mut b, 46);
    assert_eq!(b.winner, Some(1));
    let end = b.clone();
    b.step([u16::MAX; 2]);
    assert_eq!(b, end);
}

#[test]
fn third_identical_throw_can_be_read_in_sparring_but_training_stays_passive() {
    for mode in [Mode::Practice, Mode::Spar, Mode::Arena] {
        for choices in [[UP, UP, UP], [UP, UP, DOWN]] {
            let mut bout = Bout::new(mode);
            bout.delay_partner(40);
            let mut outcomes = vec![];
            let mut serial = 0;
            for _ in 0..600 {
                let me = bout.players[0];
                let choice = match me.action {
                    Action::Ready => GRAB,
                    Action::Reach if me.age == 3 => HEAVY | choices[outcomes.len()],
                    _ => 0,
                };
                bout.step([WRESTLE | choice, 0]);
                let e = bout.feedback;
                if e.serial == serial {
                    continue;
                }
                serial = e.serial;
                if e.action.reversible() {
                    outcomes.push(e.kind);
                    if outcomes.len() == 3 {
                        break;
                    }
                }
            }
            let counter = mode != Mode::Practice && choices[2] == UP;
            let last = if counter {
                ResultKind::Reversed
            } else {
                ResultKind::Landed
            };
            assert_eq!(
                outcomes,
                [ResultKind::Landed, ResultKind::Landed, last],
                "{mode:?} {choices:?}"
            );
        }
    }
}

#[test]
fn sparring_allows_one_final_contact_then_finishes_the_recovery_without_another_attack() {
    for (armed, attack) in [(false, HEAVY), (false, GRAB), (true, HEAVY)] {
        let mut bout = if armed {
            Bout::armed(Mode::Spar)
        } else {
            Bout::new(Mode::Spar)
        };
        bout.delay_partner(90);
        bout.players[1].health = 1;
        for tick in 0..95 {
            let keys = match tick {
                0 => attack,
                3 if attack == GRAB => UP | HEAVY,
                _ => 0,
            };
            bout.step([WRESTLE | keys, 0]);
            if bout.spar_loser().is_some() {
                break;
            }
        }
        assert_eq!(bout.spar_loser(), Some(1));
        let contact = bout.feedback;
        for _ in 0..100 {
            bout.step([WRESTLE | GRAB | HEAVY | LIGHT | RIGHT | GUARD, LIGHT]);
            assert_eq!(bout.feedback, contact);
            if bout.winner.is_some() {
                break;
            }
        }
        assert_eq!(bout.winner, Some(0));
        assert!(bout.tick - contact.tick >= 30);
        assert!(bout.players.iter().all(|p| p.action == Action::Ready));
        assert_eq!(bout.players[0].health, 100);
        let end = bout.clone();
        bout.step([LIGHT, GRAB]);
        assert_eq!(bout, end);
    }
}

#[test]
fn practice_is_safe_and_the_sparring_partner_can_finish_a_round() {
    for mode in [Mode::Practice, Mode::Counter, Mode::Spar] {
        let mut b = Bout::new(mode);
        for _ in 0..2200 {
            b.step([if mode == Mode::Practice { LIGHT } else { 0 }, 0]);
        }
        assert_eq!(b.winner, (mode == Mode::Spar).then_some(1));
        if mode != Mode::Spar {
            assert_eq!(b.players.map(|p| p.health), [100, 100]);
        }
        assert_ne!(b.feedback.serial, 0);
    }
}

#[test]
fn mixed_commands_keep_the_exchange_atomic_and_bound_the_mat() {
    let mut seed = 12345u32;
    for _ in 0..25 {
        let mut b = Bout::new(Mode::Versus);
        for _ in 0..2000 {
            let keys = std::array::from_fn(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 16) as u16
            });
            b.step(keys);
            assert!(b.players.iter().all(|p| p.x.abs() <= EDGE));
            assert!(b.gap() >= SPACE);
            if let Some(pair) = b.exchange {
                assert!(b
                    .players
                    .iter()
                    .all(|p| p.action == pair.action && p.age == pair.age));
            }
        }
    }
}

#[test]
fn equipped_actions_use_shared_specs_and_score_at_most_once() {
    for lead in 0..2 {
        for (input, action, animation, damage) in [
            (LIGHT, Action::Slash, Animation::SwordSlash, 12),
            (HEAVY, Action::Cleave, Animation::SwordCleave, 20),
            (GRAB, Action::Bash, Animation::ShieldBash, 8),
        ] {
            let mut b = Bout::armed(Mode::Versus);
            if action == Action::Bash {
                for _ in 0..3 {
                    b.step(if lead == 0 { [RIGHT, 0] } else { [0, LEFT] });
                }
            }
            let spec = action.spec(true);
            assert_eq!(spec.animation, animation);
            assert_eq!(spec.equipment, Equipment::SwordShield);
            assert_eq!(spec.hands, [HandPose::Grip; 2]);
            assert_eq!(spec.damage, damage);
            assert_eq!(spec.active, spec.contact.map(|cue| [cue, cue + 2]));
            let mut input_pair = [0; 2];
            input_pair[lead] = input;
            b.step(input_pair);
            assert_eq!(b.players[lead].action, action);
            let [first, last] = spec.active.unwrap();
            wait(&mut b, first - 1);
            assert_eq!(b.feedback.kind, ResultKind::None);
            assert_eq!(b.players[1 - lead].health, 100);
            wait(&mut b, 1);
            assert_eq!(b.feedback.kind, ResultKind::Landed);
            assert_eq!(b.feedback.action, action);
            assert_eq!(b.players[1 - lead].health, 100 - damage);
            wait(&mut b, spec.duration - first + 25);
            assert_eq!(b.feedback.serial, 1);
            assert_eq!(b.players[1 - lead].health, 100 - damage);
            assert!(last < spec.duration);
            assert!(b.exchange.is_none());
        }
    }
}

#[test]
fn held_shields_protect_and_timed_parries_open_a_counter() {
    for (key, action) in [
        (LIGHT, Action::Slash),
        (HEAVY, Action::Cleave),
        (GRAB, Action::Bash),
    ] {
        let cue = action.contact().unwrap();
        let mut held = Bout::armed(Mode::Versus);
        if action == Action::Bash {
            for _ in 0..3 {
                held.step([RIGHT, GUARD]);
            }
        }
        for tick in 0..=cue {
            held.step([if tick == 0 { key } else { 0 }, GUARD]);
        }
        if action == Action::Bash {
            assert_eq!(held.feedback.kind, ResultKind::Landed);
            assert_eq!(held.players[1].health, 100 - action.spec(true).damage);
            assert_eq!(held.players[1].action, Action::Cover);
            wait(&mut held, u16::from(action.spec(true).hit_stop));
            assert_eq!(held.players[1].action, Action::Stagger);
        } else {
            assert_eq!(held.feedback.kind, ResultKind::Blocked);
            assert_eq!(held.feedback.points, 0);
            assert_eq!(held.players[1].health, 100);
        }

        let mut timed = Bout::armed(Mode::Versus);
        if action == Action::Bash {
            for _ in 0..3 {
                timed.step([RIGHT, 0]);
            }
        }
        for tick in 0..=cue {
            timed.step([
                if tick == 0 { key } else { 0 },
                if tick == cue - 2 { GUARD } else { 0 },
            ]);
        }
        assert_eq!(timed.players[1].health, 100);
        assert_eq!(timed.feedback.kind, ResultKind::Parried);
        assert_eq!(timed.players[0].action, action);
        wait(&mut timed, u16::from(action.spec(true).parry_stop));
        assert_eq!(timed.players[0].action, Action::Stagger);
        // Throw the riposte during the opponent's recoil.
        wait(&mut timed, 4);
        timed.step([0, LIGHT]);
        wait(&mut timed, Action::Slash.contact().unwrap());
        assert_eq!(timed.feedback.kind, ResultKind::Landed);
        assert_eq!(timed.feedback.who, 1);
        assert_eq!(timed.players[0].health, 88);
    }
}

#[test]
fn weapons_connect_late_in_the_window_and_miss_at_its_end() {
    let mut start = Bout::armed(Mode::Versus);
    let spec = Action::Slash.spec(true);
    let [first, last] = spec.active.unwrap();
    // After the attack's lunge there are still 100 mm to cover.
    start.players[0].x = -950;
    start.players[1].x = 890;
    start.step([LIGHT, 0]);
    wait(&mut start, first - 1);
    start.step([0; 2]);
    assert_eq!(start.players[0].age, first);
    assert_eq!(start.feedback.kind, ResultKind::None);
    let mut missed = start.clone();
    wait(&mut missed, last - first);
    assert_eq!(missed.feedback.kind, ResultKind::Missed);
    assert_eq!(missed.feedback.serial, 1);

    start.step([0, LEFT]);
    assert_eq!(start.feedback.kind, ResultKind::None);
    start.step([0, LEFT]);
    assert_eq!(start.players[0].age, last);
    assert_eq!(start.feedback.kind, ResultKind::Landed);
    assert_eq!(start.players[1].health, 88);
    wait(&mut start, 20);
    assert_eq!(start.feedback.serial, 1);
}

#[test]
fn equipped_practice_keeps_health_and_cpu_can_finish_a_round() {
    for mode in [Mode::Practice, Mode::Counter, Mode::Spar] {
        let mut b = Bout::armed(mode);
        for _ in 0..2200 {
            b.step([if mode == Mode::Practice { LIGHT } else { 0 }, 0]);
            assert!(b.exchange.is_none());
        }
        assert_eq!(b.winner, (mode == Mode::Spar).then_some(1));
        if mode != Mode::Spar {
            assert_eq!(b.players.map(|p| p.health), [100, 100]);
        }
        assert_ne!(b.feedback.serial, 0);
    }
}

#[test]
fn a_single_weapon_cue_can_win_or_evade_a_trade() {
    let mut trade = Bout::armed(Mode::Versus);
    trade.step([LIGHT; 2]);
    wait(&mut trade, Action::Slash.contact().unwrap() + 3);
    assert_eq!(trade.feedback.serial, 1);
    assert_eq!(trade.players.map(|p| p.health), [100, 88]);

    let mut slip = Bout::armed(Mode::Versus);
    slip.step([LIGHT, 0]);
    wait(&mut slip, Action::Slash.contact().unwrap() - 1);
    slip.step([0, EVADE]);
    wait(&mut slip, 5);
    assert_eq!(slip.feedback.kind, ResultKind::Evaded);
    assert_eq!(slip.players[1].health, 100);
    assert_eq!(slip.feedback.serial, 1);
}

#[test]
fn armed_feints_cancel_only_before_commitment_and_require_a_new_light_press() {
    for (attack, input) in [
        (Action::Slash, LIGHT),
        (Action::Cleave, HEAVY),
        (Action::Bash, GRAB),
    ] {
        for defensive_key in [GUARD, EVADE] {
            let mut b = Bout::armed(Mode::Versus);
            b.step([input, 0]);
            assert!(b.players[0].can_cancel());
            let window_end = attack.spec(true).cancel_before;
            wait(&mut b, window_end - 1);
            assert!(b.players[0].can_cancel());
            let mut committed = b.clone();
            committed.step([0; 2]);
            assert!(!committed.players[0].can_cancel());
            committed.step([defensive_key, 0]);
            assert_eq!(committed.players[0].action, attack);
            b.step([defensive_key, 0]);
            assert_eq!(
                b.players[0].action,
                if defensive_key == GUARD {
                    Action::Cover
                } else {
                    Action::Slip
                }
            );
            wait(&mut b, attack.duration() + 32);
            assert_eq!(b.feedback.serial, 0);
        }
    }

    let mut b = Bout::armed(Mode::Versus);
    b.step([LIGHT, 0]);
    b.step([LIGHT | EVADE, 0]);
    for _ in 0..40 {
        b.step([LIGHT, 0]);
    }
    assert_eq!(b.feedback.serial, 0);
    assert_eq!(b.players[0].action, Action::Ready);
    b.step([0, 0]);
    b.step([LIGHT, 0]);
    assert_eq!(b.players[0].action, Action::Slash);
}

#[test]
fn hit_stop_freezes_impact_and_preserves_a_tapped_counter() {
    let mut bout = Bout::armed(Mode::Versus);
    let attack = Action::Cleave;
    for tick in 0..=attack.contact().unwrap() {
        bout.step([
            if tick == 0 { HEAVY } else { 0 },
            if tick == 13 { GUARD } else { 0 },
        ]);
    }
    assert_eq!(bout.feedback.kind, ResultKind::Parried);
    assert!(bout.players[0].resolved());
    let stop = attack.spec(true).parry_stop;
    assert_eq!(bout.hit_stop, stop);
    let contact = bout.clone();
    for i in 0..stop {
        bout.step([RIGHT, if i == 0 { LIGHT } else { 0 }]);
        assert_eq!(bout.tick, contact.tick + u32::from(i) + 1);
        assert_eq!(bout.hit_stop, stop - i - 1);
        assert_eq!(bout.feedback, contact.feedback);
        assert_eq!(bout.players.map(|p| p.x), contact.players.map(|p| p.x));
        if bout.hit_stop > 0 {
            assert_eq!(bout.players[0].action, attack);
            assert_eq!(bout.players.map(|p| p.age), contact.players.map(|p| p.age));
        }
    }
    assert_eq!(bout.players[0].action, Action::Stagger);
    bout.step([0; 2]);
    assert_eq!(bout.players[1].action, Action::Slash);
    wait(&mut bout, Action::Slash.contact().unwrap());
    assert_eq!(bout.feedback.kind, ResultKind::Landed);
    assert_eq!(bout.feedback.who, 1);
    assert_eq!(bout.players[0].health, 88);
}

#[test]
fn armed_spacing_and_expired_guard_contacts() {
    let mut bout = Bout::armed(Mode::Versus);
    assert_eq!(bout.gap(), 1500);
    for _ in 0..100 {
        bout.step([RIGHT, LEFT]);
        assert!(bout.gap() >= ARMED_SPACE);
    }
    assert_eq!(bout.gap(), ARMED_SPACE);
    bout.step([LIGHT, 0]);
    wait(&mut bout, Action::Slash.contact().unwrap());
    assert_eq!(bout.hit_stop, Action::Slash.spec(true).hit_stop);
    let health = bout.players[1].health;
    assert_eq!(health, 88);
    // Guard sampled during the pause should survive release, but the
    // interrupted fighter cannot cancel the already scored strike.
    bout.step([0, GUARD]);
    let remaining = bout.hit_stop;
    wait(&mut bout, u16::from(remaining) + 2);
    assert_eq!(bout.players[1].health, health);
    assert_eq!(bout.players[1].action, Action::Hit);
}

fn wrestle_step(b: &mut Bout, lead: usize, command: u16, defense: u16) {
    let mut inputs = [WRESTLE; 2];
    inputs[lead] |= command;
    inputs[1 - lead] |= defense;
    b.step(inputs);
}

fn wrestle_wait(b: &mut Bout, ticks: u16) {
    for _ in 0..ticks {
        b.step([WRESTLE; 2]);
    }
}

fn wrestle_duration(action: Action) -> u16 {
    action.duration() + u16::from(action.combat_spec(false, true).hit_stop)
}

fn wrestle_clinch(lead: usize) -> Bout {
    let mut b = Bout::new(Mode::Versus);
    wrestle_step(&mut b, lead, GRAB, 0);
    wrestle_wait(&mut b, Action::Reach.contact().unwrap() + GRIP_OPEN - 1);
    assert_eq!(b.exchange.unwrap().action, Action::Clinch);
    b
}

#[test]
fn wrestling_keeps_the_first_early_followup_and_its_directions() {
    for lead in 0..2 {
        for press_age in [2, 10, 11, 18, 21, 22] {
            let mut b = Bout::new(Mode::Versus);
            wrestle_step(&mut b, lead, GRAB, 0);
            let open = Action::Reach.contact().unwrap() + GRIP_OPEN;
            for age in 1..=open {
                let input = if age == press_age {
                    UP | HEAVY
                } else if age == press_age + 2 {
                    DOWN | LIGHT
                } else {
                    0
                };
                wrestle_step(&mut b, lead, input, 0);
            }
            assert_eq!(
                b.exchange.unwrap().action,
                Action::Slam,
                "press age {press_age}"
            );
            assert_eq!(b.exchange.unwrap().lead, lead);
            assert_eq!(b.players[lead].grapple_queue, 0);
            wrestle_wait(
                &mut b,
                wrestle_duration(Action::Slam) + Action::Rise.duration(),
            );
            assert_eq!(b.players[lead].action, Action::Ready);
        }
    }
    let mut b = Bout::new(Mode::Versus);
    b.players[0].x = -1800;
    b.players[1].x = 1800;
    wrestle_step(&mut b, 0, GRAB, 0);
    wrestle_wait(&mut b, 3);
    wrestle_step(&mut b, 0, UP | HEAVY, 0);
    wrestle_wait(&mut b, 40);
    assert_eq!(b.feedback.kind, ResultKind::Missed);
    assert_eq!(b.players[0].action, Action::Ready);
    assert_eq!(b.players[0].grapple_queue, 0);
}

#[test]
fn wrestling_standing_modifiers_and_directional_clinch_choices() {
    for (key, expected) in [
        (LIGHT, Action::Jab),
        (HEAVY, Action::Uppercut),
        (GRAB, Action::Reach),
        (LIGHT | MODIFIER, Action::BodyShot),
        (HEAVY | MODIFIER, Action::Lift),
        (GRAB | MODIFIER, Action::Shoot),
    ] {
        let mut b = Bout::new(Mode::Versus);
        wrestle_step(&mut b, 0, key, 0);
        assert_eq!(b.players[0].action, expected);
    }
    for lead in 0..2 {
        let forward = if lead == 0 { RIGHT } else { LEFT };
        let backward = if lead == 0 { LEFT } else { RIGHT };
        for (key, expected) in [
            (LIGHT, Action::Knee),
            (UP | LIGHT, Action::Hip),
            (forward | LIGHT, Action::Hip),
            (backward | LIGHT, Action::Hip),
            (HEAVY, Action::Shoulder),
            (UP | HEAVY, Action::Slam),
            (DOWN | HEAVY, Action::Reap),
            (forward | HEAVY, Action::Slam),
            (backward | HEAVY, Action::Reap),
            (MODIFIER | LIGHT, Action::Double),
            (MODIFIER | HEAVY, Action::Double),
        ] {
            let mut b = wrestle_clinch(lead);
            wrestle_step(&mut b, lead, key, 0);
            assert_eq!(b.exchange.unwrap().action, expected);
            if expected == Action::Double {
                wrestle_wait(&mut b, wrestle_duration(Action::Double) + BRIDGE_OPEN - 1);
                assert_eq!(b.exchange.unwrap().action, Action::Control);
                wrestle_step(&mut b, lead, HEAVY, 0);
                assert_eq!(b.exchange.unwrap().action, Action::Ground);
            }
        }
    }
}

#[test]
fn wrestling_whips_require_a_second_press_and_release_in_the_requested_direction() {
    for lead in 0..2 {
        let mut held = Bout::new(Mode::Versus);
        for _ in 0..50 {
            wrestle_step(&mut held, lead, GRAB, 0);
        }
        assert_eq!(held.exchange.unwrap().action, Action::Clinch);
        wrestle_wait(&mut held, 1);
        wrestle_step(&mut held, lead, GRAB, 0);
        assert_eq!(held.exchange.unwrap().action, Action::Whip);

        let sign = held.exchange.unwrap().sign;
        for (direction, expected) in [(0, sign), (UP, sign), (DOWN, -sign), (LEFT, -1), (RIGHT, 1)]
        {
            let mut b = wrestle_clinch(lead);
            wrestle_step(&mut b, lead, GRAB | direction, 0);
            let whip = b.exchange.unwrap();
            assert_eq!((whip.action, whip.whip_direction), (Action::Whip, expected));
            let cue = Action::Whip.impact().unwrap();
            wrestle_wait(&mut b, cue - 1);
            assert_eq!(b.feedback.kind, ResultKind::Gripped);
            wrestle_wait(&mut b, 1);
            assert_eq!(
                (b.feedback.kind, b.feedback.action, b.feedback.points),
                (ResultKind::Landed, Action::Whip, 0)
            );
            wrestle_wait(&mut b, Action::Whip.duration() - cue);
            assert_eq!(b.players.map(|p| p.health), [100; 2]);
            assert_eq!(b.facing(lead), expected);
            assert_eq!(b.gap(), 2000);
            assert!(b.exchange.is_none());
            assert!(b.players.iter().all(|p| p.action == Action::Ready));

            // Edge-constrained landing keeps the same release direction and
            // preserves separation, even when running toward the mat edge.
            let edge_pair = Exchange {
                center: EDGE * expected,
                ..whip
            };
            let landing = edge_pair.landing();
            assert_eq!(landing.other, EDGE * expected);
            assert_eq!(landing.other - landing.lead, expected * 2000);
        }
        let mut reversed = wrestle_clinch(lead);
        wrestle_step(&mut reversed, lead, GRAB | DOWN, 0);
        wrestle_wait(&mut reversed, REVERSE_OPEN - 1);
        wrestle_step(&mut reversed, lead, 0, GUARD);
        assert_eq!(reversed.feedback.kind, ResultKind::Reversed);
        assert_eq!(reversed.feedback.action, Action::Whip);
        assert_eq!(reversed.exchange.unwrap().lead, 1 - lead);
        assert!(reversed.exchange.unwrap().counter);
    }
}

#[test]
fn wrestling_defense_uses_tap_reversal_or_one_dodge_after_a_hold() {
    let mut tap = Bout::new(Mode::Versus);
    wrestle_step(&mut tap, 0, GUARD, 0);
    assert_eq!(tap.players[0].action, Action::Ready);
    wrestle_wait(&mut tap, 1);
    assert_eq!(tap.players[0].action, Action::Cover);
    assert_eq!(tap.players[0].parry, WRESTLE_REVERSAL);

    let mut hold = Bout::new(Mode::Versus);
    for _ in 0..DODGE_HOLD - 1 {
        wrestle_step(&mut hold, 0, GUARD, 0);
        assert_eq!(hold.players[0].action, Action::Ready);
    }
    wrestle_step(&mut hold, 0, GUARD, 0);
    assert_eq!(hold.players[0].action, Action::Slip);
    for _ in 0..48 {
        wrestle_step(&mut hold, 0, GUARD, 0);
    }
    assert_eq!(hold.players[0].action, Action::Ready);
    wrestle_wait(&mut hold, 1);
    assert_eq!(hold.players[0].action, Action::Ready);

    for lead in 0..2 {
        let mut b = Bout::new(Mode::Versus);
        wrestle_step(&mut b, lead, HEAVY, 0);
        wrestle_wait(&mut b, Action::Uppercut.contact().unwrap() - 1);
        wrestle_step(&mut b, lead, 0, GUARD);
        assert_eq!(b.feedback.kind, ResultKind::Parried);
        assert_eq!(b.feedback.who, 1 - lead);
    }
    let mut armed = Bout::armed(Mode::Versus);
    wrestle_step(&mut armed, 0, GUARD, 0);
    assert_eq!(armed.players[0].action, Action::Cover);
    for _ in 0..8 {
        wrestle_step(&mut armed, 0, GUARD, 0);
        assert_eq!(armed.players[0].action, Action::Cover);
    }
}

#[test]
fn wrestling_counter_across_the_full_telegraph_including_the_last_tick() {
    let contact = Action::Uppercut.contact().unwrap();
    for left in 1..=9 {
        let mut b = Bout::new(Mode::Versus);
        wrestle_step(&mut b, 0, HEAVY, 0);
        wrestle_wait(&mut b, contact - left);
        wrestle_step(&mut b, 0, 0, GUARD);
        if left > 1 {
            assert_eq!(b.players[1].parry, 9);
            assert!(!b.players[1].parry_ready());
            wrestle_wait(&mut b, left - 1);
        }
        assert_eq!(
            b.feedback.kind,
            ResultKind::Parried,
            "{left} ticks before contact"
        );
        assert_eq!(b.players[1].health, 100);
    }
    let mut b = Bout::new(Mode::Versus);
    wrestle_step(&mut b, 0, HEAVY, 0);
    wrestle_wait(&mut b, contact);
    wrestle_step(&mut b, 0, 0, GUARD);
    assert_eq!(b.feedback.kind, ResultKind::Landed);
}

#[test]
fn wrestling_state_roundtrips_with_pending_input_and_whip_direction() {
    let mut b = Bout::new(Mode::Versus);
    wrestle_step(&mut b, 0, GRAB, 0);
    wrestle_wait(&mut b, 3);
    wrestle_step(&mut b, 0, GRAB | LEFT, 0);
    let mut replay: Bout = bitcode::decode(&bitcode::encode(&b)).unwrap();
    assert_eq!(replay, b);
    wrestle_wait(&mut b, 18);
    wrestle_wait(&mut replay, 18);
    assert_eq!(b, replay);
    assert_eq!(b.exchange.unwrap().whip_direction, -1);
    let replay: Bout = bitcode::decode(&bitcode::encode(&b)).unwrap();
    assert_eq!(replay, b);
}

#[test]
fn arena_tracks_sparring_outcomes_without_owning_health() {
    let mut spar = Bout::new(Mode::Spar);
    let mut arena = Bout::new(Mode::Arena);
    // The room with no confirmed kill continues fighting, while a
    // second replay that confirms the same hit must match the spar
    // through the last tick of its dismount.
    let mut confirmed: Option<Bout> = None;
    for _ in 0..2200 {
        let playing = spar.winner.is_none();
        spar.step([WRESTLE, 0]);
        arena.step([WRESTLE, 0]);
        if playing {
            if let Some(end) = &mut confirmed {
                end.step([WRESTLE | FINISH, 0]);
            } else if spar.spar_loser().is_some() {
                confirmed = Some(arena.clone());
            }
            let matching = confirmed.as_ref().unwrap_or(&arena);
            assert_eq!(matching.feedback, spar.feedback);
            assert_eq!(matching.exchange, spar.exchange);
            assert_eq!(
                matching.players.map(|mut p| {
                    p.health = 100;
                    p
                }),
                spar.players.map(|mut p| {
                    p.health = 100;
                    p
                })
            );
        }
        assert_eq!(arena.players.map(|p| p.health), [100; 2]);
        assert!(arena.winner.is_none());
    }
    assert_eq!(spar.winner, Some(1));
    assert!(arena.feedback.serial > spar.feedback.serial);
}

#[test]
fn top_control_buffers_one_fresh_choice_but_still_loses_to_a_bridge() {
    for lead in 0..2 {
        for (attack, defense, expected) in [
            (LIGHT, 0, Some(Action::Ground)),
            (HEAVY, 0, Some(Action::Ground)),
            (GRAB, 0, None),
            (HEAVY, GRAB, Some(Action::Bridge)),
            (0, 0, Some(Action::Control)),
        ] {
            let mut b = wrestle_clinch(lead);
            wrestle_step(&mut b, lead, MODIFIER | HEAVY, 0);
            wrestle_wait(&mut b, wrestle_duration(Action::Double));
            wrestle_step(&mut b, lead, attack, 0);
            wrestle_wait(&mut b, BRIDGE_OPEN - 2);
            assert_eq!(b.exchange.unwrap().action, Action::Control);
            wrestle_step(&mut b, lead, 0, defense);
            assert_eq!(b.exchange.map(|p| p.action), expected);
        }
    }
}

#[test]
fn a_fresh_grab_after_landing_mounts_without_replaying_the_impact() {
    for lead in 0..2 {
        for (key, throw) in [(UP | HEAVY, Action::Slam), (DOWN | HEAVY, Action::Reap)] {
            let mut b = wrestle_clinch(lead);
            wrestle_step(&mut b, lead, key, 0);
            assert_eq!(b.mount_choice(), None);
            // Tapping twice before contact must not buy the continuation.
            wrestle_step(&mut b, lead, GRAB, 0);
            wrestle_wait(&mut b, throw.impact().unwrap() - 1);
            assert!(b.hit_stop > 0);
            assert_eq!(b.mount_choice(), Some(false));
            let hp = b.players[1 - lead].health;
            let mut normal = b.clone();
            let left = wrestle_duration(throw) - throw.impact().unwrap();
            wrestle_wait(&mut normal, left);
            assert_eq!(normal.players[lead].action, Action::Rise);
            // A fresh tap in the contact pause counts, in either role.
            wrestle_step(&mut b, lead, GRAB, 0);
            wrestle_wait(&mut b, left - 1);
            assert_eq!(b.players[lead].action, Action::Mount);
            assert_eq!(normal.room_positions(), b.room_positions());
            wrestle_step(&mut b, lead, LIGHT, 0);
            wrestle_wait(&mut b, Action::Mount.duration() - 1);
            assert_eq!(b.players[lead].action, Action::Control);
            assert_eq!(b.players[1 - lead].health, hp);
            wrestle_wait(&mut b, BRIDGE_OPEN - 1);
            let mut escape = b.clone();
            wrestle_step(&mut escape, lead, 0, GRAB);
            assert_eq!(escape.players[lead].action, Action::Bridge);
            wrestle_step(&mut b, lead, 0, 0);
            assert_eq!(b.players[lead].action, Action::Ground);
            wrestle_wait(&mut b, Action::Ground.impact().unwrap());
            assert_eq!(
                b.players[1 - lead].health,
                hp - Action::Ground.spec(false).damage
            );
        }
    }
}

#[test]
fn live_partner_delay_allows_the_first_grapple() {
    let mut b = Bout::new(Mode::Arena);
    b.delay_partner(40);
    b.step([WRESTLE | GRAB, 0]);
    for _ in 0..Action::Reach.contact().unwrap() {
        assert_eq!(b.players[1].action, Action::Ready);
        b.step([WRESTLE, 0]);
    }
    let pair = b.exchange.unwrap();
    assert_eq!((pair.lead, pair.action), (0, Action::Clinch));
}

#[test]
fn wrestling_stops_both_clocks_on_contact_and_keeps_a_tap_during_hit_stop() {
    for (input, action, hold) in [
        (LIGHT, Action::Jab, 1),
        (MODIFIER | LIGHT, Action::BodyShot, 2),
        (HEAVY, Action::Uppercut, 3),
    ] {
        let mut b = Bout::new(Mode::Versus);
        wrestle_step(&mut b, 0, input, 0);
        wrestle_wait(&mut b, action.contact().unwrap());
        assert_eq!(b.feedback.action, action);
        assert_eq!(b.hit_stop, hold);
        let positions = b.players.map(|p| (p.action, p.x, p.age));
        let scored = b.feedback;
        for _ in 0..hold {
            assert_eq!(b.players.map(|p| (p.action, p.x, p.age)), positions);
            wrestle_step(&mut b, 0, 0, GRAB);
            assert_eq!(b.feedback, scored);
        }
        assert_ne!(b.players[1].stopped_edges & GRAB, 0);
        wrestle_step(&mut b, 0, 0, 0);
        assert_eq!(b.players[1].stopped_edges, 0);
        assert_eq!(b.feedback, scored);
    }
    let mut pair = wrestle_clinch(0);
    wrestle_step(&mut pair, 0, UP | HEAVY, 0);
    wrestle_wait(&mut pair, Action::Slam.impact().unwrap());
    assert_eq!(pair.hit_stop, 4);
    let scored = pair.clone();
    wrestle_wait(&mut pair, 4);
    assert_eq!(pair.exchange, scored.exchange);
    assert_eq!(pair.feedback, scored.feedback);
    assert_eq!(pair.players[1].health, 72);
}

#[test]
fn field_heavies_can_feint_but_a_committed_attack_cannot() {
    for (age, input, expected) in [
        (2, GUARD, Action::Cover),
        (4, EVADE, Action::Slip),
        (4, GUARD, Action::Cover),
        (5, GUARD, Action::Uppercut),
        (6, EVADE, Action::Uppercut),
    ] {
        let mut b = Bout::new(Mode::Versus);
        wrestle_step(&mut b, 0, HEAVY, 0);
        wrestle_wait(&mut b, age);
        assert_eq!(b.players[0].can_cancel(), age < 5);
        wrestle_step(&mut b, 0, input, 0);
        assert_eq!(b.players[0].action, expected);
        wrestle_wait(&mut b, 16);
        assert_eq!(b.feedback.points > 0, age >= 5);
    }
}

#[test]
fn a_confirmed_street_hit_counts_down_to_the_first_legal_step() {
    for (first, follow, action, delay) in [
        (LIGHT, 0, Action::Jab, 3),
        (HEAVY, 0, Action::Uppercut, 6),
        (GRAB, LIGHT, Action::Knee, 5),
        (GRAB, UP | LIGHT, Action::Hip, 6),
        (GRAB, HEAVY, Action::Shoulder, 6),
        (GRAB, DOWN | HEAVY, Action::Reap, 7),
        (GRAB, UP | HEAVY, Action::Slam, 7),
    ] {
        let mut b = Bout::street(930, None, Default::default(), None);
        for tick in 0..110 {
            let keys = match tick {
                0 => first,
                3 => follow,
                _ => 0,
            };
            b.step([WRESTLE | keys, 0]);
            if b.feedback.kind == ResultKind::Landed {
                break;
            }
            assert_eq!(b.street_move_in(), None, "{action:?} before contact");
        }
        assert_eq!(b.feedback.action, action);
        for remaining in (0..=delay).rev() {
            assert_eq!(b.street_move_in(), Some(remaining), "{action:?}");
            assert_eq!(b.street_can_move(), remaining == 0);
            b.step([WRESTLE, 0]);
        }
    }
}

#[test]
fn street_chains_accept_one_fresh_press_before_during_or_after_impact() {
    for second in [None, Some(2), Some(7), Some(8), Some(10), Some(13)] {
        let mut b = Bout::street(950, None, Default::default(), None);
        let mut hits = Vec::new();
        for tick in 0..48 {
            let pressed = tick == 0 || second == Some(tick);
            let previous = b.feedback.serial;
            b.step([WRESTLE | if pressed { LIGHT } else { 0 }, 0]);
            if b.feedback.serial != previous {
                hits.push((b.feedback.action, tick));
                assert!(!b.street_can_move());
            }
            if second.is_some_and(|press| press <= tick) && b.players[0].action == Action::Jab {
                assert_eq!(b.street_move_in(), None, "the cross owns the next move");
            }
        }
        assert_eq!(hits[0], (Action::Jab, 7));
        if second.is_some() {
            assert_eq!(hits.len(), 2);
            assert_eq!(hits[1].0, Action::Cross);
            assert!(hits[1].1 <= 21);
        } else {
            assert_eq!(hits.len(), 1);
        }
    }
}

#[test]
fn a_pedestrian_covers_after_a_combination_but_can_still_be_grabbed() {
    for (follow, result) in [
        (LIGHT, ResultKind::Blocked),
        (GRAB, ResultKind::Gripped),
        (0, ResultKind::Landed),
    ] {
        let mut b = Bout::street(930, None, Default::default(), None);
        let mut hits = Vec::new();
        let mut free = false;
        let mut cover = false;
        for i in 0..75 {
            let keys = match i {
                0 | 4 | 15 => LIGHT,
                27 => follow,
                _ => 0,
            };
            b.step([WRESTLE | keys, 0]);
            if b.feedback.tick == b.tick {
                hits.push(b.feedback.kind);
            }
            cover |= b.players[1].action == Action::Cover;
            free |= b.street_can_move() && b.players[1].action == Action::Cover;
            assert_eq!(b.players[1].parry, 0);
            if hits.len() == 4 {
                break;
            }
        }
        assert_eq!(hits[..3], [ResultKind::Landed; 3]);
        assert_eq!(hits.len(), if follow == 0 { 3 } else { 4 });
        assert_eq!(hits.last(), Some(&result));
        assert!(cover);
        if follow == 0 {
            assert!(free);
            assert_eq!(b.players[1].action, Action::Ready);
        }
    }
}

#[test]
fn a_street_mount_follows_the_actual_landing_without_standing_up_or_jumping_roots() {
    for (key, action) in [(UP, Action::Slam), (DOWN, Action::Reap)] {
        for delay in [0, 6, 13] {
            let mut b = Bout::street(930, None, Default::default(), None);
            let mut down = None;
            let mut entry = None;
            for i in 0..135 {
                let before = b.room_positions();
                let keys = match i {
                    0 => GRAB,
                    3 => key | HEAVY,
                    _ if down == Some(i - delay) => GRAB,
                    _ => 0,
                };
                b.step([WRESTLE | keys, 0]);
                if b.feedback.action == action && b.feedback.tick == b.tick {
                    down = Some(i + 1);
                }
                if b.mount_choice() == Some(true) {
                    assert_eq!(b.street_move_in(), None);
                }
                if b.players[0].action == Action::Mount {
                    let tick = *entry.get_or_insert(i);
                    if i == tick {
                        let at = b.room_positions();
                        assert!((0..2).all(|j| (at[j] - before[j]).abs() < 60));
                        let earliest = if action == Action::Reap { 19 } else { 7 };
                        assert_eq!(tick - down.unwrap(), delay.max(earliest));
                    }
                    let age = action.impact().unwrap() + (tick - down.unwrap() + 1 - 2) as u16;
                    assert_eq!(b.landing_age(), age);
                }
                if b.players[0].action == Action::Control {
                    break;
                }
            }
            assert!(entry.is_some());
            assert_eq!(b.players[0].action, Action::Control);
        }
    }
}

#[test]
fn dodge_can_cancel_our_own_reach_or_release_the_grip_before_the_throw() {
    for (tick, expected) in [
        (5, Action::Slip),
        (11, Action::Break),
        (15, Action::Break),
        (20, Action::Slam),
    ] {
        let mut b = Bout::street(930, None, Default::default(), None);
        for i in 0..=tick {
            let keys = if i == 0 {
                GRAB
            } else if i == tick {
                EVADE
            } else if i == 3 {
                UP | HEAVY
            } else {
                0
            };
            b.step([WRESTLE | keys, 0]);
        }
        assert_eq!(b.players[0].action, expected);
        wait(&mut b, 7);
        assert_eq!(b.street_can_move(), expected != Action::Slam);
        assert_eq!(b.feedback.points, 0);
    }
}

#[test]
fn a_street_defender_cannot_walk_out_of_a_throw_or_their_own_rise() {
    let mut b = Bout::street(950, Some(Action::Reach), Default::default(), None);
    let mut thrown = false;
    let mut rising = false;
    for _ in 0..170 {
        b.step([WRESTLE | DOWN, 0]);
        if b.exchange.is_some() || b.players[0].action == Action::Rise {
            thrown |= b.exchange.is_some_and(|p| p.action.ends_grounded());
            rising |= b.players[0].action == Action::Rise;
            assert_eq!(b.street_move_in(), None);
        }
        if rising && b.players[0].action == Action::Ready {
            assert!(b.street_can_move());
            break;
        }
    }
    assert!(thrown && rising);
}
