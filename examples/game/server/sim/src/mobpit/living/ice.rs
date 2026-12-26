//! Survey once, then evaluate the same snowline and ice with each seasonal
//! update in the host, the shoreline renderer and the floating ice mesh.
use super::{altitude, grid, uv, water_field, water_owner, world, year, PitRoomContext, BASIN};
use crate::mobpit::{drainage, ease};
use distributed_game_world::ecology::{MAX_RISE, PERIOD};

/// Minimum ice concentration that forms a load-bearing sheet.
pub const SOLID_COVER: f32 = 0.5;
const LOWEST_LINE: f32 = 0.564 - 0.069;

pub fn snowline_height(seed: u32, seconds: f64) -> f32 {
    0.564 + 0.069 * (year(seed, seconds) * std::f32::consts::TAU - 0.55).sin()
}

/// Effective freezing line after heat exchange with the water. Integrate
/// the seasonal sinusoid against an exponential 38-second heat memory in
/// closed form. A cold room and a resident one get exactly the same lag.
pub fn ice_line(seed: u32, seconds: f64) -> f32 {
    const INERTIA: f32 = std::f32::consts::TAU * 38. / (8. * PERIOD as f32);
    let (s, c) = (year(seed, seconds) * std::f32::consts::TAU - 0.55).sin_cos();
    0.564 + 0.069 * (s - INERTIA * c) / (1. + INERTIA * INERTIA)
}

#[derive(Clone, Copy, Debug)]
pub struct IceSite {
    pub altitude: f32,
    edge: f32,
    flow: f32,
    sea: f32,
}

impl IceSite {
    pub fn new(ctx: &PitRoomContext, at: [f32; 2]) -> Self {
        let altitude = altitude(ctx.seed, world(ctx, at));
        if ease((altitude - LOWEST_LINE) / 0.152) < 0.17 {
            return Self {
                altitude,
                edge: 0.,
                flow: 0.,
                sea: 0.,
            };
        }
        let sample = drainage::survey(ctx.seed, (ctx.x, ctx.y), at[0], at[1]);
        let edge = grid::noise(
            ctx.seed,
            988,
            (ctx.x, ctx.y),
            ((at[0] + 20.) * 0.8, (at[1] + 20.) * 0.8),
            4,
        ) - 0.5;
        Self {
            altitude,
            edge,
            flow: sample.flow,
            sea: sample.sea,
        }
    }

    pub fn cold(self, line: f32) -> f32 {
        ease((self.altitude - line) / 0.152)
    }

    pub fn fraction(self, line: f32, level: f32) -> f32 {
        let chill = self.cold(line);
        if chill < 0.17 {
            return 0.;
        }
        // Rising runoff floods and undermines a sheet most strongly
        // in fast channels. An isolated pond is less sensitive to stage.
        let rise = ((level - BASIN.level()) / MAX_RISE).clamp(0., 1.);
        let scour = self.flow * (0.14 + rise * 0.13) + rise * 0.016;
        ease((chill - 0.34 + self.edge * 0.22 - scour - self.sea * 0.16) * 2.5)
    }

    pub fn cover(self, line: f32, level: f32) -> u8 {
        (self.fraction(line, level) * 255.).round() as u8
    }
}

pub fn ice_cover(ctx: &PitRoomContext, at: [f32; 2], seconds: f64) -> f32 {
    let (owner, p) = water_owner(ctx, at);
    let sample = IceSite::new(&owner, p);
    let line = ice_line(owner.seed, seconds);
    if sample.cold(line) < 0.17 {
        return 0.;
    }
    let field = water_field(&owner, (seconds * 4.).floor() * 0.25);
    sample.fraction(line, field.at(uv(p)))
}

pub fn thickness_for_cover(cover: f32) -> f32 {
    if cover < SOLID_COVER {
        0.
    } else {
        0.016 + 0.056 * (cover - SOLID_COVER)
    }
}

pub fn ice_thickness(ctx: &PitRoomContext, at: [f32; 2], seconds: f64) -> f32 {
    thickness_for_cover(ice_cover(ctx, at, seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_memory_matches_continuous_history_without_room_state() {
        for t in [0., 158., 823., 1_798_012_375.] {
            let mut integral = 0.;
            for k in 0..2048 {
                let age = (k as f64 + 0.5) * 0.25;
                integral += f64::from(snowline_height(731, t - age)) * (-age / 38.).exp() / 152.;
            }
            assert!((f64::from(ice_line(731, t)) - integral).abs() < 0.00001);
        }
    }

    #[test]
    fn rising_channel_can_break_an_ice_crossing_before_a_sheltered_pond() {
        let mut site = IceSite {
            altitude: 0.655,
            edge: 0.,
            flow: 1.,
            sea: 0.,
        };
        let low = BASIN.level();
        let flood = low + MAX_RISE;
        assert!(site.fraction(0.56, low) >= SOLID_COVER);
        assert!(site.fraction(0.56, flood) < SOLID_COVER);
        site.flow = 0.;
        assert!(site.fraction(0.56, flood) >= SOLID_COVER);
    }
}
