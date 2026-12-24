//! A finite, weather-aware orchard search. It never opens a room or reads
//! mutable player scars; those remain subject to live authority on arrival.
use super::{
    fuel_moisture, fuel_weather_at_altitude, uv, water_field, FuelSample, FuelSite, FuelSurvey,
    WaterField,
};
use crate::mobpit::{
    pit_room, PitRoomContext, RoomMovement, StormQuery, GROUND_MASK, LASER_MASK, MAX_ROOM,
    ROOM_SIZE,
};
use distributed_game::{
    collide::{walkable, Colliders, Ray},
    game_pure, GameRecord,
};
use distributed_game_world::ecology::{woodland::GRID, Front};

const SEARCH: i32 = 3;
const FORECAST: u8 = 30;
const SAMPLE: u8 = 5;
const STRIKE_CAUTION: u32 = 120;
// Existing spawn reservations, including the two central lane positions.
const STARTS: [[f32; 2]; 6] = [
    [-4.5, -4.5],
    [4.5, -4.5],
    [4.5, 4.5],
    [-4.5, 4.5],
    [0., -5.5],
    [0., 5.5],
];

#[derive(Debug, Clone, Copy, Default, PartialEq, GameRecord)]
pub struct DryFuel {
    pub found: bool,
    pub x: i32,
    pub y: i32,
    pub tree_x: f32,
    pub tree_y: f32,
    /// Approximate uninterrupted dry forecast, sampled every five seconds.
    pub dry_seconds: u8,
    /// Another potentially combustible bed lies across a downwind edge.
    pub edge: bool,
}

fn available(ctx: &PitRoomContext, bed: FuelSample, seconds: u32) -> bool {
    let seconds = f64::from(seconds);
    bed.dry_at(water_field(ctx, seconds))
        && fuel_weather_at_altitude(ctx, bed.point, seconds, bed.altitude)
            .ignition_block(bed.moisture, bed.moisture)
            .is_none()
}

fn recent_strike(ctx: &PitRoomContext, tree: FuelSite, bed: FuelSample, seconds: u32) -> bool {
    super::orchard_strikes(ctx, tree.point, seconds)
        .into_iter()
        .flatten()
        .any(|event| seconds.saturating_sub(event) < STRIKE_CAUTION && available(ctx, bed, event))
}

fn horizon(ctx: &PitRoomContext, tree: FuelSite, bed: FuelSample, second: u32) -> u8 {
    let mut dry = 0;
    for offset in (0..=FORECAST).step_by(usize::from(SAMPLE)) {
        let Some(t) = second.checked_add(u32::from(offset)) else {
            break;
        };
        if !available(ctx, bed, t) || recent_strike(ctx, tree, bed, t) {
            break;
        }
        dry = offset;
    }
    dry
}

fn footing(ground: &Colliders, field: WaterField, p: [f32; 2]) -> Option<f32> {
    let g = ground.ground_at(p, GROUND_MASK)?;
    (walkable(g.normal) && g.height > field.at(uv(p)) + 0.025).then_some(g.height)
}

fn clear_shot(
    colliders: &Colliders,
    from: [f32; 3],
    to: [f32; 3],
    tree: [f32; 2],
    bed: f32,
) -> bool {
    let d = std::array::from_fn(|i| to[i] - from[i]);
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    length > 0.
        && to[2] >= bed
        && to[2] <= bed + 4.8
        && colliders
            .raycast(&Ray::new(from, d, length).mask(LASER_MASK))
            .is_none_or(|hit| {
                (hit.point[0] - tree[0]).hypot(hit.point[1] - tree[1]) < 0.9
                    && (bed..=bed + 4.8).contains(&hit.point[2])
            })
}

/// Count viable spawn shots. If blocked, sample a short, dry walking
/// approach to a clear shot within a few metres of the trunk.
fn approach(movement: &RoomMovement, field: WaterField, tree: FuelSite) -> Option<u8> {
    let colliders = movement.colliders();
    let ground = movement.ground();
    let mut direct = 0;
    let mut reachable = false;
    for p in STARTS {
        let Some(z) = footing(ground, field, p) else {
            continue;
        };
        let [x, y] = tree.point;
        let aimed = clear_shot(
            &colliders,
            [p[0], p[1], z + 1.5],
            [x, y, tree.elevation + 1.5],
            tree.point,
            tree.elevation,
        );
        let hip = clear_shot(
            &colliders,
            [p[0], p[1], z + 0.6],
            [x, y, z + 0.6],
            tree.point,
            tree.elevation,
        );
        if aimed || hip {
            direct += u8::from(aimed) + u8::from(hip);
            reachable = true;
            continue;
        }
        let delta = [x - p[0], y - p[1]];
        let distance = delta[0].hypot(delta[1]);
        let length = (distance - 2.5).max(0.);
        if length <= 0. {
            continue;
        }
        let steps = (length / 0.5).ceil() as usize;
        let mut last = [p[0], p[1], z];
        let mut dry = true;
        for i in 1..=steps {
            let f = (i as f32 / steps as f32) * length / distance;
            let next = [p[0] + delta[0] * f, p[1] + delta[1] * f];
            let Some(h) = footing(ground, field, next) else {
                dry = false;
                break;
            };
            let d = [next[0] - last[0], next[1] - last[1], h - last[2]];
            let span = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if d[2].abs() > 0.35
                || colliders
                    .raycast(
                        &Ray::new([last[0], last[1], last[2] + 0.85], d, span).mask(LASER_MASK),
                    )
                    .is_some()
            {
                dry = false;
                break;
            }
            last = [next[0], next[1], h];
        }
        reachable |= dry
            && clear_shot(
                &colliders,
                [last[0], last[1], last[2] + 1.5],
                [x, y, tree.elevation + 1.5],
                tree.point,
                tree.elevation,
            );
    }
    reachable.then_some(direct)
}

fn survey(
    ctx: PitRoomContext,
    movement: &RoomMovement,
    layout: &crate::mobpit::PitRoomLayout,
) -> FuelSurvey {
    let terrain = movement.terrain();
    FuelSurvey::from_terrain(&ctx, layout, movement.sites(), &terrain, None)
}

fn edge_fuel(ctx: PitRoomContext, fuel: &FuelSurvey, tree: FuelSite, seconds: u32) -> bool {
    let wind = Front::at(ctx.seed, super::world(&ctx, tree.point), f64::from(seconds)).wind;
    let axis = usize::from(wind[1].abs() > wind[0].abs());
    let side = if wind[axis] < 0. { -1 } else { 1 };
    let half = ROOM_SIZE * 0.5;
    if half - side as f32 * tree.point[axis] > 10. {
        return false;
    }
    let cell = ROOM_SIZE / GRID as f32;
    let mut p = tree.point;
    p[axis] = side as f32 * (half - cell * 0.5);
    if fuel
        .sample_at(fuel.at(p).point)
        .is_none_or(|bed| !available(&ctx, bed, seconds))
    {
        return false;
    }
    let next = PitRoomContext {
        x: ctx.x + if axis == 0 { side } else { 0 },
        y: ctx.y + if axis == 1 { side } else { 0 },
        ..ctx
    };
    if next.x.abs().max(next.y.abs()) > MAX_ROOM {
        return false;
    }
    p[axis] = -p[axis];
    let layout = pit_room(&next);
    let movement = RoomMovement::new(next);
    let fuel = survey(next, &movement, &layout);
    fuel.sample_at(fuel.at(p).point)
        .is_some_and(|bed| available(&next, bed, seconds))
}

/// One bounded, nearest-first search. Prefer durable dry windows, clear
/// spawn shots and potential downwind spread within the selected region.
#[game_pure(DryFuelFn)]
pub fn dry_fuel(query: &StormQuery) -> DryFuel {
    if query.x.unsigned_abs().max(query.y.unsigned_abs()) > MAX_ROOM as u32
        || query.second.checked_add(u32::from(SAMPLE)).is_none()
    {
        return DryFuel::default();
    }
    let mut offsets: Vec<_> = (-SEARCH..=SEARCH)
        .flat_map(|x| (-SEARCH..=SEARCH).map(move |y| (x * x + y * y, x, y)))
        .collect();
    offsets.sort_unstable();
    let mut best = None;
    for (distance, dx, dy) in offsets {
        // A fully dry room can offer two shots per spawn and one downwind
        // edge. Distances are sorted and ties keep the earlier room. Stop
        // before generating terrain, even if the next orchard would be wet.
        let maximum = i32::from(FORECAST) * 4 + STARTS.len() as i32 * 2 * 3 + 10 - distance * 4;
        if best.is_some_and(|(score, _)| score >= maximum) {
            break;
        }
        let ctx = PitRoomContext {
            seed: query.seed,
            x: query.x + dx,
            y: query.y + dy,
        };
        if ctx.x.abs().max(ctx.y.abs()) > MAX_ROOM {
            continue;
        }
        let layout = pit_room(&ctx);
        let movement = RoomMovement::new(ctx);
        let Some(point) = movement.sites().tree else {
            continue;
        };
        let base = fuel_moisture(layout.biome);
        // Skip the more expensive survey on snowbound, rain-soaked orchards.
        if super::fuel_weather(&ctx, point, f64::from(query.second))
            .ignition_block(base, base)
            .is_some()
        {
            continue;
        }
        let fuel = survey(ctx, &movement, &layout);
        let site = fuel.at(point);
        if site.point != point || !site.tree {
            continue;
        }
        let Some(bed) = fuel.sample_at(point) else {
            continue;
        };
        let dry_seconds = horizon(&ctx, site, bed, query.second);
        if dry_seconds < SAMPLE {
            continue;
        }
        let field = water_field(&ctx, f64::from(query.second));
        let Some(direct) = approach(&movement, field, site) else {
            continue;
        };
        let edge = edge_fuel(ctx, &fuel, site, query.second);
        let candidate = DryFuel {
            found: true,
            x: ctx.x,
            y: ctx.y,
            tree_x: point[0],
            tree_y: point[1],
            dry_seconds,
            edge,
        };
        let score = i32::from(dry_seconds) * 4 + i32::from(direct) * 3 + i32::from(edge) * 10
            - distance * 4
            - i32::from(layout.boss) * 20;
        if best.is_none_or(|(old, _)| score > old) {
            best = Some((score, candidate));
        }
    }
    best.map_or_else(DryFuel::default, |(_, result)| result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::DEFAULT_SEED;
    use distributed_game::{
        prediction::PredictContext, protocol::wire::Reader, pure::call_bytes, Wire,
    };

    #[test]
    fn survey_uses_real_orchard_weather_and_a_dry_approach_at_signed_coordinates() {
        for (x, y) in [(-88, -94), (-999_999, 999_999)] {
            let query = StormQuery {
                seed: DEFAULT_SEED,
                x,
                y,
                second: 1_798_011_322,
            };
            let start = std::time::Instant::now();
            let result = dry_fuel(&query);
            eprintln!("dry fuel search {x},{y}: {:?}", start.elapsed());
            assert!(result.found, "{query:?}");
            assert!((result.x - x).abs().max((result.y - y).abs()) <= SEARCH);
            let ctx = PitRoomContext {
                seed: query.seed,
                x: result.x,
                y: result.y,
            };
            let layout = pit_room(&ctx);
            let movement = RoomMovement::new(ctx);
            let point = [result.tree_x, result.tree_y];
            assert_eq!(movement.sites().tree, Some(point));
            let fuel = survey(ctx, &movement, &layout);
            let tree = fuel.at(point);
            let bed = fuel.sample_at(point).unwrap();
            assert!(tree.tree && tree.point == point);
            assert!(available(&ctx, bed, query.second));
            assert_eq!(horizon(&ctx, tree, bed, query.second), result.dry_seconds);
            assert!(
                approach(&movement, water_field(&ctx, f64::from(query.second)), tree).is_some()
            );
            assert_eq!(result, dry_fuel(&query));
            let encoded = call_bytes::<DryFuelFn>(&query.encode_context()).unwrap();
            let mut reader = Reader::new(&encoded);
            assert_eq!(DryFuel::decode(&mut reader).unwrap(), result);
        }
    }

    #[test]
    fn out_of_world_and_expired_forecast_return_no_candidate() {
        let invalid = StormQuery {
            seed: DEFAULT_SEED,
            x: i32::MAX,
            y: 0,
            second: 1_798_011_322,
        };
        assert_eq!(dry_fuel(&invalid), DryFuel::default());
        let expired = StormQuery {
            x: -88,
            y: -94,
            second: u32::MAX,
            ..invalid
        };
        assert_eq!(dry_fuel(&expired), DryFuel::default());
    }
}
