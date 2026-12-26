//! A bounded world-space forecast for the playable storm atlas.
use super::ROOM_SIZE;
use distributed_game::{game_pure, GameRecord};
use distributed_game_world::ecology::{Front, SPEED};

const SIDE: usize = 65;
const STEP: f64 = 10.;
const RADIUS: f64 = (SIDE / 2) as f64 * STEP;
const FORECAST_POINTS: usize = 9;
const FORECAST_STEP: f64 = 5.;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, GameRecord)]
pub struct StormQuery {
    pub seed: u32,
    pub x: i32,
    pub y: i32,
    pub second: u32,
}

/// A vortex position in decimetres relative to the chart centre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, GameRecord)]
pub struct StormPoint {
    pub x: i16,
    pub y: i16,
}

#[derive(Debug, Clone, PartialEq, Eq, GameRecord)]
pub struct StormPath {
    pub id: u32,
    pub points: Vec<StormPoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, GameRecord)]
pub struct StormChart {
    /// North to south, then west to east, with 10 metre spacing.
    pub rain: Vec<u8>,
    /// Forecasts ordered by the present vortex's distance from the centre.
    pub paths: Vec<StormPath>,
    pub peak: u16,
    /// Local surface wind in decimetres per second.
    pub wind_x: i16,
    pub wind_y: i16,
}

#[game_pure(StormChartFn)]
pub fn storm_chart(query: &StormQuery) -> StormChart {
    let origin = [query.x, query.y].map(|v| f64::from(v) * f64::from(ROOM_SIZE));
    let now = f64::from(query.second);
    let local = Front::at(query.seed, origin, now);
    let mut rain = Vec::with_capacity(SIDE * SIDE);
    let mut fronts: Vec<Front> = Vec::new();
    for row in 0..SIDE {
        for col in 0..SIDE {
            let point = [
                origin[0] + col as f64 * STEP - RADIUS,
                origin[1] + RADIUS - row as f64 * STEP,
            ];
            let front = Front::at(query.seed, point, now);
            rain.push((front.rain * 255.).round() as u8);
            if !fronts.iter().any(|f| f.id == front.id) {
                fronts.push(front);
            }
        }
    }
    let distance =
        |f: &Front| (f.vortex[0] - origin[0]).powi(2) + (f.vortex[1] - origin[1]).powi(2);
    fronts.sort_unstable_by(|a, b| distance(a).total_cmp(&distance(b)).then(a.id.cmp(&b.id)));
    let paths = fronts
        .into_iter()
        .map(|front| StormPath {
            id: front.id,
            points: (0..FORECAST_POINTS)
                .map(|i| {
                    let dt = i as f64 * FORECAST_STEP;
                    // Advance the centre of this particular band, keeping the
                    // same lattice column and row through a period wrap.
                    let point = std::array::from_fn(|axis| {
                        front.centre[axis] + front.heading[axis] * SPEED * dt
                    });
                    let next = Front::at(query.seed, point, now + dt);
                    debug_assert_eq!(next.id, front.id);
                    StormPoint {
                        x: ((next.vortex[0] - origin[0]) * 10.).round() as i16,
                        y: ((next.vortex[1] - origin[1]) * 10.).round() as i16,
                    }
                })
                .collect(),
        })
        .collect();
    StormChart {
        rain,
        paths,
        peak: local.peak_in().round() as u16,
        wind_x: (local.wind[0] * 10.).round() as i16,
        wind_y: (local.wind[1] * 10.).round() as i16,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::DEFAULT_SEED;
    use distributed_game::{
        prediction::PredictContext, protocol::wire::Reader, pure::call_bytes, Wire,
    };
    use std::collections::BTreeSet;

    #[test]
    fn chart_samples_the_shared_field_from_northwest_to_southeast() {
        for (x, y, second) in [
            (0, 0, 0),
            (-23, 17, 191),
            (1_000_000, -1_000_000, 1_795_000_320),
        ] {
            let query = StormQuery {
                seed: DEFAULT_SEED,
                x,
                y,
                second,
            };
            let chart = storm_chart(&query);
            assert_eq!(chart.rain.len(), SIDE * SIDE);
            let origin = [x, y].map(|v| f64::from(v) * f64::from(ROOM_SIZE));
            let now = f64::from(second);
            let mut ids = BTreeSet::new();
            let mut closest: Option<(f64, u32)> = None;
            for (i, &sample) in chart.rain.iter().enumerate() {
                let p = [
                    origin[0] + (i % SIDE) as f64 * STEP - RADIUS,
                    origin[1] + RADIUS - (i / SIDE) as f64 * STEP,
                ];
                let front = Front::at(query.seed, p, now);
                assert_eq!(sample, (255. * front.rain).round() as u8);
                if ids.insert(front.id) {
                    let d = (front.vortex[0] - origin[0]).hypot(front.vortex[1] - origin[1]);
                    if closest.is_none_or(|(best, id)| d < best || (d == best && front.id < id)) {
                        closest = Some((d, front.id));
                    }
                }
            }
            assert_eq!(chart.paths.first().unwrap().id, closest.unwrap().1);
            assert_eq!(
                chart.paths.iter().map(|p| p.id).collect::<BTreeSet<_>>(),
                ids
            );
            assert_eq!(chart.paths.len(), ids.len());
            let centre = Front::at(query.seed, origin, now);
            assert_eq!(chart.peak, centre.peak_in().round() as u16);
            assert_eq!(
                [chart.wind_x, chart.wind_y],
                centre.wind.map(|v| (v * 10.).round() as i16)
            );
            let bytes = call_bytes::<StormChartFn>(&query.encode_context()).unwrap();
            let mut reader = Reader::new(&bytes);
            assert_eq!(StormChart::decode(&mut reader).unwrap(), chart);
            reader.finish().unwrap();
        }
    }

    #[test]
    fn forecast_tracks_each_vortex_across_periods_and_wire_epoch_limit() {
        for query in [
            StormQuery {
                seed: DEFAULT_SEED,
                x: 1_000_000,
                y: -1_000_000,
                second: 191,
            },
            StormQuery {
                seed: 0xdead_beef,
                x: -1_000_000,
                y: 1_000_000,
                second: 1_795_000_319,
            },
            StormQuery {
                seed: 0xdead_beef,
                x: i32::MIN,
                y: i32::MAX,
                second: u32::MAX - 10,
            },
        ] {
            let chart = storm_chart(&query);
            let origin = [query.x, query.y].map(|v| f64::from(v) * f64::from(ROOM_SIZE));
            let bearing = Front::bearing(query.seed);
            let mut previous_distance = 0.;
            for path in chart.paths {
                assert_eq!(path.points.len(), FORECAST_POINTS);
                let world = |p: StormPoint| {
                    [
                        origin[0] + f64::from(p.x) * 0.1,
                        origin[1] + f64::from(p.y) * 0.1,
                    ]
                };
                let nearest = world(path.points[0]);
                let distance = (nearest[0] - origin[0]).hypot(nearest[1] - origin[1]);
                assert!(distance + 0.15 >= previous_distance);
                previous_distance = distance;
                for (i, &p) in path.points.iter().enumerate() {
                    let position = world(p);
                    let time = f64::from(query.second) + i as f64 * FORECAST_STEP;
                    let f = Front::at(query.seed, position, time);
                    assert_eq!(f.id, path.id);
                    assert!((f.vortex[0] - position[0]).hypot(f.vortex[1] - position[1]) < 0.08);
                    if i > 0 {
                        let prior = world(path.points[i - 1]);
                        let forward = (position[0] - prior[0]) * bearing[0]
                            + (position[1] - prior[1]) * bearing[1];
                        assert!((forward - SPEED * FORECAST_STEP).abs() < 0.15);
                    }
                }
            }
        }
    }
}
