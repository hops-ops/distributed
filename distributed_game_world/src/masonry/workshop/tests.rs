//! What a surveyor would check before anybody works in there.
use super::*;
use crate::masonry::tests::walk;

/// So that the walls begin at 0.
const HERE: Frame = Frame {
    at: [0., -1e-3 * APRON as f32, 0.],
    turn: [0., 0., 0., 1.],
};

#[test]
fn one_walks_in_and_up_to_the_loft() {
    // Past the door that is half open, to the stairs along the right wall.
    let way = [
        [5.0, -0.8],
        [5.0, 1.2],
        [5.0, 4.9],
        [8.14, 4.9],
        [8.14, 9.6],
        [2.0, 10.2],
    ];
    let feet = walk(&workshop(7, HERE), &way, f32::from(FLOOR - 50) * 1e-3);
    assert!((feet - f32::from(LOFT) * 1e-3).abs() < 1e-3, "{feet}");
}
