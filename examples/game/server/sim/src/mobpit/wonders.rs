//! Rare country, each kind showing one effect of the light, the water or the
//! ground. Placement depends only on the seed and the position, so a room, its
//! neighbours, the map and the atlas agree without asking each other.
use super::{
    living::{climate_cell, world},
    PitRoomContext, PitRoomLayout,
};
use crate::grid;

/// Strength of one regional effect: 0 outside, 1 well inside. The countries
/// are hundreds of metres across and their borders take a room or two to cross.
fn country(seed: u32, salt: u32, point: [f64; 2], rooms: i32, from: f32) -> f32 {
    let (cell, at) = climate_cell(point);
    let size = rooms * grid::CELL as i32;
    let field = 0.8 * grid::noise(seed, salt, cell, at, size)
        + 0.2 * grid::noise(seed, salt + 1, cell, at, size / 4);
    super::ease((field - from) / 0.08)
}

/// Northern lights, seen on clear nights.
pub fn aurora(seed: u32, point: [f64; 2]) -> f32 {
    country(seed, 15501, point, 16, 0.68)
}

/// Plankton that lights up where the water is disturbed, seen after dark.
pub fn plankton(seed: u32, point: [f64; 2]) -> f32 {
    country(seed, 15511, point, 8, 0.65)
}

/// Coral-like growth over the bare stone of a whole room.
pub fn living_stone(ctx: &PitRoomContext) -> bool {
    country(ctx.seed, 16283, world(ctx, [0.; 2]), 8, 0.66) > 0.5
}

/// Loose sand in dry country, from a room-local point and its height over the
/// water table. Pools keep a green bank, so they read as oases, and it slides
/// off a crag.
pub fn sand(ctx: &PitRoomContext, point: [f32; 2], above_water: f32) -> f32 {
    let shore = super::ease((above_water - 0.25) / 0.4);
    let upland = super::upland::upland(ctx.seed, (ctx.x, ctx.y));
    if shore == 0. || upland.crag(point[0], point[1]) > 0.3 {
        return 0.;
    }
    let at = world(ctx, point);
    let (cell, local) = climate_cell(at);
    let arid = super::ease((0.47 - grid::moisture(ctx.seed, cell, local)) / 0.06);
    shore * arid * country(ctx.seed, 15531, at, 8, 0.54)
}

/// A black hole hanging over the plinth of some column rings. Returns the
/// plinth, which carries a ruined arch: the star itself blocks nobody.
pub fn fallen_star(ctx: &PitRoomContext, layout: &PitRoomLayout) -> Option<usize> {
    if layout.pattern != 2 || grid::mix(ctx.seed, 15521, ctx.x, ctx.y) % 4 != 1 {
        return None;
    }
    layout
        .obstacles
        .iter()
        .position(|o| o.look == 0 && o.r == 2. && o.x == 0. && o.y == 0.)
}

/// A rounded hall whose crystal has seeded the whole floor. Returns the
/// crystal's own footing.
pub fn crystal_hollow(ctx: &PitRoomContext, layout: &PitRoomLayout) -> Option<usize> {
    if layout.pattern != super::CAVERN
        && (layout.pattern != 4 || !grid::mix(ctx.seed, 15547, ctx.x, ctx.y).is_multiple_of(3))
    {
        return None;
    }
    layout.obstacles.iter().position(|o| o.look == 3)
}

/// A room drawn in another hand. Whoever stands inside sees everything that
/// way; from outside, its gates show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Ink,
    Neon,
}

/// The look of one room in about twenty. Such a room is walled on all sides
/// ([`super::open_sides`]) and never next to another one, so each of its four
/// gates stands between it and the ordinary world.
pub fn look(seed: u32, (x, y): (i32, i32)) -> Option<Look> {
    if let Some(cave) = super::upland::upland(seed, (x, y)).cave() {
        return cave.neon().then_some(Look::Neon);
    }
    if super::city::block(seed, (x, y)).is_some() || super::portal::temple((x, y)) {
        return None;
    }
    let roll = |x, y| grid::mix(seed, LOOK, x, y);
    let chosen = |x, y| roll(x, y).is_multiple_of(12);
    if !chosen(x, y)
        || x.unsigned_abs().saturating_add(y.unsigned_abs()) < 3
        || [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .any(|&(dx, dy)| chosen(x.wrapping_add(dx), y.wrapping_add(dy)))
        || super::boss_room(seed, super::hood_of((x, y))) == (x, y)
        || super::drainage::offshore_room(seed, (x, y))
        || !super::upland::upland(seed, (x, y)).level()
    {
        return None;
    }
    Some(if grid::hash32(roll(x, y)) & 1 == 0 {
        Look::Ink
    } else {
        Look::Neon
    })
}
const LOOK: u32 = 28255;

/// An old wood, a few rooms of trees so tall that their crowns meet overhead.
/// Nobody built in it, and no walls divide it.
pub fn wood(seed: u32, room: (i32, i32)) -> bool {
    super::city::block(seed, room).is_none()
        && wooded(seed, room)
        && !super::drainage::offshore_room(seed, room)
        && look(seed, room).is_none()
}

/// Where an old wood stands unless the sea or a drawn room is in its place,
/// which both depend on this.
pub(super) fn wooded(seed: u32, (x, y): (i32, i32)) -> bool {
    x.unsigned_abs().saturating_add(y.unsigned_abs()) >= 3
        && country(
            seed,
            WOOD,
            world(&PitRoomContext { seed, x, y }, [0.; 2]),
            5,
            0.6,
        ) > 0.5
        && !super::portal::temple((x, y))
        && super::upland::upland(seed, (x, y)).level()
}
/// Chosen so that one stands between the entrance and the mountains east of it,
/// and none in a room the atlas leads to.
const WOOD: u32 = 2_010_216;

/// How much of the sky the leaves of an old wood take from a room-local point.
pub fn canopy(ctx: &PitRoomContext, point: [f32; 2]) -> f32 {
    super::ease(country(ctx.seed, WOOD, world(ctx, point), 5, 0.6) * 2.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{pit_room, DEFAULT_SEED};

    fn room(x: i32, y: i32) -> PitRoomContext {
        PitRoomContext {
            seed: DEFAULT_SEED,
            x,
            y,
        }
    }

    /// The rooms the atlas sends people to, client/index.html.
    #[test]
    fn atlas_rooms_hold_what_their_cards_promise() {
        let middle = |x, y| world(&room(x, y), [0.; 2]);
        assert!(aurora(DEFAULT_SEED, middle(-4, -5)) > 0.9);
        assert!(plankton(DEFAULT_SEED, middle(-7, 2)) > 0.9);
        assert!(sand(&room(-4, 11), [0.; 2], 2.) > 0.9);
        assert!(living_stone(&room(0, -7)));
        assert!(wood(DEFAULT_SEED, (4, 0)) && wood(DEFAULT_SEED, (4, -1)));
        assert!(fallen_star(&room(0, -10), &pit_room(&room(0, -10))).is_some());
        assert!(crystal_hollow(&room(4, -4), &pit_room(&room(4, -4))).is_some());
        assert_eq!(look(DEFAULT_SEED, (-3, -1)), Some(Look::Ink));
        assert_eq!(look(DEFAULT_SEED, (-4, -3)), Some(Look::Neon));
        // Whoever comes to the foundry stands at its furnace.
        let guide = crate::mobpit::field_guide::field_guide(&room(4, -17));
        let furnace = guide.places.iter().find(|place| place.kind == 2).unwrap();
        assert!((furnace.x - 4.5).hypot(furnace.y - 4.5) < 3., "{furnace:?}");
    }

    /// Places tuned by hand before these effects existed keep their look.
    #[test]
    fn curated_rooms_stay_as_they_were() {
        let trails = [(4, 20), (4, 21), (4, 22), (-22, 15), (10, -17)];
        let old = [
            (-88, -94),
            (-18, 10),
            (-16, 16),
            (-16, 29),
            (-12, 18),
            (-11, -12),
            (-9, -11),
            (-6, 0),
            (-4, 1),
            (-3, 1),
            (6, -3),
            (7, 3),
            (10, -7),
        ];
        for (x, y) in trails.into_iter().chain(old) {
            assert!(!wooded(DEFAULT_SEED, (x, y)), "{x}, {y}");
        }
        for room in [(4, -17), (-22, 15), (0, -10)] {
            assert_eq!(crate::mobpit::ruin::building(DEFAULT_SEED, room), None);
        }
        for (x, y) in [(22, -16), (2, -7), (6, -8), (-9, -16), (6, 8), (4, -17)] {
            let ctx = room(x, y);
            let layout = pit_room(&ctx);
            assert!(!living_stone(&ctx), "{x}, {y}");
            assert_eq!(fallen_star(&ctx, &layout), None, "{x}, {y}");
            assert_eq!(crystal_hollow(&ctx, &layout), None, "{x}, {y}");
            assert_eq!(look(DEFAULT_SEED, (x, y)), None, "{x}, {y}");
            assert!(!wooded(DEFAULT_SEED, (x, y)), "{x}, {y}");
        }
    }

    #[test]
    fn a_drawn_room_is_walled_and_borders_only_ordinary_ones() {
        let mut found = [0; 2];
        for x in -30..30 {
            for y in -30..30 {
                let Some(kind) = look(DEFAULT_SEED, (x, y)) else {
                    continue;
                };
                found[kind as usize] += 1;
                assert_eq!(
                    crate::mobpit::open_sides(DEFAULT_SEED, (x, y)),
                    0,
                    "{x}, {y}"
                );
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    assert_eq!(look(DEFAULT_SEED, (x + dx, y + dy)), None, "{x}, {y}");
                }
            }
        }
        assert!(found.iter().all(|n| *n > 50), "{found:?}");
    }

    #[test]
    fn an_old_wood_is_one_open_place_with_room_between_its_trunks() {
        let rooms = (-30..30).flat_map(|x| (-30..30).map(move |y| (x, y)));
        let rooms: Vec<_> = rooms.filter(|&at| wood(DEFAULT_SEED, at)).collect();
        assert!((60..600).contains(&rooms.len()), "{}", rooms.len());
        for &(x, y) in &rooms {
            let layout = pit_room(&room(x, y));
            assert!(layout.holes.is_empty() && layout.ramps.is_empty());
            for (i, a) in layout.obstacles.iter().enumerate() {
                for b in &layout.obstacles[..i] {
                    let gap = (a.x - b.x).hypot(a.y - b.y) - a.r - b.r;
                    assert!(gap > 1.2, "{x}, {y}: {gap}");
                }
            }
            for (bit, (dx, dy)) in crate::mobpit::DOORWAYS {
                let beyond = wood(DEFAULT_SEED, (x + dx, y + dy));
                assert!(!beyond || layout.open & bit != 0, "{x}, {y}: {dx}, {dy}");
            }
        }
        // There is one on the way out of the entrance, with a portal in it.
        assert!(canopy(&room(4, 0), [0.; 2]) > 0.9);
        assert!(wood(DEFAULT_SEED, (4, 0)) && wood(DEFAULT_SEED, (4, -1)));
        assert!(!pit_room(&room(4, -1)).portals.is_empty());
    }

    #[test]
    fn regional_effects_fade_in_across_rooms_and_sand_stops_at_the_bank() {
        for step in 0..4000 {
            let at = |s: i32| [f64::from(s) * 0.5 - 1000., 137.];
            for effect in [aurora, plankton] {
                let change = effect(DEFAULT_SEED, at(step)) - effect(DEFAULT_SEED, at(step + 1));
                assert!(change.abs() < 0.05, "{step}: {change}");
            }
        }
        assert_eq!(sand(&room(-4, 11), [0.; 2], 0.2), 0.);
    }
}
