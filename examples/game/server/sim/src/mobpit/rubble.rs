//! Broken rock that has rolled down from the crags. That what falls gathers below
//! steep faces, after Overclock.js, https://github.com/Cookiebubba/Overclock.js (MIT).
use super::{ease, upland::Upland, ROOM_SIZE};

/// The farthest that a piece rolls from the rock (m).
const REACH: f32 = 7.;
/// Posts of the map stand a metre apart, and this many of them outside each wall.
const MARGIN: usize = REACH as usize + 1;
const SIDE: usize = ROOM_SIZE as usize + 2 * MARGIN + 1;
/// Rock lower than this breaks off no pieces (m).
const LOWEST: f32 = 1.;

/// How much farther a piece could roll from each post around a room.
pub(super) struct Rubble(Vec<f32>);

impl Rubble {
    pub fn new(upland: &Upland) -> Self {
        let post = |i: usize| i as f32 - MARGIN as f32 - ROOM_SIZE / 2.;
        let posts = || (0..SIDE * SIDE).map(|k| (post(k % SIDE), post(k / SIDE)));
        let crags: Vec<_> = posts().map(|(x, y)| upland.crag(x, y)).collect();
        let ground: Vec<_> = posts()
            .zip(&crags)
            .map(|((x, y), crag)| upland.mountain(x, y) - crag)
            .collect();
        // From a higher face it rolls farther.
        let mut left: Vec<_> = crags
            .iter()
            .map(|&crag| if crag > LOWEST { REACH.min(crag) } else { 0. })
            .collect();
        // Once along the rows and once back carries it all the way.
        let mut roll = |to: usize, back: bool| {
            let (i, j) = (to % SIDE, to / SIDE);
            for (di, dj) in [(1, 0), (0, 1), (1, 1), (-1, 1)] {
                let (di, dj) = if back { (di, dj) } else { (-di, -dj) };
                let (a, b) = (i as i32 + di, j as i32 + dj);
                if !(0..SIDE as i32).contains(&a) || !(0..SIDE as i32).contains(&b) {
                    continue;
                }
                let from = a as usize + b as usize * SIDE;
                let far = (di as f32).hypot(dj as f32);
                let climb = (ground[to] - ground[from]).max(0.);
                left[to] = left[to].max(left[from] - far - 3. * climb);
            }
        };
        (0..SIDE * SIDE).for_each(|to| roll(to, false));
        (0..SIDE * SIDE).rev().for_each(|to| roll(to, true));
        // The rock itself is bare.
        for (left, crag) in left.iter_mut().zip(crags) {
            if crag > LOWEST {
                *left = 0.;
            }
        }
        Self(left)
    }

    /// How much of it lies at a place in the room, 0 to 1. Its edge is moved by `fray` metres.
    pub fn at(&self, x: f32, y: f32, fray: f32) -> f32 {
        let last = (SIDE - 2) as f32;
        let [x, y] = [x, y].map(|p| p + MARGIN as f32 + ROOM_SIZE / 2.);
        let [i, j] = [x, y].map(|p| p.floor().clamp(0., last));
        let [u, v] = [(x - i).clamp(0., 1.), (y - j).clamp(0., 1.)];
        let left = |a: usize, b: usize| self.0[i as usize + a + (j as usize + b) * SIDE];
        let row = |b| left(0, b) + (left(1, b) - left(0, b)) * u;
        let left = row(0) + (row(1) - row(0)) * v;
        if left <= 0. {
            return 0.;
        }
        ease((left + fray) / 3.)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{upland::upland, DEFAULT_SEED};

    #[test]
    fn rubble_lies_at_the_foot_of_the_crags_and_nowhere_else() {
        let (mut near, mut rocky) = (0, 0);
        for room in (6..=16).flat_map(|x| (-9..=2).map(move |y| (x, y))) {
            let here = upland(DEFAULT_SEED, room);
            for k in 0..39 * 39 {
                let [x, y] = [k % 39, k / 39].map(|p| p as f32 - 19.);
                let much = here.rubble(x, y);
                assert!((0. ..=1.).contains(&much), "{room:?} {x} {y} {much}");
                // A piece rolls no farther than it can, and one post on.
                let crag = |r: f32| here.craggy(x, y, r);
                if much > 0. {
                    assert!(
                        (0..=9).any(|r| crag(r as f32)),
                        "{room:?} {x} {y} {much}: no rock near"
                    );
                    near += 1;
                }
                rocky += usize::from(here.crag(x, y) > 3. && much < 0.5);
            }
        }
        assert!(near > 2000, "{near} places have rubble");
        assert!(rocky > 500, "{rocky} places on the rock are bare");
        assert_eq!(upland(DEFAULT_SEED, (0, 0)).rubble(3., 4.), 0.);
    }

    #[test]
    fn neighbours_agree_on_the_rubble_at_their_wall() {
        let mut lies = 0;
        for room in (6..=15).flat_map(|x| (-9..=1).map(move |y| (x, y))) {
            let here = upland(DEFAULT_SEED, room);
            let east = upland(DEFAULT_SEED, (room.0 + 1, room.1));
            let north = upland(DEFAULT_SEED, (room.0, room.1 + 1));
            for along in -19..=19 {
                let along = along as f32;
                for (there, a, b) in [
                    (&east, here.rubble(20., along), east.rubble(-20., along)),
                    (&north, here.rubble(along, 20.), north.rubble(along, -20.)),
                ] {
                    // None lies in a cave.
                    if here.enclosed() || there.enclosed() {
                        continue;
                    }
                    assert!((a - b).abs() < 0.02, "{room:?} {along}: {a} {b}");
                    lies += usize::from(a > 0.);
                }
            }
        }
        assert!(lies > 100, "{lies}");
    }
}
