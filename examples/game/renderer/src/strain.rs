//! How far movements pull the sleeves and the shoulders of what a figure wears.
use crate::motion_bank::Clip::*;
use crate::rig_fixture::{Figure, Part, Pose};
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3 as V;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as V;

/// For each triangle its area at rest, and how much longer the cloth in it is now in the
/// direction in which it is pulled most.
fn pulled(part: &Part, now: &[V]) -> Vec<(f64, f64)> {
    let triangles = part.index.as_chunks::<3>().0;
    let strain = |t: &[u32; 3]| {
        let sides = |of: &[V]| {
            let [a, b, c] = t.map(|i| of[i as usize]);
            [b - a, c - a]
        };
        let [a, b] = sides(&part.points);
        let [u, v] = sides(now);
        // The triangle at rest, flat.
        let long = a.length().max(1e-9);
        let along = b.dot(a) / long;
        let high = (b.length_squared() - along * along).max(0.).sqrt();
        if high < 1e-6 {
            return (0., 1.);
        }
        // Where a step along each of its two axes goes.
        let x = u / long;
        let y = (v - x * along) / high;
        let (p, q, r) = (x.length_squared(), y.length_squared(), x.dot(y));
        let most = 0.5 * (p + q + ((p - q).powi(2) + 4. * r * r).sqrt());
        (0.5 * long * high, most.sqrt())
    };
    triangles.iter().map(strain).collect()
}

/// By how much the hundredth of a garment that is pulled most is pulled at least.
fn worst(part: &Part, now: &[V]) -> f64 {
    let mut all = pulled(part, now);
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    let area: f64 = all.iter().map(|a| a.0).sum();
    let mut seen = 0.;
    let edge = all.iter().find(|a| {
        seen += a.0;
        seen > 0.01 * area
    });
    edge.unwrap().1
}

/// The armpit gives most, when a jump or a fall throws the arms up. These limits are what it
/// does today and a tenth more: a new garment or movement must not be worse. To see where
/// something pulls, look at it with vesper/stretch.json.
#[test]
fn no_movement_pulls_a_sleeve_further_than_today() {
    const LIMITS: [(&str, f64); 12] = [
        ("Crew neck T-shirt", 3.7),
        ("coat_2_Shell_Leather", 3.4),
        ("coat_3_Shell_Textile", 3.5),
        ("coat_4_Shell_Textile", 3.2),
        ("coat_5_Shell_Textile", 3.4),
        ("coat_6_Shell_Leather", 2.7),
        ("VestSleeve_Top_Textile", 5.8),
        ("Tunic_Textile", 3.2),
        ("Liner_Top_Textile", 2.7),
        ("Sports_top", 3.0),
        ("Body_0", 2.3),
        ("Body_4", 1.9),
    ];
    let clips = [
        Idle, Walk, Run, Jog, Guard, Takeoff, Air, Land, Strike, Recover, Hit, Death,
    ];
    for name in ["kael", "lyra"] {
        let figure = Figure::read(name);
        let stood = clips.iter().flat_map(|clip| {
            let pose = |i| figure.stand(&clip.sample(f64::from(i) / 8.));
            (0..8).map(move |i| (format!("{clip:?} {i}/8"), pose(i)))
        });
        let played = ["Combo", "Slash", "Flight"].iter().flat_map(|clip| {
            let pose = |i| figure.play(clip, f64::from(i) / 8.);
            (0..12).map(move |i| (format!("{clip} {i}/8 s"), pose(i)))
        });
        let poses: Vec<(String, Pose)> = stood.chain(played).collect();
        for (garment, limit) in LIMITS {
            let part = figure.part(garment);
            for (when, pose) in &poses {
                let sleeves = figure.sleeves(pose);
                let weights: &[f64] = if part.moves.len() == 2 { &sleeves } else { &[] };
                let most = worst(&part, &figure.wear(&part, pose, weights));
                assert!(
                    most < limit,
                    "{name}, {garment}, {when}: pulled {most:.2} times"
                );
            }
        }
    }
}
