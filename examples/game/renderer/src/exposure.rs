//! Weather at an emitter's location, independent of camera position.
//! Only presentation overrides replace the physical source.
use distributed_game_world::ecology::{rain_at, Front};
use game_sim::mobpit::{living, PitRoomContext};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Sample {
    pub rain: f32,
    pub snow: f32,
    /// Render-space +X, +Z. Matches the flame shader's scaled advection.
    pub advection: [f32; 2],
}

impl Sample {
    pub fn strength(self) -> f32 {
        1. - self.rain * 0.44 - self.snow * 0.19
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Source {
    Fixed(Sample),
    Live(f64),
    /// A local travelling-front preview is expressed in render coordinates.
    Preview {
        center: [f64; 2],
        heading: [f64; 2],
        width: f32,
        speed: f32,
    },
}

impl Source {
    pub fn at(self, ctx: &PitRoomContext, p: [f32; 2]) -> Sample {
        let point = living::world(ctx, p);
        const SCALE: f32 = 0.082 * 0.45;
        match self {
            Self::Fixed(sample) => sample,
            Self::Live(seconds) => {
                let f = Front::at(ctx.seed, point, seconds);
                let snow = f.rain * living::cold(ctx.seed, point, seconds);
                let [x, y] = f.wind;
                let scale = SCALE * (18. / x.hypot(y).max(18.));
                Sample {
                    rain: f.rain - snow,
                    snow,
                    advection: [x * scale, -y * scale],
                }
            }
            Self::Preview {
                center,
                heading,
                width,
                speed,
            } => {
                let rain = rain_at(1., center, heading, width, [point[0], -point[1]]);
                Sample {
                    rain,
                    snow: 0.,
                    advection: heading.map(|d| d as f32 * SCALE * speed),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_emitter_keeps_its_weather_when_a_signed_room_origin_changes() {
        let seed = 1139;
        let west = PitRoomContext {
            seed,
            x: -900_001,
            y: 716,
        };
        let east = PitRoomContext {
            seed,
            x: -900_000,
            y: 716,
        };
        let point = living::world(&west, [20., 6.]);
        let t = 1_798_000_100.;
        let peak = t + Front::at(seed, point, t).peak_in();
        let sky = Source::Live(peak);
        let a = sky.at(&west, [20., 6.]);
        let b = sky.at(&east, [-20., 6.]);
        assert_eq!(a.advection, b.advection);
        assert_eq!(a.strength(), b.strength());
        assert!((a.rain + a.snow - Front::at(seed, point, peak).rain).abs() < 1e-6);
        let dry = Source::Fixed(Sample {
            rain: 0.,
            snow: 0.,
            advection: [0.; 2],
        });
        assert!(a.strength() < dry.at(&west, [0., 0.]).strength());
    }

    #[test]
    fn a_shower_can_quench_one_side_of_a_room_and_leave_the_other_dry() {
        let ctx = PitRoomContext {
            seed: 553,
            x: 13,
            y: -11,
        };
        let [x, y] = living::world(&ctx, [0., 14.]);
        let band = Source::Preview {
            center: [x, -y],
            heading: [0., -1.],
            width: 10.,
            speed: 14.,
        };
        let a = band.at(&ctx, [0., 14.]);
        let b = band.at(&ctx, [0., -14.]);
        assert_eq!(a.rain, 1.);
        assert_eq!(b.rain, 0.);
        assert!(a.strength() < b.strength());
    }
}
