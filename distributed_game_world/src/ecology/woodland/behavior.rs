//! Deterministic boundaries between stored, active and atmospheric state.
use super::bed::{address, xy};
use super::*;
use crate::combustion::Reaction;

const STRAW: FuelMass = FuelMass {
    green: 0.,
    cured: 0.85,
    litter: 0.,
    wood: 0.,
};
const EAST: [f32; 2] = [5.5, 0.];

fn stand(survey: impl Fn(i32, i32) -> FuelMass) -> Woodland {
    let mut w = Woodland::new(73, 40., |_| FuelCell {
        fuel: 0.85,
        fuel_rate: 0.725,
        moisture: 0.12,
        ..Default::default()
    });
    w.front.config.ember_capacity = 0;
    w.set_landscape([-80, 280], 73, 0.25, |i| FuelBed {
        mass: std::array::from_fn(|j| {
            let [x, y] = xy(i, j);
            survey(x as i32 - 20, y as i32 - 20)
        }),
        moisture: [0.12; SITES],
        ..Default::default()
    });
    w.set_tick(7_200_000_000);
    w
}

fn site(w: &Woodland, x: i32, y: i32) -> Reaction {
    let (i, j) = address((x + 20) as usize, (y + 20) as usize);
    w.bed.tiles[i].at(j, w.exact_scar(i))
}

fn advance(w: &mut Woodland, quarters: usize, wind: [f32; 2]) {
    for _ in 0..quarters {
        w.step(0.25, wind, 0., |_| -5.);
    }
}

#[test]
fn local_fire_time_accumulates_across_frames() {
    for hz in [30, 60, 120] {
        let mut w = stand(|_, _| STRAW);
        assert!(w.kindle([0.5, 0.5], 1.));
        w.set_tick(100);
        w.step(0.25, EAST, 0., |_| -5.);
        assert_eq!(w.bed.tick, 100);
        for _ in 0..hz {
            w.step(1. / hz as f32, EAST, 0., |_| -5.);
        }
        assert_eq!(w.bed.tick, 104, "{hz} Hz");
    }
}

#[test]
fn converted_scar_survives_both_direct_ignition_and_adjacent_preheat() {
    let mut w = stand(|_, _| STRAW);
    w.restore_precise(&[(55, 0., 0.75), (54, 0., 0.98)], 0.);
    assert!(!w.kindle([-0.5, 0.5], 1.));
    assert!(w.kindle([0.5, 0.5], 1.));
    assert!(w.front.fuel[55] <= 0.85 * 0.25);
    assert!((site(&w, 1, 0).spent(STRAW) - 0.75).abs() < 1e-5);
    advance(&mut w, 1, [-7., 0.]);
    assert!(site(&w, -1, 0).heat > 0.);
    assert!(site(&w, -1, 0).spent(STRAW) > 0.97);
    assert!(!w.kindle([-0.5, 0.5], 1.));
    assert!(w.release_at([-0.5, 0.5]) == 0.);
    let still_lit = w.release_at([0.5, 0.5]);
    assert!(w.age_ember_after_quench([1.5, 0.5], 10., 8.));
    assert_eq!(w.release_at([0.5, 0.5]), still_lit);
    advance(&mut w, 1, [0.; 2]);
    assert!(site(&w, 1, 0).spent(STRAW) > 0.90);
    assert!(site(&w, 2, 0).spent(STRAW) < 0.76);
}

#[test]
fn a_quarter_restores_without_relighting_reseeding_or_rounding_and_truncation_is_atomic() {
    let make = || {
        let mut w = stand(|_, _| STRAW);
        w.front.config.ember_capacity = flights::LOCAL_LIMIT;
        w.front.config.ember_rate = 10.;
        w
    };
    let mut continuous = make();
    assert!(continuous.kindle([0.5, 0.5], 1.));
    advance(&mut continuous, 20, EAST);
    assert!(!continuous.front.embers.is_empty());
    let save = continuous.checkpoint();
    let mut restored = make();
    assert!(restored.restore_checkpoint(&save, 0.));
    assert_eq!(restored.checkpoint(), save);
    assert_eq!(restored.fireline(), continuous.fireline());
    let mut torn = save.clone();
    torn.replace_range(10..11, "?");
    for bad in [
        torn.as_str(),
        &save[..save.len() - 3],
        &save[..save.len() / 2],
        "",
        "1",
        "2",
    ] {
        assert!(!restored.restore_checkpoint(bad, 0.));
        assert_eq!(restored.checkpoint(), save);
    }
    for _ in 0..20 {
        advance(&mut continuous, 1, EAST);
        advance(&mut restored, 1, EAST);
        assert_eq!(restored.front.fuel, continuous.front.fuel);
        assert_eq!(restored.front.heat, continuous.front.heat);
        assert_eq!(
            restored.front.stats.fuel_consumed,
            continuous.front.stats.fuel_consumed
        );
        assert_eq!(restored.checkpoint(), continuous.checkpoint());
    }
    assert!(restored.restore_checkpoint(&save, 600.));
    assert!(restored.front.embers.is_empty());
    assert!(restored.fire_patches().is_empty());
    assert!(restored.visible.is_empty());
    assert!(!restored.awake);
}

#[test]
fn a_burning_metre_does_not_melt_its_neighbors_snow_shield() {
    let mut w = stand(|_, _| STRAW);
    assert!(w.kindle([0.5, 0.5], 1.));
    advance(&mut w, 1, EAST);
    let snow = FuelWeather {
        snow: 0.58,
        ..Default::default()
    };
    assert!(site(&w, 0, 0).release > 0.2);
    assert!(!w.kindle_weather([1.5, 0.5], 1., snow));
    for _ in 0..5 {
        w.step_weather_spatial(0.25, EAST, |_| snow, |_| -5.);
    }
    assert!(site(&w, 0, 0).release > 0.1);
    let edge = site(&w, 1, 0);
    assert!(!edge.reached && !edge.warm());
}

#[test]
fn a_retreating_channel_leaves_only_its_own_metres_wet_through_a_save() {
    let make = || stand(|_, _| STRAW);
    let mut w = make();
    assert!(w.kindle([0.5, 0.5], 1.));
    advance(&mut w, 2, EAST);
    w.step(0.25, EAST, 0., |uv| {
        if Scar::index(uv) == 55 && Scar::site(uv) == 0 {
            1.
        } else {
            -5.
        }
    });
    assert_eq!(w.release_at([0.5, 0.5]), 0.);
    assert!(site(&w, 0, 0).quenched);
    let mut shore = make();
    assert!(shore.restore_checkpoint(&w.checkpoint(), 0.));
    assert!(site(&shore, 0, 0).quenched);
    advance(&mut shore, 2, EAST);
    assert!(!shore.kindle([0.5, 0.5], 1.));
    assert!(shore.kindle([1.5, 0.5], 1.));
    assert_eq!(shore.release_at([0.5, 0.5]), 0.);
    advance(&mut shore, 12, [-9., 0.]);
    assert_eq!(shore.release_at([0.5, 0.5]), 0.);
    shore.age_existing(20.);
    assert!(shore.kindle([0.5, 0.5], 1.));
}

#[test]
fn delayed_heat_and_green_cover_are_not_a_source_of_gas() {
    let mut w = stand(|x, _| {
        if x == 0 {
            FuelMass {
                green: 0.85,
                ..Default::default()
            }
        } else {
            STRAW
        }
    });
    let p = [0.5, 0.5];
    assert!(!w.can_kindle(p, FuelWeather::default(), 0.12));
    assert!(!w.kindle(p, 1.));
    assert!(w.bed.tiles[55].sites.is_none());
    assert!(w.age_ember([1.5, 0.5], 2.));
    assert!(site(&w, 1, 0).heat > 0.5);
    assert!(!w.has_flame(55));
    assert!(!w.has_live_fire());
    advance(&mut w, 4, EAST);
    assert_eq!(site(&w, 2, 0).heat, 0.);
    assert_eq!(w.front.stats.burning, 0);
    assert_eq!(w.front.stats.fuel_consumed, 0.);
}

#[test]
fn a_change_of_season_drops_surviving_stems_into_litter_without_replacing_loss() {
    let mut w = stand(|_, _| STRAW);
    w.restore_precise(&[(55, 0., 0.5)], 0.);
    assert!(w.kindle([0.5, 0.5], 1.));
    let before = site(&w, 0, 0).remaining();
    w.set_landscape([-80, 280], 73, 0.79, |_| FuelBed {
        mass: [FuelMass {
            cured: 0.17,
            litter: 0.68,
            ..Default::default()
        }; SITES],
        ..Default::default()
    });
    let fallen = site(&w, 0, 0);
    assert!((fallen.stock.litter - before * 0.8).abs() < 1e-5);
    assert!((fallen.remaining() - before).abs() < 1e-5);
}

#[test]
fn the_front_forks_around_a_channel_then_meets_on_the_far_bank() {
    let mut w = stand(|x, y| {
        if (-5..=5).contains(&x) && y.abs() <= 1 {
            STRAW
        } else {
            FuelMass::default()
        }
    });
    assert!(w.kindle([-4.5, 0.5], 1.));
    let mut divided = false;
    let mut joined = false;
    for _ in 0..80 {
        w.step(0.25, EAST, 0., |uv| {
            let x = (uv[0] * 40.).floor() as i32 - 20;
            let y = (uv[1] * 40.).floor() as i32 - 20;
            if y == 0 && (-2..=1).contains(&x) {
                1.
            } else {
                -5.
            }
        });
        for x in -2..=1 {
            let cut = site(&w, x, 0);
            assert!(!cut.reached && cut.heat == 0. && cut.spent(STRAW) == 0.);
        }
        let arms = [site(&w, 0, -1), site(&w, 0, 1)];
        let bridge = site(&w, 2, 0);
        divided |= arms.iter().all(|s| s.release > 0.1) && !bridge.reached;
        if bridge.release > 0.1 && !joined {
            assert!(divided);
            assert!(arms
                .iter()
                .all(|s| s.age > bridge.age && s.spent(STRAW) > bridge.spent(STRAW)));
            joined = true;
        }
    }
    assert!(divided && joined && site(&w, 5, 0).spent(STRAW) > 0.9);
    // No corner shortcut across a missing face.
    let mut corner = stand(|x, y| if x == y { STRAW } else { FuelMass::default() });
    assert!(corner.kindle([0.5, 0.5], 1.));
    advance(&mut corner, 32, EAST);
    assert!(!site(&corner, 1, 1).reached);
}

#[test]
fn a_wind_reversal_turns_the_head_without_restarting_the_rear() {
    let mut w = stand(|_, y| if y == 0 { STRAW } else { FuelMass::default() });
    assert!(w.kindle([0.5, 0.5], 1.));
    advance(&mut w, 6, [10., 0.]);
    let first = site(&w, 0, 0);
    assert!(site(&w, 1, 0).reached && !site(&w, -1, 0).reached);
    advance(&mut w, 6, [-10., 0.]);
    assert!(site(&w, -1, 0).reached);
    assert!(site(&w, 0, 0).age > first.age + 1.45);
    advance(&mut w, 20, [-10., 0.]);
    assert!(site(&w, -3, 0).reached);
    assert!(site(&w, 0, 0).release < 0.001 && site(&w, 0, 0).spent(STRAW) > 0.99);
}

#[test]
fn a_bucket_cuts_only_the_near_arm_and_both_sides_agree_on_reach() {
    let mut w = stand(|_, _| STRAW);
    let near = [0.5, 0.5];
    let far = [3.5, 0.5];
    for root in [near, far] {
        assert!(w.kindle(root, 1.));
    }
    let observer = |w: &Woodland| {
        let mut v = FireView::default();
        let rows: Vec<_> = w.fire_patches().iter().map(|p| p.data.clone()).collect();
        assert!(v.observe(w.fireline(), &rows));
        v
    };
    let p = bed::uv(55, 0);
    let q = bed::uv(55, 3);
    let reach = 1.3 / 40.;
    assert!(w.can_douse(p, reach) && observer(&w).can_douse(p, reach));
    let mut history = Vec::new();
    w.douse_sites(near, 1.3, |i, mask, ttl| history.push((i, mask, ttl)));
    assert!(history
        .iter()
        .any(|&(i, m, ttl)| i == 55 && m == 0b10011 && ttl >= 10));
    let v = observer(&w);
    assert!(!w.can_douse(p, reach) && !v.can_douse(p, reach));
    assert!(w.can_douse(q, reach) && v.can_douse(q, reach));
    assert_eq!(v.patch(55).unwrap().quenched, 1);
    assert!(w.release_at(near) == 0. && w.release_at(far) > 0.42);
    assert!(!w.kindle(near, 1.));
    assert!(w.kindle([3.5, 3.5], 1.));
}

#[test]
fn an_ember_in_flight_keeps_the_fire_live_after_its_source_is_doused() {
    let mut w = stand(|_, _| STRAW);
    let source = [0.5, 0.5];
    let landing = [4.5, 0.5];
    assert!(w.kindle(source, 1.));
    w.front.embers.push(crate::combustion::Ember {
        from: [5, 5],
        to: [6, 5],
        progress: 0.75,
        life: 0.5,
        size: 0.5,
        heat: 1.,
    });
    w.douse(source, 1.);
    assert!(!w.has_flame(55) && w.has_live_fire());
    advance(&mut w, 1, EAST);
    assert!(w.front.embers.is_empty());
    assert!(w.has_flame(56) && w.has_live_fire());
    w.douse(landing, 1.);
    assert!(!w.has_live_fire());
}

#[test]
fn a_single_hot_metre_can_feed_a_face_but_a_douse_cancels_the_outgoing_pulse() {
    let mut w = stand(|_, _| STRAW);
    let tip = [19.5, 0.5];
    assert!(w.kindle(tip, 1.));
    advance(&mut w, 1, EAST);
    assert_eq!(w.face(1).iter().map(|s| s.lane).collect::<Vec<_>>(), [20]);
    for edge in [0, 2, 3, 4] {
        assert!(w.face(edge).is_empty());
    }
    w.douse(tip, 0.8);
    assert!(w.face(1).is_empty());
    assert!(w.release_at(tip) == 0.);
}
