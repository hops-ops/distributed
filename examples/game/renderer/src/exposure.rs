//! Weather at an emitter's location, independent of camera position.
//! Only presentation overrides replace the physical source.
use distributed_game_world::ecology::{
    front_axes, live_rain_at, rain_at, wrap_front_axes, Front, WaterField,
};
use game_sim::mobpit::{living, PitRoomContext, ROOM_SIZE};

/// The rotating core can exceed the range of vegetation and particle motion.
/// The same limit applies at the observer and at each separate emitter.
pub(crate) const WIND_LIMIT: f32 = 18.;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Sample {
    pub rain: f32,
    pub snow: f32,
    /// Render-space +X, +Z. Matches the flame shader's scaled advection.
    pub advection: [f32; 2],
}

impl Sample {
    #[cfg(target_arch = "wasm32")]
    pub const CALM: Self = Self {
        rain: 0.,
        snow: 0.,
        advection: [0.; 2],
    };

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
                let scale = SCALE * (WIND_LIMIT / x.hypot(y).max(WIND_LIMIT));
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

/// Liquid precipitation over one roof/foliage pool. The front is rebased
/// once per room, and its temperature corners use the same signed grid as
/// the falling particles. The budget is a conservative upper bound; each
/// individual patch admits only the rain at its own position.
#[derive(Clone, Copy)]
pub(crate) enum SurfaceRain {
    Fixed(f64),
    Band {
        front: [f64; 2],
        heading: [f64; 2],
        width: f32,
        peak: f32,
        cold: Option<WaterField>,
    },
}

impl SurfaceRain {
    pub fn budget(self) -> f64 {
        match self {
            Self::Fixed(rain) => rain,
            Self::Band {
                front,
                heading,
                width,
                peak,
                cold,
            } => {
                let cell = front_axes(front, heading, [0.; 2]);
                let across = cold.map_or(cell[0], |_| wrap_front_axes(cell)[0]);
                // Roof triangles can extend one metre beyond the bed cut.
                let reach =
                    (f64::from(ROOM_SIZE) * 0.5 + 1.) * (heading[0].abs() + heading[1].abs());
                let nearest = (across.abs() - reach).max(0.) / f64::from(width.max(1.));
                // The envelope bounds all cellular cosine phases in a tile.
                let t = ((nearest - 0.16) / 0.84).clamp(0., 1.);
                let envelope = 1. - t * t * (3. - 2. * t);
                let warmth =
                    cold.map_or(1., |field| 1. - field.0.into_iter().fold(1_f32, f32::min));
                envelope * f64::from(peak * warmth)
            }
        }
    }

    pub fn at(self, p: [f64; 2]) -> f64 {
        match self {
            Self::Fixed(rain) => rain,
            Self::Band {
                front,
                heading,
                width,
                peak,
                cold,
            } => {
                let target = [p[0], -p[1]];
                let rain = if let Some(field) = cold {
                    live_rain_at(peak, front, heading, width, target)
                        * (1. - field.at(living::uv(p.map(|v| v as f32))))
                } else {
                    rain_at(peak, front, heading, width, target)
                };
                f64::from(rain)
            }
        }
    }

    pub fn fraction(self, p: [f64; 2], budget: f64) -> f64 {
        if budget <= 0. {
            0.
        } else {
            (self.at(p) / budget).clamp(0., 1.)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runoff_admits_wet_edge_patches_even_when_the_room_centre_is_dry() {
        use distributed_game_world::weather::runoff::{
            Runoff, RunoffConfig, RunoffControls, RunoffHost,
        };
        use glam::{dvec2, dvec3, DVec2, DVec3};

        struct Roofs {
            rainfall: SurfaceRain,
            points: [[f64; 2]; 2],
        }
        impl RunoffHost for Roofs {
            fn surface(&mut self, i: usize, uv: DVec2) -> DVec3 {
                let [x, y] = self.points[i];
                dvec3(x + uv.x * 0.16, 2. - uv.y * 0.08, y + uv.y * 0.16)
            }
            fn area(&self, _: usize) -> Option<f64> {
                Some(0.24)
            }
            fn visibility(&self, i: usize) -> f64 {
                self.rainfall
                    .fraction(self.points[i], self.rainfall.budget())
            }
        }
        for (distance, live) in [(105., true), (90., true), (105., false)] {
            let rainfall = SurfaceRain::Band {
                front: [distance, 0.],
                heading: [1., 0.],
                width: 98.,
                peak: 1.,
                cold: live.then_some(WaterField([0.; 4])),
            };
            let mut host = Roofs {
                rainfall,
                points: [[19.5, 0.], [-19.5, 0.]],
            };
            let budget = rainfall.budget();
            assert!(budget > 0.018);
            assert!(rainfall.at(host.points[0]) > 0.018);
            assert_eq!(rainfall.at(host.points[1]), 0.);
            assert_eq!(rainfall.at([0.; 2]) > 0., distance < 98.);
            let mut solver = Runoff::new(RunoffConfig {
                surfaces: 2,
                seed: 123,
                capacity: 96,
                direct_rain: true,
            })
            .unwrap();
            for _ in 0..120 {
                solver
                    .update(
                        RunoffControls {
                            rain: budget * 0.72,
                            water: 0.8,
                            wind: dvec2(0., 0.),
                        },
                        0.05,
                        &mut host,
                    )
                    .unwrap();
                assert!(solver
                    .drops()
                    .iter()
                    .all(|p| p.surface != Some(1) && p.source != Some(1) && p.position.x > 0.));
            }
            assert!(solver.stats().spawned > 0);
        }
    }

    #[test]
    fn runoff_band_keeps_temperature_and_rain_continuous_through_signed_rebases() {
        use distributed_game_world::ecology::{LANE, SPACING};
        let west = SurfaceRain::Band {
            front: [105., 0.],
            heading: [1., 0.],
            width: 98.,
            peak: 1.,
            cold: Some(WaterField([0., 0.25, 0., 0.25])),
        };
        let east = SurfaceRain::Band {
            front: [65. + SPACING, LANE],
            heading: [1., 0.],
            width: 98.,
            peak: 1.,
            cold: Some(WaterField([0.25, 0.5, 0.25, 0.5])),
        };
        let left = west.at([20., 0.]);
        let right = east.at([-20., 0.]);
        assert!((left - right).abs() < 1e-6);
        assert!((west.budget() * west.fraction([20., 0.], west.budget()) - left).abs() < 1e-9);
        assert!((east.budget() * east.fraction([-20., 0.], east.budget()) - right).abs() < 1e-9);
        let frozen = SurfaceRain::Band {
            front: [0., 0.],
            heading: [1., 0.],
            width: 98.,
            peak: 1.,
            cold: Some(WaterField([1.; 4])),
        };
        assert_eq!(frozen.budget(), 0.);
        assert_eq!(frozen.at([0.; 2]), 0.);
        let manual = SurfaceRain::Fixed(0.55);
        assert_eq!(manual.budget(), 0.55);
        assert_eq!(manual.fraction([-20., 20.], manual.budget()), 1.);
    }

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
