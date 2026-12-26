//! The halls of the temple. Each 40 m block of stone is cut by a hall both
//! ways and by lower aisles a third as wide, and the blocks repeat without
//! end: the largest two cuts of the fractal that the renderer draws.
use super::*;

/// Height of the floor over the datum, clear of all water.
pub const FLOOR: f32 = 16.;
/// Half the width of a hall.
pub const HALL: f32 = 20. / 3.;
/// Half the width of an aisle, and how far its middle lies from the hall's.
pub const AISLE: [f32; 2] = [20. / 9., 40. / 3.];
/// Rooms with this look draw an obstacle elsewhere, not from a recipe.
pub const UNLISTED_LOOK: u8 = 5;

/// Metres from a place in a room to the nearest wall, less than zero in it.
fn clear(x: f32, y: f32) -> (f32, f32) {
    let (x, y) = (x.abs(), y.abs());
    let [half, middle] = AISLE;
    let aisle = |p: f32| half - (p - middle).abs();
    (HALL - x.min(y), aisle(x).max(aisle(y)))
}

/// Height of the ground: the floor, and the stone around it.
pub fn ground(x: f32, y: f32) -> f32 {
    let (hall, aisle) = clear(x, y);
    FLOOR + 12. * ease(-hall.max(aisle) * 2.)
}

/// Height of the stone overhead.
pub fn ceiling(x: f32, y: f32) -> f32 {
    let (hall, _) = clear(x, y);
    FLOOR + if hall > 0. { 8.8 } else { 2. * AISLE[0] }
}

/// The columns down both sides of the halls.
pub fn columns() -> impl Iterator<Item = Obstacle> {
    const ACROSS: f32 = 16. / 3.;
    let signs = [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)];
    [10., 50. / 3.].into_iter().flat_map(move |along: f32| {
        signs.into_iter().flat_map(move |(sx, sy): (f32, f32)| {
            [(ACROSS, along), (along, ACROSS)].map(|(x, y)| Obstacle {
                x: x * sx,
                y: y * sy,
                r: 0.62,
                look: UNLISTED_LOOK,
            })
        })
    })
}
