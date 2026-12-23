use super::*;
use crate::mobpit::{crossing, into_neighbour, pit_room, terrain, RoomMovement, DEFAULT_SEED};

fn room(x: i32, y: i32) -> PitRoomContext {
    PitRoomContext {
        seed: DEFAULT_SEED,
        x,
        y,
    }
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
    let onboard = water.float(s, command, s, -0.98);
    assert_eq!(onboard.travel, BOAT | USING);
    let held = water.float(onboard, command, onboard, -0.98);
    assert_eq!(held.travel, onboard.travel);
    let sailing = water.float(held, release, held, -0.79);
    assert_eq!(sailing.travel, BOAT);
    let shore = water.float(sailing, command, sailing, -0.79);
    assert_eq!(shore.travel & MODE, FOOT);
    let skating = ice.float(s, command, s, -0.98);
    assert_eq!(skating.travel & MODE, ICE);
    assert!((skating.z - ice.level - 0.018).abs() < 0.001);
    assert_eq!(water.float(skating, release, skating, -2.1).travel, SWIM);
    assert_eq!(water.float(s, command, s, -40.).travel & MODE, FOOT);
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
