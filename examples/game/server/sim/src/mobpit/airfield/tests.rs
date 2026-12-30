use super::*;
use crate::mobpit::DEFAULT_SEED as SEED;

mod aerobatics;

fn keys(buttons: u16) -> PitInput {
    PitInput {
        buttons,
        ..Default::default()
    }
}
const IDLE: PitInput = PitInput {
    mx: 0,
    my: 0,
    buttons: 0,
    yaw: 0.,
    pitch: 0.,
    shot: 0,
    delay_ms: 0,
};
const UP: PitInput = PitInput { pitch: 1., ..IDLE };
const DOWN: PitInput = PitInput { pitch: -1., ..IDLE };
const GO: PitInput = PitInput { my: 127, ..IDLE };

struct Test {
    s: PitState,
    p: Pilot,
    fleet: [Stand; COUNT],
}

impl Test {
    fn new() -> Self {
        Self {
            s: spawn(1),
            p: Pilot::default(),
            fleet: HOME,
        }
    }
    fn advance(&mut self, n: usize, input: PitInput) {
        for _ in 0..n {
            let event = step(SEED, &self.fleet, &mut self.s, &mut self.p, input);
            if let Some(Change::Park(v)) = event {
                self.fleet[(v.slot - 1) as usize] = v;
            }
            if let Some(v) = self.p.vehicle(self.s) {
                self.fleet[(v.slot - 1) as usize] = v;
            }
            assert_eq!(self.p, Pilot::read(self.p.words()));
            assert_eq!(self.s, snap(self.s));
        }
    }
    fn board(slot: u8) -> Self {
        let mut t = Self::new();
        let [x, y] = HOME[(slot - 1) as usize].step();
        t.s = PitState {
            x,
            y,
            ..Default::default()
        };
        t.advance(HOLD.into(), keys(PitInput::INTERACT));
        assert_eq!(t.p.phase, Phase::Boarding, "slot {slot}");
        assert_eq!(t.p.slot, slot);
        t.advance(BOARD.into(), GO);
        assert_eq!(t.p.phase, Phase::Cold);
        assert_eq!(speed(t.s), 0.);
        t.advance(1, keys(PitInput::ATTACK));
        assert_eq!(t.p.phase, Phase::Running);
        t
    }
}

#[test]
fn a_blocked_step_prevents_shutdown_or_reverses_the_climb_down() {
    for slot in [1, 2] {
        let mut t = Test::board(slot);
        t.advance(92, IDLE);
        let clear = t.p.exit_point(SEED, t.s, &t.fleet).unwrap();
        let neighbour = t.fleet[3];
        // The tip of another aircraft's tail is alongside the door.
        let obstruction = Stand {
            x: clear[0] + 4.1,
            y: clear[1],
            ..neighbour
        };
        t.fleet[3] = obstruction;
        let hold = keys(PitInput::INTERACT);
        assert!(t.p.exit_point(SEED, t.s, &t.fleet).is_none());
        t.advance(18, hold);
        assert_eq!(t.p.phase, Phase::Running);
        assert_eq!(t.p.ticks, 0);
        t.fleet[3] = neighbour;
        t.advance(1, IDLE);
        t.advance(HOLD.into(), hold);
        assert_eq!(t.p.phase, Phase::Stopping);
        t.fleet[3] = obstruction;
        t.advance(52, IDLE);
        assert_eq!(t.p.phase, Phase::Cold);
        t.fleet[3] = neighbour;
        t.advance(usize::from(HOLD + BOARD), hold);
        assert_eq!(t.p.phase, Phase::Exiting);
        let progress = t.p.boarding();
        t.fleet[3] = obstruction;
        t.advance(1, hold);
        assert_eq!(t.p.phase, Phase::Boarding);
        assert!((t.p.boarding() - progress).abs() < 1e-6);
        assert!(t.fleet[usize::from(slot - 1)].occupied);
        t.fleet[3] = neighbour;
        t.advance(90, hold);
        assert_eq!(t.p.phase, Phase::Cold);
        t.advance(1, IDLE);
        // The cold engine spends one tick in Stopping.
        t.advance(usize::from(HOLD + 1 + BOARD), hold);
        assert_eq!(t.p.phase, Phase::Walk);
        assert!((t.s.x - clear[0]).abs() < 0.02 && (t.s.y - clear[1]).abs() < 0.02);
    }
}

#[test]
fn one_hold_cannot_open_the_door_twice() {
    let hold = keys(PitInput::INTERACT);
    let mut t = Test::new();
    let [x, y] = HOME[0].step();
    t.s = PitState {
        x,
        y,
        ..Default::default()
    };
    t.advance(184, hold);
    assert_eq!(t.p.phase, Phase::Cold);
    t.advance(1, IDLE);
    t.advance(178, hold);
    assert_eq!(t.p, Pilot::default());
    assert!(!t.fleet[0].occupied);
    t.advance(1, IDLE);
    t.advance(HOLD.into(), hold);
    assert_eq!(t.p.phase, Phase::Boarding);
}

#[test]
fn only_a_continuous_hold_beside_the_cabin_claims_a_seat() {
    let mut t = Test::new();
    let hold = keys(PitInput::INTERACT);
    t.advance(100, hold);
    assert_eq!(t.p, Pilot::default());
    for v in HOME {
        let [x, y] = v.local(0., -1.5);
        t.s = PitState {
            x,
            y,
            ..Default::default()
        };
        t.advance(20, hold);
        assert_eq!(t.p, Pilot::default());
        let [x, y] = v.step();
        t.s = PitState {
            x,
            y,
            ..Default::default()
        };
        t.advance((HOLD - 1).into(), hold);
        t.advance(1, IDLE);
        t.advance(3, hold);
        assert_eq!(t.p.phase, Phase::Walk);
        t.fleet[usize::from(v.slot - 1)].occupied = true;
        t.advance(30, hold);
        assert_eq!(t.p, Pilot::default());
    }
}

#[test]
fn both_front_doors_can_be_reached_from_every_spawn_without_walking_through_a_hull() {
    for id in 0..3 {
        for (slot, mx) in [(1, -90), (2, 90)] {
            let mut t = Test::new();
            t.s = spawn(id);
            t.advance(72, PitInput { mx, my: 90, ..IDLE });
            t.advance(4, IDLE);
            assert_eq!(
                nearby(t.s, &HOME).map(|v| v.slot),
                Some(slot),
                "{id} {slot} {:?}",
                t.s
            );
            t.advance(30, GO);
            assert!(t.s.y < -0.4);
        }
    }
}

#[test]
fn helicopter_spools_climbs_hovers_banks_then_parks_where_it_landed() {
    let mut t = Test::board(1);
    t.advance(54, UP);
    assert!(t.s.grounded());
    t.advance(88, UP);
    assert!(t.s.z > 12.);
    t.advance(60, IDLE);
    assert!(t.s.vz.abs() < 0.1);
    let z = t.s.z;
    t.advance(45, keys(PitInput::INTERACT));
    assert!((t.s.z - z).abs() < 0.05 && t.p.phase == Phase::Running);
    t.advance(42, GO);
    assert!(speed(t.s) > 5. && t.p.pitch < -0.2);
    t.advance(160, IDLE);
    assert!(speed(t.s) < 0.25, "{:?}", t.s);
    t.advance(260, DOWN);
    assert!(
        t.s.grounded() && t.p.phase == Phase::Running,
        "{:?} {:?}",
        t.s,
        t.p
    );
    let stop = t.s;
    t.advance(138, keys(PitInput::INTERACT));
    assert_eq!(t.p.phase, Phase::Walk);
    let stand = t.fleet[0];
    assert_eq!((stop.x, stop.y), (stand.x, stand.y));
    assert!(!stand.occupied);
    t.advance(1, IDLE);
    t.advance(12, keys(PitInput::INTERACT));
    assert_eq!(t.p.phase, Phase::Boarding);
}

#[test]
fn plane_needs_airspeed_to_rotate_and_can_flare_brake_and_shut_down() {
    let mut t = Test::board(2);
    t.advance(90, UP);
    assert_eq!(speed(t.s), 0.);
    t.advance(85, GO);
    assert!(t.s.grounded() && speed(t.s) > 4.);
    t.advance(48, PitInput { pitch: 1., ..GO });
    assert!(t.s.z > 1. && t.s.x > 25., "{:?} {:?}", t.s, t.p);
    t.advance(20, PitInput { my: -127, ..IDLE });
    t.advance(11, PitInput { my: -127, ..DOWN });
    assert!(t.s.vz < 0.);
    for _ in 0..160 {
        if t.s.z < 1.6 {
            break;
        }
        t.advance(
            1,
            PitInput {
                pitch: -0.22,
                my: -127,
                ..IDLE
            },
        );
    }
    assert!(
        (0. ..1.6).contains(&t.s.z) && !t.s.grounded(),
        "flare point {:?}",
        t.s
    );
    for _ in 0..170 {
        if t.s.grounded() {
            break;
        }
        t.advance(
            1,
            PitInput {
                pitch: -0.065,
                my: -127,
                ..IDLE
            },
        );
    }
    assert!(
        t.s.grounded() && t.p.phase == Phase::Running,
        "{:?} {:?}",
        t.s,
        t.p
    );
    t.advance(175, PitInput { my: -127, ..IDLE });
    assert!(speed(t.s) < 0.01);
    assert!((40. ..432.).contains(&t.s.x));
    t.advance(130, keys(PitInput::INTERACT));
    assert_eq!(t.p.phase, Phase::Walk);
}

#[test]
fn bank_turns_the_plane_and_stall_lowers_the_nose() {
    let mut t = Test::board(2);
    t.advance(205, PitInput { pitch: 1., ..GO });
    assert!(t.s.z > 16.);
    t.advance(51, PitInput { mx: 127, ..IDLE });
    assert!(t.p.bank > 0.7 && t.p.yaw < -0.3);
    t.s.z = 180.;
    t.s.vx = 8.;
    t.s.vy = 0.;
    t.p.power = 0;
    t.advance(11, UP);
    assert!(t.s.vz < 0. && t.p.pitch < 0.);
}

#[test]
fn an_impact_returns_the_pilot_on_foot() {
    let mut t = Test::board(3);
    t.s.z = 1.0;
    t.s.vz = -12.;
    t.s.air = 1;
    t.advance(4, IDLE);
    assert_eq!(t.p.phase, Phase::Wreck);
    t.advance(RESCUE.into(), IDLE);
    assert_eq!(t.p.phase, Phase::Walk);
    assert_eq!(t.s, spawn(3));
}

#[test]
fn ordinary_positions_keep_their_exact_wire_precision() {
    for (old, new) in [
        (super::super::POS, POSITION),
        (arena::VEL, VELOCITY),
        (super::super::HEIGHT, ELEVATION),
    ] {
        for i in -10000..10000 {
            let v = arena::snap(old, i as f32 * 0.003221);
            assert_eq!(v, arena::snap(new, v));
        }
    }
}

#[test]
fn heading_error_stays_below_one_wire_step() {
    for i in -31416..=31416 {
        let a = i as f32 / 10000.;
        let (s, c) = direction(a);
        assert!((s - a.sin()).abs() + (c - a.cos()).abs() < 0.00001);
    }
}

#[test]
fn keyboard_climb_and_reduced_power_descent_fit_the_strip() {
    for altitude in [3., 8., 12., 18.] {
        let mut t = Test::board(2);
        for _ in 0..250 {
            t.advance(1, PitInput { pitch: 1., ..GO });
            if t.s.z >= altitude {
                break;
            }
        }
        assert!(t.s.z >= altitude);
        let start = t.s;
        let mut touchdown = None;
        for _ in 0..550 {
            t.advance(1, PitInput { my: -127, ..DOWN });
            assert_eq!(
                t.p.phase,
                Phase::Running,
                "from {start:?} to {:?} {:?}",
                t.s,
                t.p
            );
            if t.s.grounded() {
                touchdown.get_or_insert(t.s);
                if speed(t.s) < 0.05 {
                    break;
                }
            }
        }
        assert!(
            touchdown.is_some_and(|at| at.x > start.x && at.x < t.s.x),
            "expected rollout between {start:?} and {:?}",
            t.s
        );
        assert!(t.s.grounded() && speed(t.s) < 0.05 && t.s.x < 432.);
    }
}

#[test]
fn neutral_controls_hold_altitude_after_climb_or_descent() {
    for slot in [1, 2] {
        for climb in [-9., 9.] {
            let mut t = Test::board(slot);
            t.s.z = 200.;
            t.s.vz = climb;
            t.s.air = 1;
            t.s.vx = if slot == 1 { 0. } else { 45. };
            t.p.rpm = FULL;
            t.p.power = FULL;
            t.advance(160, IDLE);
            assert_eq!(t.s.vz, 0., "{slot} {climb} {:?}", t.s);
            let height = t.s.z;
            t.advance(270, IDLE);
            assert_eq!(height, t.s.z);
        }
    }
}

#[test]
fn a_straight_departure_rolls_back_inland_before_the_edge() {
    for (slot, speed_out) in [(1, 27.), (2, 56.), (2, 74.)] {
        let mut t = Test::board(slot);
        t.s = PitState {
            x: TURN_BACK - 2.,
            z: 250.,
            vx: speed_out,
            air: 1,
            ..Default::default()
        };
        t.p.yaw = 0.;
        t.p.power = FULL;
        t.p.rpm = FULL;
        let mut turned = false;
        for _ in 0..330 {
            t.advance(1, GO);
            assert_eq!(t.p.phase, Phase::Running, "{:?}", t.s);
            assert!(t.s.x < LIMIT);
            if t.s.x < TURN_BACK - 20. && t.s.vx < 0. {
                turned = true;
                break;
            }
        }
        assert!(turned, "{slot}: {:?} {:?}", t.s, t.p);
    }
}

#[test]
fn a_pilot_can_cross_the_channel_land_and_walk_away() {
    let mut t = Test::board(2);
    for _ in 0..360 {
        if t.s.z >= 52. {
            break;
        }
        t.advance(1, PitInput { pitch: 1., ..GO });
    }
    for _ in 0..1500 {
        if t.s.x >= 1900. {
            break;
        }
        t.advance(1, IDLE);
    }
    assert!(t.s.x >= 1900. && t.s.z >= 52., "{:?}", t.s);
    let mut touchdown = None;
    for _ in 0..680 {
        let elevator = if t.s.x < 2020. { 0. } else { -1. };
        t.advance(
            1,
            PitInput {
                pitch: elevator,
                my: -127,
                ..IDLE
            },
        );
        assert_eq!(t.p.phase, Phase::Running, "{:?} {:?}", t.s, t.p);
        if t.s.grounded() {
            touchdown.get_or_insert(t.s);
            if speed(t.s) < 0.1 {
                break;
            }
        }
    }
    let wheels = touchdown.expect("wheels on the new deck");
    assert!(
        wheels.x >= islands::EAST[0] && t.s.x < islands::EAST[2],
        "{wheels:?} {:?}",
        t.s
    );
    assert_eq!(t.s.z, islands::EAST_HEIGHT);
    t.advance(135, keys(PitInput::INTERACT));
    assert_eq!(t.p, Pilot::default());
    assert_eq!(nearby(t.s, &t.fleet).unwrap().slot, 2);
    t.advance(48, DOWN_WALK);
    assert!(
        t.s.y < -4. && t.s.z == islands::EAST_HEIGHT,
        "{wheels:?} {:?}",
        t.s
    );
}

const DOWN_WALK: PitInput = PitInput { my: -127, ..IDLE };

#[test]
fn repeated_contacts_across_all_terrain_bands_match_the_unsampled_surface() {
    let mut terrain = islands::patch(SEED);
    for i in -islands::WEST..=islands::OUTER {
        let east = islands::easting(i);
        let north = if i % 2 == 0 { 1404. } else { -72. };
        for (dx, dy) in [(-0.1, 0.3), (0., 0.), (0.3, 1.1), (6.2, -3.1), (-0.1, 0.3)] {
            let (x, y) = (east + dx, north + dy);
            assert_eq!(terrain(x, y), islands::terrain(SEED, x, y));
        }
    }
}

#[test]
fn grid_transitions_and_landing_sites_match_the_same_terrain() {
    for seed in [0, SEED, u32::MAX] {
        for i in -islands::OUTER + 1..islands::OUTER {
            let x = islands::axis(i);
            for y in [-2214., -28. * 6., 11. * 6., 1818.] {
                assert_eq!(islands::post(seed, x, y), islands::terrain(seed, x, y));
            }
        }
        for i in -islands::WEST + 46..=-islands::OUTER {
            let x = islands::easting(i);
            assert_eq!(islands::west_post_index(x), (i + islands::WEST) as usize);
            for y in [0., 864., 1620., 1836.] {
                assert_eq!(islands::post(seed, x, y), islands::terrain(seed, x, y));
            }
        }
        for rect in [
            islands::STRIP,
            islands::NORTH,
            islands::EAST,
            islands::west::BREAKWATER,
            islands::west::COPPERCROSS,
            islands::west::TAXI,
            islands::west::RAMP,
        ] {
            let [l, b, r, t] = rect;
            let elevation = islands::terrain(seed, l, b);
            for x in [l, (l + r) * 0.5, r] {
                for y in [b, (b + t) * 0.5, t] {
                    assert!((islands::terrain(seed, x, y) - elevation).abs() < 0.001);
                }
            }
        }
        for [x, y, z] in [islands::LIGHTHOUSE, islands::RIDGE] {
            assert_eq!(islands::terrain(seed, x, y), z);
            assert!(!islands::solid(seed, x, y, z, 5.));
        }
    }
}

#[test]
fn encoded_flight_commands_match_prediction_including_neutral_trim() {
    use distributed_game::GameInput;
    for slot in [1, 2] {
        let mut local = Test::board(slot);
        let mut room = Test::board(slot);
        for tick in 0..812 {
            let input = match (slot, tick) {
                (1, 0..=181) => UP,
                (2, 0..=239) => PitInput { pitch: 1., ..GO },
                (2, 380..=522) => UP,
                (2, 555..=587) => PitInput { mx: -127, ..GO },
                (2, 684..=754) => PitInput {
                    mx: 86,
                    pitch: 0.737,
                    yaw: 0.114,
                    ..GO
                },
                (_, 300..=312) => PitInput {
                    pitch: -0.6713,
                    yaw: 0.3145,
                    ..IDLE
                },
                _ => IDLE,
            };
            let decoded = PitInput::from_payload(&input.to_payload()).unwrap();
            local.advance(1, input);
            room.advance(1, decoded);
            assert_eq!(
                (local.s, local.p),
                (room.s, room.p),
                "{slot} at {tick} {decoded:?}"
            );
        }
    }
}

fn cruise(slot: u8, z: f32, speed: f32) -> Test {
    let mut t = Test::board(slot);
    t.s.x = 45.;
    t.s.y = 0.;
    t.s.z = z;
    t.s.vx = speed;
    t.s.air = 1;
    t.p.yaw = 0.;
    t.p.rpm = FULL;
    t.p.power = if slot == 1 { 115 } else { FULL };
    t.p.systems.drive = FULL;
    t
}

#[test]
fn showers_cover_the_water_and_clear_each_approach() {
    for [x, y, w, h] in Wind::SHOWERS {
        assert_eq!(Wind::rain(x, y), 1.);
        assert_eq!(Wind::rain(x + w, y), 0.);
        assert_eq!(Wind::rain(x, y - h), 0.);
        assert!(Wind::rain(x + 0.5 * w, y) > 0.76);
        assert!(Wind::rain(x, y - 0.98 * h) < 0.01);
        for i in 0..40 {
            let wind = Wind::at(x, y, 12. * i as f32);
            assert!(wind.up.abs() < 2.9 && wind.east.abs() < 7.3 && wind.north.abs() < 6.);
        }
    }
    for [x, y, _] in [islands::LIGHTHOUSE, islands::RIDGE, [0.; 3]] {
        assert_eq!(Wind::rain(x, y), 0.);
    }
    for [a, b, c, d] in [
        islands::EAST,
        islands::NORTH,
        islands::west::BREAKWATER,
        islands::west::COPPERCROSS,
    ] {
        assert_eq!(Wind::rain(a, b) + Wind::rain(c, d), 0.);
    }
}

#[test]
fn one_air_mass_changes_runway_roll_cross_track_drift_and_indicated_speed() {
    let wind = Wind::at(0., 0., 0.);
    let head = wind.indicated(Kind::Plane, 16., 0., 0.);
    let tail = wind.indicated(Kind::Plane, -16., 0., PI);
    assert!(head > LIFTOFF && tail < LIFTOFF);
    let mut upwind = cruise(2, 0., 16.);
    upwind.s.air = 0;
    let mut downwind = cruise(2, 0., -16.);
    downwind.s.air = 0;
    downwind.p.yaw = PI;
    upwind.advance(5, UP);
    downwind.advance(5, UP);
    assert!(!upwind.s.grounded() && downwind.s.grounded());
    let mut crossing = cruise(2, 150., 45.);
    crossing.s.y = 190.;
    crossing.advance(60, IDLE);
    assert!(
        crossing.s.y > 192. && crossing.p.yaw.abs() < 0.01,
        "{:?}",
        crossing.s
    );
}

#[test]
fn the_rotor_carries_energy_through_a_power_loss_and_flare() {
    let mut t = cruise(1, 46., 0.);
    t.advance(1, keys(PitInput::JUMP));
    assert!(t.p.systems.cut && t.p.rpm > 225);
    for _ in 0..360 {
        if t.s.z < 3.8 {
            break;
        }
        t.advance(1, DOWN);
    }
    assert!(
        t.p.systems.drive == 0 && t.p.rpm > 186 && t.s.vz < -4.,
        "{:?} {:?}",
        t.s,
        t.p
    );
    let stored = t.p.rpm;
    let before = t.s.vz;
    t.advance(12, UP);
    assert!(t.s.vz > before && t.p.rpm < stored, "{:?} {:?}", t.s, t.p);
    for _ in 0..55 {
        if t.s.grounded() {
            break;
        }
        t.advance(1, IDLE);
    }
    assert!(
        t.s.grounded() && t.p.phase == Phase::Running && t.p.systems.damage == 0,
        "{:?} {:?}",
        t.s,
        t.p
    );
}

#[test]
fn the_plane_can_windmill_glide_and_restart_without_releasing_the_pilot() {
    let mut t = cruise(2, 155., 44.);
    t.advance(1, keys(PitInput::JUMP));
    t.advance(94, IDLE);
    assert!(t.s.z < 154. && t.s.vz < -1.);
    assert!(t.p.systems.cut && t.p.systems.drive == 0 && t.p.rpm > 0);
    t.advance(1, keys(PitInput::ATTACK));
    t.advance(120, GO);
    assert!(!t.p.systems.cut && t.p.systems.drive == FULL && t.s.vz == 0.);
    assert_eq!(t.p.phase, Phase::Running);
    assert!(t.fleet[1].occupied);
}

#[test]
fn high_angle_of_attack_can_stall_a_fast_wing_and_recover() {
    let mut t = cruise(2, 210., 39.);
    t.s.vz = -11.;
    t.p.pitch = 0.39;
    t.advance(6, UP);
    assert!(
        t.p.systems.stall > 40 && t.s.vx > LIFTOFF,
        "{:?} {:?}",
        t.s,
        t.p
    );
    t.advance(15, DOWN);
    t.advance(120, GO);
    assert_eq!(t.p.systems.stall, 0);
    assert_eq!(t.s.vz, 0.);
}

#[test]
fn a_forced_descent_onto_a_hangar_cannot_strand_a_pilot_above_the_field() {
    let hangar = islands::HANGARS[0];
    // Loss of power in a hover and a stalled wing just above the roof.
    for (slot, height, speed, sink, input) in [
        (1, 4., 0., 0., keys(PitInput::JUMP)),
        (2, 0.05, 1., -2., IDLE),
    ] {
        let mut t = cruise(slot, hangar.height + height, speed);
        [t.s.x, t.s.y] = hangar.center;
        t.s.vz = sink;
        t.advance(1, input);
        for _ in 0..60 {
            t.advance(1, IDLE);
            assert!(t.s.z + 0.001 >= hangar.height);
        }
        assert_eq!(t.p.phase, Phase::Wreck);
        assert!(t.s.grounded() && (t.s.z - hangar.height).abs() < 0.001);
        t.advance(180, IDLE);
        assert_eq!(t.p.phase, Phase::Walk, "{:?} {:?}", t.s, t.p);
        assert_eq!(t.s, spawn(u32::from(slot)));
    }
}

#[test]
fn a_powered_helicopter_can_lift_clear_after_a_gentle_roof_contact() {
    let hangar = islands::HANGARS[0];
    let mut t = cruise(1, hangar.height + 0.025, 0.);
    [t.s.x, t.s.y] = hangar.center;
    t.s.vz = -1.1;
    t.advance(1, DOWN);
    assert_eq!(t.s.vz, 0.);
    assert!(t.s.z >= hangar.height && !t.s.grounded());
    t.advance(42, UP);
    assert_eq!(t.p.phase, Phase::Running);
    assert!(
        t.s.z > hangar.height + 5. && !t.p.systems.cut,
        "{:?} {:?}",
        t.s,
        t.p
    );
}

#[test]
fn gusting_past_a_windsock_checks_the_whole_disk_at_its_banked_height() {
    let [pole_x, pole_y, ground] = islands::SOCKS[0];
    assert_eq!(islands::wreck_surface(SEED, pole_x, pole_y), ground);
    let mut fast = cruise(1, 2., 20.);
    fast.s.x = pole_x - 5.5;
    fast.s.y = pole_y;
    fast.advance(1, IDLE);
    assert_eq!(fast.p.phase, Phase::Wreck);
    for (forward, right, z, pitch, bank, hit) in [
        (4.83, 0., 2., 0., 0., true),
        (5.36, 0., 2., 0., 0., false),
        (3.18, 3.86, 2., 0., 0., true),
        (4., 4., 2., 0., 0., false),
        (4., 0., 4.64, 0., 0., false),
        (4., 0., 4.64, -0.28, 0., true),
        (0., 4., 4.64, 0., 0.28, true),
        (0., 4., 4.64, 0., -0.28, false),
    ] {
        let mut t = cruise(1, z, 0.);
        t.s.x = pole_x - forward;
        t.s.y = pole_y + right;
        t.p.pitch = pitch;
        t.p.bank = bank;
        t.advance(1, IDLE);
        assert_eq!(t.p.phase, Phase::Running);
        assert_eq!(t.p.systems.cut, hit, "{forward} {right} {z} {pitch} {bank}");
        assert_eq!(t.p.systems.damage > 0, hit);
        assert_eq!(t.p.rpm < FULL, hit);
    }
}

#[test]
fn two_helicopters_cannot_hover_through_one_anothers_blades() {
    for (offset, dz, hit) in [(10.2, 0., true), (10.5, 0., false), (10.2, 1., false)] {
        let mut t = cruise(1, 82., 0.);
        t.fleet[2] = Stand {
            x: t.s.x,
            y: t.s.y + offset,
            z: t.s.z + dz,
            heading: 0.,
            occupied: true,
            ..HOME[2]
        };
        t.advance(1, IDLE);
        assert_eq!(t.p.systems.cut, hit);
        if hit {
            let rpm = t.p.rpm;
            t.advance(1, IDLE);
            assert!(
                t.p.rpm.abs_diff(rpm) < 7,
                "a single hit cannot drain the rotor twice"
            );
        }
    }
}

#[test]
fn a_pole_can_clip_the_inner_wing_between_the_hull_and_tip() {
    let [x, y, _] = islands::SOCKS[0];
    let mut t = cruise(2, 3., 24.);
    t.s.x = x - 24. * DT;
    t.s.y = y + 2.54;
    t.advance(1, IDLE);
    assert_eq!(t.p.phase, Phase::Running);
    assert!(t.p.systems.cut && t.p.systems.damage > 0 && t.p.bank < -0.08);
}

#[test]
fn a_hard_touchdown_stays_on_site_with_the_engine_out_until_stopped() {
    for (slot, speed) in [(1, 0.), (2, 21.)] {
        let mut t = cruise(slot, 0.08, speed);
        t.s.vz = -6.7;
        t.advance(1, IDLE);
        assert!(
            t.s.grounded() && t.p.systems.damage > 100 && t.p.systems.cut,
            "{:?} {:?}",
            t.s,
            t.p
        );
        assert_eq!(t.p.phase, Phase::Running);
        t.advance(1, keys(PitInput::ATTACK));
        assert!(t.p.systems.cut);
        t.advance(
            270,
            PitInput {
                buttons: PitInput::DASH,
                my: -127,
                ..IDLE
            },
        );
        assert!(t.p.systems.cut && t.p.systems.damage == 0 && t.p.rpm == 0);
        t.advance(1, keys(PitInput::ATTACK));
        assert!(!t.p.systems.cut);
        assert!(t.s.x >= 45. && t.s.y.abs() < 1.);
    }
}

const PORT: [f32; 4] = [-16326., 1620., 16., 360.];
const BREAKWATER: [f32; 4] = [-8334., 864., 9., 216.];
const PAD: [f32; 4] = [-16366., 1689., 16., 0.];

fn fly_passage(t: &mut Test, site: [f32; 4]) {
    assert!(super::cruise(SEED, t.s, t.p, site).is_none());
    let heli = kind(t.p.slot) == Kind::Helicopter;
    let base = t.s.z;
    for _ in 0..450 {
        t.advance(
            1,
            if heli {
                UP
            } else {
                PitInput { pitch: 1., ..GO }
            },
        );
        if t.s.z - base > 31. {
            break;
        }
    }
    assert!(t.s.z - base > 31.);
    let mut ticks = 0;
    while let Some(command) = super::cruise(SEED, t.s, t.p, site) {
        t.advance(1, command);
        ticks += 1;
        assert!(ticks < 27000);
        assert!(!returning(t.s, t.p));
        assert_eq!(t.p.phase, Phase::Running, "{:?} {:?}", t.s, t.p);
        assert!(!t.s.grounded() && !t.p.systems.cut);
    }
    let [x, y, deck, half] = site;
    let distance = (x - t.s.x).hypot(y - t.s.y);
    if heli {
        assert!((208. ..211.).contains(&distance));
        assert!((40. ..54.).contains(&(t.s.z - deck)));
    } else {
        assert!((506. ..511.).contains(&(distance - half)));
        assert!((t.s.y - y).abs() < 4., "{:?}", t.s);
        assert!((72. ..86.).contains(&(t.s.z - deck)), "{:?}", t.s);
    }

    // From here the pilot must make the landing. Follow the same brake
    // lead and flare cues displayed in the cockpit using digital keys.
    let mut touchdown = None;
    let side = (t.s.x - x).signum();
    for _ in 0..990 {
        let dx = (t.s.x - x) * side;
        let remaining = dx - half;
        let v = speed(t.s);
        let input = if heli {
            let stop = v * (0.63 + v * (0.054 - 0.000655 * v));
            PitInput {
                my: if dx > stop + 3. { 127 } else { 0 },
                pitch: if dx < 42. { -1. } else { 0. },
                ..IDLE
            }
        } else {
            let reduce = (0.069 * v * v - 26.).max(88.);
            let lower = ((t.s.z - deck) * 2.18 - 30.).clamp(48., 290.);
            PitInput {
                my: if remaining <= reduce || t.p.power < 150 {
                    -127
                } else {
                    0
                },
                pitch: if remaining < lower { -1. } else { 0. },
                ..IDLE
            }
        };
        t.advance(1, input);
        assert_eq!(t.p.phase, Phase::Running, "{:?} {:?}", t.s, t.p);
        if t.s.grounded() {
            touchdown.get_or_insert(t.s);
            if speed(t.s) < 0.1 {
                break;
            }
        }
    }
    let wheels = touchdown.expect("landed on the far side of the passage");
    for s in [wheels, t.s] {
        assert_eq!(s.z, deck);
        assert!((s.y - y).abs() < 7., "{s:?}");
        assert!((s.x - x).abs() < half.max(4.), "{s:?}");
    }
    assert_eq!(t.p.systems.damage, 0);
    assert!(speed(t.s) < 0.1);
}

#[test]
fn the_western_passage_is_flyable_from_the_apron() {
    for site in [BREAKWATER, PORT, PAD] {
        let mut t = Test::board(if site == PAD { 1 } else { 2 });
        fly_passage(&mut t, site);
        if site == PORT {
            fly_passage(&mut t, [216., 0., 0., 216.]);
        }
        let slot = t.p.slot;
        t.advance(150, keys(PitInput::INTERACT));
        assert_eq!(t.p.phase, Phase::Walk);
        assert_eq!(nearby(t.s, &t.fleet).unwrap().slot, slot);
    }
}

#[test]
fn market_blocks_match_the_city_and_leave_the_arrival_walk_clear() {
    use islands::west::*;
    assert_eq!(MARKET, [-16320., 1840.]);
    district(SEED, |lots| {
        assert!(lots.len() > 100);
        for lot in lots {
            let b = lot.shell;
            let [x, y] = b.center;
            assert_eq!(islands::terrain(SEED, x, y), DECK);
            assert!(near_market(x, y, 0.));
            let [a, c] = lot.building.point(-lot.building.width, lot.building.depth);
            assert!(((a - lot.building.center[0]).abs() - b.half[0]).abs() < 0.001);
            assert!(((c - lot.building.center[1]).abs() - b.half[1]).abs() < 0.001);
        }
    });
    let [x, y, h] = district(SEED, |lots| {
        let lot = lots
            .iter()
            .find(|l| l.building.trade == crate::mobpit::city::Trade::Hall)
            .unwrap();
        [lot.shell.center[0], lot.shell.center[1], lot.shell.height]
    });
    assert_eq!(islands::wreck_surface(SEED, x, y), DECK + h);
    assert!(islands::solid(SEED, x, y, DECK + h - 0.01, 0.1));
    assert!(!islands::solid(SEED, x, y, DECK + h + 0.01, 0.1));
    for i in 0..94 {
        let y = 1620. + i as f32;
        assert!(!islands::solid(SEED, MARKET[0], y, DECK, 0.4));
        assert_eq!(islands::terrain(SEED, MARKET[0], y), DECK);
    }
    assert!(islands::solid(SEED, MARKET[0], 1714., DECK, 0.4));
}
