//! What a master would check before anybody pays for the shop.
use super::*;
use std::collections::BTreeSet;

/// So that the walls begin at 0.
const HERE: Frame = Frame {
    at: [0., -1e-3 * PAVED as f32, 0.],
    turn: [0., 0., 0., 1.],
};

#[test]
fn no_joint_lies_above_a_joint() {
    let plan = shop(7, HERE);
    for on in WALLS {
        let k = usize::from(on.turn % 2);
        // The bricks that one sees of this wall.
        let seen = plan.seats.iter().filter(|s| {
            let [x, y] = [s.at[0], s.at[1]];
            let outside = match on.turn {
                0 => y == 0,
                1 => x + s.size[0] == LONG,
                2 => y + s.size[1] == DEEP,
                _ => x == 0,
            };
            s.frame == 0 && s.material == Brick && outside && s.at[2] < CORNICE * COURSE
        });
        let ends: [BTreeSet<_>; 2] = [0, 1].map(|end| {
            let seen = seen.clone();
            seen.map(|s| (s.at[2] / COURSE, s.at[k] + end * s.size[k]))
                .collect()
        });
        let joints: BTreeSet<_> = &ends[0] & &ends[1];
        assert!(joints.len() > 400, "{on:?}: {}", joints.len());
        for (course, at) in &joints {
            let above = joints.contains(&(course + 1, *at));
            assert!(!above, "{on:?}, course {course}: {at}");
        }
    }
}

#[test]
fn one_walks_in_and_up_the_stairs() {
    // Somebody this wide and tall, who steps this high (m).
    let [wide, tall, step] = [0.34, 1.7, 0.36];
    let plan = shop(7, HERE);
    let pieces = plan.built().pieces;
    let boxes: Vec<_> = pieces
        .iter()
        .flat_map(|p| p.boxes(&plan, &Frame::level([0.; 3])))
        .collect();
    let mut feet = f32::from(BASE) * 1e-3;
    // From the street through the door, up, around the well and to the front.
    let way = [
        [2.75, -0.6],
        [2.75, 0.63],
        [4.67, 0.63],
        [4.67, 4.3],
        [3.4, 4.3],
        [3.4, 0.8],
    ];
    for leg in way.windows(2) {
        for i in 0..=100 {
            let at: [f32; 2] =
                std::array::from_fn(|k| leg[0][k] + (leg[1][k] - leg[0][k]) * i as f32 / 100.);
            let off = |[lo, hi]: &[[f32; 3]; 2]| {
                let away = |k: usize| (lo[k] - at[k]).max(at[k] - hi[k]).max(0.);
                away(0).hypot(away(1))
            };
            let below = boxes
                .iter()
                .filter(|b| off(b) == 0. && b[1][2] < feet + step);
            feet = below
                .map(|b| b[1][2])
                .fold(f32::from(BASE) * 1e-3, f32::max);
            let hits = |b: &&[[f32; 3]; 2]| {
                off(b) < wide && b[1][2] > feet + step + 0.02 && b[0][2] < feet + tall
            };
            let hit = boxes.iter().find(hits);
            assert!(hit.is_none(), "{at:?} at {feet} m: {hit:?}");
        }
    }
    assert!((feet - f32::from(UPPER) * 1e-3).abs() < 1e-3, "{feet}");
}
