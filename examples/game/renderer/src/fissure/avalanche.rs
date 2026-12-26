//! A deterministic ash run in a dry volcanic channel. The gas travels
//! over the melt and spills up its walls. All collision stays with the cut.
use super::{active, key, PitRoomContext, PitRoomLayout, Quality, LAVA_LEVEL};
use distributed_game_world::combustion::{AshFlow, AshLobe};
use game_sim::mobpit::{Hole, RoomTerrain};

const CELL: f32 = 0.5;
const MARGIN: f32 = 6.;

/// A small, immutable height patch around the hot cut. It samples the same
/// terrain triangles and stone/ramps used by the room and avoids scanning
/// solids during the ash simulation. The smooth interpolation softens the
/// contact fan as a wide cloud crosses a cliff or stepping stone.
struct AshGround {
    origin: [f32; 2],
    width: usize,
    height: usize,
    levels: Vec<f32>,
}

impl AshGround {
    fn new(hole: &Hole, layout: &PitRoomLayout, terrain: &RoomTerrain) -> Self {
        let low = [terrain.min_x, terrain.min_y];
        let high = [
            low[0] + f32::from(terrain.nx - 1) * terrain.cell,
            low[1] + f32::from(terrain.ny - 1) * terrain.cell,
        ];
        let origin = [
            (hole.x0 - MARGIN).max(low[0]),
            (hole.y0 - MARGIN).max(low[1]),
        ];
        let finish = [
            (hole.x1 + MARGIN).min(high[0]),
            (hole.y1 + MARGIN).min(high[1]),
        ];
        let width = ((finish[0] - origin[0]) / CELL).ceil() as usize + 1;
        let height = ((finish[1] - origin[1]) / CELL).ceil() as usize + 1;
        let mut levels = Vec::with_capacity(width * height);
        for row in 0..height {
            for column in 0..width {
                let x = (origin[0] + column as f32 * CELL).min(high[0]);
                let y = (origin[1] + row as f32 * CELL).min(high[1]);
                let mut level = terrain.surface(x, y).map_or(LAVA_LEVEL, |p| p.0);
                let inside = |x0: f32, y0: f32, x1: f32, y1: f32| {
                    (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
                };
                for platform in &layout.platforms {
                    if inside(platform.x0, platform.y0, platform.x1, platform.y1) {
                        level = level.max(platform.height);
                    }
                }
                for ramp in &layout.ramps {
                    if inside(ramp.x0, ramp.y0, ramp.x1, ramp.y1) {
                        let u = (x - ramp.x0) / (ramp.x1 - ramp.x0).max(0.001);
                        let v = (y - ramp.y0) / (ramp.y1 - ramp.y0).max(0.001);
                        let climb = match ramp.uphill {
                            0 => u,
                            1 => 1. - u,
                            2 => v,
                            _ => 1. - v,
                        };
                        level = level.max(ramp.height * climb.clamp(0., 1.));
                    }
                }
                levels.push(level);
            }
        }
        Self {
            origin,
            width,
            height,
            levels,
        }
    }

    fn at(&self, x: f64, y: f64) -> f64 {
        let axis = |p: f64, origin: f32, n: usize| {
            let u = ((p - f64::from(origin)) / f64::from(CELL)).clamp(0., (n - 1) as f64);
            let i = (u.floor() as usize).min(n.saturating_sub(2));
            let f = u - i as f64;
            (i, f * f * (3. - 2. * f))
        };
        let (i, u) = axis(x, self.origin[0], self.width);
        let (j, v) = axis(y, self.origin[1], self.height);
        let i1 = (i + 1).min(self.width - 1);
        let j1 = (j + 1).min(self.height - 1);
        let sample = |x, y| f64::from(self.levels[y * self.width + x]);
        let mix = |a, b, t| a + (b - a) * t;
        mix(
            mix(sample(i, j), sample(i1, j), u),
            mix(sample(i, j1), sample(i1, j1), u),
            v,
        )
    }

    fn settle(&self, lobe: &mut AshLobe) {
        let level = self.at(lobe.center[0], lobe.center[2]);
        // The dense head and its thinner basal roll touch the actual surface.
        // Suspended backwash and drifting ash keep their rise history but
        // cannot spend their visible mass underneath a bank or stepping stone.
        if lobe.basal > 0.5 {
            let lift = if lobe.basal > 0.8 { 0.392 } else { 0.203 };
            lobe.center[1] = level + lift * lobe.radius[1];
        } else {
            lobe.center[1] = lobe.center[1].max(level + 0.45 * lobe.radius[1]);
        }
    }
}

pub(crate) struct Avalanche {
    pub center: [f32; 2],
    flow: AshFlow,
    ground: AshGround,
    phase: f64,
}

impl Avalanche {
    pub(crate) fn new(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
    ) -> Option<Self> {
        let (i, h) = layout
            .holes
            .iter()
            .enumerate()
            .filter(|(i, _)| active(ctx, layout, *i))
            .max_by(|(_, a), (_, b)| {
                ((a.x1 - a.x0) * (a.y1 - a.y0)).total_cmp(&((b.x1 - b.x0) * (b.y1 - b.y0)))
            })?;
        let seed = key(ctx, i);
        let [dx, dy] = [h.x1 - h.x0, h.y1 - h.y0];
        let width = f64::from(dx.min(dy));
        let center = [(h.x0 + h.x1) * 0.5, (h.y0 + h.y1) * 0.5];
        let path = (0..=6)
            .map(|n| {
                let t = f64::from(n) / 6.;
                let along = (t - 0.5) * if seed & 0x100 == 0 { 0.94 } else { -0.94 };
                let bend = (t * 8.31 + f64::from(seed & 15)).sin() * 0.156;
                let [u, v] = if dx > dy {
                    [along, bend]
                } else {
                    [bend, along]
                };
                [
                    f64::from(center[0]) + u * f64::from(dx),
                    f64::from(LAVA_LEVEL) + 1.18 * (1. - t).powi(2) + 0.36,
                    f64::from(center[1]) + v * f64::from(dy),
                ]
            })
            .collect();
        let duration = (f64::from(dx.max(dy)) / 2.5).clamp(4.6, 12.);
        let flow = AshFlow::new(
            seed,
            Quality::Balanced,
            path,
            (width * 0.64).clamp(1.65, 4.7),
            duration,
        )
        .ok()?;
        Some(Self {
            center,
            flow,
            ground: AshGround::new(h, layout, terrain),
            phase: f64::from(seed % 881) * 0.01,
        })
    }

    pub(crate) fn sample(
        &mut self,
        seconds: f64,
        wind: [f32; 2],
        rain: f32,
        reduced: bool,
    ) -> Result<&[AshLobe], &'static str> {
        let t = if reduced {
            self.flow.duration * 0.61
        } else {
            (seconds + self.phase).rem_euclid(self.flow.duration * 1.85)
        };
        self.flow.intensity = 1.08 - 0.59 * f64::from(rain.clamp(0., 1.));
        self.flow.wind = wind.map(|v| f64::from(v) * 0.21);
        let ground = &self.ground;
        self.flow.update(t, |x, y| Some(ground.at(x, y)))?;
        for lobe in &mut self.flow.lobes {
            ground.settle(lobe);
        }
        Ok(&self.flow.lobes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, Platform, Ramp, DEFAULT_SEED, TERRAIN_HOLE};

    #[test]
    fn ash_support_includes_lava_banks_stones_and_ramps() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        };
        let mut layout = pit_room(&ctx);
        let hole = Hole {
            x0: -1.,
            x1: 1.,
            y0: -3.,
            y1: 3.,
        };
        layout.holes = vec![hole];
        layout.platforms = vec![Platform {
            x0: -0.5,
            x1: 0.5,
            y0: -0.5,
            y1: 0.5,
            height: 0.6,
        }];
        layout.ramps = vec![Ramp {
            x0: 2.,
            x1: 3.,
            y0: -0.5,
            y1: 0.5,
            height: 1.,
            uphill: 0,
            degrees: 45,
        }];
        let mut heights = Vec::new();
        for y in 0..21 {
            for x in 0..21 {
                heights.push(if hole.contains(x as f32 * 0.5 - 5., y as f32 * 0.5 - 5.) {
                    TERRAIN_HOLE
                } else {
                    0.2
                });
            }
        }
        let terrain = RoomTerrain {
            min_x: -5.,
            min_y: -5.,
            cell: 0.5,
            nx: 21,
            ny: 21,
            heights,
        };
        let field = AshGround::new(&hole, &layout, &terrain);
        assert!((field.at(0., 2.) - f64::from(LAVA_LEVEL)).abs() < 1e-6);
        assert!((field.at(0., 0.) - 0.6).abs() < 1e-6);
        assert!((field.at(3.5, 2.) - 0.2).abs() < 1e-6);
        assert!((field.at(3., 0.) - 1.).abs() < 1e-6);
        let a = field.at(1.5 - 0.0001, 2.);
        let b = field.at(1.5 + 0.0001, 2.);
        assert!((a - b).abs() < 0.001);
        let mut cloud = AshLobe {
            center: [0., -1.5, 0.],
            radius: [0.5, 0.4, 0.5],
            mass: 1.,
            basal: 0.97,
            direction: [0., 1.],
            tilt: 0.,
        };
        field.settle(&mut cloud);
        assert!((cloud.center[1] - (0.6 + 0.4 * 0.392)).abs() < 1e-6);
        cloud.basal = 0.07;
        cloud.center[1] = 2.;
        field.settle(&mut cloud);
        assert_eq!(cloud.center[1], 2.);
    }

    #[test]
    fn ash_head_stays_in_the_seeded_cut_and_restarts_without_clock_drift() {
        let mut seen = 0;
        for x in -10..=10 {
            for y in -10..=10 {
                let ctx = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                let layout = pit_room(&ctx);
                if !layout
                    .holes
                    .iter()
                    .enumerate()
                    .any(|(i, _)| active(&ctx, &layout, i))
                {
                    continue;
                }
                let ground = terrain(&ctx);
                let Some(mut run) = Avalanche::new(&ctx, &layout, &ground) else {
                    continue;
                };
                let [cx, cy] = run.center;
                assert!(layout
                    .holes
                    .iter()
                    .any(|h| (h.x0..=h.x1).contains(&cx) && (h.y0..=h.y1).contains(&cy)));
                let period = run.flow.duration * 1.85;
                let t = period - run.phase + 0.39 * period;
                assert!(run
                    .sample(t, [3., 1.], 0., false)
                    .unwrap()
                    .iter()
                    .any(|l| l.mass > 0.02));
                for lobe in &run.flow.lobes {
                    let floor = run.ground.at(lobe.center[0], lobe.center[2]);
                    assert!(lobe.center[1].is_finite());
                    assert!(lobe.center[1] > floor);
                }
                let front = run.flow.state.front;
                let [x, _, y] = front.map(|x| x as f32);
                assert!(layout
                    .holes
                    .iter()
                    .any(|h| (h.x0..=h.x1).contains(&x) && (h.y0..=h.y1).contains(&y)));
                run.sample(t + period, [3., 1.], 0., false).unwrap();
                assert!(run
                    .flow
                    .state
                    .front
                    .iter()
                    .zip(front)
                    .all(|(a, b)| (a - b).abs() < 1e-4));
                seen += 1;
            }
        }
        assert!(seen > 8);
    }
}
