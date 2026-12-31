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
