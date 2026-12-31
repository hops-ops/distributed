//! Where the small buildings of a room stand, and which way they look. Each has
//! the plot of an obstacle, which it no longer fills. And the steps and podiums where a
//! layout has its ramps and platforms.
use super::{
    drainage::BASIN,
    roads::region,
    ruin::{self, Site},
    PitRoomContext, PitRoomLayout, RoomTerrain,
};
use crate::{arena::HALF, grid};
use distributed_game_world::{
    masonry::{Building, Plan, Steps, StepsKind, Village},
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

/// What is built of pieces where a layout has its ramps, and its platforms but for the
/// stones across a trench. What is too steep to walk up a ramp is that here as well.
pub fn steps(layout: &PitRoomLayout) -> impl Iterator<Item = Site> + '_ {
    let site = |[x0, y0, x1, y1]: [f32; 4], high: f32, turn: u8, kind| {
        let mut size = [x1 - x0, y1 - y0];
        if turn % 2 == 1 {
            size.reverse();
        }
        let size = [size[0], size[1], high].map(|v| (v * 1e3).round() as i16);
        let region = region(layout.biome);
        Site {
            what: Building::Steps(Steps { region, size, kind }),
            at: [0.5 * (x0 + x1), 0.5 * (y0 + y1)],
            turn,
        }
    };
    let ramps = layout.ramps.iter().map(move |r| {
        let kind = if r.walkable() {
            StepsKind::Flight
        } else {
            StepsKind::Tiers
        };
        // The front looks down.
        let turn = [3, 1, 0, 2][usize::from(r.uphill % 4)];
        site([r.x0, r.y0, r.x1, r.y1], r.height, turn, kind)
    });
    let raised = layout.platforms.iter().filter(|p| p.height > 0.);
    let podium =
        move |p: &super::Platform| site([p.x0, p.y0, p.x1, p.y1], p.height, 0, StepsKind::Podium);
    ramps.chain(raised.map(podium))
}

/// Put them into the plan of a room. The ground around them was levelled.
pub fn raise(ctx: &PitRoomContext, layout: &PitRoomLayout, plan: &mut Option<Plan>) {
    for (i, site) in (0..).zip(steps(layout)) {
        let key = grid::hash32(ruin::key(ctx) ^ (2 << 16 | i));
        let Some(steps) = site.plan(key, |_, _| Some(0.)) else {
            continue;
        };
        match plan {
            Some(plan) => plan.join(steps),
            None => *plan = Some(steps),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{
        pit_room, roads::settlement_recipes, PitRoomContext, RoomMovement, DEFAULT_SEED,
    };

    /// A hole in a house that a room saved before it had pillars, or a fire that one can
    /// overturn, stays where it was.
    #[test]
    fn newer_kinds_do_not_change_the_numbers_of_older_stones() {
        let mut both = [0; 3];
        for i in 0..225 {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x: i % 15 - 7,
                y: i / 15 - 7,
            };
            let room = RoomMovement::new(ctx);
            let ground = |x, y| Some(room.terrain().surface(x, y)?.0);
            let (sites, all) = (&room.sites, &room.village);
            let plan = |village: &[Option<Site>]| ruin::plan(&ctx, sites, village, ground);
            // Then come the walls, and the steps after them.
            let mut walls = room.walls[0].iter().map(|side| &side.walls);
            let first = walls.find(|seats| !seats.is_empty());
            if let (Some(first), Some(plan)) = (first, plan(all)) {
                assert_eq!(usize::from(first.start), plan.seats.len());
            }
            for (rank, both) in (1..).zip(&mut both) {
                let old = |s: &Site| matches!(s.what, Building::Village(v) if v.rank() < rank);
                let older: Vec<_> = all.iter().map(|site| site.filter(old)).collect();
                let (Some(all), Some(older)) = (room.ruin(), plan(&older)) else {
                    continue;
                };
                *both += usize::from(all.seats.len() > older.seats.len());
                let same = all.seats.iter().zip(&older.seats);
                assert!(same.clone().count() == older.seats.len());
                for (a, b) in same {
                    assert_eq!((a.at, a.size), (b.at, b.size), "{ctx:?}");
                }
            }
        }
        assert!(both.iter().all(|&n| n > 5), "{both:?}");
    }

    /// One gets up every flight of steps by walking, and up nothing that is steeper.
    #[test]
    fn a_walker_gets_up_all_that_was_a_gentle_slope() {
        use crate::{
            arena::DT,
            mobpit::{PitInput, PitState},
        };
        let mut met = [0; 3];
        // Some of the last ones are flooded.
        for i in 0..225 {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x: i % 15 - 5,
                y: i / 15 - 5,
            };
            let mut room = RoomMovement::new(ctx);
            // As a page that has just come in has it.
            room.tell(&ruin::PiecesReport::default());
            for site in steps(&pit_room(&ctx)) {
                let Building::Steps(steps) = site.what else {
                    panic!("{site:?}");
                };
                let [dx, dy] = Site::facing(site.turn);
                let [_, deep, high] = steps.size.map(|v| f32::from(v) * 1e-3);
                let far = 0.5 * deep + 0.9;
                let (x, y) = (site.at[0] + far * dx, site.at[1] + far * dy);
                let mut s = PitState {
                    x,
                    y,
                    ..PitState::default()
                };
                let mut top = 0_f32;
                for _ in 0..((deep + 2.) / 2.5 / DT) as usize {
                    let input = PitInput {
                        mx: (-127. * dx) as i8,
                        my: (-127. * dy) as i8,
                        ..PitInput::default()
                    };
                    s = room.step(s, input);
                    if !site.clear([s.x, s.y], 0.) {
                        top = top.max(s.z);
                    }
                }
                let up = (top - high).abs() < 0.05;
                assert_eq!(
                    up,
                    steps.kind == StepsKind::Flight,
                    "{ctx:?} {site:?}: {top}"
                );
                met[steps.kind as usize] += 1;
            }
        }
        println!("{met:?} flights, tiers and podiums");
        assert!(met.iter().all(|&n| n > 10), "{met:?}");
    }

    /// Every door opens on dry ground, and all foundations stand in the ground. What is
    /// on a bank, as the fires in the last two rooms, is not buried in it.
    #[test]
    fn villages_stand_on_dry_ground_that_one_gets_to() {
        let (mut all, mut shut) = (0, 0);
        let near = (0..225).map(|i| [i % 15 - 7, i / 15 - 7]);
        for [x, y] in near.chain([[-9, 19], [11, -4]]) {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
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
                let ground = |x, y| Some(terrain.surface(x, y)?.0);
                let [low, high] = site.relief(ground).expect("it is on the ground");
                let foot = site.plan(1, ground).unwrap().frames[0].at[2];
                let buried = high - foot - site.what.depth();
                assert!(
                    foot <= low && buried < 0.9,
                    "{ctx:?} {site:?}: {foot} {buried}"
                );
                let [dx, dy] = Site::facing(site.turn);
                let before = [o.x + (o.r + 0.7) * dx, o.y + (o.r + 0.7) * dy];
                let dry = terrain
                    .surface(before[0], before[1])
                    .is_some_and(|(h, _)| h > BASIN.level());
                shut += usize::from(!dry);
            }
        }
        println!("{all} buildings, {shut} without a dry step before the door");
        assert!(all > 40 && shut * 20 < all, "{shut} of {all}");
    }
}
