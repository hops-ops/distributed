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
            drive: v.drive.0,
            ..Default::default()
        })
        .expect("an open door");
    let from = PitState {
        travel: living::LIFT,
        ..person
    };
    let rider = room.step(from, controls(0, 0, PitInput::INTERACT));
    assert_eq!(rider.drive, v.drive.0, "at {v:?} from {from:?}");
    assert_eq!(rider.travel, living::LIFT | WHEELS | living::USING);
    assert!(room.transfer_vehicle(from, rider));
    // Another player at the same door cannot take the same set of wheels.
    assert_ne!(
        room.step(from, controls(0, 0, PitInput::INTERACT)).drive,
        v.drive.0
    );
    let held = room.step(rider, controls(0, 0, PitInput::INTERACT));
    assert_eq!(Drive(held.drive).id(), v.drive.id());
    assert!(Drive(held.drive).braking());
    room.step(held, PitInput::default())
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
                    room.road_contact(v, v, kind, kind.chassis()).is_none(),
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
                let exit = room.step(s, controls(0, 0, PitInput::INTERACT));
                assert_eq!(exit.drive, 0, "cannot exit {i} {j} {v:?}");
                assert_eq!(exit.travel, living::LIFT | living::USING);
                assert!(room.transfer_vehicle(s, exit));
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
fn car_coasts_brakes_reverses_and_survives_handoffs_to_the_outer_kerb() {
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
            assert!(next.1 <= -58);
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
        }
    }
    assert!(peak > 14.5 && peak < 16.);
    assert_eq!(at, (20, -58));
    assert!((17.3..17.9).contains(&s.y), "{s:?}");
    assert!(s.vy.abs() < 0.01);
    let on_foot = room.step(s, controls(0, 0, PitInput::INTERACT));
    assert_eq!(on_foot.drive, 0, "cannot park at the end of the avenue");
    for _ in 0..45 {
        s = room.step(s, controls(0, -127, 0));
    }
    assert!(s.vy < -3.);
    let coast = room.step(s, PitInput::default());
    let brake = room.step(s, controls(0, 0, PitInput::ATTACK));
    assert!(brake.vy > coast.vy && coast.vy > s.vy && coast.vy < -3.);
    assert!(Drive(brake.drive).braking());
    let fast = room.step(s, controls(0, 0, PitInput::INTERACT));
    assert_eq!(Drive(fast.drive).id(), car.drive.id());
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
fn emergency_braking_spends_speed_and_only_rear_lock_breaks_traction() {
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
            assert_eq!(sliding, hand && kind.enclosed(), "{kind:?}");
            assert!(!Drive(room.step(s, PitInput::default()).drive).skid());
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
        drive: Drive::new(171, FRAC_PI_2, 0.),
        x: 1.6,
        y: -17.4,
    };
    assert!(obstacle.can_park());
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
            assert_eq!((state.y, state.vy), (arrival.y, 0.));
        }
        // Retreat through the same handoff even if the nose is still
        // over the line when the driver's centre crosses it.
        for _ in 0..60 {
            state = north.step(state, controls(0, -127, 0));
            if north.onward(state).is_some() {
                break;
            }
        }
        let (back, driver) = north.onward(state).expect("blocked at the handoff");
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
    for _ in 0..35 {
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
fn pull_out_of_the_market_bays_without_scrubbing_the_rear_axle_into_the_kerb() {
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
            s.x > 7. && (-2.2..-0.52).contains(&s.y) && Drive(s.drive).yaw().abs() < 0.14,
            "{s:?}"
        );
    }
}

#[test]
fn a_glancing_kerb_contact_scrubs_speed_and_keeps_the_body_on_the_road() {
    let mut room = RoomMovement::new(CENTRE);
    room.restore_parking(&[FORMAT]);
    for v in bays(&CENTRE) {
        let kind = v.drive.kind().unwrap();
        let s = kind.chassis();
        let limit = if kind.enclosed() { KERB + 0.04 } else { 4.5 };
        for (tilt, speed) in [(0.15_f32, 6.), (-0.15, 6.), (0.15, -1.)] {
            let drive = Drive::new(v.drive.id(), tilt, 0.);
            let [u, w] = drive.axis();
            let start = canonicalize(PitState {
                x: 10.,
                y: (limit - s.width - (s.half - s.width) * w.abs() - 0.002).copysign(w * speed),
                vx: u * speed,
                vy: w * speed,
                travel: WHEELS,
                drive: drive.0,
                ..Default::default()
            });
            let mut car = start;
            for i in 0..14 {
                let at = Vehicle::of(car).unwrap();
                assert!(
                    room.road_contact(at, at, kind, s).is_none(),
                    "overlap {kind:?} at {car:?}"
                );
                car = room.step(car, PitInput::default());
                if i == 0 {
                    assert!(
                        car.vx / start.vx > 0.7 && car.vx / start.vx < 1.,
                        "{kind:?} speed {speed} after {car:?}"
                    );
                    assert!(car.vy.abs() < 0.01, "{kind:?} {car:?}");
                }
            }
            assert!((car.x - start.x) / speed > 0.25, "{kind:?} {car:?}");
            assert!(Drive(car.drive).axis()[1].abs() < w.abs());
        }

        let hit = PitState {
            x: 10.,
            y: limit - s.half - 0.02,
            vy: 6.,
            drive: Drive::new(v.drive.id(), FRAC_PI_2, 0.).0,
            travel: WHEELS,
            ..Default::default()
        };
        let stopped = room.step(hit, PitInput::default());
        assert_eq!((stopped.vx, stopped.vy), (0., 0.), "{kind:?}");
        assert!(Drive(stopped.drive).braking());
    }
}

#[test]
fn sliding_along_a_kerb_does_not_skip_a_parked_car_in_the_same_step() {
    let mut room = RoomMovement::new(CENTRE);
    room.restore_parking(&[FORMAT]);
    let drive = Drive::new(121, 0.12, 0.);
    let [u, w] = drive.axis();
    let start = canonicalize(PitState {
        x: 8.,
        y: 2.057,
        vx: 14. * u,
        vy: 14. * w,
        drive: drive.0,
        travel: WHEELS,
        ..Default::default()
    });
    let slide = room.step(start, PitInput::default());
    assert!(slide.vx > 10. && slide.vy.abs() < 0.01);
    let parked = Vehicle {
        drive: Drive::new(131, 0., 0.),
        x: start.x + 4.5,
        y: start.y,
    };
    assert!(!Vehicle::of(start).unwrap().overlaps(parked));
    assert!(Vehicle::of(slide).unwrap().overlaps(parked));
    room.restore_parking(&Parking(vec![parked]).pack());
    let stopped = room.step(start, PitInput::default());
    assert_eq!((stopped.vx, stopped.vy), (0., 0.));
    assert!(!Vehicle::of(stopped).unwrap().overlaps(parked));
}
