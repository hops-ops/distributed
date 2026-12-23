//! Survey once, then evaluate the same snowline and ice with each seasonal
//! update in the host, the shoreline renderer and the floating ice mesh.
use super::{altitude, grid, world, year, PitRoomContext};
use crate::mobpit::{drainage, ease};

/// Minimum ice concentration that forms a load-bearing sheet.
pub const SOLID_COVER: f32 = 0.5;
const LOWEST_LINE: f32 = 0.564 - 0.069;

pub fn snowline_height(seed: u32, seconds: f64) -> f32 {
    0.564 + 0.069 * (year(seed, seconds) * std::f32::consts::TAU - 0.55).sin()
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

    pub fn fraction(self, line: f32) -> f32 {
        let chill = self.cold(line);
        if chill < 0.17 {
            return 0.;
        }
        ease((chill - 0.34 + self.edge * 0.22 - self.flow * 0.19 - self.sea * 0.16) * 2.5)
    }

    pub fn cover(self, line: f32) -> u8 {
        (self.fraction(line) * 255.).round() as u8
    }
}

pub fn ice_cover(ctx: &PitRoomContext, at: [f32; 2], seconds: f64) -> f32 {
    IceSite::new(ctx, at).fraction(snowline_height(ctx.seed, seconds))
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
