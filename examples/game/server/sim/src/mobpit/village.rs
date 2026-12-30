//! Where the small buildings of a room stand, and which way they look. Each has
//! the plot of an obstacle, which it no longer fills.
use super::{drainage::BASIN, roads::region, ruin::Site, PitRoomLayout, RoomTerrain};
use crate::arena::HALF;
use distributed_game_world::{
    masonry::{Building, Village},
    settlement::Recipe,
};

/// What is built of pieces on the plot of each obstacle.
pub fn sites(
    layout: &PitRoomLayout,
    recipes: &[Recipe],
    terrain: &RoomTerrain,
) -> Vec<Option<Site>> {
    layout
        .obstacles
        .iter()
        .zip(recipes)
        .enumerate()
        .map(|(i, (o, &recipe))| {
            Some(Site {
                what: Building::Village(Village::on(recipe, region(layout.biome), o.r)?),
                at: [o.x, o.y],
                turn: front(layout, i, terrain),
            })
        })
        .collect()
}

/// By how many quarter turns a front looks away from -y: to where one gets to it
/// on dry and level ground, best from the middle of the room.
fn front(layout: &PitRoomLayout, plot: usize, terrain: &RoomTerrain) -> u8 {
    let own = &layout.obstacles[plot];
    let cost = |turn: &u8| {
        let [dx, dy] = Site::facing(*turn);
        let step = |far: f32| {
            let [x, y] = [own.x + (own.r + far) * dx, own.y + (own.r + far) * dy];
            let beside = |x0: f32, y0: f32, x1: f32, y1: f32| {
                (x0 - 0.5..x1 + 0.5).contains(&x) && (y0 - 0.5..y1 + 0.5).contains(&y)
            };
            let blocked = x.abs().max(y.abs()) > HALF - 0.8
                || layout
                    .obstacles
                    .iter()
                    .enumerate()
                    .any(|(i, o)| i != plot && (o.x - x).hypot(o.y - y) < o.r + 0.5)
                || layout.ramps.iter().any(|r| beside(r.x0, r.y0, r.x1, r.y1))
                || layout
                    .platforms
                    .iter()
                    .any(|p| beside(p.x0, p.y0, p.x1, p.y1));
            match terrain.surface(x, y) {
                Some((h, slope)) if !blocked && h > BASIN.level() + 0.1 => {
                    3. * slope[0].hypot(slope[1])
                }
                _ => 10.,
            }
        };
        let steps: f32 = [0.7, 1.5, 2.4].into_iter().map(step).sum();
        // As far as it looks away from the middle.
        steps + 0.1 * (own.x * dx + own.y * dy)
    };
    (0..4)
        .min_by(|a, b| cost(a).total_cmp(&cost(b)))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{
        pit_room, roads::settlement_recipes, PitRoomContext, RoomMovement, DEFAULT_SEED,
    };

    /// A hole in a house that a room saved before it had pillars stays where it was.
    #[test]
    fn pillars_do_not_change_the_numbers_of_older_stones() {
        let mut both = 0;
        for i in 0..225 {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x: i % 15 - 7,
                y: i / 15 - 7,
            };
            let room = RoomMovement::new(ctx);
            let ground = |x, y| Some(room.terrain().surface(x, y)?.0);
            let (sites, all) = (&room.sites, &room.village);
            let older: Vec<_> = (all.iter().copied())
                .map(|site| {
                    site.filter(|s| !matches!(s.what, Building::Village(v) if v.is_pillar()))
                })
                .collect();
            let plan = |village| super::super::ruin::plan(&ctx, sites, village, ground);
            let (Some(all), Some(older)) = (plan(all), plan(&older)) else {
                continue;
            };
            both += usize::from(all.seats.len() > older.seats.len());
            let same = all.seats.iter().zip(&older.seats);
            assert!(same.clone().count() == older.seats.len());
            for (a, b) in same {
                assert_eq!((a.at, a.size), (b.at, b.size), "{ctx:?}");
            }
        }
        assert!(both > 5, "{both}");
    }

    /// Every door opens on dry ground, and the ground below is level enough for
    /// the foundations.
    #[test]
    fn villages_stand_on_dry_ground_that_one_gets_to() {
        let (mut all, mut shut, mut hanging) = (0, 0, Vec::new());
        for i in 0..225 {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x: i % 15 - 7,
                y: i / 15 - 7,
            };
            let layout = pit_room(&ctx);
            let room = RoomMovement::new(ctx);
            let terrain = room.terrain();
            let recipes = settlement_recipes(&ctx, &layout, &terrain);
            for (site, o) in sites(&layout, &recipes, &terrain)
                .into_iter()
                .zip(&layout.obstacles)
            {
                let Some(site) = site else { continue };
                all += 1;
                let [[x0, y0], [x1, y1]] = site.area();
                assert!((x1 - x0).hypot(y1 - y0) < 2. * o.r + 0.01, "{site:?}");
                let relief = site.relief(|x, y| Some(terrain.surface(x, y)?.0));
                if relief.is_none_or(|[low, high]| high - low >= site.what.depth()) {
                    hanging.push(format!("{ctx:?} {site:?}: {relief:?}"));
                }
                let [dx, dy] = Site::facing(site.turn);
                let before = [o.x + (o.r + 0.7) * dx, o.y + (o.r + 0.7) * dy];
                let dry = terrain
                    .surface(before[0], before[1])
                    .is_some_and(|(h, _)| h > BASIN.level());
                shut += usize::from(!dry);
            }
        }
        assert!(hanging.is_empty(), "{}", hanging.join("\n"));
        println!("{all} buildings, {shut} without a dry step before the door");
        assert!(all > 40 && shut * 20 < all, "{shut} of {all}");
    }
}
