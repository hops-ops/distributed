use super::*;
use crate::mobpit::{crossing, into_neighbour, pit_room, terrain, RoomMovement, DEFAULT_SEED};

#[test]
fn sow_requests_and_three_published_beds_never_alias_another_command_or_plot() {
    use crate::mobpit::PitInput as Input;
    let guard = Input {
        buttons: Input::BED_ONE | Input::EXPLORE | Input::AIM,
        ..Default::default()
    };
    assert!(guard.guard());
    assert_eq!(guard.sowing(), None);
    let open = Planting {
        seed: 0,
        remaining: SOW_WINDOW,
        sown: false,
    };
    assert_eq!(unpack_plantings(0), [Planting::default(); 3]);
    for index in 0..3 {
        for seed in 1..=SEED_COUNT {
            let buttons =
                (Input::SEED_ONE * u16::from(seed)) | (Input::BED_ONE * (index as u16 + 1));
            assert!(!Input { buttons, ..guard }.guard());
            let choice = |buttons| {
                Input {
                    buttons,
                    ..Default::default()
                }
                .sowing()
            };
            assert_eq!(
                choice(buttons | Input::EXPLORE | Input::AIM),
                Some((index, seed))
            );
            assert_eq!(choice(buttons & (Input::BED_ONE - 1)), None);
            for other in [
                Input::ATTACK,
                Input::DASH,
                Input::JUMP,
                Input::FIRE,
                Input::INTERACT,
                Input::DIVE,
            ] {
                assert_eq!(choice(buttons | other), None);
            }
            let mut beds = [open; 3];
            beds[index] = Planting {
                seed,
                sown: true,
                remaining: 0,
            };
            assert_eq!(unpack_plantings(pack_plantings(beds)), beds);
        }
    }
}

fn room(x: i32, y: i32) -> PitRoomContext {
    PitRoomContext {
        seed: DEFAULT_SEED,
        x,
        y,
    }
}

#[test]
fn head_runs_along_the_channel_and_open_water_keeps_wind_leeway() {
    let channel = CurrentSite {
        flow: 1.,
        sea: 0.,
        normal: [1., 0.],
    };
    let slope = [0.001, 0.001];
    let v = channel.flow_at(slope, [-18., 8.]);
    assert!((v[1] - 0.55).abs() < 1e-5);
    assert!(v[0] > 0. && v[0] < v[1] * 0.15);
    let sea = CurrentSite {
        flow: 0.,
        sea: 1.,
        normal: [1., 0.],
    };
    assert_eq!(sea.flow_at([0.; 2], [2., -1.]), [0.07, -0.035]);
    assert_eq!(channel.flow_at([0.; 2], [0.; 2]), [0.; 2]);
    let junction = CurrentSite {
        normal: [0., 0.],
        ..channel
    };
    assert_eq!(junction.flow_at(slope, [0.; 2]), [0.55, 0.55]);
}

#[test]
fn water_is_the_same_on_both_sides_of_a_signed_room_handoff() {
    let mut changing = 0;
    let mut frozen = 0;
    for (x, y) in [(6, 8), (-9, -12), (0, -1), (-1, 0), (999982, -999982)] {
        let a = room(x, y);
        for (dx, dy) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
            let b = room(x + dx, y + dy);
            let axis = if dx != 0 { 0 } else { 1 };
            for seconds in [1.25, 191.75, 192.00, 354.75, 1_798_011_322.] {
                let first = water_field(&a, seconds);
                let other = water_field(&b, seconds);
                changing += usize::from(first.0 != water_field(&a, seconds + 48.).0);
                for across in [-15., -1.5, 0., 1.5, 15.] {
                    for extra in [-1., -0.25, 0., 0.25, 1.] {
                        let mut p = [across; 2];
                        p[axis] = (dx + dy) as f32 * (arena::HALF + extra);
                        let q = [p[0] - dx as f32 * ROOM_SIZE, p[1] - dy as f32 * ROOM_SIZE];
                        let lhs = WaterContact::at(&a, first, seconds, p, false);
                        let rhs = WaterContact::at(&b, other, seconds, q, false);
                        assert_eq!(
                            lhs.encode(),
                            rhs.encode(),
                            "{x},{y} -> {dx},{dy} at {p:?} t={seconds}"
                        );
                        assert_eq!(lhs.velocity, water_velocity(&a, first, seconds, p));
                        assert_eq!(rhs.velocity, water_velocity(&b, other, seconds, q));
                        frozen += usize::from(lhs.solid);
                        let packed = WaterContact::decode(lhs.encode());
                        assert!((lhs.level - packed.level).abs() < 0.00051);
                        for (u, v) in lhs.velocity.into_iter().zip(packed.velocity) {
                            assert!((u.clamp(-3., 3.) - v).abs() <= 1. / 64. + 1e-6);
                        }
                    }
                }
            }
        }
    }
    assert!(frozen > 0 && changing > 0);
}

#[test]
fn channel_launch_and_predicted_seat_stay_clear_through_each_season() {
    let ctx = room(6, 8);
    let movement = RoomMovement::new(ctx);
    let terrain = terrain(&ctx);
    let p = [4.5; 2];
    let support = |x, y| movement.solids.support(&terrain, x, y);
    let mut shifted = false;
    for tick in 0..384 {
        let t = 1_798_011_322. + 4. * f64::from(tick);
        let contact = WaterContact::at(&ctx, water_field(&ctx, t), t, p, false);
        let water = WaterContact::decode(contact.encode());
        let expected = movement.solids.launch(p, water.level, support).unwrap();
        let mut state = PitState {
            x: p[0],
            y: p[1],
            z: support(p[0], p[1]).unwrap(),
            ambient: water.encode(),
            ..Default::default()
        };
        state = movement.step(
            state,
            PitInput {
                buttons: PitInput::INTERACT,
                ..Default::default()
            },
        );
        assert_eq!(state.travel & MODE, BOAT, "stage {}, time {t}", water.level);
        assert!((state.x - expected[0]).hypot(state.y - expected[1]) < 0.001);
        assert!(keel_clear([state.x, state.y], water.level, support));
        shifted |= expected != p;
        for _ in 0..6 {
            state = movement.step(state, PitInput::default());
            assert_eq!(
                state.travel & MODE,
                BOAT,
                "stage {}, time {t}, {state:?}, wind {:?}",
                water.level,
                water.velocity
            );
        }
    }
    assert!(shifted);
}

#[test]
fn a_glancing_bow_skirts_the_launch_bank_with_a_valid_draft_until_handoff() {
    let ctx = room(6, 8);
    let movement = RoomMovement::new(ctx);
    let map = terrain(&ctx);
    let support = |x, y| movement.solids.support(&map, x, y);
    // Sample a year of currents and the gust that previously ejected
    // the rider beside a spit with a metre of water beneath the seat.
    for start in (0..32)
        .map(|i| 1_798_011_322. + 48. * f64::from(i))
        .chain([1_798_030_655.])
    {
        let mut s = PitState {
            x: 4.5,
            y: 4.5,
            z: support(4.5, 4.5).unwrap(),
            ..Default::default()
        };
        for i in 0..165 {
            let now = start + f64::from(i) / 30.;
            let contact = WaterContact::at(&ctx, water_field(&ctx, now), now, [s.x, s.y], false);
            s.ambient = contact.encode();
            let input = if i < 6 {
                PitInput {
                    buttons: if i == 0 { PitInput::INTERACT } else { 0 },
                    ..Default::default()
                }
            } else {
                let dy = (arena::HALF - s.y).max(2.);
                let k = 127. / dy.hypot(s.x);
                PitInput {
                    mx: (-s.x * k).round() as i8,
                    my: (dy * k).round() as i8,
                    ..Default::default()
                }
            };
            let next = movement.step(s, input);
            assert_eq!(
                next.travel & MODE,
                BOAT,
                "{start} frame {i} from {s:?} to {next:?}"
            );
            assert!(keel_clear(
                [next.x, next.y],
                WaterContact::decode(s.ambient).level,
                support
            ));
            if i > 0 {
                assert!((next.x - s.x).hypot(next.y - s.y) < arena::MAX_SPEED * arena::DT + 0.01);
            }
            s = next;
            if crossing(s.x, s.y).is_some() {
                break;
            }
        }
        assert_eq!(
            crossing(s.x, s.y),
            Some((0, 1)),
            "stalled at {start}: {s:?}"
        );
    }
}

#[test]
fn a_skiff_and_a_diver_keep_support_through_a_real_deep_gate() {
    let a = room(6, 8);
    let b = room(6, 9);
    let north = RoomMovement::new(a);
    let south = RoomMovement::new(b);
    let seconds = 1_798_011_322.;
    let mut modes = Vec::new();
    for mode in [BOAT, SWIM, DIVE] {
        let mut moved = false;
        let mut s = PitState {
            x: 0.,
            y: 18.6,
            vy: 2.1,
            z: match mode {
                BOAT => -0.21,
                SWIM => -1.48,
                _ => -2.55,
            },
            travel: mode,
            ..Default::default()
        };
        for frame in 0..100 {
            let (ctx, ground) = if moved { (&b, &south) } else { (&a, &north) };
            let t = seconds + f64::from(frame) / 30.;
            let field = water_field(ctx, t);
            let water = WaterContact::at(ctx, field, t, [s.x, s.y], false);
            assert!(!water.solid);
            s.ambient = water.encode();
            let input = PitInput {
                my: 127,
                buttons: if mode == DIVE { PitInput::DIVE } else { 0 },
                ..Default::default()
            };
            let next = ground.step(s, input);
            assert_eq!(next.travel & MODE, mode, "frame {frame}: {next:?}");
            assert!(next.grounded());
            if mode == BOAT {
                assert!((next.z - water.level - 0.21).abs() < 0.002);
            }
            if mode == SWIM {
                assert!((next.z - water.level + SWIM_DRAFT).abs() < 0.002);
            }
            if mode == DIVE {
                assert!(next.z < water.level - 1.56);
            }
            if let Some(step) = crossing(next.x, next.y) {
                assert_eq!(step, (0, 1));
                assert!(!moved);
                s = into_neighbour(step, next);
                assert_eq!(s.travel, next.travel);
                assert_eq!(s.ambient, next.ambient);
                assert_eq!(s.z, next.z);
                moved = true;
            } else {
                s = next;
            }
            if moved && s.y > -18.75 {
                break;
            }
        }
        assert!(moved && s.y > -18.75, "mode {mode} stalled at {s:?}");
        modes.push(s.travel & MODE);
    }
    assert_eq!(modes, [BOAT, SWIM, DIVE]);
}

#[test]
fn skiffs_and_swimmers_keep_their_off_center_marine_lane_through_handoff() {
    let a = room(6, 8);
    let b = room(6, 9);
    let south = RoomMovement::new(a);
    let north = RoomMovement::new(b);
    assert_ne!(south.open() & 4, 0);
    assert_ne!(north.open() & 8, 0);
    for mode in [BOAT, SWIM] {
        let mut moved = false;
        let mut s = PitState {
            x: 8.,
            y: 18.6,
            z: -0.3,
            travel: mode,
            ..Default::default()
        };
        for frame in 0..100 {
            let (ctx, movement) = if moved { (&b, &north) } else { (&a, &south) };
            let seconds = 1_798_011_322. + f64::from(frame) / 30.;
            let field = water_field(ctx, seconds);
            let water = WaterContact::at(ctx, field, seconds, [s.x, s.y], false);
            if frame == 0 {
                s.z = water.level + if mode == BOAT { 0.21 } else { -SWIM_DRAFT };
            }
            let prior = s;
            s.ambient = water.encode();
            s = movement.step(
                s,
                PitInput {
                    my: 127,
                    ..Default::default()
                },
            );
            assert_eq!(s.travel & MODE, mode, "{s:?}");
            assert!(super::super::admissible_with_open(&s, movement.open()));
            assert!(
                (s.x - prior.x).abs() < 0.3 && s.x > 5.,
                "the vessel or swimmer stays in its broad lane: {s:?}"
            );
            if let Some(step) = crossing(s.x, s.y) {
                assert_eq!(step, (0, 1));
                assert!(!moved);
                let across = into_neighbour(step, s);
                assert_eq!(across.x.to_bits(), s.x.to_bits());
                assert!((across.y + super::super::ROOM_SIZE - s.y).abs() < 0.002);
                s = across;
                moved = true;
            }
            if moved && s.y > -18.75 {
                break;
            }
        }
        assert!(moved && s.y > -18.75, "{mode}: {s:?}");
    }
}

#[test]
fn interact_has_a_rising_edge_and_ice_overrides_boating() {
    let water = WaterContact {
        level: -0.48,
        velocity: [0.; 2],
        solid: false,
    };
    let ice = WaterContact {
        solid: true,
        ..water
    };
    let command = PitInput {
        buttons: PitInput::INTERACT,
        ..Default::default()
    };
    let release = PitInput::default();
    let s = PitState {
        z: -0.98,
        ..Default::default()
    };
    let crowded = water.float(s, command, s, -0.98, false);
    assert_eq!(crowded.travel, FOOT | USING);
    assert_eq!(
        water.float(crowded, command, crowded, -0.98, true).travel,
        FOOT | USING
    );
    let onboard = water.float(s, command, s, -0.98, true);
    assert_eq!(onboard.travel, BOAT | USING);
    let held = water.float(onboard, command, onboard, -0.98, true);
    assert_eq!(held.travel, onboard.travel);
    let sailing = water.float(held, release, held, -0.79, true);
    assert_eq!(sailing.travel, BOAT);
    let shore = water.float(sailing, command, sailing, -0.79, true);
    assert_eq!(shore.travel & MODE, FOOT);
    let skating = ice.float(s, command, s, -0.98, true);
    assert_eq!(skating.travel & MODE, ICE);
    assert!((skating.z - ice.level - 0.018).abs() < 0.001);
    assert_eq!(
        water.float(skating, release, skating, -2.1, true).travel,
        SWIM
    );
    assert_eq!(water.float(s, command, s, -40., true).travel & MODE, FOOT);
}

#[test]
fn a_skiff_needs_support_under_its_turning_keel() {
    let center = [0.; 2];
    let level = -0.37;
    assert!(keel_clear(center, level, |_, _| Some(level - 0.28)));
    for quarter in 0..4 {
        let grounding = |x: f32, y: f32| [x, y, -x, -y][quarter];
        // A shoal can lie beyond the beam, a raised step just below it,
        // or a cut can remove the floor entirely.
        for obstacle in [Some(level), Some(level - 0.08), None] {
            assert!(!keel_clear(center, level, |x, y| {
                if grounding(x, y) >= 1.2 {
                    obstacle
                } else {
                    Some(level - 1.5)
                }
            }));
        }
        assert!(!keel_clear(center, level, |x, y| {
            Some(if (grounding(x, y) - SKIFF_HALF_WIDTH).abs() < 0.05 {
                level - 0.14
            } else {
                level - 1.5
            })
        }));
    }
    // Allow the bow's actual upward sweep at the shore.
    assert!(keel_clear(center, level, |x, _| Some(if x > 1. {
        level - 0.15
    } else {
        level - 0.4
    })));
}

#[test]
fn shoals_reject_launch_and_beach_a_vessel_before_the_middle_runs_dry() {
    let ctx = room(6, 8);
    let movement = RoomMovement::new(ctx);
    let water = WaterContact {
        level: BASIN.level(),
        solid: false,
        velocity: [0.; 2],
    };
    let bed = |u, v| {
        movement
            .ground()
            .ground_at([u, v], crate::mobpit::GROUND_MASK)
            .map(|g| g.height)
    };
    let [mut samples, mut beside, mut afloat, mut beached] = [0; 4];
    for ix in -34..=34 {
        for iy in -34..=34 {
            let p = [ix as f32 * 0.5, iy as f32 * 0.5];
            let [x, y] = p;
            let Some(z) = bed(x, y) else { continue };
            let depth = water.draft(z);
            if !(EMBARK_DEPTH..=SWIM_DEPTH).contains(&depth)
                || !movement.solids.fits(p)
                || keel_clear(p, water.level, bed)
            {
                continue;
            }
            let state = PitState {
                x,
                y,
                z,
                ambient: water.encode(),
                ..Default::default()
            };
            let launch = movement.step(
                state,
                PitInput {
                    buttons: PitInput::INTERACT,
                    ..Default::default()
                },
            );
            if launch.travel & MODE == BOAT {
                assert!((launch.x - x).hypot(launch.y - y) < arena::PLAYER_RADIUS);
                assert!(keel_clear([launch.x, launch.y], water.level, bed));
                assert!(movement.solids.fits([launch.x, launch.y]));
                beside += 1;
            } else {
                samples += 1;
            }
            let moored = movement.step(
                PitState {
                    travel: BOAT,
                    z: water.level + 0.21,
                    ..state
                },
                PitInput::default(),
            );
            // It shoves off into clear water within reach, or it beaches.
            if moored.travel & MODE == BOAT {
                assert!((moored.x - x).hypot(moored.y - y) <= 0.11);
                assert!(keel_clear([moored.x, moored.y], water.level, bed));
                afloat += 1;
            } else {
                beached += 1;
            }
        }
    }
    assert!(
        samples > 0 && beside > 0 && afloat > 0 && beached > afloat,
        "rejected {samples}, seated {beside}, afloat {afloat}, beached {beached}"
    );
}

#[test]
fn skiff_sweep_clears_real_jambs_open_edges_and_obstacles_without_snap() {
    use crate::mobpit::boat_swept_blocked;
    let check = |a, b, open, aboard| boat_swept_blocked(a, b, [], open, aboard);
    // The exact same world-space trajectory expressed on either side of
    // a closed east/west gateway. The original player-radius lane at 2m
    // remains valid on foot but can no longer carry the wider craft.
    for across in [-2., -0.9, 0., 0.9, 2.] {
        let from = [17.5, across];
        let to = [20.7, across];
        let hit = check(from, to, 0, true);
        assert_eq!(hit, across.abs() > 2.5 - SKIFF_CLEARANCE_RADIUS);
        assert_eq!(
            hit,
            check([from[0] - 40., across], [to[0] - 40., across], 0, true)
        );
    }
    assert!(!check([17.5, 12.], [20.7, 12.], 1, true));
    assert!(!check([-22.5, 12.], [-19.3, 12.], 2, true));
    assert!(check([17.5, 19.], [20.7, 19.], 1, true));
    // Legacy boats already near a jamb can reverse straight out. Boarding
    // there is forbidden and turning into the stone cannot move the boat.
    assert!(check([19.5, 2.], [19.5, 2.], 0, false));
    assert!(!check([19.5, 2.], [18., 2.], 0, true));
    assert!(check([19.5, 2.], [20.0, 2.], 0, true));

    let rocks = [(0., 0., 0.4)];
    let sweep = |a, b, aboard| boat_swept_blocked(a, b, rocks, 15, aboard);
    assert!(sweep([-2.5, 0.], [2.5, 0.], true));
    assert!(!sweep([-2.5, 2.0], [2.5, 2.0], true));
    assert!(sweep([-1.0, 0.], [-1.0, 0.], false));
    assert!(!sweep([-1.0, 0.], [-2.5, 0.], true));
    assert!(sweep([-1.0, 0.], [-0.5, 0.], true));
}

#[test]
fn skiff_movement_can_steer_into_a_gateway_without_sideways_correction() {
    use crate::mobpit::{step_among, Colliders};
    let ground = Colliders::new();
    let step = |s, mx, my, open| {
        step_among(
            s,
            PitInput {
                mx,
                my,
                ..Default::default()
            },
            &[],
            &ground,
            open,
        )
    };
    let mut state = PitState {
        x: 16.0,
        y: 1.8,
        travel: BOAT,
        ..Default::default()
    };
    for _ in 0..50 {
        state = step(state, 127, 0, 0);
        assert!(
            (state.y - 1.8).abs() < 0.01,
            "sideways correction {state:?}"
        );
        assert!(crossing(state.x, state.y).is_none());
    }
    assert!(state.x > 17.5);
    // Steering along the wall into the actual free lane restores forward
    // movement. The complete craft fits the signed doorway crossing.
    for _ in 0..16 {
        state = step(state, 0, -127, 0);
        if state.y < 0.35 {
            break;
        }
    }
    for _ in 0..45 {
        state = step(state, 127, 0, 0);
        if crossing(state.x, state.y).is_some() {
            break;
        }
    }
    assert_eq!(crossing(state.x, state.y), Some((1, 0)), "{state:?}");
    assert!(state.y.abs() <= 2.5 - SKIFF_CLEARANCE_RADIUS + 0.01);
    let arrived = into_neighbour((1, 0), state);
    assert_eq!(arrived.travel, BOAT);
    assert_eq!(arrived.vx, state.vx);
    assert_eq!(arrived.y, state.y);

    // A fully open edge retains a broad crossing away from its posts.
    let mut along = PitState {
        x: 16.,
        y: 12.,
        travel: BOAT,
        ..Default::default()
    };
    for _ in 0..45 {
        along = step(along, 127, 0, 1);
        if crossing(along.x, along.y).is_some() {
            break;
        }
    }
    assert_eq!(crossing(along.x, along.y), Some((1, 0)));
    assert!((along.y - 12.).abs() < 0.01);
}

#[test]
fn the_authority_and_render_survey_pick_the_same_physical_sites() {
    let mut totals = [0; 3];
    for (x, y) in [
        (-12, 18),
        (4, -17),
        (-16, 16),
        (6, 8),
        (-3, -1),
        (0, 0),
        (-999982, 999974),
    ] {
        let ctx = room(x, y);
        let layout = pit_room(&ctx);
        let mesh = terrain(&ctx);
        let art = Sites::new(&ctx, &layout, &mesh);
        let physics = RoomMovement::new(ctx);
        let server = physics.sites();
        assert_eq!(art.garden, server.garden);
        assert_eq!(art.tree, server.tree);
        assert_eq!(art.smithy, server.smithy);
        assert_eq!(art.fall, server.fall);
        for (count, site) in
            totals
                .iter_mut()
                .zip([art.garden.map(|g| g.center), art.tree, art.smithy])
        {
            if let Some([x, y]) = site {
                *count += 1;
                assert!(mesh.surface(x, y).is_some_and(
                    |(h, _)| h > BASIN.level() + distributed_game_world::ecology::MAX_RISE
                ));
            }
        }
    }
    assert!(totals.iter().all(|n| *n > 0));
}

#[test]
fn the_spring_ledge_stops_players_and_lasers_but_leaves_the_plunge_pool_open() {
    use crate::mobpit::{PitInput, PitState, LAYER_SOLID};
    use distributed_game::collide::Ray;

    let ctx = room(0, -3);
    let movement = RoomMovement::new(ctx);
    let ledge = movement.sites().fall.expect("a spring");
    let [x, y] = ledge.pool;
    let [dx, dy] = ledge.forward;
    let shot = |z| Ray::new([x, y, z], [-dx, -dy, 0.], 2.5).mask(LAYER_SOLID);
    let world = movement.colliders();
    let hit = world
        .raycast(&shot(ledge.height - 0.1))
        .expect("hits the rock");
    let range = (x - hit.point[0]).hypot(y - hit.point[1]);
    assert!((1.1..1.5).contains(&range));
    let top = ledge
        .ledge()
        .map(|(_, _, h)| h)
        .fold(ledge.height, f32::max);
    assert!(world.raycast(&shot(top + 0.1)).is_none());
    let mut player = PitState {
        x,
        y,
        z: BASIN.level(),
        ..Default::default()
    };
    for _ in 0..50 {
        player = movement.step(
            player,
            PitInput {
                mx: (-127. * dx).round() as i8,
                my: (-127. * dy).round() as i8,
                ..Default::default()
            },
        );
        for (p, radius, _) in ledge.ledge() {
            assert!(
                (player.x - p[0]).hypot(player.y - p[1]) >= radius + arena::PLAYER_RADIUS - 0.001
            );
        }
    }
    assert!((player.x - x).hypot(player.y - y) > 0.2);
}

#[test]
fn mobile_creatures_wade_float_and_stand_on_intact_ice() {
    for height in [0.9, 1.5, 2., 2.8] {
        let level = -0.42;
        let draft = height * 0.58;
        let dry = MobSupport::at(0., level, false, height);
        assert_eq!(dry, MobSupport::default());
        let shallow = MobSupport::at(level - draft * 0.5, level, false, height);
        assert_eq!(shallow.travel, FOOT);
        assert!((shallow.z - (level - draft * 0.5)).abs() < 1e-6);
        assert!((shallow.pace - 0.775).abs() < 1e-6);
        let at_bank = MobSupport::at(level - draft + 0.001, level, false, height);
        let afloat = MobSupport::at(level - draft - 0.001, level, false, height);
        assert_eq!(at_bank.travel, FOOT);
        assert_eq!(afloat.travel, SWIM);
        assert!((afloat.z - at_bank.z).abs() < 0.002);
        assert!((afloat.pace - at_bank.pace).abs() < 1e-5);
        let deep = MobSupport::at(-3.6, level, false, height);
        assert_eq!(deep, afloat);
        let frozen = MobSupport::at(-3.6, level, true, height);
        assert_eq!(frozen.travel, ICE);
        assert_eq!(frozen.z, level + 0.018);
        assert!(frozen.pace > deep.pace);
    }
}

#[test]
fn wet_fuel_uses_the_same_local_snow_and_temperature_across_room_ownership() {
    let west = room(-15, -18);
    let east = room(-14, -18);
    let mut snow = 0_f32;
    for t in (1_798_011_252..1_798_011_444).step_by(6) {
        let seconds = f64::from(t);
        for y in [-19., 0., 19.] {
            let a = [20.2, y];
            let b = [-19.8, y];
            let first = fuel_weather(&west, a, seconds);
            let second = fuel_weather(&east, b, seconds);
            // Construct the same global site through either room's apron.
            for (a, b) in [
                (first.rain, second.rain),
                (first.snow, second.snow),
                (first.melt, second.melt),
                (first.wetness, second.wetness),
            ] {
                assert!((a - b).abs() < 1e-5);
                assert!((0. ..=1.).contains(&a));
            }
            let point = world(&west, a);
            let altitude = altitude(west.seed, point);
            let local = distributed_game_world::ecology::seasonal_drainage(
                west.seed,
                point,
                seconds,
                |t| cold_at_altitude(west.seed, altitude, t),
            );
            assert_eq!(first.snow, local.snow);
            assert_eq!(first.melt, local.melt);
            assert_eq!(first, fuel_weather_at_altitude(&west, a, seconds, altitude));
            snow = snow.max(first.snow);
        }
    }
    assert!(snow > 0.1);
}
