//! What a master would check before anybody pays for the shop.
use super::*;
use crate::masonry::tests::walk;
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
    // From the street through the door, up, around the well and to the front.
    let way = [
        [2.75, -0.6],
        [2.75, 0.63],
        [4.67, 0.63],
        [4.67, 4.3],
        [3.4, 4.3],
        [3.4, 0.8],
    ];
    let feet = walk(&shop(7, HERE), &way, f32::from(BASE) * 1e-3);
    assert!((feet - f32::from(UPPER) * 1e-3).abs() < 1e-3, "{feet}");
}
