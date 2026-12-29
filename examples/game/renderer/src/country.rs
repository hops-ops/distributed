//! The rooms as far as one sees, each in a few bits. Where no room is drawn the
//! distance shows the land from them (render/climate.wgsl).
use game_sim::{
    grid,
    mobpit::{city, drainage, open_sides, upland::upland, wonders::wood},
};
use std::collections::HashMap;

type Room = (i32, i32);

/// Rooms from the middle to the rim. The block of uniforms that they are in is full.
pub(crate) const REACH: i32 = 15;
const SIDE: usize = 2 * REACH as usize + 1;
/// The middle room, then four rooms in each, from the southwest on to the east.
pub(crate) type Page = [[u32; 4]; 1 + (SIDE * SIDE).div_ceil(4)];

/// Which of 4×4 places of a room are under water, from the southwest on.
const POOLS: usize = 4;
/// After them the biome in two bits, and then one for each of these.
const WOOD: u32 = 1 << 18;
const SEA: u32 = 1 << 19;
const CITY: u32 = 1 << 20;
const HIGH: u32 = 1 << 21;
/// Whether a wall stands along the west and along the south of a room.
const WEST: u32 = 1 << 22;
const SOUTH: u32 = 1 << 23;

fn survey(seed: u32, room: Room) -> u32 {
    let town = city::block(seed, room).is_some();
    let step = 2. * game_sim::arena::HALF / POOLS as f32;
    let axis: [f32; POOLS] =
        std::array::from_fn(|i| (i as f32 + 0.5) * step - game_sim::arena::HALF);
    let water = drainage::survey_square(seed, room, &axis);
    let mut bits = 0;
    let mut sea = 0;
    for k in 0..POOLS * POOLS {
        let sample = water(k % POOLS, k / POOLS);
        // A town is drained.
        bits |= u32::from(sample.depth > 0. && !town) << k;
        sea += usize::from(sample.sea > 0.5);
    }
    let middle = grid::CELL / 2.;
    bits |= u32::from(grid::biome(seed, room, (middle, middle))) << 16;
    let open = open_sides(seed, room);
    let is = |bit: u32, so: bool| if so { bit } else { 0 };
    bits | is(WOOD, wood(seed, room))
        | is(SEA, 2 * sea > POOLS * POOLS)
        | is(CITY, town)
        | is(HIGH, !upland(seed, room).level())
        | is(WEST, open & 2 == 0)
        | is(SOUTH, open & 8 == 0)
}

/// What is known of the rooms around the hero.
#[derive(Default)]
pub(crate) struct Country {
    at: Option<(u32, Room)>,
    known: HashMap<Room, u32>,
    page: Option<Box<Page>>,
}

impl Country {
    /// The rooms around one, as climate.wgsl reads them.
    pub fn around(&mut self, seed: u32, middle: Room) -> &Page {
        if self.at.is_none_or(|(of, _)| of != seed) {
            self.known.clear();
        }
        let page = self.page.get_or_insert_with(|| Box::new([[0; 4]; _]));
        if self.at != Some((seed, middle)) {
            self.at = Some((seed, middle));
            // The noise of the ground repeats every 32 rooms.
            page[0] = [middle.0, middle.1, 0, 0].map(|v| v.rem_euclid(32) as u32);
            let near = |room: &Room, by: i32| {
                let away = |a: i32, b: i32| a.abs_diff(b) <= (REACH + by) as u32;
                away(room.0, middle.0) && away(room.1, middle.1)
            };
            self.known.retain(|room, _| near(room, 4));
            let words = page[1..].as_flattened_mut();
            for (i, word) in words.iter_mut().take(SIDE * SIDE).enumerate() {
                let away = [i % SIDE, i / SIDE].map(|v| v as i32 - REACH);
                let room = (middle.0 + away[0], middle.1 + away[1]);
                *word = *self.known.entry(room).or_insert_with(|| survey(seed, room));
            }
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{DEFAULT_SEED, MAX_ROOM};

    fn word(page: &Page, x: i32, y: i32) -> u32 {
        page[1..].as_flattened()[(x + REACH) as usize + SIDE * (y + REACH) as usize]
    }

    #[test]
    fn a_step_to_the_next_room_moves_the_map_by_one() {
        let mut country = Country::default();
        let here = *country.around(DEFAULT_SEED, (3, 2));
        let next = *country.around(DEFAULT_SEED, (4, 2));
        for y in -REACH..=REACH {
            for x in -REACH..REACH {
                assert_eq!(word(&here, x + 1, y), word(&next, x, y));
            }
        }
        assert_eq!(next[0], [4, 2, 0, 0]);
        // A page made from nothing says the same.
        assert_eq!(next, *Country::default().around(DEFAULT_SEED, (4, 2)));
    }

    #[test]
    fn the_map_shows_the_sea_the_old_wood_and_the_mountains() {
        let mut country = Country::default();
        let start = *country.around(DEFAULT_SEED, (0, 0));
        assert_eq!(word(&start, 0, 0) & (SEA | HIGH | WOOD), 0);
        assert_ne!(word(&start, 9, 9) & SEA, 0, "the bay in the northeast");
        assert_ne!(word(&start, 8, 0) & HIGH, 0, "the range in the east");
        assert_ne!(word(&start, 4, 0) & WOOD, 0, "the wood before it");
    }

    #[test]
    fn a_wall_stands_where_the_room_has_one() {
        let mut country = Country::default();
        let page = *country.around(DEFAULT_SEED, (0, 0));
        for (x, y) in [(0, 0), (1, 0), (0, 1), (2, -3), (-4, 1)] {
            let open = open_sides(DEFAULT_SEED, (x, y));
            assert_eq!(word(&page, x, y) & WEST == 0, open & 2 != 0);
            assert_eq!(word(&page, x, y) & SOUTH == 0, open & 8 != 0);
        }
    }

    #[test]
    fn the_rim_of_the_world_has_a_view() {
        Country::default().around(DEFAULT_SEED, (MAX_ROOM, -MAX_ROOM));
        // Beyond it is no room, but one sees there.
        let (x, y) = (MAX_ROOM + REACH, -MAX_ROOM - REACH);
        let ctx = game_sim::mobpit::PitRoomContext {
            seed: DEFAULT_SEED,
            x,
            y,
        };
        crate::forest::trees(&ctx);
        crate::architecture::city::far::block(DEFAULT_SEED, (x, y), &Default::default());
        game_sim::mobpit::ruin::building(DEFAULT_SEED, (x, y));
    }
}
