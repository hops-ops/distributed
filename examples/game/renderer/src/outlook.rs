//! Sample the authority's catchment underneath a world-space observer. The
//! chart is opt-in, so ordinary play never computes or transfers a forecast.
use distributed_game_world::ecology::Front;
use game_sim::mobpit::{living, PitRoomContext};

const INTERVAL: usize = 4;
const MINUTES: usize = 3;
const STEPS: usize = MINUTES * 60 / INTERVAL;

pub(crate) fn forecast(ctx: &PitRoomContext, local: [f32; 2], now: f64) -> Vec<f32> {
    let location = living::world(ctx, local);
    let mut data = Vec::with_capacity((STEPS + 1) * 6);
    for index in 0..=STEPS {
        let offset = index * INTERVAL;
        let stamp = now + offset as f64;
        let pulse = Front::at(ctx.seed, location, stamp).rain;
        let basin = living::runoff(ctx.seed, location, stamp);
        let snow = pulse * living::cold(ctx.seed, location, stamp);
        data.extend([
            offset as f32,
            basin.rise,
            pulse - snow,
            snow,
            basin.melt,
            basin.overflow,
        ]);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{drainage::BASIN, DEFAULT_SEED};

    #[test]
    fn chart_matches_the_loaded_simulation_and_neighbour_after_rebase() {
        let now = 1_798_011_342.25;
        for (x, y) in [(-1, 0), (6, 8), (-9, -16), (999_973, -999_966)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let east = PitRoomContext { x: x + 1, ..ctx };
            let site = [20., -0.25];
            let chart = forecast(&ctx, site, now);
            assert_eq!(chart, forecast(&east, [-20., -0.25], now));
            assert_eq!(chart.len(), (STEPS + 1) * 6);
            for &[dt, rise, rain, snow, melt, spill] in chart.as_chunks::<6>().0 {
                let field = living::water_field(&ctx, now + f64::from(dt));
                assert!((field.at(living::uv(site)) - BASIN.level() - rise).abs() < 0.00001);
                for v in [rain, snow, melt, spill] {
                    assert!((0. ..=1.).contains(&v));
                }
            }
        }
    }
}
