use super::*;

fn running_helicopter() -> Test {
    let mut t = Test::board(1);
    t.advance(234, UP);
    t.advance(160, PitInput { my: 127, ..UP });
    assert!(t.s.z > 90. && speed(t.s) > 20. && t.p.surfaces.is_none());
    t
}

#[test]
fn powered_cyclic_can_flip_or_roll_from_a_fast_run_then_settle_into_hover() {
    for (command, ticks) in [
        (PitInput { my: -127, ..UP }, 121),
        (PitInput { mx: 127, ..UP }, 88),
        (PitInput { mx: -127, ..UP }, 88),
    ] {
        let mut t = running_helicopter();
        t.advance(ticks / 2, command);
        assert!(Axes::new(&t.p).up[2] < -0.90);
        t.advance(ticks - ticks / 2, command);
        t.advance(155, IDLE);
        assert!(t.p.surfaces.is_none());
        assert_eq!(t.p.phase, Phase::Running);
        assert_eq!(t.s.vz, 0.);
        assert!(speed(t.s) < 0.2 && t.s.z > 70.);
    }
}

#[test]
fn pushing_forward_on_rollout_resumes_translation_without_a_neutral_tick() {
    for (command, ticks) in [
        (PitInput { my: -127, ..UP }, 112),
        (PitInput { mx: 127, ..UP }, 86),
        (PitInput { mx: -127, ..UP }, 86),
    ] {
        let mut t = running_helicopter();
        t.advance(ticks, command);
        t.advance(183, PitInput { my: 127, ..UP });
        assert!(t.p.surfaces.is_none(), "{:?}", t.p);
        assert!(t.p.pitch < -0.35 && t.p.bank.abs() < 0.04);
        assert!(t.s.vz > 6. && indicated(&t) > 19.);
    }
}

#[test]
fn full_manual_power_extends_the_fast_run_but_release_returns_to_cruise() {
    let mut t = cruise(2, 95., 53.);
    t.advance(310, GO);
    let fast = indicated(&t);
    assert!((65. ..74.).contains(&fast), "{fast}");
    t.advance(280, IDLE);
    let level = indicated(&t);
    assert!((53. ..60.).contains(&level), "{level}");
    assert_eq!(t.s.vz, 0.);
}

#[test]
fn an_inverted_rotor_cannot_support_the_aircraft_and_recovery_costs_height() {
    let mut t = running_helicopter();
    let roll = PitInput { mx: -127, ..UP };
    t.advance(44, roll);
    let top = t.s.z;
    t.advance(47, UP);
    assert!(t.s.z < top - 10. && t.s.vz < -12. && t.p.bank.abs() > 3.1);
    t.advance(44, roll);
    t.advance(105, UP);
    assert!(t.s.z < top - 28. && t.s.vz > 6.);
    assert!(t.p.surfaces.is_none() && t.p.bank.abs() < 0.03);
    for (height, forward, input) in [
        (18., 24., roll),
        (90., 0., roll),
        (90., 24., PitInput { mx: -127, ..IDLE }),
    ] {
        let mut t = cruise(1, height, forward);
        t.advance(20, input);
        assert!(t.p.surfaces.is_none());
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn indicated(t: &Test) -> f32 {
    Wind::sample(t.s).airspeed(t.p, [t.s.vx, t.s.vy, t.s.vz])
}

#[test]
fn packed_attitudes_are_continuous_through_both_poles_and_the_roll_seam() {
    for pitch in [-FRAC_PI_2, -0.55, 0., 0.55, FRAC_PI_2] {
        for bank in [-PI, -2.3, -0.8, 0., 0.8, 2.3, PI] {
            for yaw in [-3.1, -0.7, 0., 1.4, PI] {
                let mut pilot = Pilot {
                    pitch,
                    bank,
                    yaw,
                    ..Pilot::default()
                };
                let axes = Axes::new(&pilot);
                pilot.yaw = 0.28;
                axes.store(&mut pilot);
                let decoded = Axes::new(&Pilot::read(pilot.words()));
                assert!(dot(axes.forward, decoded.forward) > 0.99999);
                assert!(dot(axes.right, decoded.right) > 0.99999);
                assert!(dot(axes.up, decoded.up) > 0.99999);
            }
        }
    }
    let mut p = Pilot {
        slot: 2,
        phase: Phase::Running,
        ..Pilot::default()
    };
    for r in -7..=7 {
        for e in -7..=7 {
            p.surfaces = Some([r, e]);
            assert_eq!(p, Pilot::read(p.words()));
        }
    }
}

#[test]
fn holding_the_elevator_flies_inside_and_outside_loops_without_a_false_stall() {
    for (input, sign) in [(UP, 1.), (DOWN, -1.)] {
        let mut t = cruise(2, 200., 53.);
        let initial = indicated(&t);
        let mut prev = Axes::new(&t.p);
        for tick in 1..=286 {
            t.advance(1, input);
            let current = Axes::new(&t.p);
            assert!(dot(prev.forward, current.forward) > 0.998);
            assert!(dot(prev.up, current.up) > 0.998);
            prev = current;
            assert!(indicated(&t) > 30.);
            assert_eq!(t.p.systems.stall, 0);
            assert_eq!(t.p.phase, Phase::Running);
            match tick {
                37 | 180 => assert!(sign * t.s.vz > 30. && speed(t.s) < 16.),
                73 => {
                    assert!(current.up[2] < -0.99 && t.s.vx < -32.);
                    assert!(sign * (t.s.z - 200.) > 60.);
                    assert!(sign * (initial - indicated(&t)) > 5.);
                }
                109 | 252 => assert!(sign * t.s.vz < -30.),
                144 | 286 => assert!(current.up[2] > 0.99 && t.s.vx > 37.),
                _ => {}
            }
        }
        t.advance(130, IDLE);
        assert_eq!(t.s.vz, 0.);
        assert!(t.p.surfaces.is_none());
    }
}

#[test]
fn roll_both_ways_and_hold_inverted_until_the_pilot_rolls_out() {
    for mx in [-127, 127] {
        let mut t = cruise(2, 190., 53.);
        let roll = PitInput { mx, ..IDLE };
        t.advance(33, roll);
        t.advance(240, IDLE);
        assert!(t.s.x > 460. && (t.s.z - 190.).abs() < 2.);
        assert!(Axes::new(&t.p).up[2] < -0.999);
        assert!(crate::mobpit::airfield::cruise(SEED, t.s, t.p, PORT).is_none());
        t.advance(33, roll);
        t.advance(90, IDLE);
        assert!(t.p.bank.abs() < 0.02 && t.p.surfaces.is_none());
        assert!(t.s.vx > 46. && t.s.vz == 0.);
        assert!(crate::mobpit::airfield::cruise(SEED, t.s, t.p, PORT).is_some());
    }
}

#[test]
fn simultaneous_or_linked_axes_change_the_trajectory() {
    let roll = PitInput { mx: 127, ..IDLE };
    let mut t = cruise(2, 200., 53.);
    t.advance(35, PitInput { pitch: 1., ..roll });
    assert!(Axes::new(&t.p).up[2] < -0.85 && t.s.z > 216. && t.s.y < -13.);
    t.advance(41, PitInput { pitch: 1., ..roll });
    t.advance(110, IDLE);
    assert!(t.s.y < -45. && (t.s.z - 200.).abs() < 5. && t.s.vx > 42.);
    for (first, second, gain) in [((72, UP), (33, roll), 1.), ((33, roll), (72, UP), -1.)] {
        let mut t = cruise(2, 200., 53.);
        for (ticks, input) in [first, second] {
            t.advance(ticks, input);
            t.advance(42, IDLE);
        }
        assert!(gain * (t.s.z - 200.) > 60.);
        assert!(t.p.bank.abs() < 0.03 && t.s.vx < -40.);
    }
}

#[test]
fn protect_the_ceiling_and_turn_inland_from_fast_inverted_flight() {
    let mut t = cruise(2, CEILING - 40., 54.);
    for _ in 0..220 {
        t.advance(1, UP);
        assert!(t.s.z < CEILING && indicated(&t) > 42.);
    }
    t.advance(25, DOWN);
    assert!(t.s.vz < -25.);
    let mut t = cruise(2, 220., 85.);
    t.s.x = TURN_BACK - 3.;
    t.p.bank = PI;
    t.p.surfaces = Some([0, 0]);
    t.advance(410, GO);
    assert!(t.s.x < TURN_BACK && t.s.vx < 0.);
    assert_eq!(t.p.phase, Phase::Running);
}

#[test]
fn a_roll_is_cancellable_and_an_inverted_aircraft_remains_vulnerable() {
    let mut t = cruise(2, 188., 53.);
    t.advance(11, PitInput { mx: 127, ..IDLE });
    t.advance(11, PitInput { mx: -127, ..IDLE });
    t.advance(40, IDLE);
    assert!(t.p.bank.abs() < 0.02 && t.p.surfaces.is_none());
    t.advance(33, PitInput { mx: -127, ..IDLE });
    t.advance(60, IDLE);
    t.advance(1, keys(PitInput::JUMP));
    t.advance(150, IDLE);
    assert!(t.p.systems.cut && t.p.systems.drive == 0 && t.s.z < 178.);
    t.advance(1, keys(PitInput::ATTACK));
    t.advance(100, GO);
    assert!(!t.p.systems.cut && t.p.bank.abs() > 3.1);
    t.s.z = 1.;
    t.s.x = 180.;
    t.s.y = 0.;
    t.advance(2, IDLE);
    assert_eq!(t.p.phase, Phase::Wreck);
}
