use super::*;
use crate::mobpit::{DEFAULT_SEED, ROOM_SIZE};

const CENTRE: PitRoomContext = PitRoomContext {
    seed: DEFAULT_SEED,
    x: 20,
    y: -60,
};

fn controls(mx: i8, my: i8, buttons: u16) -> PitInput {
    PitInput {
        mx,
        my,
        buttons,
        ..Default::default()
    }
}

fn get_in(room: &mut RoomMovement, v: Vehicle) -> PitState {
    let person = room
        .leave_vehicle(PitState {
            x: v.x,
            y: v.y,
            z: v.z,
            drive: v.drive.0,
            ..Default::default()
        })
        .expect("an open door");
    let from = PitState {
        travel: living::LIFT,
        ..person
    };
    if v.locals & Seat::DRIVER.mask() != 0 {
        let passenger = room.step(from, controls(0, 0, PitInput::INTERACT));
        assert!(Seat::of(passenger.travel).passenger());
        assert!(room.unseat(v, Seat::DRIVER));
    }
    let rider = room.step(from, controls(0, 0, PitInput::INTERACT));
    assert_eq!(rider.drive, v.drive.0, "at {v:?} from {from:?}");
    assert_eq!(rider.travel, living::LIFT | WHEELS | living::USING);
    assert!(room.transfer_vehicle(from, rider, &mut 0));
    // Another player at the same door cannot take the same set of wheels.
    assert_ne!(
        room.step(from, controls(0, 0, PitInput::INTERACT)).drive,
        v.drive.0
    );
    let held = room.step(rider, controls(0, 0, PitInput::INTERACT));
    assert_eq!(Drive(held.drive).id(), v.drive.id());
    assert!(Drive(held.drive).braking());
    settle_door(room, held)
}

#[test]
fn a_crater_lowers_the_car_and_its_footprint_but_preserves_shop_floors() {
    let mut room = RoomMovement::new(CENTRE);
    let v = room
        .parking()
        .0
        .iter()
        .copied()
        .find(|v| v.drive.id() == 121)
        .unwrap();
    assert!(room.excavate([v.x, v.y, v.z]));
    let after = room
        .parking()
        .0
        .iter()
        .copied()
        .find(|c| c.drive == v.drive)
        .unwrap();
    assert!(after.z < v.z - 0.3);
    let at = [v.x, v.y];
    assert!((room.terrain().surface(v.x, v.y).unwrap().0 - after.z).abs() < 0.001);
    let roof = room
        .ground
        .ground_at(at, super::super::LAYER_PARKED)
        .unwrap();
    assert!((roof.height - after.z - v.drive.kind().unwrap().chassis().height).abs() < 0.001);
    for b in crate::mobpit::city::buildings(CENTRE.seed, (CENTRE.x, CENTRE.y)) {
        let [x, y] = b.entrance(false);
        room.excavate([x, y, 0.]);
        assert!(!room.cuts().disturbed(x, y));
    }
}

#[test]
fn a_missed_grab_still_falls_and_never_takes_a_free_vehicle() {
    let room = RoomMovement::new(CENTRE);
    let car = bays(&CENTRE)[0];
    let mut s = PitState {
        x: car.x + 1.52,
        y: car.y,
        z: 0.65,
        air: 1,
        ..Default::default()
    };
    for _ in 0..22 {
        s = room.step(s, controls(0, 0, PitInput::INTERACT | PitInput::SEED_ONE));
        assert_eq!(s.drive, 0);
        assert_ne!(s.travel & living::USING, 0);
    }
    assert!(s.grounded());
    assert_eq!(room.step(s, controls(0, 0, PitInput::INTERACT)).drive, 0);
    s = room.step(s, controls(0, 0, 0));
    assert_eq!(
        room.step(s, controls(0, 0, PitInput::INTERACT)).drive,
        car.drive.0
    );
}

#[test]
fn the_person_pulled_out_plants_their_feet_beside_the_actor() {
    let mut room = RoomMovement::new(CENTRE);
    let car = bays(&CENTRE)[0];
    let driver = get_in(&mut room, car);
    for along in [-0.91, -0.35, 0., 0.18, 0.94] {
        for side in [-1.47, 1.47] {
            let [x, y] = car.point(along, side);
            let actor = PitState {
                x,
                y,
                ..Default::default()
            };
            let exit = room.pull_out(driver, actor).unwrap();
            let feet = settle_door(&room, Boarding::pull(driver, exit));
            assert!(length(x - feet.x, y - feet.y) > 0.75);
            assert!(length(exit.x - feet.x, exit.y - feet.y) < 0.025);
        }
    }
}

fn settle_door(room: &RoomMovement, mut s: PitState) -> PitState {
    let hold = [s.x, s.y, s.z];
    let motion = Boarding::read(s.dash, s.cd, s.buf).expect("boarding");
    for i in 0..motion.remaining {
        assert_eq!([s.x, s.y, s.z], hold);
        assert_eq!(s.dash & 63, motion.remaining - i);
        s = room.step(s, controls(0, 127, 0));
    }
    assert_eq!(s.dash, 0);
    assert_eq!(s.buf, 0);
    assert_eq!(s.cd, 0);
    assert_eq!(s.drive == 0, motion.exiting);
    s
}

fn get_out(room: &RoomMovement, s: PitState) -> PitState {
    let opening = room.step(s, controls(0, 0, PitInput::INTERACT));
    settle_door(room, opening)
}

#[test]
fn all_district_bays_are_accessible_unique_and_fit_their_street() {
    let mut seen = [false; 256];
    for i in -2..=2 {
        for j in -2..=2 {
            let context = PitRoomContext {
                x: CENTRE.x + i,
                y: CENTRE.y + j,
                ..CENTRE
            };
            let mut room = RoomMovement::new(context);
            let all = bays(&context);
            assert_eq!(room.parking().0, all);
            for v in all {
                let index = v.drive.id() as usize;
                assert!(!std::mem::replace(&mut seen[index], true));
                let kind = v.drive.kind().unwrap();
                assert!(
                    room.road_contact(v, v, kind.chassis(), None).is_none(),
                    "{i} {j} {v:?}"
                );
                let mut s = get_in(&mut room, v);
                for _ in 0..8 {
                    s = room.step(s, controls(0, 127, 0));
                }
                assert!(length(s.vx, s.vy) > 0.35, "cannot pull away {i} {j} {v:?}");
                for _ in 0..15 {
                    s = room.step(s, controls(0, 0, PitInput::ATTACK));
                }
                let exit = get_out(&room, s);
                assert_eq!(exit.drive, 0, "cannot exit {i} {j} {v:?}");
                assert_eq!(exit.travel, living::LIFT | living::USING);
                assert!(room.transfer_vehicle(s, exit, &mut 0));
                let bytes = room.parking_bytes();
                assert_eq!(bytes, Parking::read(&context, &bytes).pack());
                assert_eq!(
                    room.parking()
                        .nearby(PitState { travel: 0, ..exit })
                        .unwrap()
                        .drive
                        .id(),
                    v.drive.id()
                );
            }
        }
    }
    assert!(seen.iter().filter(|&&on| on).count() > 85);
}

#[test]
fn car_can_leave_the_district_park_remount_and_drive_back() {
    let mut room = RoomMovement::new(CENTRE);
    let car = bays(&CENTRE)[0];
    let mut s = get_in(&mut room, car);
    let mut at = (20, -60);
    let mut peak = 0f32;
    for _ in 0..420 {
        s = room.step(s, controls(0, 127, 0));
        peak = peak.max(s.vy);
        if let Some((next, moved)) = room.onward(s) {
            assert_eq!(next, (at.0, at.1 + 1));
            assert!(next.1 <= -57);
            assert_eq!(Drive(moved.drive).id(), car.drive.id());
            assert!((moved.y + ROOM_SIZE - s.y).abs() < 0.001);
            assert_eq!(moved.vy, s.vy);
            at = next;
            room = RoomMovement::new(PitRoomContext {
                x: at.0,
                y: at.1,
                ..CENTRE
            });
            s = moved;
            if at.1 == -57 {
                break;
            }
        }
    }
    assert!(peak > 14.5 && peak < 16.);
    assert_eq!(at, (20, -57));
    assert!(room.layout.city.is_empty());
    for _ in 0..70 {
        s = room.step(s, controls(0, 0, PitInput::ATTACK));
    }
    assert!(s.vy.abs() < 0.01);
    // The north road descends into a pond. The same full-throttle
    // launch on its dry bank throws gravel, while the submerged tyres
    // churn water and must not be marked as a dirt burnout.
    let y = -14.;
    let z = room
        .ground()
        .terrain()
        .unwrap()
        .height_at([s.x, y])
        .unwrap()
        .0;
    let bank = PitState { y, z, ..s };
    for (mut launch, dry) in [(s, false), (bank, true)] {
        assert_eq!(
            launch.z >= living::WaterContact::decode(launch.ambient).level,
            dry
        );
        for _ in 0..6 {
            launch = room.step(launch, controls(0, 127, 0));
        }
        assert!(Drive(launch.drive).power());
        assert_eq!(Drive(launch.drive).skid(), dry, "launch {launch:?}");
    }
    let on_foot = get_out(&room, s);
    assert_eq!(on_foot.drive, 0, "cannot park beyond town {s:?}");
    assert!(room.transfer_vehicle(s, on_foot, &mut 0));
    let mut restored = RoomMovement::new(room.context);
    restored.restore_parking(&room.parking_bytes());
    let parked = restored
        .parking()
        .nearby(PitState {
            travel: 0,
            ..on_foot
        })
        .unwrap();
    assert!(parked.same_spot(Vehicle::of(s).unwrap()));
    room = restored;
    s = get_in(&mut room, parked);
    for _ in 0..45 {
        s = room.step(s, controls(0, -127, 0));
    }
    assert!(s.vy < -3., "{s:?}");
    let coast = room.step(s, PitInput::default());
    let brake = room.step(s, controls(0, 0, PitInput::ATTACK));
    assert!(brake.vy > coast.vy && coast.vy > s.vy && coast.vy < -3.);
    assert!(Drive(brake.drive).braking());
    let fast = room.step(s, controls(0, 0, PitInput::INTERACT));
    assert_eq!(Drive(fast.drive).id(), car.drive.id());
    for _ in 0..200 {
        s = room.step(s, controls(0, -127, 0));
        if let Some((next, moved)) = room.onward(s) {
            assert_eq!(next, (20, -58));
            assert_eq!(Drive(moved.drive).id(), car.drive.id());
            return;
        }
    }
    panic!("could not come back into town: {s:?}");
}

#[test]
fn steering_is_speed_dependent_and_does_not_use_look_or_spin_in_place() {
    let mut room = RoomMovement::new(CENTRE);
    room.restore_parking(&[FORMAT]);
    for v in bays(&CENTRE) {
        let start = PitState {
            x: 0.,
            y: 0.,
            travel: WHEELS,
            drive: Drive::new(v.drive.id(), 0., 0.).0,
            ..Default::default()
        };
        let parked = room.step(start, controls(127, 0, 0));
        assert_eq!(Drive(parked.drive).yaw(), 0.);
        let mut s = start;
        for _ in 0..21 {
            let input = controls(94, 127, 0);
            let fwd = room.step(s, input);
            let looking_back = room.step(
                s,
                PitInput {
                    yaw: PI,
                    pitch: 0.3,
                    ..input
                },
            );
            assert_eq!(fwd, looking_back);
            s = fwd;
        }
        assert!(Drive(s.drive).yaw() < -0.07 && s.y < -0.015, "{v:?} {s:?}");
        let rev = room.step(PitState { vx: -2., ..start }, controls(127, -127, 0));
        assert!(Drive(rev.drive).yaw() > 0.);
    }
}

#[test]
fn independent_pedals_meter_power_and_brake_force_while_turning() {
    let mut room = RoomMovement::new(CENTRE);
    room.restore_parking(&[FORMAT]);
    for v in bays(&CENTRE) {
        let start = PitState {
            travel: WHEELS,
            drive: Drive::new(v.drive.id(), 0., 0.).0,
            ..Default::default()
        };
        for direction in [-1i8, 1] {
            let step = |speed, axis: i8| {
                room.step(
                    PitState { vx: speed, ..start },
                    controls(0, axis * direction, 0),
                )
                .vx * f32::from(direction)
            };
            let soft = step(0., 32);
            let full = step(0., 127);
            assert!(
                0. < soft && soft < full * 0.5,
                "{:?}: {soft} {full}",
                v.drive.kind()
            );
            let speed = f32::from(direction) * 1.1;
            assert!(step(speed, -32) > step(speed, -127));
        }
    }
    // Removing kinetic energy from the forward component alone could
    // push the velocity to the outside of a handbrake turn.
    for sign in [-1i8, 1] {
        let mut s = PitState {
            vx: 13.4,
            x: -9.,
            drive: 121,
            travel: WHEELS,
            ..Default::default()
        };
        for _ in 0..17 {
            s = room.step(s, controls(-127 * sign, 0, PitInput::DASH));
            assert!(s.vy * f32::from(sign) > 0., "{s:?}");
        }
    }
}

#[test]
fn brakes_and_steering_need_ground_contact_to_redirect_momentum() {
    let room = RoomMovement::new(CENTRE);
    for id in 121..=127 {
        let airborne = PitState {
            x: 0.,
            y: 0.,
            z: 2.5,
            vz: -1.5,
            air: 1,
            vx: 4.,
            vy: -3.,
            drive: Drive::new(id, 0., 0.).0,
            travel: WHEELS,
            ..Default::default()
        };
        for input in [controls(127, 127, 0), controls(-127, 0, PitInput::ATTACK)] {
            let (next, hit) = room.road_step(airborne, input).unwrap();
            assert!(hit.is_none() && !next.grounded());
            assert_eq!((next.vx, next.vy), (airborne.vx, airborne.vy));
            assert!(next.vz < airborne.vz);
            assert_ne!(Drive(next.drive).steer(), 0.);
        }
    }
}

#[test]
fn a_crushed_wheel_adds_drag_and_pulls_towards_the_struck_corner() {
    let room = RoomMovement::new(CENTRE);
    let coast = |dents| {
        let mut state = PitState {
            drive: Drive::new(121, 0., 0.).0,
            vx: 8.,
            dents,
            travel: WHEELS,
            ..Default::default()
        };
        for _ in 0..10 {
            state = room.road_step(state, PitInput::default()).unwrap().0;
        }
        state
    };
    let straight = coast(0);
    let left = coast(15 << 4);
    let right = coast(15 << 28);
    assert_eq!(Panels(left.dents).tyres(), [1., 0., 0., 0.]);
    assert_eq!(Panels(right.dents).tyres(), [0., 1., 0., 0.]);
    assert!(left.vx < straight.vx - 0.28 && right.vx < straight.vx - 0.28);
    assert!(left.vy > 0. && right.vy < 0.);
    assert_eq!(
        coast(3 << 4),
        PitState {
            dents: 3 << 4,
            ..straight
        }
    );
}

#[test]
fn hard_braking_skids_under_all_seven_vehicles_and_releases_with_grip() {
    let mut room = RoomMovement::new(CENTRE);
    room.restore_parking(&[FORMAT]);
    for v in bays(&CENTRE) {
        let kind = v.drive.kind().unwrap();
        let speed = kind.chassis().speed.min(8.);
        for hand in [false, true] {
            let mut s = PitState {
                x: -1.8,
                travel: WHEELS,
                drive: Drive::new(v.drive.id(), 0., 0.).0,
                vx: speed,
                ..Default::default()
            };
            let buttons = if hand && kind.enclosed() {
                PitInput::DASH
            } else {
                PitInput::ATTACK
            };
            let mut sliding = false;
            for _ in 0..9 {
                let next = room.step(s, controls(-106, 0, buttons));
                let drive = Drive(next.drive);
                assert!(drive.braking());
                assert!(next.vx.hypot(next.vy) < s.vx.hypot(s.vy));
                sliding |= drive.skid();
                s = next;
            }
            assert!(sliding, "{kind:?}");
            for _ in 0..20 {
                s = room.step(s, PitInput::default());
            }
            assert!(!Drive(s.drive).skid(), "{s:?}");
        }
    }
}

#[test]
fn a_driver_meeting_an_occupied_lane_on_entry_can_back_out_but_not_drive_through() {
    let market = RoomMovement::new(CENTRE);
    let mut north = RoomMovement::new(PitRoomContext {
        y: CENTRE.y + 1,
        ..CENTRE
    });
    let obstacle = Vehicle {
        taxi: None,
        drive: Drive::new(171, FRAC_PI_2, 0.),
        locals: 0,
        dents: 0,
        x: 1.6,
        y: -17.4,
        z: 0.,
    };
    north.restore_parking(&Parking(vec![obstacle]).pack());

    for id in [121, 122, 123] {
        let crossing = PitState {
            x: obstacle.x,
            y: 20.58,
            vy: 8.,
            drive: Drive::new(id, FRAC_PI_2, 0.).0,
            travel: WHEELS,
            ..Default::default()
        };
        let (_, arrival) = market.onward(crossing).unwrap();
        assert!(Vehicle::of(arrival).unwrap().overlaps(obstacle));
        let mut state = arrival;
        for _ in 0..10 {
            state = north.step(state, controls(0, 127, 0));
            assert!(state.y <= arrival.y, "pushed into occupied lane: {state:?}");
        }
        // Retreat through the same handoff even if the nose is still
        // over the line when the driver's centre crosses it.
        for _ in 0..60 {
            state = north.step(state, controls(0, -127, 0));
            if north.onward(state).is_some() {
                break;
            }
        }
        let (back, driver) = north
            .onward(state)
            .unwrap_or_else(|| panic!("blocked at the handoff {state:?}"));
        assert_eq!(back, (CENTRE.x, CENTRE.y));
        assert!(driver.vy < 0.);
        assert_eq!(Drive(driver.drive).id(), id);
    }
}

#[test]
fn no_picking_up_from_another_storey_or_driving_through_a_parked_car() {
    let room = RoomMovement::new(CENTRE);
    let v = bays(&CENTRE)[0];
    let high = PitState {
        x: v.x,
        y: v.y,
        z: city::STOREY,
        ..Default::default()
    };
    assert!(room.parking().nearby(high).is_none());
    let mut s = PitState {
        x: v.x,
        y: -2.,
        vy: 15.5,
        drive: Drive::new(101, FRAC_PI_2, 0.).0,
        travel: WHEELS,
        ..Default::default()
    };
    for _ in 0..65 {
        s = room.step(s, controls(0, 127, 0));
    }
    assert!((3.7..4.5).contains(&s.y) && s.vy.abs() < 0.01, "{s:?}");
    assert!(!Vehicle::of(s).unwrap().overlaps(v));
    assert!(Parking::read(&CENTRE, &[1]).0.is_empty());
    for bytes in [
        &[1, 2][..],
        &[1, 0, 0, 0, 0, 0, 0, 0],
        &[1, 5, 255, 127, 0, 0, 0, 0],
    ] {
        assert_eq!(Parking::read(&CENTRE, bytes).0, bays(&CENTRE));
    }
}

#[test]
fn pull_out_of_the_market_bays_in_one_smooth_turn() {
    for v in &bays(&CENTRE)[..2] {
        let mut room = RoomMovement::new(CENTRE);
        let mut s = get_in(&mut room, *v);
        let initial = Drive(s.drive);
        let [dx, dy] = initial.axis();
        for _ in 0..31 {
            s = room.step(s, controls(-127, 127, 0));
        }
        let ahead = (s.x - v.x) * dx + (s.y - v.y) * dy;
        let into_street = (s.y - v.y) * dx - (s.x - v.x) * dy;
        assert!(
            ahead > 1. && into_street > 0.32 && length(s.vx, s.vy) > 2.,
            "{v:?} got stuck at {s:?}"
        );
    }
}

#[test]
fn a_low_speed_right_turn_fits_the_crossroads_and_straightens_on_the_next_lane() {
    let room = RoomMovement::new(CENTRE);
    for (id, entry) in [(121, -3.46), (122, -4.33)] {
        let mut s = PitState {
            x: 1.34,
            y: entry,
            vy: 3.,
            drive: Drive::new(id, FRAC_PI_2, 0.).0,
            travel: WHEELS,
            ..Default::default()
        };
        let mut straight = false;
        for _ in 0..122 {
            let heading = Drive(s.drive).yaw();
            straight |= heading < 0.135;
            s = room.step(
                s,
                controls(
                    if straight { 0 } else { 127 },
                    if length(s.vx, s.vy) < 3. { 62 } else { 0 },
                    0,
                ),
            );
            assert!(length(s.vx, s.vy) > 2.5, "clipped a corner {s:?}");
        }
        assert!(
            s.x > 7. && (-2.2..-0.25).contains(&s.y) && Drive(s.drive).yaw().abs() < 0.14,
            "{s:?}"
        );
    }
}

#[test]
fn every_kind_can_cross_both_pavements_and_park_in_the_cottage_yard() {
    let mut room = RoomMovement::new(CENTRE);
    for vehicle in bays(&CENTRE) {
        room.restore_parking(&[FORMAT]);
        let mut state = PitState {
            x: -18.5,
            y: 0.,
            vy: -5.,
            drive: Drive::new(vehicle.drive.id(), -FRAC_PI_2, 0.).0,
            travel: WHEELS,
            ..Default::default()
        };
        for _ in 0..32 {
            state = room.step(state, controls(0, 127, 0));
        }
        assert!(state.y < -5. && state.vy < -4.9, "{state:?}");
        for _ in 0..50 {
            state = room.step(state, controls(0, 0, PitInput::ATTACK));
        }
        let exit = get_out(&room, state);
        assert_eq!(exit.drive, 0, "{state:?}");
        assert!(room.transfer_vehicle(state, exit, &mut 0));
        let parked = Parking::read(&CENTRE, &room.parking_bytes()).0[0];
        assert!(parked.same_spot(Vehicle::of(state).unwrap()));
        let mut start = get_in(&mut room, parked);
        for _ in 0..580 {
            start = room.step(start, controls(0, -127, 0));
            if start.y > 3.2 {
                break;
            }
        }
        assert!(start.y > KERB, "{start:?}");
    }
}

#[test]
fn same_plate_from_another_district_survives_a_transfer_on_a_slope() {
    let mut room = RoomMovement::new(PitRoomContext {
        x: 22,
        y: -56,
        ..CENTRE
    });
    let mut v = bays(&CENTRE)[0];
    v.z = 2.53;
    v.x = -6.2;
    let other = Vehicle {
        x: 9.,
        y: -8.,
        z: -1.38,
        ..v
    };
    let parked = Parking(vec![v, other]);
    room.restore_parking(&parked.pack());
    assert_eq!(room.parking_bytes()[0], RAISED);
    assert_eq!(room.parking_bytes(), parked.pack());
    let feet = PitState {
        x: v.x,
        y: v.y,
        z: v.z,
        ..Default::default()
    };
    let driver = room.step(feet, controls(0, 0, PitInput::INTERACT));
    assert!(room.transfer_vehicle(feet, driver, &mut 0));
    assert!(Vehicle::of(driver).unwrap().same_spot(v));
    assert_eq!(room.parking().0.len(), 1);
    assert!(room.parking().0[0].same_spot(other));
}

#[test]
fn a_powered_drift_has_sideslip_and_countersteering_recovers_it() {
    let mut room = RoomMovement::new(CENTRE);
    room.restore_parking(&[FORMAT]);
    let start = PitState {
        x: -10.,
        vx: 12.,
        drive: 121,
        travel: WHEELS,
        ..Default::default()
    };
    let side = |s: PitState| {
        let [u, w] = Drive(s.drive).axis();
        s.vy * u - s.vx * w
    };
    let mut turning = start;
    let mut slide = start;
    for _ in 0..14 {
        turning = room.step(turning, controls(-115, 127, 0));
        slide = room.step(slide, controls(-115, 127, PitInput::DASH));
    }
    assert!(Drive(slide.drive).skid() && Drive(slide.drive).power());
    assert!(Drive(slide.drive).yaw() > 1.45 * Drive(turning.drive).yaw());
    assert!(
        side(slide) < -3. && side(turning).abs() < 1.2,
        "{slide:?} / {turning:?}"
    );
    let mut recovered = slide;
    for _ in 0..13 {
        recovered = room.step(recovered, controls(127, 127, 0));
    }
    assert!(Drive::yaw_rate(recovered) < 0., "{recovered:?}");
    assert!(
        side(recovered).abs() < side(slide).abs() * 0.45,
        "{slide:?} / {recovered:?}"
    );
    assert!(recovered.vx > 8.);
}

#[test]
fn a_walker_glances_past_a_lamp_without_stepping_through_its_base() {
    let room = RoomMovement::new(CENTRE);
    // At a crossing, giving a pedestrian space can leave the player
    // touching a lamp with both world axes pointing into its footprint.
    for side in [-1., 1.] {
        let mut p = canonicalize(PitState {
            x: 3.762 * side,
            y: 3.973 * side,
            ..Default::default()
        });
        let target = [-8.75 * side, -2. * side];
        for _ in 0..24 {
            let yaw = (target[1] - p.y).atan2(target[0] - p.x);
            p = room.step(
                p,
                controls(
                    (yaw.cos() * 127.).round() as i8,
                    (yaw.sin() * 127.).round() as i8,
                    PitInput::EXPLORE,
                ),
            );
            let gap = (p.x - 3.54 * side).hypot(p.y - 3.54 * side);
            assert!(
                gap >= 0.137 + super::super::SLIM - 0.001,
                "cut through the pole at {p:?}"
            );
        }
        assert!(p.x * side < 1.5, "caught on the lamp at {p:?}");
    }
}

#[test]
fn a_lamp_still_stops_a_walker_approaching_head_on() {
    let room = RoomMovement::new(CENTRE);
    let (_, x, y, radius, _) = FITTINGS[0];
    let mut p = canonicalize(PitState {
        x,
        y: y - 1.4,
        ..Default::default()
    });
    for _ in 0..45 {
        p = room.step(p, controls(0, 127, PitInput::EXPLORE));
    }
    let stop = y - radius - super::super::SLIM;
    assert!(
        (p.x - x).abs() < 0.01 && (stop - 0.06..=stop + 0.001).contains(&p.y),
        "{p:?}"
    );
}

#[test]
fn a_bumper_topples_each_street_fitting_only_with_enough_momentum() {
    let mut room = RoomMovement::new(CENTRE);
    for (i, (_, x, y, r, _)) in FITTINGS.into_iter().enumerate() {
        room.tell(&super::super::ruin::PiecesReport {
            parking: vec![FORMAT],
            ..Default::default()
        });
        let dir = x.signum();
        let car = PitState {
            x: x - dir * (2.14 + r + 0.006),
            y,
            vx: dir * 12.,
            drive: Drive::new(121, if dir > 0. { 0. } else { PI }, 0.).0,
            travel: WHEELS,
            ..Default::default()
        };
        let (_, soft) = room
            .road_step(
                PitState {
                    vx: dir * 0.6,
                    ..car
                },
                PitInput::default(),
            )
            .unwrap();
        let v = Vehicle::of(car).unwrap();
        assert!(!v.breaks(soft.unwrap()));
        let (after, hard) = room.road_step(car, PitInput::default()).unwrap();
        let hard = hard.unwrap();
        assert_eq!(hard.obstacle, Obstacle::Fixture(i));
        assert!(v.breaks(hard));
        assert!(after.vx * dir > 3.);
        let mut damage = city::Damage::default();
        let buildings = city::buildings(CENTRE.seed, (CENTRE.x, CENTRE.y));
        assert!(damage.topple(&buildings, i, hard.direction));
        assert!(!damage.topple(&buildings, i, [1., 0.]));
        room.tell(&super::super::ruin::PiecesReport {
            city: damage.bytes().to_vec(),
            parking: vec![FORMAT],
            ..Default::default()
        });
        assert!(room
            .road_step(car, PitInput::default())
            .unwrap()
            .1
            .is_none());
        assert!(!room
            .ground
            .overlaps([x, y], 0.05, [0.1, 0.6], super::super::LAYER_FIXTURE));
    }
}

#[test]
fn a_real_wall_takes_the_strike_and_a_parked_car_can_be_shunted() {
    let mut room = RoomMovement::new(CENTRE);
    let ram = PitState {
        x: 8.5,
        y: 2.75,
        vy: 14.,
        drive: Drive::new(121, FRAC_PI_2, 0.).0,
        travel: WHEELS,
        ..Default::default()
    };
    let (after, hit) = room.road_step(ram, PitInput::default()).unwrap();
    let hit = hit.expect("contact against the front of the hall");
    assert_eq!(hit.obstacle, Obstacle::Structure);
    assert!(after.vy < 0. && hit.speed > 13.);
    let mut damage = city::Damage::default();
    assert!(damage.strike(
        &city::buildings(CENTRE.seed, (CENTRE.x, CENTRE.y)),
        hit.at,
        3
    ));
    room.tell(&super::super::ruin::PiecesReport {
        city: damage.bytes().to_vec(),
        ..Default::default()
    });
    assert!(room.step(ram, PitInput::default()).vy > 12.);
    let parked = room.parking().0[0];
    let driver = PitState {
        x: parked.x,
        y: parked.y - 4.45,
        drive: Drive::new(221, FRAC_PI_2, 0.).0,
        ..ram
    };
    let (_, bump) = room.road_step(driver, PitInput::default()).unwrap();
    let bump = bump.unwrap();
    assert_eq!(bump.obstacle, Obstacle::Parked(parked));
    assert!(room.shunt(Vehicle::of(driver).unwrap(), bump));
    assert!(room.parking().0[0].y > parked.y + 1.);
}

#[test]
fn a_melee_hit_ends_on_the_cars_door_and_the_dent_survives_a_driver_change() {
    use crate::mobpit::ruin::{lands, Strike};
    let mut room = RoomMovement::new(CENTRE);
    let car = bays(&CENTRE)[0];
    let blow = Strike {
        at: [car.x + 1.52, car.y, 0.],
        face: PI,
        pitch: None,
        cut: 1,
        sword: true,
    };
    let contact = lands(&room.colliders(), blow).expect("the door is in reach");
    let [x, y, z] = contact.hit.point;
    assert!((x - car.x - 0.89).abs() < 0.1);
    assert_eq!(room.strike_parked([x, y, z + 3.], 2), None);
    assert!(room.strike_parked([x, y, z], 2).is_some());
    let mut restored = RoomMovement::new(CENTRE);
    restored.restore_parking(&room.parking_bytes());
    let mounted = get_in(&mut restored, car);
    let damage = Panels(mounted.dents);
    assert_eq!(damage.grade(6), 2);
    assert_eq!(damage.grade(2), 0);
    assert_eq!(damage.grade(0), 0);
}
