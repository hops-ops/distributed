//! One terrain-guided drainage network is sampled on the corners of the
//! room grid. Cache only pure results. Different load orders, resets or
//! evictions do not change the answer on either side of a handoff.
use super::{altitude, cold_at_altitude, PitRoomContext, WaterField, BASIN, ROOM_SIZE};
use distributed_game_world::ecology::{Catchment, Runoff};
use std::cell::RefCell;

const SIDE: i32 = 16;
const SPACING: f64 = ROOM_SIZE as f64;

struct Basin {
    key: (u32, i32, i32),
    terrain: Catchment,
    last: (f64, Runoff),
}

thread_local! {
    // A direct-mapped 16×16 grid. Near nodes do not collide, moving
    // through an infinite world cannot grow it, and authorities in other
    // worker threads never contend on a global lock.
    static NETWORK: RefCell<Vec<Option<Basin>>> =
        RefCell::new((0..SIDE * SIDE).map(|_| None).collect());
}

fn sample(seed: u32, x: i32, y: i32, seconds: f64) -> Runoff {
    let index = (y.rem_euclid(SIDE) * SIDE + x.rem_euclid(SIDE)) as usize;
    NETWORK.with_borrow_mut(|network| {
        let slot = &mut network[index];
        let key = (seed, x, y);
        if slot.as_ref().is_some_and(|b| b.key != key) {
            *slot = None;
        }
        let basin = slot.get_or_insert_with(|| {
            let point = [x, y].map(|v| (f64::from(v) - 0.5) * SPACING);
            Basin {
                key,
                terrain: Catchment::survey(point, SPACING, |p| altitude(seed, p)),
                last: (f64::NAN, Runoff::default()),
            }
        });
        if seconds != basin.last.0 {
            let value = basin
                .terrain
                .sample(seed, seconds, |a, t| cold_at_altitude(seed, a, t));
            basin.last = (seconds, value);
        }
        basin.last.1
    })
}

fn patch(seed: u32, x: i32, y: i32, seconds: f64) -> [Runoff; 4] {
    std::array::from_fn(|i| sample(seed, x + (i & 1) as i32, y + (i >> 1) as i32, seconds))
}

/// Physical water and liquid discharge at a signed world-space position.
pub fn runoff(seed: u32, point: [f64; 2], seconds: f64) -> Runoff {
    let [x, y] = point.map(|n| n / SPACING + 0.5);
    let u = (x - x.floor()) as f32;
    let v = (y - y.floor()) as f32;
    let [a, b, c, d] = patch(seed, x.floor() as i32, y.floor() as i32, seconds);
    a.mix(b, u).mix(c.mix(d, u), v)
}

pub fn water_field(ctx: &PitRoomContext, seconds: f64) -> WaterField {
    WaterField(patch(ctx.seed, ctx.x, ctx.y, seconds).map(|site| BASIN.level() + site.rise))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{living::cold, DEFAULT_SEED};
    use distributed_game_world::ecology::{seasonal_drainage, Front};

    #[test]
    fn warm_valley_receives_delayed_meltwater_from_a_different_cold_room() {
        let seed = DEFAULT_SEED;
        let ridge = [-940., -2020.];
        let valley = [-900., -2020.];
        let upstream = 1_798_012_618.;
        let arrival = upstream + SPACING / 5.;
        let local = |p, t| seasonal_drainage(seed, p, t, |s| cold(seed, p, s));
        assert!(altitude(seed, ridge) > altitude(seed, valley));
        assert_eq!(Front::at(seed, ridge, upstream).rain, 0.);
        assert!(local(ridge, upstream - 128.).snow > local(ridge, upstream).snow);
        assert!(local(ridge, upstream).melt > 0.5);
        assert_eq!(local(valley, arrival).melt, 0.);
        assert_eq!(Front::at(seed, valley, arrival).rain, 0.);
        let joined = runoff(seed, valley, arrival);
        assert_eq!(joined.snow, 0.);
        assert!(joined.melt > 0.02, "downstream runoff {joined:?}");
        assert!(joined.storage > 0. && joined.overflow > 0.);
        let far = [valley[0] + SPACING * f64::from(SIDE), valley[1]];
        let _ = runoff(seed, far, arrival + 10.);
        let _ = runoff(seed.wrapping_add(1), valley, arrival);
        let repeated = runoff(seed, valley, arrival);
        assert_eq!(joined.rise, repeated.rise);
        assert_eq!(joined.melt, repeated.melt);
    }
}
