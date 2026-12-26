//! Bounded location search for an imported building that has no actual
//! site in the currently rendered room window. No zone is opened, and no
//! road geometry, settlement mesh or other presentation state is created.
use super::{
    recipe_homes, settlement_recipes, PitRoomContext, PitRoomLayout, DWELLING_FOUNDATION_LOOK,
};
use game_sim::mobpit::{
    boss_room, drainage::offshore_room, hood_of, pit_room, terrain, MAX_ROOM, ROOM_SIZE,
};

const RADIUS: i32 = 4;
const SKIPS_PER_FRAME: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HomeSite {
    pub owner: [i32; 2],
    point: [f32; 2],
}

impl HomeSite {
    pub fn relative_to(self, origin: &PitRoomContext) -> [f32; 2] {
        [
            self.point[0] + (i64::from(self.owner[0]) - i64::from(origin.x)) as f32 * ROOM_SIZE,
            self.point[1] + (i64::from(self.owner[1]) - i64::from(origin.y)) as f32 * ROOM_SIZE,
        ]
    }
}

fn choose(
    origin: &PitRoomContext,
    owner: &PitRoomContext,
    points: impl Iterator<Item = [f32; 2]>,
) -> Option<HomeSite> {
    points
        .map(|point| HomeSite {
            owner: [owner.x, owner.y],
            point,
        })
        .min_by(|a, b| {
            let distance = |home: &HomeSite| {
                let p = home.relative_to(origin);
                p[0] * p[0] + p[1] * p[1]
            };
            distance(a)
                .total_cmp(&distance(b))
                .then(a.point[0].total_cmp(&b.point[0]))
                .then(a.point[1].total_cmp(&b.point[1]))
        })
}

fn offsets() -> Vec<[i32; 2]> {
    // Visit each square ring once, nearest offsets first, with a stable
    // signed tie break. Stop at the first room containing an eligible home.
    let mut out = (-RADIUS..=RADIUS)
        .flat_map(|x| (-RADIUS..=RADIUS).map(move |y| [x, y]))
        .filter(|&p| p != [0, 0])
        .collect::<Vec<_>>();
    out.sort_unstable_by_key(|&[x, y]| (x.abs().max(y.abs()), x * x + y * y, x, y));
    out
}

fn adjacent(origin: &PitRoomContext, [dx, dy]: [i32; 2]) -> Option<PitRoomContext> {
    let (x, y) = (origin.x.checked_add(dx)?, origin.y.checked_add(dy)?);
    (x.unsigned_abs().max(y.unsigned_abs()) <= MAX_ROOM as u32).then_some(PitRoomContext {
        x,
        y,
        ..*origin
    })
}

#[derive(Default)]
pub(crate) struct HomeSearch {
    origin: Option<PitRoomContext>,
    offsets: Vec<[i32; 2]>,
    next: usize,
    pending: Option<(PitRoomContext, PitRoomLayout)>,
    result: Option<HomeSite>,
    done: bool,
}

impl HomeSearch {
    /// View-only access. The cached result belongs to this signed tile
    /// and seed, including when an exhausted search found no foundation.
    pub fn result(&self, origin: &PitRoomContext) -> Option<HomeSite> {
        (self.origin.as_ref() == Some(origin))
            .then_some(self.result)
            .flatten()
    }

    pub fn done(&self, origin: &PitRoomContext) -> bool {
        self.origin.as_ref() == Some(origin) && self.done
    }

    fn finish(&mut self, result: Option<HomeSite>) {
        self.result = result;
        self.done = true;
    }

    /// At most one expensive step per rendered frame. Pure sea and world
    /// limit skips are cheap and bounded. Layout generation and the terrain
    /// survey are split over two frames if a secondary facade is possible.
    pub fn advance(&mut self, origin: &PitRoomContext) -> bool {
        if self.origin.as_ref() != Some(origin) {
            if self.offsets.is_empty() {
                self.offsets = offsets();
            }
            self.origin = Some(*origin);
            self.next = 0;
            self.pending = None;
            self.result = None;
            self.done = false;
        }
        if self.done {
            return false;
        }
        if let Some((ctx, layout)) = self.pending.take() {
            let ground = terrain(&ctx);
            let recipes = settlement_recipes(&ctx, &layout, &ground, true);
            if let Some(home) = choose(origin, &ctx, recipe_homes(&recipes, &layout)) {
                self.finish(Some(home));
            }
            return true;
        }
        for _ in 0..SKIPS_PER_FRAME {
            let Some(&offset) = self.offsets.get(self.next) else {
                self.finish(None);
                return false;
            };
            self.next += 1;
            let Some(ctx) = adjacent(origin, offset) else {
                continue;
            };
            let cell = (ctx.x, ctx.y);
            if offshore_room(ctx.seed, cell) || boss_room(ctx.seed, hood_of(cell)) == cell {
                continue;
            }
            let layout = pit_room(&ctx);
            // Allocated dwelling foundations always receive Recipe::House
            // and remain homes through settlement promotion. They need no
            // repeated terrain survey for this static bearing.
            if let Some(home) = choose(
                origin,
                &ctx,
                layout
                    .obstacles
                    .iter()
                    .filter(|o| o.look == DWELLING_FOUNDATION_LOOK)
                    .map(|o| [o.x, o.y]),
            ) {
                self.finish(Some(home));
            } else if layout
                .obstacles
                .iter()
                .any(|o| o.r >= 0.8 && !matches!(o.look, 2 | 3))
            {
                self.pending = Some((ctx, layout));
            }
            // Even a room without a possible facade has spent this frame's
            // layout budget. Never generate the next room in this tick.
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architecture::{build_styled, region, settlement_plan, AUTHORED_MASONRY};
    use distributed_game_world::architecture::{BuildingStyle, Random};
    use game_sim::mobpit::{living::Sites, DEFAULT_SEED};

    #[test]
    fn an_offshore_locator_returns_a_site_that_really_builds_on_arrival() {
        let origin = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -11,
            y: -12,
        };
        assert!(offshore_room(origin.seed, (origin.x, origin.y)));
        let mut search = HomeSearch::default();
        assert_eq!(search.result(&origin), None);
        let mut frames = 0;
        // The search cannot inspect more than 80 candidates or build
        // more than one layout/terrain stage per call.
        while !search.done(&origin) && frames <= 161 {
            let prior = search.next;
            let pending = search.pending.is_some();
            search.advance(&origin);
            assert!(search.next - prior <= SKIPS_PER_FRAME);
            if pending {
                assert_eq!(prior, search.next);
            }
            frames += 1;
        }
        assert!(search.done(&origin));
        let home = search
            .result(&origin)
            .expect("dry settlement within four rooms of the open sea");
        let delta = [home.owner[0] - origin.x, home.owner[1] - origin.y];
        assert!((1..=RADIUS).contains(&delta[0].abs().max(delta[1].abs())));
        assert!(frames <= 161);
        let ctx = PitRoomContext {
            seed: origin.seed,
            x: home.owner[0],
            y: home.owner[1],
        };
        assert!(!offshore_room(ctx.seed, (ctx.x, ctx.y)));
        let layout = pit_room(&ctx);
        let ground = terrain(&ctx);
        let sites = Sites::new(&ctx, &layout, &ground);
        let plan = settlement_plan(&ctx, &layout, &ground, &sites, true);
        assert!(plan.homes(&layout).any(|point| point == home.point));
        let style = BuildingStyle::regional(region(layout.biome), 1.75, &mut Random::new(42));
        let (mesh, tags) = build_styled(&ctx, &layout, &ground, Some(&style));
        let place = mesh
            .placements
            .iter()
            .find(|p| p.center == home.point)
            .unwrap();
        assert!(tags[place.vertices.clone()].contains(&(AUTHORED_MASONRY + layout.biome)));
        let relative = home.relative_to(&origin);
        assert_eq!(
            relative.map(|value| (value / ROOM_SIZE).round() as i32),
            delta
        );
        assert_eq!(home.relative_to(&ctx), home.point);
        let cursor = search.next;
        for _ in 0..8 {
            assert!(!search.advance(&origin));
        }
        assert_eq!(search.next, cursor);
        assert_eq!(search.result(&origin), Some(home));
        assert_eq!(
            search.result(&PitRoomContext {
                seed: origin.seed ^ 1,
                ..origin
            }),
            None
        );
        eprintln!(
            "offshore design in pit.{}.{} at {:?}, {} search frames",
            ctx.x, ctx.y, home.point, frames
        );
    }

    #[test]
    fn signed_world_limits_and_rebasing_preserve_exact_local_bearings() {
        let origin = PitRoomContext {
            seed: 919,
            x: MAX_ROOM,
            y: -MAX_ROOM,
        };
        let choices = offsets();
        assert_eq!(choices.len(), 80);
        assert_eq!(
            choices.iter().filter_map(|&o| adjacent(&origin, o)).count(),
            24
        );
        assert!(choices
            .windows(2)
            .all(|p| p[0][0].abs().max(p[0][1].abs()) <= p[1][0].abs().max(p[1][1].abs())));
        assert!(adjacent(&origin, [1, 0]).is_none());
        assert!(adjacent(&origin, [0, -1]).is_none());
        let owner = adjacent(&origin, [-1, 2]).unwrap();
        let home = HomeSite {
            owner: [owner.x, owner.y],
            point: [1.25, -9.75],
        };
        assert_eq!(home.relative_to(&origin), [-38.75, 70.25]);
        assert_eq!(home.relative_to(&owner), [1.25, -9.75]);
        let mut search = HomeSearch::default();
        for _ in 0..161 {
            if search.done(&origin) {
                break;
            }
            search.advance(&origin);
        }
        assert!(search.done(&origin));
        if let Some(found) = search.result(&origin) {
            assert!(found
                .owner
                .iter()
                .all(|n| n.unsigned_abs() <= MAX_ROOM as u32));
            assert!(found
                .relative_to(&origin)
                .iter()
                .all(|v| v.abs() < (RADIUS as f32 + 0.5) * ROOM_SIZE));
        }
    }
}
