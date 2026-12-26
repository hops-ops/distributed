use super::*;
use crate::ecology::woodland::{FirePatch, FireSample};

fn fuel(anchor: usize, bed: [f32; SAMPLES]) -> Fuel {
    Fuel {
        bed,
        anchor: offset(anchor),
        wind: [0.; 2],
        scar: Scar {
            heat: 1.,
            char: 0.5,
        },
    }
}

fn update(line: &mut Fireline, seed: u32, dt: f32, observations: &[(Key, Fuel)]) {
    line.begin(seed, dt);
    for &(key, fuel) in observations {
        line.observe(key, fuel);
    }
    line.finish();
}

fn samples(line: &Fireline, key: Key) -> [Scar; SAMPLES] {
    let patch = line.patch(key).expect("observed fire patch");
    std::array::from_fn(|i| patch.sample(i))
}

#[test]
fn repeated_nonfinite_firebreaks_do_not_restart_spread() {
    let mut line = Fireline::default();
    for frame in 0..30 {
        let mut bed = [0.; SAMPLES];
        bed[2] = if frame % 2 == 0 {
            f32::NAN
        } else {
            f32::NEG_INFINITY
        };
        update(&mut line, 4, 0.05, &[([0, 0], fuel(0, bed))]);
    }
    let seen = samples(&line, [0, 0]);
    assert!(seen[1].heat > 0.);
    assert_eq!(seen[2].heat, 0.);
}

#[test]
fn flame_follows_a_winding_supported_path() {
    let key = [2, -3];
    let route = [0, 1, 5, 6, 10, 14, 15];
    let mut bed = [f32::NEG_INFINITY; SAMPLES];
    for i in route {
        bed[i] = 0.2;
    }
    let stand = [(key, fuel(route[0], bed))];
    let mut line = Fireline::default();
    update(&mut line, 4, 0.05, &stand);
    let first = samples(&line, key);
    assert!(first[0].heat > 0. && first[0].heat < 1.);
    assert!(first[1..].iter().all(|s| s.heat == 0.));

    let mut arrival = [None; SAMPLES];
    for frame in 1..=100 {
        update(&mut line, 4, 0.025, &stand);
        for (i, scar) in samples(&line, key).iter().enumerate() {
            if scar.heat > 0. {
                arrival[i].get_or_insert(frame);
            }
        }
    }
    assert!(route.windows(2).all(|p| arrival[p[0]] < arrival[p[1]]));
    for (i, scar) in samples(&line, key).iter().enumerate() {
        let expected = if route.contains(&i) {
            stand[0].1.scar
        } else {
            Scar::default()
        };
        assert_eq!(*scar, expected, "sample {i}");
    }
    assert!(line.patch([key[0] + 1, key[1]]).is_none());
}

#[test]
fn wind_cannot_jump_a_missing_strip_or_a_steep_drop() {
    let key = [0, 0];
    for barrier in [f32::NEG_INFINITY, -1.3] {
        let bed = std::array::from_fn(|i| {
            if i % SIDE == 2 || barrier.is_finite() && i % SIDE == 3 {
                barrier
            } else {
                0.2
            }
        });
        let mut patch = fuel(4, bed);
        patch.wind = [30., 0.];
        let mut line = Fireline::default();
        for _ in 0..30 {
            update(&mut line, 7, 0.1, &[(key, patch)]);
        }
        let scars = samples(&line, key);
        for row in scars.as_chunks::<SIDE>().0 {
            assert_eq!(&row[..2], &[patch.scar; 2]);
            assert_eq!(&row[2..], &[Scar::default(); 2]);
        }
    }
}

#[test]
fn a_new_wet_break_cancels_unreached_arrivals_until_the_ground_drains() {
    let key = [0, 0];
    let dry = fuel(4, [0.2; SAMPLES]);
    let mut line = Fireline::default();
    update(&mut line, 7, 0.05, &[(key, dry)]);
    assert_eq!(samples(&line, key)[7].heat, 0.);

    let flooded = Fuel {
        bed: std::array::from_fn(|i| {
            if i % SIDE == 2 {
                f32::NEG_INFINITY
            } else {
                0.2
            }
        }),
        ..dry
    };
    for _ in 0..20 {
        update(&mut line, 7, 0.05, &[(key, flooded)]);
    }
    for row in samples(&line, key).as_chunks::<SIDE>().0 {
        assert_eq!(&row[..2], &[dry.scar; 2]);
        assert_eq!(&row[2..], &[Scar::default(); 2]);
    }

    for _ in 0..20 {
        update(&mut line, 7, 0.05, &[(key, dry)]);
    }
    assert_eq!(samples(&line, key), [dry.scar; SAMPLES]);
}

#[test]
fn established_front_enters_the_facing_sample_across_signed_seams() {
    for (before, after, exit, entry, across) in [
        ([-1, 2], [0, 2], 7, 4, [4, 5, 6, 7]),
        ([2, -1], [2, 0], 13, 1, [1, 5, 9, 13]),
    ] {
        let mut bed = [f32::NEG_INFINITY; SAMPLES];
        for i in across {
            bed[i] = 0.2;
        }
        let stand = fuel(exit, bed);
        let mut line = Fireline::default();
        for _ in 0..5 {
            update(&mut line, 7, 0.1, &[(before, stand)]);
        }
        update(&mut line, 7, 0.1, &[(after, stand), (before, stand)]);
        assert!(line.patch(before).unwrap().source_heat() > 0.);
        assert!(samples(&line, after)[entry].heat > 0.);
        assert_eq!(line.patch(after).unwrap().source_heat(), 0.);
    }
}

#[test]
fn one_packet_follows_the_front_through_multiple_rows_in_either_order() {
    let old = [-1, -1];
    let east = [0, -1];
    let north = [0, 0];
    let last = [1, 0];
    let upper_east = fuel(3, [0.2; SAMPLES]);
    let upper_north = fuel(13, [0.2; SAMPLES]);
    let end = fuel(15, [0.2; SAMPLES]);
    let west = fuel(7, [0.2; SAMPLES]);
    let packet = [
        (old, west),
        (east, upper_east),
        (north, upper_north),
        (last, end),
    ];
    let reversed = [packet[3], packet[2], packet[1], packet[0]];
    let mut forward = Fireline::default();
    let mut backward = Fireline::default();
    for _ in 0..8 {
        update(&mut forward, 7, 0.1, &packet[..1]);
        update(&mut backward, 7, 0.1, &packet[..1]);
    }
    update(&mut forward, 7, 0.09, &packet);
    update(&mut backward, 7, 0.09, &reversed);
    assert!(samples(&forward, east)[4].heat > 0.);
    for key in [east, north, last] {
        assert_eq!(forward.patch(key).unwrap().source_heat(), 0.);
    }
    assert!(samples(&forward, north).iter().all(|s| s.heat == 0.));
    assert!(samples(&forward, last).iter().all(|s| s.heat == 0.));
    for _ in 0..45 {
        for (key, _) in packet {
            assert_eq!(samples(&forward, key), samples(&backward, key));
        }
        update(&mut forward, 7, 0.04, &packet);
        update(&mut backward, 7, 0.04, &reversed);
    }
    for key in [east, north, last] {
        assert_eq!(forward.patch(key).unwrap().source_heat(), 1.);
    }
}

#[test]
fn disconnected_reported_ignitions_remain_spots_and_ties_use_signed_order() {
    let leading = [-1, 0];
    let downwind = [0, 0];
    let spot = [2, 0];
    let bed = [0.2; SAMPLES];
    let packet = [
        (spot, fuel(7, bed)),
        (downwind, fuel(7, bed)),
        (leading, fuel(7, bed)),
    ];
    let mut line = Fireline::default();
    update(&mut line, 7, 0.05, &packet);
    assert!(line.patch(leading).unwrap().source_heat() > 0.);
    assert_eq!(line.patch(downwind).unwrap().source_heat(), 0.);
    assert!(line.patch(spot).unwrap().source_heat() > 0.);
    assert!(line.patch([1, 0]).is_none());
}

#[test]
fn quenching_removes_heat_immediately_and_preserves_cooling_char() {
    let key = [0, 0];
    let stand = fuel(0, [0.2; SAMPLES]);
    let mut line = Fireline::default();
    for _ in 0..12 {
        update(&mut line, 7, 0.1, &[(key, stand)]);
    }
    assert_eq!(samples(&line, key), [stand.scar; SAMPLES]);
    let doused = Fuel {
        scar: Scar {
            heat: 0.,
            char: 0.4,
        },
        ..stand
    };
    update(&mut line, 7, 0.01, &[(key, doused)]);
    let cooled = samples(&line, key);
    assert!(cooled
        .iter()
        .all(|s| s.heat == 0. && (0.4..=0.5).contains(&s.char)));

    update(&mut line, 7, 0.02, &[(key, stand)]);
    let rekindled = samples(&line, key);
    assert!(rekindled[0].heat > 0.);
    assert!(rekindled[1..].iter().all(|s| s.heat == 0.));
    assert!(rekindled[15].char >= 0.4);
}

#[test]
fn leaving_the_window_or_changing_seed_starts_a_new_visual_observation() {
    let key = [-32, -1];
    let stand = [(key, fuel(0, [0.2; SAMPLES]))];
    let mut line = Fireline::default();
    for _ in 0..12 {
        update(&mut line, 7, 0.1, &stand);
    }
    assert_eq!(samples(&line, key)[15].heat, 1.);
    update(&mut line, 7, 0.1, &[]);
    assert!(line.patch(key).is_none());
    update(&mut line, 7, 0.04, &stand);
    let reentered = samples(&line, key);
    assert!(reentered[0].heat > 0. && reentered[15].heat == 0.);

    for _ in 0..12 {
        update(&mut line, 7, 0.1, &stand);
    }
    assert_eq!(samples(&line, key)[15].heat, 1.);
    update(&mut line, 8, 0.04, &stand);
    assert_eq!(samples(&line, key), reentered);
}

#[test]
fn attack_envelope_is_stable_at_different_small_timesteps() {
    let key = [-1, 0];
    let path = [(key, fuel(0, [0.2; SAMPLES]))];
    let after = |frames: u32| {
        let mut line = Fireline::default();
        for _ in 0..frames {
            update(&mut line, 7, 0.40 / frames as f32, &path);
        }
        samples(&line, key)
    };
    let slow = after(10);
    let fast = after(40);
    assert!(slow.iter().any(|s| s.heat > 0. && s.heat < 1.));
    assert!(slow.iter().any(|s| s.heat == 0.));
    for (a, b) in slow.iter().zip(fast) {
        assert!((a.heat - b.heat).abs() < 0.00001, "{a:?} != {b:?}");
        assert!((a.char - b.char).abs() < 0.00001, "{a:?} != {b:?}");
    }
}

fn observation(patch: Option<&FirePatch>, tick: u64, elapsed: f32) -> Authority<'_> {
    Authority {
        tick,
        elapsed,
        patch,
        bed: [0.2; SAMPLES],
        ground: u16::MAX,
        char: 0.52,
        wind: [4., 0.],
    }
}

fn release(generation: u16, reached: u16) -> FirePatch {
    FirePatch {
        index: 0,
        generation,
        reached,
        quenched: 0,
        sites: [FireSample {
            release: 0.70,
            glow: 0.26,
            smoke: 0.33,
            heat: 0.48,
            char: 0.52,
            age: 1.2,
            wood: false,
        }; SAMPLES],
        ..FirePatch::default()
    }
}

fn emissions(line: &Fireline, key: Key) -> [FireSample; SAMPLES] {
    let patch = line.patch(key).expect("observed authoritative patch");
    std::array::from_fn(|i| patch.emission(i).unwrap())
}

#[test]
fn authority_budget_and_reach_are_preserved_for_a_late_viewer() {
    let mut line = Fireline::default();
    let key = [-1, 4];
    let patch = release(3, 0x13);
    line.begin(17, 1. / 60.);
    line.observe_release(key, observation(Some(&patch), 301, 0.12));
    line.finish();
    let view = emissions(&line, key);
    let power: f32 = view.iter().map(|s| s.release).sum();
    assert!((power - 2.1).abs() < 0.001);
    for (i, s) in view.into_iter().enumerate() {
        if (1 << i) & patch.reached != 0 {
            assert!((s.age - 1.32).abs() < 0.001);
            assert_eq!(s.heat, 0.48);
        } else {
            assert_eq!(s.release, 0.);
            assert_eq!(s.heat, 0.);
        }
    }
}

#[test]
fn ordinary_retirement_breaks_up_at_all_display_rates() {
    let keys = [[-1, 4], [0, 4], [-1, 5], [0, 5]];
    let patch = release(3, u16::MAX);
    for hz in [30., 60., 120.] {
        for phase in [0., 0.003, 0.011] {
            let dt = 1. / hz;
            let mut line = Fireline::default();
            let mut previous = [SAMPLES; 4];
            let mut largest_cell_loss = 0;
            let mut largest_frame_loss = 0;
            let mut stopped = 0;
            for frame in 0..(4. * hz) as u32 {
                let t = frame as f32 * dt + phase;
                let tick = (t / 0.25).floor() as u64;
                line.begin(17, dt);
                for key in keys {
                    line.observe_release(
                        key,
                        observation((tick == 0).then_some(&patch), tick, t - tick as f32 * 0.25),
                    );
                }
                line.finish();
                let next = keys.map(|key| {
                    emissions(&line, key)
                        .iter()
                        .filter(|s| s.release > 0.025)
                        .count()
                });
                let losses: [usize; 4] =
                    std::array::from_fn(|i| previous[i].saturating_sub(next[i]));
                largest_cell_loss = largest_cell_loss.max(losses.into_iter().max().unwrap());
                largest_frame_loss = largest_frame_loss.max(losses.into_iter().sum());
                previous = next;
                if next == [0; 4] {
                    stopped = frame;
                    break;
                }
            }
            assert!(
                largest_cell_loss <= 6,
                "{hz} Hz, {phase}: {largest_cell_loss}"
            );
            assert!(
                largest_frame_loss <= 14,
                "{hz} Hz, {phase}: {largest_frame_loss}"
            );
            assert!(stopped > hz as u32 / 2);
            assert!(keys
                .iter()
                .all(|&key| emissions(&line, key).iter().all(|s| s.char == 0.52)));
        }
    }
}

#[test]
fn hard_stop_ends_local_emission_and_wet_ground_cannot_replay_an_old_sample() {
    let key = [-2, -8];
    let mut line = Fireline::default();
    let mut patch = release(2, u16::MAX);
    line.begin(17, 0.016);
    line.observe_release(key, observation(Some(&patch), 391, 0.));
    line.finish();
    assert!(emissions(&line, key).iter().all(|s| s.release > 0.));

    patch.quenched = 1;
    let mut flood = observation(Some(&patch), 392, 0.);
    flood.bed[1] = f32::NEG_INFINITY;
    line.begin(17, 0.016);
    line.observe_release(key, flood);
    line.finish();
    let view = emissions(&line, key);
    for s in &view[..2] {
        assert_eq!([s.release, s.glow, s.smoke, s.heat], [0.; 4]);
        assert_eq!(s.char, 0.52);
    }
    assert!(view[2].release > 0.9 * 0.70);
    let (hit, power) = line.patch(key).unwrap().quench_contact().unwrap();
    assert_eq!(hit, 0);
    assert!(power > 0.1);

    line.begin(17, 0.016);
    line.observe_release(key, observation(Some(&patch), 392, 0.02));
    assert_eq!(emissions(&line, key)[1].release, 0.);
    assert!(line.patch(key).unwrap().quench_contact().is_none());
    let mut late = Fireline::default();
    late.begin(17, 0.016);
    late.observe_release(key, observation(Some(&patch), 392, 0.02));
    assert!(late.patch(key).unwrap().quench_contact().is_none());
}

#[test]
fn wind_turn_and_merge_do_not_restart_surviving_root_ages() {
    let key = [-1, 2];
    let mut line = Fireline::default();
    let mut patch = release(3, 0x0f);
    let mut active = observation(Some(&patch), 4, 0.);
    line.begin(17, 0.05);
    line.observe_release(key, active);
    let before = emissions(&line, key)[0];
    patch.generation += 1;
    patch.reached |= 1 << 4;
    patch.sites[0].age += 0.25;
    patch.sites[4].age = 0.;
    active = observation(Some(&patch), 5, 0.03);
    active.wind = [0., 4.];
    line.begin(17, 0.05);
    line.observe_release(key, active);
    assert!(emissions(&line, key)[0].age > before.age);
    assert!(emissions(&line, key)[4].release < 0.18);
    let [east, north] = line.patch(key).unwrap().wind();
    assert!(east > 2. && north > 0. && north < 2.);
}
